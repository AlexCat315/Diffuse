//! `Editor/Sources/EditorCore/Application/AI/AIRequests.swift`.
//!
//! Natural-language requests, commit policies, plans, and confirmation resolution.

use std::collections::BTreeSet;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use diffuse_ai::planning::proposal::Proposal;
use diffuse_ai::planning::scene_edit_plan_executor::SceneEditPlanExecutor;
use diffuse_ai::session::session::Session;
use diffuse_ai::session::signal::Signal;
use diffuse_intent::BuiltInTypedCapabilityCatalog;
use diffuse_intent::planning::intent_ir::IntentSource;

use diffuse_intent::intent_runtime_coordinator::CapabilityInvocationResult;
use diffuse_intent::invocation::capability_invocation::{
    ConfirmationAnswer, ConfirmationAnswerOutcome, ConfirmationResolution,
};
use diffuse_intent::invocation::capability_invocation_planning::CapabilityInvocationContext;
use diffuse_intent::pipeline::commit_pipeline::{
    CommitDecision, CommitEntry, CommitHandlerError, CommitRequest,
};
use diffuse_intent::transactions::transaction_ir::TransactionIR;
use diffuse_intent::transactions::transaction_ir::TransactionOperation;

use crate::ai::chat::ai_chat_message::{AIChatAssistantState, AIChatMessage, AIChatMessageRole};
use crate::ai::chat::editor_agent_task_service::{EditorAgentTaskPhase, EditorAgentTaskTarget};
use crate::ai::chat::editor_ai_request_policy::{EditorAIRequestPolicy, EditorPlanSubmissionError};
use crate::application::editor_application::{EditorApplication, SendableAppHandle};
use crate::application::plugins::editor_plugin_capability_error::EditorPluginCapabilityError;
use crate::state::editor_reducer::EditorAction;
use crate::state::editor_state::EditorConsoleSeverity;
use crate::state::workspace::editor_workbench_state::EditorIssueTarget;

type RequestFailure = Box<dyn std::error::Error + Send + Sync>;

enum AgentRequestEvent {
    PluginsReady(Result<(), String>),
    Finished(Result<Box<Proposal>, String>),
}

#[derive(Default)]
struct AgentRequestUpdates {
    event: Option<AgentRequestEvent>,
    progress: Option<String>,
    context_warnings: Vec<(String, String)>,
}

pub(crate) struct ActiveAgentRequest {
    target: EditorAgentTaskTarget,
    signal: Signal,
    started: Instant,
    cancelled: Arc<AtomicBool>,
    updates: Arc<Mutex<AgentRequestUpdates>>,
    session: Option<Arc<Session>>,
}

impl ActiveAgentRequest {
    pub(crate) fn cancel(self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(session) = self.session {
            session.cancel_active_run();
        }
    }
}

impl EditorApplication {
    pub fn is_ai_available(&self) -> bool {
        self.session.borrow().is_some()
    }

    /// Reports acceptance so a composing surface can keep a rejected draft.
    pub fn submit_natural_language_intent(self: &Rc<Self>, text: &str) -> bool {
        if text.trim().is_empty() || !self.is_active() {
            return false;
        }
        let settings = self.store.ai_settings();
        let request_running = self.agent_execution.borrow().request_id.is_some();
        let rejection = if !self.is_scene_authoring_enabled() {
            Some("Stop simulation before submitting a scene-editing request.")
        } else if let Some(message) = EditorAIRequestPolicy::rejection_message(
            self.store.pending_confirmation_request().is_some(),
            request_running,
        ) {
            Some(message)
        } else if !self.is_ai_available() {
            Some(if settings.is_enabled() {
                "The configured AI provider has no usable credential."
            } else {
                "No AI provider configured."
            })
        } else {
            None
        };
        if let Some(message) = rejection {
            self.store
                .dispatch(EditorAction::SetAIStatusMessage(Some(message.into())));
            return false;
        }

        let target = EditorAgentTaskTarget::new(
            self.store.state().document.identity,
            self.store.scene_revision(),
            self.store.content(),
            self.store.selected_entity_ids(),
            self.store.selected_entity_id(),
        );
        let Some(task) = self
            .agent_task_service
            .borrow_mut()
            .begin(text, target.clone())
        else {
            self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                EditorAIRequestPolicy::REQUEST_IN_FLIGHT_MESSAGE.into(),
            )));
            return false;
        };
        let user = AIChatMessage::with_default_id(AIChatMessageRole::User, text, None);
        let assistant = AIChatMessage::with_default_id(
            AIChatMessageRole::Assistant,
            "",
            Some(AIChatAssistantState::Thinking),
        );
        let updates: Arc<Mutex<AgentRequestUpdates>> = Arc::default();
        let cancelled = Arc::new(AtomicBool::new(false));
        let gate = {
            let mut execution = self.agent_execution.borrow_mut();
            execution.in_flight = Some(ActiveAgentRequest {
                target,
                signal: Signal::NaturalLanguage {
                    text: text.to_owned(),
                    locale: self
                        .store
                        .language()
                        .lproj_name()
                        .unwrap_or_else(|| "en".into()),
                },
                started: Instant::now(),
                cancelled: cancelled.clone(),
                updates: updates.clone(),
                session: None,
            });
            execution.request_id = Some(task.id);
            execution.assistant_message_id = Some(assistant.id.clone());
            execution.worker_gate.clone()
        };
        self.store
            .dispatch(EditorAction::SetAIStatusMessage(Some("Planning...".into())));
        self.store.dispatch(EditorAction::AppendChatMessage(user));
        self.store
            .dispatch(EditorAction::AppendChatMessage(assistant));
        self.store.dispatch(EditorAction::SetAgentTasks(
            self.agent_task_service.borrow().tasks().to_vec(),
        ));

        let plugins = self.plugin_session.manager.clone();
        let projection_pending = self.plugin_session.runtime_projection_pending.clone();
        let startup = self.plugin_session.state().bundled_startup.take();
        let wake = self.background_display_waker();
        let worker = std::thread::Builder::new()
            .name("editor-agent-activation".into())
            .spawn(move || {
                let _guard = gate
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(startup) = startup {
                    let _ = startup.join();
                }
                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                let outcome = plugins.activate_event("onAIChat").and_then(|_| {
                    if settings.provider_id.is_empty() || cancelled.load(Ordering::Acquire) {
                        Ok(())
                    } else {
                        plugins.activate_event(&format!("onAIProvider:{}", settings.provider_id))
                    }
                });
                projection_pending.store(true, Ordering::Release);
                if !cancelled.load(Ordering::Acquire) {
                    updates
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .event = Some(AgentRequestEvent::PluginsReady(
                        outcome.map_err(|error| error.to_string()),
                    ));
                }
                wake();
            });
        if let Err(error) = worker {
            self.finish_agent_request(Err(error.to_string()));
        }
        true
    }

    pub(crate) fn poll_agent_request(self: &Rc<Self>) {
        if !self.is_active() {
            return;
        }
        self.agent_host_calls.poll(self);
        let (event, progress, warnings, assistant_id) = {
            let execution = self.agent_execution.borrow();
            let Some(request) = &execution.in_flight else {
                return;
            };
            let mut updates = request
                .updates
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            (
                updates.event.take(),
                updates.progress.take(),
                std::mem::take(&mut updates.context_warnings),
                execution.assistant_message_id.clone(),
            )
        };
        self.report_agent_context_warnings(warnings);
        if let (Some(id), Some(progress)) = (assistant_id, progress) {
            self.store.dispatch(EditorAction::UpdateChatMessage {
                id,
                assistant_state: AIChatAssistantState::Streaming(progress),
            });
        }
        match event {
            Some(AgentRequestEvent::PluginsReady(result)) => {
                let projection = self.synchronize_plugins().map_err(|error| error.to_string());
                let result = result.and(projection);
                if let Err(error) = result.and_then(|()| self.start_agent_inference()) {
                    self.finish_agent_request(Err(error));
                }
            }
            Some(AgentRequestEvent::Finished(result)) => self.finish_agent_request(result),
            None => {}
        }
    }

    fn start_agent_inference(&self) -> Result<(), String> {
        let (target, signal, cancelled, updates, gate) = {
            let execution = self.agent_execution.borrow();
            let Some(request) = &execution.in_flight else {
                // Re-projecting an updated provider may have cancelled this turn.
                return Ok(());
            };
            (
                request.target.clone(),
                request.signal.clone(),
                request.cancelled.clone(),
                request.updates.clone(),
                execution.worker_gate.clone(),
            )
        };
        self.validate_agent_task_target(&target)
            .map_err(|error| error.to_string())?;
        let session = self
            .session
            .borrow()
            .clone()
            .ok_or_else(|| "The configured AI provider is unavailable.".to_owned())?;
        if let Some(request) = self.agent_execution.borrow_mut().in_flight.as_mut() {
            request.session = Some(session.clone());
        }
        let harness = self.agent_harness().map_err(|error| error.to_string())?;
        let mut scope = self.make_agent_workflow_scope(&target);
        let contexts = self.agent_context_reader(&target);
        let pending_setup = self.pending_ai_setup_task.borrow_mut().take();
        let pending_world = self.pending_world_observation_task.borrow_mut().take();
        let host = self.agent_host_calls.worker();
        let wake = self.background_display_waker();
        std::thread::Builder::new()
            .name("editor-agent-inference".into())
            .spawn(move || {
                let _guard = gate
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                for task in [pending_setup, pending_world].into_iter().flatten() {
                    let _ = task.join();
                }
                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                let read = contexts.read(Some(&cancelled));
                scope.agent.sections = read.sections;
                if cancelled.load(Ordering::Acquire) {
                    return;
                }
                updates
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .context_warnings = read.warnings;
                wake();
                let (driver, harness_id) = harness.map_or((None, None), |harness| {
                    (Some(harness.driver), Some(harness.id))
                });
                let progress = {
                    let cancelled = cancelled.clone();
                    let updates = updates.clone();
                    let wake = wake.clone();
                    move |text| {
                        if !cancelled.load(Ordering::Acquire) {
                            updates
                                .lock()
                                .unwrap_or_else(std::sync::PoisonError::into_inner)
                                .progress = Some(text);
                            wake();
                        }
                    }
                };
                let _host_binding = host.bind(cancelled.clone());
                let outcome = session
                    .set_harness(driver, harness_id)
                    .and_then(|()| session.set_workflow_scope(scope))
                    .and_then(|()| {
                        session.process_cancellable(&signal, Some(&progress), Some(&cancelled))
                    });
                if !cancelled.load(Ordering::Acquire) {
                    updates
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .event = Some(AgentRequestEvent::Finished(
                        outcome.map(Box::new).map_err(|error| error.to_string()),
                    ));
                    wake();
                }
            })
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn finish_agent_request(&self, result: Result<Box<Proposal>, String>) {
        let Some(request) = self.agent_execution.borrow_mut().in_flight.take() else {
            return;
        };
        let failure = result.and_then(|proposal| {
            self.validate_agent_task_target(&request.target)
                .map_err(|error| error.to_string())?;
            self.apply_agent_proposal(*proposal, &request)
                .map_err(|error| error.to_string())
        });
        if let Err(message) = failure {
            let phase = if request.target.matches(
                &self.store.state().document.identity,
                self.store.scene_revision(),
            ) {
                EditorAgentTaskPhase::Failed
            } else {
                EditorAgentTaskPhase::Conflict
            };
            self.update_agent_task(phase, &message);
            self.store
                .dispatch(EditorAction::SetAIStatusMessage(Some(message.clone())));
            let mut execution = self.agent_execution.borrow_mut();
            execution.proposal = None;
            let assistant_id = execution.assistant_message_id.take();
            drop(execution);
            if let Some(id) = assistant_id {
                self.store.dispatch(EditorAction::UpdateChatMessage {
                    id,
                    assistant_state: AIChatAssistantState::Failed(message),
                });
            }
        }
        self.agent_execution.borrow_mut().request_id = None;
    }

    fn apply_agent_proposal(
        &self,
        proposal: Proposal,
        request: &ActiveAgentRequest,
    ) -> Result<(), RequestFailure> {
        if proposal.plan.is_empty() && proposal.capability_drafts.is_empty() {
            self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                "No scene changes.".into(),
            )));
            let assistant_id = self
                .agent_execution
                .borrow_mut()
                .assistant_message_id
                .take();
            if let Some(id) = assistant_id {
                let reply = if proposal.plan.summary.is_empty() {
                    "No scene changes needed.".to_owned()
                } else {
                    proposal.plan.summary.clone()
                };
                self.store.dispatch(EditorAction::UpdateChatMessage {
                    id,
                    assistant_state: AIChatAssistantState::Replied(reply),
                });
            }
            self.update_agent_task(EditorAgentTaskPhase::Completed, &proposal.plan.summary);
            if let Some(session) = &request.session {
                session.record_outcome(&proposal.tool_use_id, "Acknowledged.", Some(&proposal.id));
            }
            return Ok(());
        }

        let scene_revision = self.scene.revision();
        let scene = self.scene.scene();
        let transaction = if let Some(plugin) = proposal
            .capability_drafts
            .iter()
            .find_map(|draft| draft.source_plugin_id.as_deref())
        {
            let executor = self
                .plugin_capability_executor
                .borrow()
                .clone()
                .ok_or_else(|| EditorPluginCapabilityError::PluginNotEnabled(plugin.into()))?;
            let snapshot = proposal
                .capability_exposure_snapshot
                .as_ref()
                .ok_or(EditorPluginCapabilityError::MissingExposureSnapshot)?;
            let queries =
                self.make_plugin_query_snapshots(&proposal.capability_drafts, scene_revision)?;
            executor.build_transaction(
                &proposal.plan.summary,
                proposal.plan.reasoning.as_deref(),
                &proposal.capability_drafts,
                snapshot,
                &scene,
                scene_revision,
                &queries,
                proposal.approval_policy,
            )?
        } else {
            SceneEditPlanExecutor::new().build_transaction(
                &proposal.plan,
                &scene,
                Some(scene_revision),
                proposal.approval_policy,
                proposal.capability_exposure_snapshot.as_ref(),
                &BuiltInTypedCapabilityCatalog::registry(),
            )?
        };

        self.log_console(
            &format!("AI inference: {}ms", request.started.elapsed().as_millis()),
            EditorConsoleSeverity::Info,
            Some(proposal.plan.summary.clone()),
            None,
            None,
        );
        let context = self.make_capability_invocation_context(
            IntentSource::Ai,
            proposal.confidence,
            Vec::new(),
        );
        {
            let mut execution = self.agent_execution.borrow_mut();
            execution.confidence = proposal.confidence;
            execution.semantic_intent = Some(proposal.semantic_intent.clone());
            execution.approval_policy = Some(proposal.approval_policy);
            execution.proposal = Some(proposal);
        }
        self.submit_plan_transaction(&transaction, Some(context), CommitEntry::Ui)?;
        Ok(())
    }

    pub(crate) fn cancel_agent_transport(&self) {
        let request = self.agent_execution.borrow_mut().in_flight.take();
        if let Some(request) = request {
            request.cancel();
        }
    }
}

impl EditorApplication {
    /// Entry policies for every plan submission (UI, MCP, headless). Called
    /// once at construction; the pipeline runs them before the standard
    /// capability gates so denial precedence matches the previous pre-flight
    /// checks, and the gates still always run.
    pub fn install_commit_policies(self: &std::rc::Rc<Self>) {
        {
            let app = SendableAppHandle(std::rc::Rc::downgrade(self));
            self.intent_coordinator
                .register_commit_policy(std::sync::Arc::new(move |request: CommitRequest| {
                    let Some(app) = app.upgrade() else {
                        return Ok(CommitDecision::Proceed(request));
                    };
                    if app.store.pending_confirmation_request().is_some() {
                        return Err(Box::new(EditorPlanSubmissionError::PendingConfirmation));
                    }
                    Ok(CommitDecision::Proceed(request))
                }));
        }
        {
            let app = SendableAppHandle(std::rc::Rc::downgrade(self));
            self.intent_coordinator
                .register_commit_policy(std::sync::Arc::new(move |request: CommitRequest| {
                    let Some(app) = app.upgrade() else {
                        return Ok(CommitDecision::Proceed(request));
                    };
                    let locked: Vec<u64> = app
                        .referenced_existing_entity_ids(&request.transaction)
                        .into_iter()
                        .filter(|id| app.scene.is_entity_locked(*id))
                        .collect();
                    if !locked.is_empty() {
                        return Err(Box::new(EditorPlanSubmissionError::LockedEntities(locked)));
                    }
                    Ok(CommitDecision::Proceed(request))
                }));
        }
    }

    /// `submitPlanTransaction(_:capabilityContext:entry:)`.
    pub fn submit_plan_transaction(
        &self,
        transaction: &TransactionIR,
        capability_context: Option<CapabilityInvocationContext>,
        entry: CommitEntry,
    ) -> Result<CapabilityInvocationResult, CommitHandlerError> {
        self.run_plan_transaction(transaction, capability_context, entry)
    }

    /// `runPlanTransaction(_:capabilityContext:entry:)` — submits, applies the
    /// result, and records the confirmation target set when review is required.
    pub fn run_plan_transaction(
        &self,
        transaction: &TransactionIR,
        capability_context: Option<CapabilityInvocationContext>,
        entry: CommitEntry,
    ) -> Result<CapabilityInvocationResult, CommitHandlerError> {
        // Pending-confirmation and entity-lock checks live in the registered
        // commit policies; the target set is still computed here for
        // confirmation bookkeeping.
        let target_entity_ids = self.referenced_existing_entity_ids(transaction);
        let mut context = self.make_execution_context();
        let result = self.intent_coordinator.submit_plan(
            transaction,
            &mut context,
            capability_context,
            entry,
        )?;
        if result.disposition == diffuse_intent::intent_runtime_coordinator::CapabilityInvocationDisposition::ConfirmationRequested
        {
            self.agent_execution.borrow_mut().confirmation_target_entity_ids = target_entity_ids;
        }
        self.apply_invocation_result(&result, &mut context);
        Ok(result)
    }

    /// `referencedExistingEntityIDs(in:)` — every existing entity whose state or
    /// hierarchy the transaction directly references. Parent IDs matter as well:
    /// spawning or moving a child changes the locked parent's hierarchy even
    /// when the child itself is new.
    pub(crate) fn referenced_existing_entity_ids(
        &self,
        transaction: &TransactionIR,
    ) -> BTreeSet<u64> {
        let mut result: BTreeSet<u64> = BTreeSet::new();
        let scene = self.scene.scene();

        let insert_parent = |result: &mut BTreeSet<u64>, raw_id: u64| {
            let Some(entity) = self.entity_id(Some(raw_id)) else {
                return;
            };
            if !scene.contains(entity) {
                return;
            }
            if let Some(parent) = scene.parent(entity) {
                result.insert(parent.raw_value());
            }
        };

        for operation in &transaction.operations {
            let TransactionOperation::Scene(mutation) = operation else {
                continue;
            };
            if let Some(entity_id) = mutation.entity_id() {
                result.insert(entity_id);
            }
            match mutation {
                diffuse_intent::transactions::transaction_ir::SceneMutation::SpawnImportedMeshEntity {
                    parent_id,
                    ..
                }
                | diffuse_intent::transactions::transaction_ir::SceneMutation::SpawnEmptyEntity {
                    parent_id,
                    ..
                }
                | diffuse_intent::transactions::transaction_ir::SceneMutation::SpawnLightEntity {
                    parent_id,
                    ..
                }
                | diffuse_intent::transactions::transaction_ir::SceneMutation::SpawnCameraEntity {
                    parent_id,
                    ..
                } => {
                    if let Some(parent_id) = parent_id {
                        result.insert(*parent_id);
                    }
                }
                diffuse_intent::transactions::transaction_ir::SceneMutation::MoveEntity {
                    entity_id,
                    parent_id,
                    ..
                } => {
                    insert_parent(&mut result, *entity_id);
                    if let Some(parent_id) = parent_id {
                        result.insert(*parent_id);
                    }
                }
                diffuse_intent::transactions::transaction_ir::SceneMutation::DeleteEntity {
                    entity_id,
                } => {
                    insert_parent(&mut result, *entity_id);
                    if let Some(entity) = self.entity_id(Some(*entity_id))
                        && scene.contains(entity)
                    {
                        result.extend(scene.children(entity).into_iter().map(|child| child.raw_value()));
                    }
                }
                _ => {}
            }
        }
        result
    }

    /// `resolvePendingConfirmation(pickedOptionIDsByQuestionID:)`.
    pub fn resolve_pending_confirmation_selections(
        &self,
        selections: &std::collections::BTreeMap<String, String>,
    ) {
        let Some(request) = self.store.pending_confirmation_request() else {
            self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                "No confirmation request is pending.".into(),
            )));
            return;
        };
        if request.questions.is_empty() {
            self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                "No confirmation request is pending.".into(),
            )));
            return;
        }
        let mut answers: Vec<ConfirmationAnswer> = Vec::new();
        for question in &request.questions {
            let Some(picked_option_id) = selections.get(&question.id) else {
                self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                    "Choose an option for every confirmation item before continuing.".into(),
                )));
                return;
            };
            if !question
                .options
                .iter()
                .any(|option| &option.id == picked_option_id)
            {
                self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                    "Choose an option for every confirmation item before continuing.".into(),
                )));
                return;
            }
            let normalized = picked_option_id.to_lowercase();
            let outcome =
                if ["skip", "discard", "reject", "deny", "cancel"].contains(&normalized.as_str()) {
                    ConfirmationAnswerOutcome::Skipped
                } else {
                    ConfirmationAnswerOutcome::Accepted
                };
            let mut answer = ConfirmationAnswer::new(question.id.clone(), outcome);
            answer.picked_option_id = Some(picked_option_id.clone());
            answers.push(answer);
        }
        self.resolve_pending_confirmation(&ConfirmationResolution::new(
            request.batch_id.clone(),
            request.correlation_id.clone(),
            answers,
            false,
        ));
    }

    /// `resolvePendingConfirmation(_:)` — refuses a locked target while a
    /// mutation is accepted, then applies the coordinator's result.
    pub(crate) fn resolve_pending_confirmation(&self, resolution: &ConfirmationResolution) {
        let locked_entity_ids: Vec<u64> = self
            .agent_execution
            .borrow()
            .confirmation_target_entity_ids
            .iter()
            .copied()
            .filter(|id| self.scene.is_entity_locked(*id))
            .collect();
        let accepts_any_mutation = resolution
            .answers
            .iter()
            .any(|answer| answer.outcome == ConfirmationAnswerOutcome::Accepted);
        if !locked_entity_ids.is_empty() && accepts_any_mutation {
            let labels = locked_entity_ids
                .iter()
                .map(u64::to_string)
                .collect::<Vec<_>>()
                .join(", ");
            self.store
                .dispatch(EditorAction::SetAIStatusMessage(Some(format!(
                    "The pending plan targets locked entities: {labels}. \
                 Discard this confirmation, unlock them, and submit the action again."
                ))));
            return;
        }
        let mut context = self.make_execution_context();
        let target = self
            .agent_task_service
            .borrow()
            .active_task()
            .map(|task| task.target.clone());
        let result = (|| {
            if accepts_any_mutation && let Some(target) = &target {
                self.validate_agent_task_target(target)?;
            }
            self.intent_coordinator
                .resolve_plan_confirmation(resolution, &mut context)
                .map_err(|error| {
                    crate::ai::editor_project_tools::EditorProjectToolError::new(error.to_string())
                })
        })();
        match result {
            Ok(result) => self.apply_invocation_result(&result, &mut context),
            // Keep review active so the user can discard a stale proposal.
            Err(error) => self
                .store
                .dispatch(EditorAction::SetAIStatusMessage(Some(error.to_string()))),
        }
    }

    /// `resolvePendingConfirmation(pickedOptionID:)`.
    pub fn resolve_pending_confirmation_picked_option(&self, picked_option_id: &str) {
        let Some(request) = self.store.pending_confirmation_request() else {
            self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                "No confirmation request is pending.".into(),
            )));
            return;
        };
        let selections: std::collections::BTreeMap<String, String> = request
            .questions
            .iter()
            .filter(|question| {
                question
                    .options
                    .iter()
                    .any(|option| option.id == picked_option_id)
            })
            .map(|question| (question.id.clone(), picked_option_id.to_string()))
            .collect();
        self.resolve_pending_confirmation_selections(&selections);
    }

    /// `acceptPendingConfirmation()` — picks each question's default option, or
    /// its first option when no default is set.
    pub fn accept_pending_confirmation(&self) {
        let Some(request) = self.store.pending_confirmation_request() else {
            self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                "No confirmation request is pending.".into(),
            )));
            return;
        };
        let selections: std::collections::BTreeMap<String, String> = request
            .questions
            .iter()
            .filter_map(|question| {
                let option_id = question
                    .default_option_id
                    .clone()
                    .or_else(|| question.options.first().map(|option| option.id.clone()))?;
                Some((question.id.clone(), option_id))
            })
            .collect();
        self.resolve_pending_confirmation_selections(&selections);
    }

    /// `skipPendingConfirmation()` — answers every question with the first
    /// skip/reject option and drops the review state.
    pub fn skip_pending_confirmation(&self) {
        let Some(request) = self.store.pending_confirmation_request() else {
            self.store.dispatch(EditorAction::SetAIStatusMessage(Some(
                "No confirmation request is pending.".into(),
            )));
            return;
        };
        let answers: Vec<ConfirmationAnswer> = request
            .questions
            .iter()
            .map(|question| {
                let option_id = question
                    .options
                    .iter()
                    .find(|option| {
                        ["skip", "discard", "reject", "deny", "cancel"]
                            .contains(&option.id.to_lowercase().as_str())
                    })
                    .map(|option| option.id.clone());
                let mut answer = ConfirmationAnswer::new(
                    question.id.clone(),
                    ConfirmationAnswerOutcome::Skipped,
                );
                answer.picked_option_id = option_id;
                answer
            })
            .collect();
        self.resolve_pending_confirmation(&ConfirmationResolution::new(
            request.batch_id.clone(),
            request.correlation_id.clone(),
            answers,
            false,
        ));
        // A staging record that never reached the pipeline (or failed to
        // resolve) still has to leave review; the pipeline clears it itself on
        // the discard path, so this only runs for the leftover case.
        if self.store.pending_confirmation_request().is_some() {
            self.drop_agent_execution();
        }
    }

    /// The bookkeeping `skipPendingConfirmation` performs when the pipeline
    /// never owned the request.
    fn drop_agent_execution(&self) {
        self.cancel_agent_transport();
        self.store
            .dispatch(EditorAction::SetPendingConfirmationRequest(None));
        self.store.dispatch(EditorAction::SetAgentCanvas(None));
        let mut exec = self.agent_execution.borrow_mut();
        exec.assistant_message_id = None;
        exec.proposal = None;
        exec.request_id = None;
    }

    /// `logConsole` convenience for the confirmation paths.
    pub(crate) fn log_plan_error(&self, message: &str, detail: String) {
        self.log_console(
            message,
            EditorConsoleSeverity::Error,
            Some(detail),
            Option::<EditorIssueTarget>::None,
            None,
        );
    }
}

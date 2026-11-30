//! `Editor/Tests/EditorCoreTests/EditorAgentTransactionTests.swift`.
//!
//! Agent plans commit through the manual undo history, keep the selection they
//! were captured with, and cannot apply over a scene the user changed while the
//! review was open. Replacing the document cancels pending tasks.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use diffuse_ai::planning::proposal::Proposal;
use diffuse_ai::planning::scene_edit_plan::SceneEditPlan;
use diffuse_ai::planning::scene_edit_plan_executor::SceneEditPlanExecutor;
use diffuse_intent::planning::intent_ir::IntentSource;
use diffuse_intent::transactions::transaction_ir::TransactionApprovalPolicy;
use diffuse_intent::pipeline::commit_pipeline::CommitEntry;

use crate::ai::chat::editor_agent_task_service::{EditorAgentTaskPhase, EditorAgentTaskTarget};
use crate::application::editor_application::{EditorApplication, EditorApplicationOptions};
use crate::state::editor_reducer::EditorAction;
use crate::state::workspace::content::EditorContent;

fn directory() -> PathBuf {
    let path = std::env::temp_dir().join(diffuse_kernel::codable::new_uuid());
    fs::create_dir_all(&path).expect("project directory");
    path
}

fn launch(path: &PathBuf) -> Rc<EditorApplication> {
    EditorApplication::with_options(
        path.to_string_lossy().into_owned(),
        EditorApplicationOptions {
            seed_preview_scene: true,
            ..EditorApplicationOptions::default()
        },
    )
    .expect("launch editor")
}

/// Swift's `plan(entityID:)`.
fn plan(entity_id: u64) -> SceneEditPlan {
    let json = serde_json::json!({
        "summary": "Rename task target",
        "steps": [
            {"op": "set_name", "entity_id": format!("scene:{entity_id}"), "name": "Agent Target"}
        ]
    });
    serde_json::from_value(json).expect("decode plan")
}

fn begin(app: &Rc<EditorApplication>, entity_id: u64, plan: &SceneEditPlan) {
    let target = EditorAgentTaskTarget {
        document_id: app.store.state().document.identity,
        scene_revision: app.store.scene_revision(),
        content: EditorContent::Scene,
        selected_entity_ids: BTreeSet::from([entity_id]),
        primary_entity_id: Some(entity_id),
    };
    assert!(
        app
            .agent_task_service
            .borrow_mut()
            .begin("Rename target", target)
            .is_some()
    );
    app.agent_execution.borrow_mut().proposal = Some(Proposal::new(
        "fixture".to_string(),
        "Rename target".to_string(),
        plan.clone(),
    ));
}

#[test]
fn agent_changes_share_the_manual_history_and_captured_selection() {
    let path = directory();
    let app = launch(&path);
    let entity_id = app.scene.default_selection_id().expect("default selection");
    let original = app
        .scene
        .entity_summary(Some(entity_id))
        .expect("entity summary")
        .name;
    let plan = plan(entity_id);
    begin(&app, entity_id, &plan);

    app.store.dispatch(EditorAction::SetSelectedEntity(None));
    app.store.dispatch(EditorAction::SetContent(EditorContent::Files));
    let context = app.make_capability_invocation_context(IntentSource::Ai, 1.0, Vec::new());
    assert_eq!(context.selected_entity_id, Some(entity_id));

    let transaction = SceneEditPlanExecutor::new()
        .build_transaction_with_defaults(&plan, &app.scene.scene())
        .expect("build transaction");
    assert!(
        app.run_plan_transaction(&transaction, Some(context), CommitEntry::Ui)
            .is_ok()
    );
    if app.store.pending_confirmation_request().is_some() {
        app.accept_pending_confirmation();
    }
    assert_eq!(
        app.agent_task_service.borrow().tasks()[0].phase,
        EditorAgentTaskPhase::Applied
    );
    assert_eq!(
        app.scene
            .entity_summary(Some(entity_id))
            .expect("entity summary")
            .name,
        "Agent Target"
    );
    assert!(app.can_undo());
    app.undo();
    assert_eq!(
        app.scene
            .entity_summary(Some(entity_id))
            .expect("entity summary")
            .name,
        original
    );

    app.shutdown();
    let _ = fs::remove_dir_all(&path);
}

#[test]
fn review_rejects_a_changed_scene_and_document_replacement_cancels_tasks() {
    let path = directory();
    let app = launch(&path);
    let entity_id = app.scene.default_selection_id().expect("default selection");
    let plan = plan(entity_id);
    begin(&app, entity_id, &plan);

    let transaction = SceneEditPlanExecutor::new()
        .build_transaction(
            &plan,
            &app.scene.scene(),
            None,
            TransactionApprovalPolicy::RequiresApproval,
            None,
            &diffuse_intent::capabilities::built_in_typed_capabilities::BuiltInTypedCapabilityCatalog::registry(),
        )
        .expect("build transaction");
    assert!(
        app.run_plan_transaction(
            &transaction,
            Some(app.make_capability_invocation_context(IntentSource::Ai, 1.0, Vec::new())),
            CommitEntry::Ui,
        )
        .is_ok()
    );
    assert_eq!(
        app.agent_task_service.borrow().tasks()[0].phase,
        EditorAgentTaskPhase::AwaitingReview
    );
    assert!(app.scene.rename_entity(entity_id, "Manual Change"));
    app.accept_pending_confirmation();
    assert_eq!(
        app.scene
            .entity_summary(Some(entity_id))
            .expect("entity summary")
            .name,
        "Manual Change"
    );
    assert!(app.store.pending_confirmation_request().is_some());
    assert!(
        app.store
            .ai_status_message()
            .is_some_and(|message| message.contains("scene changed"))
    );
    app.skip_pending_confirmation();
    assert_eq!(
        app.agent_task_service.borrow().tasks()[0].phase,
        EditorAgentTaskPhase::Discarded
    );
    assert!(app.store.pending_confirmation_request().is_none());

    begin(&app, entity_id, &plan);
    let identity = app.store.state().document.identity;
    app.create_empty_scene();
    assert_eq!(
        app.agent_task_service.borrow().tasks()[0].phase,
        EditorAgentTaskPhase::Cancelled
    );
    assert_ne!(app.store.state().document.identity, identity);
    assert!(app.agent_task_service.borrow().active_task().is_none());

    app.shutdown();
    let _ = fs::remove_dir_all(&path);
}

#[path = "../../../../diffuse-ai/src/tests/ai_runtime/fixture_http.rs"]
#[allow(dead_code)]
mod inference_fixture;

fn streamed_plan(plan: serde_json::Value) -> inference_fixture::FixtureResponse {
    let start = serde_json::json!({
        "type": "content_block_start",
        "content_block": { "type": "tool_use", "id": "fixture_tool", "name": "execute_edit_plan" },
    });
    let delta = serde_json::json!({
        "type": "content_block_delta",
        "delta": { "type": "input_json_delta", "partial_json": plan.to_string() },
    });
    inference_fixture::FixtureResponse::json(
        format!("data: {start}\n\ndata: {delta}\n\ndata: [DONE]\n\n").into_bytes(),
    ).with_header("Content-Type", "text/event-stream")
}

fn poll_until(app: &Rc<EditorApplication>, condition: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(8);
    while !condition() {
        app.poll_watched_plugin_packages();
        assert!(
            std::time::Instant::now() < deadline,
            "agent request did not finish: {:?}",
            app.store.ai_status_message()
        );
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

#[test]
fn natural_language_requests_reach_review_and_keep_the_captured_target() {
    use crate::ai::chat::ai_chat_message::AIChatAssistantState;
    use diffuse_ai::session::session::Session;
    use diffuse_ai::session::session_config::SessionConfig;

    let path = directory();
    let app = launch(&path);
    let entity = app.scene.default_selection_id().expect("selected entity");
    app.store.dispatch(EditorAction::SetSelectedEntity(Some(entity)));
    let endpoint = inference_fixture::FixtureHttpServer::start_with(move |_, _| {
        streamed_plan(serde_json::json!({
            "summary": "Renamed fixture",
            "steps": [{
                "op": "set_name",
                "entity_id": format!("scene:{entity}"),
                "name": "Fixture Rename"
            }]
        }))
    });
    let mut config = SessionConfig::anthropic("loopback-fixture");
    config.base_url = endpoint.base_url().into();
    app.session.replace(Some(std::sync::Arc::new(Session::with_defaults(config))));

    assert!(app.submit_natural_language_intent("Rename the selected entity"));
    assert!(!app.submit_natural_language_intent("A second request"));
    app.store.dispatch(EditorAction::SetSelectedEntity(None));
    poll_until(&app, || app.agent_execution.borrow().request_id.is_none());

    assert_eq!(app.store.agent_tasks()[0].phase, EditorAgentTaskPhase::AwaitingReview, "{:?}", app.store.ai_status_message());
    assert!(app.store.chat_messages().iter().any(|message| matches!(
        message.assistant_state,
        Some(AIChatAssistantState::PendingConfirmation { .. })
    )));
    assert_ne!(app.scene.entity_summary(Some(entity)).unwrap().name, "Fixture Rename");
    assert!(!app.submit_natural_language_intent("Make another change before review"));
    app.accept_pending_confirmation();
    assert_eq!(app.scene.entity_summary(Some(entity)).unwrap().name, "Fixture Rename");
    assert!(app.can_undo());
    app.shutdown();
    let _ = fs::remove_dir_all(path);
}

#[test]
fn a_replaced_scene_drops_a_late_natural_language_reply() {
    use crate::ai::chat::ai_chat_message::AIChatAssistantState;
    use diffuse_ai::session::session::Session;
    use diffuse_ai::session::session_config::SessionConfig;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let path = directory();
    let app = launch(&path);
    let entered = Arc::new(AtomicBool::new(false));
    let release = Arc::new(AtomicBool::new(false));
    let endpoint = inference_fixture::FixtureHttpServer::start_with({
        let entered = entered.clone();
        let release = release.clone();
        move |_, _| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(6);
            entered.store(true, Ordering::Release);
            while !release.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            streamed_plan(serde_json::json!({ "summary": "Old document", "steps": [] }))
        }
    });
    let mut config = SessionConfig::anthropic("loopback-fixture");
    config.base_url = endpoint.base_url().into();
    app.session.replace(Some(Arc::new(Session::with_defaults(config))));
    assert!(app.submit_natural_language_intent("Check this scene"));
    poll_until(&app, || entered.load(Ordering::Acquire));
    app.create_empty_scene();
    release.store(true, Ordering::Release);
    poll_until(&app, || app.agent_execution.borrow().worker_gate.try_lock().is_ok());
    app.poll_watched_plugin_packages();
    assert!(app.agent_execution.borrow().request_id.is_none());
    assert_eq!(app.store.agent_tasks()[0].phase, EditorAgentTaskPhase::Cancelled);
    assert!(app.store.chat_messages().iter().all(|message| !matches!(
        message.assistant_state,
        Some(AIChatAssistantState::Replied(_) | AIChatAssistantState::PendingConfirmation { .. })
    )));
    assert!(app.store.pending_confirmation_request().is_none());
    app.shutdown();
    let _ = fs::remove_dir_all(path);
}

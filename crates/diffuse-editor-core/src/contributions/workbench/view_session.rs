//! Translation of
//! `Editor/Sources/EditorCore/Contributions/Workbench/ViewSession.swift`.

use std::collections::{BTreeMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use diffuse_plugin::contract::plugin_json::PluginJSON;
use diffuse_plugin::contribution::workbench::tree::{UINode, UINodeKind};
use diffuse_plugin::contribution::workbench::view::{PluginViewResult, UIEffect, UIEvent};
use std::error::Error;

use crate::application::plugins::ui_queue::PluginUIQueue;
use crate::contributions::workbench::contributed::{ContributedPanel, WorkbenchCatalog};
use crate::contributions::workbench::placements::ContributedDocumentView;

/// What a [`PluginViewSession`] shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginContentSource {
    Panel(ContributedPanel),
    Document(ContributedDocumentView, String),
}

impl PluginContentSource {
    pub fn plugin_id(&self) -> &str {
        match self {
            PluginContentSource::Panel(panel) => &panel.plugin_id,
            PluginContentSource::Document(view, _) => &view.plugin_id,
        }
    }

    pub fn key(&self) -> String {
        match self {
            PluginContentSource::Panel(panel) => format!("panel:{}", panel.id),
            PluginContentSource::Document(view, path) => {
                format!("document:{}.{}:{}", view.plugin_id, view.id, path)
            }
        }
    }

    /// Whether the catalog still contributes exactly this source.
    pub fn is_current(&self, catalog: &WorkbenchCatalog) -> bool {
        match self {
            PluginContentSource::Panel(panel) => catalog.panel(&panel.id) == Some(panel),
            PluginContentSource::Document(view, _) => catalog.document_views.contains(view),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct PluginViewSnapshot {
    pub ui: Option<UINode>,
    pub is_busy: bool,
    pub failure: Option<String>,
}

pub type PluginViewInvoke = Arc<
    dyn Fn(
            Option<&PluginJSON>,
            Option<&UIEvent>,
        ) -> Result<PluginViewResult, Box<dyn Error + Send + Sync>>
        + Send
        + Sync,
>;

/// The value both the session and the host read for one view. Hosted sessions
/// invoke capabilities on a worker in the order the UI sent them.
pub struct PluginViewSession {
    source: PluginContentSource,
    invoke: PluginViewInvoke,
    ui_queue: Arc<PluginUIQueue>,
    state: Mutex<SessionState>,
    effect_handler: Mutex<Option<Arc<dyn Fn(Vec<UIEffect>) + Send + Sync>>>,
    observers: Mutex<BTreeMap<u64, Arc<dyn Fn() + Send + Sync>>>,
    next_observer: AtomicU64,
}

struct SessionState {
    snapshot: PluginViewSnapshot,
    values: BTreeMap<String, PluginJSON>,
    plugin_values: BTreeMap<String, PluginJSON>,
    state_json: Option<PluginJSON>,
    pending: VecDeque<(u64, Option<UIEvent>)>,
    is_cancelled: bool,
    refresh_generation: u64,
    change_generation: u64,
}

impl PluginViewSession {
    /// Swift's `changeDelay`: typing pauses this long before the change action.
    pub const CHANGE_DELAY: Duration = Duration::from_millis(300);

    pub fn new(
        source: PluginContentSource,
        invoke: PluginViewInvoke,
        ui_queue: Arc<PluginUIQueue>,
    ) -> Self {
        PluginViewSession {
            source,
            invoke,
            ui_queue,
            state: Mutex::new(SessionState {
                snapshot: PluginViewSnapshot::default(),
                values: BTreeMap::new(),
                plugin_values: BTreeMap::new(),
                state_json: None,
                pending: VecDeque::new(),
                is_cancelled: false,
                refresh_generation: 0,
                change_generation: 0,
            }),
            effect_handler: Mutex::new(None),
            observers: Mutex::new(BTreeMap::new()),
            next_observer: AtomicU64::new(0),
        }
    }

    pub fn value(&self, id: &str) -> Option<PluginJSON> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values
            .get(id)
            .cloned()
    }

    pub fn source(&self) -> &PluginContentSource {
        &self.source
    }

    pub fn snapshot(&self) -> PluginViewSnapshot {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .snapshot
            .clone()
    }

    pub fn values(&self) -> BTreeMap<String, PluginJSON> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values
            .clone()
    }

    pub fn set_effect_handler(&self, handler: Option<Arc<dyn Fn(Vec<UIEffect>) + Send + Sync>>) {
        *self
            .effect_handler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = handler;
    }

    /// Draws the view again from the current state.
    pub fn render(self: &Arc<Self>) {
        self.enqueue(None);
    }

    /// Raises a component's action with the current control values.
    pub fn send(
        self: &Arc<Self>,
        action: &str,
        arguments: Option<PluginJSON>,
        value: Option<PluginJSON>,
    ) {
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state.change_generation = state.change_generation.wrapping_add(1);
        }
        let values = self.values();
        self.enqueue(Some(UIEvent {
            action: action.to_string(),
            arguments,
            value,
            values,
        }));
    }

    /// Records a control's new value. With a `change` action, the plugin hears
    /// about it once typing pauses.
    pub fn set_value(self: &Arc<Self>, value: PluginJSON, id: &str, change_action: Option<&str>) {
        let change_generation;
        let values;
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.values.get(id) == Some(&value) {
                return;
            }
            state.values.insert(id.to_string(), value.clone());
            state.change_generation = state.change_generation.wrapping_add(1);
            change_generation = state.change_generation;
            values = state.values.clone();
        }
        self.send_notification();
        let Some(action) = change_action else {
            return;
        };
        let event = UIEvent {
            action: action.to_string(),
            arguments: None,
            value: Some(value),
            values,
        };
        let session = self.clone();
        let ui_queue = self.ui_queue.clone();
        std::thread::spawn(move || {
            std::thread::sleep(PluginViewSession::CHANGE_DELAY);
            let current = session
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .change_generation;
            if current != change_generation {
                return;
            }
            let work = Arc::new(move || session.enqueue(Some(event.clone())));
            ui_queue.schedule(work);
        });
    }

    pub fn cancel(&self) {
        let mut state = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        state.is_cancelled = true;
        state.pending.clear();
        state.refresh_generation = state.refresh_generation.wrapping_add(1);
        state.change_generation = state.change_generation.wrapping_add(1);
    }

    fn enqueue(self: &Arc<Self>, event: Option<UIEvent>) {
        {
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.is_cancelled {
                return;
            }
            state.refresh_generation = state.refresh_generation.wrapping_add(1);
            let generation = state.refresh_generation;
            state.pending.push_back((generation, event));
            if state.snapshot.is_busy {
                return;
            }
            state.snapshot.is_busy = true;
        }
        self.send_notification();
        let session = self.clone();
        std::thread::spawn(move || session.run_queued());
    }

    fn run_queued(self: Arc<Self>) {
        loop {
            let request = {
                let mut state = self
                    .state
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some((generation, event)) = state.pending.pop_front() {
                    Some((generation, event, state.state_json.clone()))
                } else {
                    state.snapshot.is_busy = false;
                    None
                }
            };
            let Some((generation, event, state_json)) = request else {
                self.send_notification();
                return;
            };
            let result = (self.invoke)(state_json.as_ref(), event.as_ref());
            let mut state = self
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if state.is_cancelled {
                continue;
            }
            match result {
                Ok(result) => {
                    if result.state.is_some() {
                        state.state_json = result.state;
                    }
                    let SessionState {
                        values,
                        plugin_values,
                        ..
                    } = &mut *state;
                    Self::adopt_values(&result.ui, event.is_some(), values, plugin_values);
                    state.snapshot.ui = Some(result.ui);
                    state.snapshot.failure = None;
                    drop(state);
                    self.send_notification();
                    let handler = self
                        .effect_handler
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .clone();
                    if let Some(handler) = handler {
                        handler(result.effects);
                    }
                    if let Some(milliseconds) = result.refresh_after_milliseconds {
                        self.schedule_refresh(generation, milliseconds);
                    }
                }
                Err(error) => {
                    state.snapshot.failure = Some(error.to_string());
                    drop(state);
                    self.send_notification();
                }
            }
        }
    }

    fn schedule_refresh(self: &Arc<Self>, generation: u64, milliseconds: i64) {
        let session = Arc::downgrade(self);
        let ui_queue = self.ui_queue.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(milliseconds.max(0) as u64));
            ui_queue.schedule(Arc::new(move || {
                if let Some(session) = session.upgrade() {
                    let current = session
                        .state
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .refresh_generation;
                    if current == generation {
                        session.render();
                    }
                }
            }));
        });
    }

    /// Carries out a result's effects; installed by the workbench.
    fn adopt_values(
        tree: &UINode,
        after_event: bool,
        values: &mut BTreeMap<String, PluginJSON>,
        plugin_values: &mut BTreeMap<String, PluginJSON>,
    ) {
        let mut seen: BTreeMap<String, Option<PluginJSON>> = BTreeMap::new();
        collect_values(tree, &mut seen);
        let mut next: BTreeMap<String, PluginJSON> = BTreeMap::new();
        for (id, value) in &seen {
            match value {
                Some(value)
                    if after_event
                        || plugin_values.get(id) != Some(value)
                        || values.get(id).is_none() =>
                {
                    next.insert(id.clone(), value.clone());
                }
                Some(value) => {
                    next.insert(
                        id.clone(),
                        values.get(id).cloned().unwrap_or_else(|| value.clone()),
                    );
                }
                None => {
                    next.insert(
                        id.clone(),
                        values
                            .get(id)
                            .cloned()
                            .unwrap_or_else(|| PluginJSON::String(String::new())),
                    );
                }
            }
        }
        *plugin_values = seen
            .into_iter()
            .filter_map(|(id, value)| value.map(|value| (id, value)))
            .collect();
        *values = next;
    }

    /// Swift's `publisher.send()`: value edits are not part of the snapshot but
    /// still notify observers.
    fn send_notification(&self) {
        let handlers: Vec<Arc<dyn Fn() + Send + Sync>> = self
            .observers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for handler in handlers {
            handler();
        }
    }

    pub fn register_observer(&self, handler: Arc<dyn Fn() + Send + Sync>) -> u64 {
        let token = self.next_observer.fetch_add(1, Ordering::SeqCst);
        self.observers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(token, handler);
        token
    }

    pub fn unregister_observer(&self, token: u64) {
        self.observers
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&token);
    }
}

/// The value each control in the tree carries, by component ID; `None` for a
/// field that leaves its text to the host.
fn collect_values(node: &UINode, values: &mut BTreeMap<String, Option<PluginJSON>>) {
    match &node.kind {
        UINodeKind::TextField(field) => {
            values.insert(
                field.id.clone(),
                field.value.clone().map(PluginJSON::String),
            );
        }
        UINodeKind::Toggle(toggle) => {
            values.insert(toggle.id.clone(), Some(PluginJSON::Bool(toggle.value)));
        }
        UINodeKind::Select(select) => {
            values.insert(
                select.id.clone(),
                Some(PluginJSON::String(select.value.clone())),
            );
        }
        UINodeKind::Column(stack) | UINodeKind::Row(stack) => {
            for child in &stack.children {
                collect_values(child, values);
            }
        }
        UINodeKind::Scroll(child) => collect_values(child, values),
        UINodeKind::Section { children, .. } => {
            for child in children {
                collect_values(child, values);
            }
        }
        UINodeKind::Disclosure(disclosure) => {
            for child in &disclosure.children {
                collect_values(child, values);
            }
        }
        UINodeKind::Spacer
        | UINodeKind::Text(_)
        | UINodeKind::Badge { .. }
        | UINodeKind::Icon { .. }
        | UINodeKind::Progress(_)
        | UINodeKind::Button(_)
        | UINodeKind::Table(_) => {}
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc;

    use diffuse_plugin::contribution::workbench::tree::Text;

    use super::*;

    #[test]
    fn queued_view_events_keep_their_values_and_publish_the_last_tree_on_failure() {
        let (actions, action_rx) = mpsc::channel();
        let (resume, resume_rx) = mpsc::channel();
        let resume_rx = Mutex::new(resume_rx);
        let source = PluginContentSource::Document(
            ContributedDocumentView {
                plugin_id: "test.documents".into(),
                id: "preview".into(),
                title: "Preview".into(),
                extensions: vec!["txt".into()],
                entry_point: "render".into(),
            },
            "notes.txt".into(),
        );
        let session = Arc::new(PluginViewSession::new(
            source,
            Arc::new(move |state, event| {
                let value = event.and_then(|event| event.values.get("field")).cloned();
                actions.send((state.cloned(), value.clone())).unwrap();
                if event.is_none() {
                    resume_rx
                        .lock()
                        .unwrap()
                        .recv_timeout(Duration::from_secs(3))
                        .unwrap();
                }
                if event.is_some_and(|event| event.action == "fail") {
                    return Err(std::io::Error::other("render failed").into());
                }
                let title = value
                    .as_ref()
                    .and_then(PluginJSON::string_value)
                    .unwrap_or("initial");
                let ui = UINode::new(UINodeKind::Text(Text {
                    text: title.to_owned(),
                    ..Text::default()
                }));
                Ok(PluginViewResult::new(
                    Some(PluginJSON::String(title.to_owned())),
                    ui,
                    vec![],
                ))
            }),
            Arc::new(PluginUIQueue::new()),
        ));
        let (updates, update_rx) = mpsc::channel();
        let observed = Arc::downgrade(&session);
        session.register_observer(Arc::new(move || {
            if let Some(session) = observed.upgrade() {
                let _ = updates.send(session.snapshot());
            }
        }));

        let timeout = Duration::from_secs(3);
        session.render();
        assert_eq!(action_rx.recv_timeout(timeout).unwrap(), (None, None));
        assert!(session.snapshot().is_busy);
        let one = PluginJSON::String("one".into());
        let two = PluginJSON::String("two".into());
        session.set_value(one.clone(), "field", None);
        session.send("update", None, None);
        session.set_value(two.clone(), "field", None);
        session.send("fail", None, None);
        resume.send(()).unwrap();

        assert_eq!(
            action_rx.recv_timeout(timeout).unwrap(),
            (
                Some(PluginJSON::String("initial".into())),
                Some(one.clone())
            )
        );
        assert_eq!(
            action_rx.recv_timeout(timeout).unwrap(),
            (Some(one), Some(two))
        );
        let final_snapshot = loop {
            let snapshot = update_rx.recv_timeout(timeout).unwrap();
            if snapshot.failure.is_some() && !snapshot.is_busy {
                break snapshot;
            }
        };
        assert_eq!(final_snapshot.failure.as_deref(), Some("render failed"));
        let Some(UINodeKind::Text(text)) = final_snapshot.ui.map(|node| node.kind) else {
            panic!("last successful render was lost");
        };
        assert_eq!(text.text, "one");
    }
}

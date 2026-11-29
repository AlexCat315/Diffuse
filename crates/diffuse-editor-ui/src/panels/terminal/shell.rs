//! Project shell and task output from `Editor/Sources/EditorUI/Panels/Terminal/Shell.swift`.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};

use cove_runtime::scene::WakeCallback;
use cove_ui::terminal::process::TerminalCommand;
use cove_ui::terminal::session::{SessionEvent, SessionStatus, TerminalSession};
use cove_ui::terminal::view::TerminalView;
use cove_ui_compose::modifiers::layout::{EdgeInsets, FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::feedback::Spinner;
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::scene_core::{
    Align, FlexDirection, Justify, ObservableObject, ObservablePublisher, Wrap,
};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ToggleButtonStyle, ghost};
use cove_ui_compose::theme::tokens::{ControlSize, ControlSizeViewExt};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, DynamicField, LayoutDebugExt, Observed, Row, Scope, Spacer, TupleView,
    VerticalAlignment, View, ViewExt,
};
use diffuse_editor_core::tasks::results::{TaskOutputEvent, TaskRun};
use diffuse_editor_core::tasks::runner::EditorTasks;

use crate::localization::localized;
use crate::panels::tasks::runner::TasksPanel;

const SCROLLBACK_LINES: usize = 10_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tab {
    Shell,
    Task,
}

struct TaskTerminal {
    session: Rc<TerminalSession>,
    run: TaskRun,
}

/// The bundle and mounted view share one shell on the UI thread.
pub struct EditorTerminal {
    directory: PathBuf,
    shell: RefCell<Rc<TerminalSession>>,
    task: RefCell<Option<TaskTerminal>>,
    selection: Cell<Tab>,
    revision: Cell<u64>,
    publisher: ObservablePublisher,
    task_sender: mpsc::Sender<TaskOutputEvent>,
    task_inbox: mpsc::Receiver<TaskOutputEvent>,
    wake: Arc<Mutex<Option<WakeCallback>>>,
}

impl EditorTerminal {
    pub fn new(project_directory: impl Into<PathBuf>) -> Rc<Self> {
        let directory = project_directory.into();
        let shell = Self::make_session(&directory);
        let (task_sender, task_inbox) = mpsc::channel();
        let terminal = Rc::new(Self {
            directory,
            shell: RefCell::new(shell.clone()),
            task: RefCell::new(None),
            selection: Cell::new(Tab::Shell),
            revision: Cell::new(0),
            publisher: ObservablePublisher::default(),
            task_sender,
            task_inbox,
            wake: Arc::new(Mutex::new(None)),
        });
        terminal.observe_shell(&shell);
        terminal
    }

    fn make_session(directory: &Path) -> Rc<TerminalSession> {
        let command = TerminalCommand::login_shell().with_working_directory(directory);
        Rc::new(TerminalSession::new(command, SCROLLBACK_LINES))
    }

    fn observe_shell(self: &Rc<Self>, session: &TerminalSession) {
        let terminal = Rc::downgrade(self);
        session.set_on_event(Some(Rc::new(move |event| {
            if matches!(event, SessionEvent::Exited(_))
                && let Some(terminal) = terminal.upgrade()
            {
                terminal.publish();
            }
        })));
    }

    pub fn follow(&self, tasks: &EditorTasks) {
        let sender = self.task_sender.clone();
        let wake = self.wake.clone();
        tasks.set_on_output(Some(Arc::new(move |event| {
            if sender.send(event).is_ok() {
                let notify = wake
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .clone();
                if let Some(notify) = notify {
                    notify();
                }
            }
        })));
    }

    pub fn set_waker(&self, wake: Option<WakeCallback>) {
        *self
            .wake
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = wake;
    }

    /// Applies output on the owning thread and reports whether a task started.
    pub fn poll(&self) -> bool {
        let shell = self.shell.borrow().clone();
        shell.pump();
        let mut reveal = false;
        for event in self.task_inbox.try_iter() {
            match event {
                TaskOutputEvent::Started(run) => {
                    let session = Rc::new(TerminalSession::display(SCROLLBACK_LINES));
                    if let Some(previous) = self.task.replace(Some(TaskTerminal { session, run })) {
                        previous.session.terminate();
                    }
                    self.selection.set(Tab::Task);
                    self.publish();
                    reveal = true;
                }
                TaskOutputEvent::Output(bytes) => {
                    if let Some(task) = self.task.borrow().as_ref() {
                        task.session.show(&bytes);
                    }
                }
                TaskOutputEvent::Finished(run) => {
                    if let Some(task) = self.task.borrow_mut().as_mut() {
                        task.session.show_exit(run.status.unwrap_or(1));
                        task.run = run;
                    } else {
                        continue;
                    }
                    self.publish();
                }
            }
        }
        reveal
    }

    fn select(&self, tab: Tab) {
        if self.selection.replace(tab) != tab {
            self.publish();
        }
    }

    fn restart(self: &Rc<Self>) {
        let shell = Self::make_session(&self.directory);
        self.observe_shell(&shell);
        let previous = self.shell.replace(shell);
        previous.set_on_event(None);
        previous.terminate();
        self.publish();
    }

    pub fn shutdown(&self) {
        self.set_waker(None);
        let shell = self.shell.borrow().clone();
        shell.set_on_event(None);
        shell.terminate();
        if let Some(task) = self.task.take() {
            task.session.terminate();
        }
    }

    fn publish(&self) {
        self.revision.set(self.revision.get().wrapping_add(1));
        self.publisher.send();
    }
}

impl ObservableObject for EditorTerminal {
    fn register_observer(&self, handler: Rc<dyn Fn()>) -> u64 {
        self.publisher.register_observer(handler)
    }

    fn unregister_observer(&self, token: u64) {
        self.publisher.unregister_observer(token);
    }
}

pub struct EditorTerminalPanel {
    terminal: Rc<EditorTerminal>,
    revision: Observed<EditorTerminal, u64>,
}

impl EditorTerminalPanel {
    pub fn new(terminal: Rc<EditorTerminal>) -> Self {
        Self {
            revision: Observed::new(terminal.clone(), |terminal| terminal.revision.get()),
            terminal,
        }
    }

    fn tab_button(
        &self,
        label: impl View + 'static,
        tab: Tab,
        selected: Tab,
    ) -> impl View + 'static {
        let terminal = self.terminal.clone();
        Button::new(label, move || terminal.select(tab))
            .selected(selected == tab)
            .button_style(ToggleButtonStyle::new(0.0, 22.0))
    }
}

impl View for EditorTerminalPanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        self.revision.get();
        let selected = self.terminal.selection.get();
        let task = self.terminal.task.borrow();
        let mut views = Vec::new();
        if let Some(task) = task.as_ref() {
            let mut task_label = Vec::new();
            if task.run.is_running {
                task_label.push(AnyView::new(Spinner::new().size(9.0)));
            }
            task_label.push(caption(TasksPanel::title(&task.run)));
            let tabs = Row::new(
                VerticalAlignment::Center,
                2.0,
                AnyView::new(TupleView::new(vec![
                    AnyView::new(self.tab_button(
                        caption(localized("Shell")),
                        Tab::Shell,
                        selected,
                    )),
                    AnyView::new(
                        self.tab_button(
                            Row::new(
                                VerticalAlignment::Center,
                                4.0,
                                AnyView::new(TupleView::new(task_label)),
                            ),
                            Tab::Task,
                            selected,
                        )
                        .debug_name("editor-terminal-task-tab"),
                    ),
                    AnyView::new(Spacer::default()),
                ])),
            )
            .padding_insets(EdgeInsets::new(0.0, 0.0, 4.0, 0.0));
            views.push(AnyView::new(tabs));
        }
        let displayed_task = task.as_ref().filter(|_| selected == Tab::Task);
        let session = displayed_task
            .map(|task| task.session.clone())
            .unwrap_or_else(|| self.terminal.shell.borrow().clone());
        let id = Rc::as_ptr(&session) as usize;
        views.push(AnyView::new(
            TerminalView::new(session.clone())
                .font_size(12.5)
                .id(id)
                .flex(1.0)
                .frame(None, None, Some(0.0), Some(0.0), None, None)
                .debug_name(if displayed_task.is_some() {
                    "editor-terminal-task"
                } else {
                    "editor-terminal"
                }),
        ));
        let status = session.status();
        if displayed_task.is_none()
            && matches!(status, SessionStatus::Exited(_) | SessionStatus::Failed(_))
        {
            let terminal = self.terminal.clone();
            let mut controls = Vec::new();
            if matches!(status, SessionStatus::Exited(_)) {
                controls.push(AnyView::new(
                    caption(localized("The shell has exited."))
                        .semantic_foreground(SemanticColorRef::on_surface_muted()),
                ));
            }
            controls.push(AnyView::new(Spacer::default()));
            controls.push(AnyView::new(
                Button::title(localized("Restart"), move || terminal.restart())
                    .button_style(ghost())
                    .control_size(ControlSize::Small)
                    .debug_name("editor-terminal-restart"),
            ));
            views.push(AnyView::new(
                Row::new(
                    VerticalAlignment::Center,
                    8.0,
                    AnyView::new(TupleView::new(controls)),
                )
                .padding_edges(10.0, 0.0)
                .frame_height(32.0),
            ));
        }

        AnyView::new(
            BoxView::new(
                FlexDirection::Column,
                Align::Stretch,
                Justify::FlexStart,
                Wrap::NoWrap,
                0.0,
                AnyView::new(TupleView::new(views)),
            )
            .padding_insets(EdgeInsets::new(4.0, 8.0, 4.0, 4.0))
            .frame(None, None, Some(0.0), Some(0.0), None, None),
        )
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![self.revision.dynamic_field("terminal")]
    }
}

fn caption(title: String) -> AnyView {
    AnyView::new(
        Text::new(title)
            .line_limit(Some(1))
            .semantic_font(SemanticFontRef::caption()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use diffuse_editor_core::tasks::results::TaskKind;

    #[test]
    fn task_output_keeps_the_project_shell_and_consumes_events_in_order() {
        let directory = std::env::temp_dir();
        let terminal = EditorTerminal::new(&directory);
        let shell = terminal.shell.borrow().clone();
        assert_eq!(
            shell.command().unwrap().working_directory.as_deref(),
            Some(directory.as_path())
        );

        let submit = terminal.task_sender.clone();
        let mut run = TaskRun::new(TaskKind::Build, None);
        let worker = std::thread::spawn({
            let run = run.clone();
            move || {
                submit.send(TaskOutputEvent::Started(run.clone())).unwrap();
                submit
                    .send(TaskOutputEvent::Output(b"project output\n".to_vec()))
                    .unwrap();
                submit
                    .send(TaskOutputEvent::Finished(TaskRun {
                        is_running: false,
                        status: Some(3),
                        ..run
                    }))
                    .unwrap();
            }
        });
        worker.join().unwrap();
        assert!(terminal.poll());
        assert!(!terminal.poll());
        assert!(terminal.selection.get() == Tab::Task);
        let previous_task = {
            let task = terminal.task.borrow();
            let task = task.as_ref().unwrap();
            assert_eq!(task.session.status(), SessionStatus::Exited(3));
            assert_eq!(task.run.status, Some(3));
            assert!(
                task.session
                    .frame()
                    .text_of_row(0)
                    .contains("project output")
            );
            task.session.clone()
        };

        terminal.select(Tab::Shell);
        assert!(Rc::ptr_eq(&terminal.shell.borrow(), &shell));
        run.kind = TaskKind::Test;
        terminal
            .task_sender
            .send(TaskOutputEvent::Started(run))
            .unwrap();
        assert!(terminal.poll());
        assert!(!Rc::ptr_eq(
            &terminal.task.borrow().as_ref().unwrap().session,
            &previous_task
        ));
        terminal.restart();
        assert!(!Rc::ptr_eq(&terminal.shell.borrow(), &shell));
        terminal.shutdown();
    }
}

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use cove_runtime::scene::WakeCallback;

use crate::application::editor_application::EditorApplication;

type HostCall = Box<dyn FnOnce(&EditorApplication) + Send>;

/// An inference worker sends host operations to the editor that owns the scene.
pub(crate) struct AgentHostCalls {
    sender: mpsc::Sender<HostCall>,
    receiver: mpsc::Receiver<HostCall>,
    active: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl AgentHostCalls {
    pub(crate) fn new() -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            sender,
            receiver,
            active: Arc::default(),
        }
    }

    pub(crate) fn worker(&self) -> AgentHostWorker {
        AgentHostWorker {
            active: self.active.clone(),
        }
    }

    pub(crate) fn dispatcher(&self, wake: WakeCallback) -> AgentHostDispatcher {
        AgentHostDispatcher {
            sender: self.sender.clone(),
            active: self.active.clone(),
            wake,
            editor_thread: std::thread::current().id(),
        }
    }

    pub(crate) fn poll(&self, editor: &EditorApplication) {
        for call in self.receiver.try_iter() {
            call(editor);
        }
    }
}

pub(crate) struct AgentHostWorker {
    active: Arc<Mutex<Option<Arc<AtomicBool>>>>,
}

impl AgentHostWorker {
    /// The caller holds the editor's inference gate while this binding exists.
    pub(crate) fn bind(&self, cancelled: Arc<AtomicBool>) -> impl Drop + use<'_> {
        struct Binding<'a>(&'a Mutex<Option<Arc<AtomicBool>>>);
        impl Drop for Binding<'_> {
            fn drop(&mut self) {
                self.0
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take();
            }
        }
        self.active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .replace(cancelled);
        Binding(&self.active)
    }
}

pub(crate) struct AgentHostDispatcher {
    sender: mpsc::Sender<HostCall>,
    active: Arc<Mutex<Option<Arc<AtomicBool>>>>,
    wake: WakeCallback,
    editor_thread: std::thread::ThreadId,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum AgentHostCallError {
    #[error("Editor host tools require a background inference request.")]
    Unavailable,
    #[error("The assistant request was cancelled.")]
    Cancelled,
}

impl AgentHostDispatcher {
    pub(crate) fn call<T: Send + 'static>(
        &self,
        operation: impl FnOnce(&EditorApplication) -> T + Send + 'static,
    ) -> Result<T, AgentHostCallError> {
        // A synchronous call from the editor would wait for its own event loop.
        if std::thread::current().id() == self.editor_thread {
            return Err(AgentHostCallError::Unavailable);
        }
        let cancelled = self
            .active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
            .ok_or(AgentHostCallError::Unavailable)?;
        let (reply, result) = mpsc::sync_channel(1);
        let token = cancelled.clone();
        self.sender
            .send(Box::new(move |editor| {
                if editor.is_active() && !token.load(Ordering::Acquire) {
                    let _ = reply.send(operation(editor));
                }
            }))
            .map_err(|_| AgentHostCallError::Unavailable)?;
        (self.wake)();
        while !cancelled.load(Ordering::Acquire) {
            match result.recv_timeout(Duration::from_millis(25)) {
                Ok(value) => return Ok(value),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        Err(AgentHostCallError::Cancelled)
    }
}

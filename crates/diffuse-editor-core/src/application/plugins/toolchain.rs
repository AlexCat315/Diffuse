//! Coordinates toolchain changes with the script compiler and language plugin.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, TryLockError};

use diffuse_plugin::lifecycle::manager::PluginManager;

use super::language_service::PluginLanguageService;
use crate::application::editor_application::EditorApplication;
use crate::scripting::assets::script_workspace_model::ScriptWorkspaceModel;
use crate::scripting::toolchain::activity::ScriptToolchainActivity;
use crate::scripting::toolchain::installation::{
    SwiftToolchainInstallProgress, SwiftToolchainInstallation,
};
use crate::scripting::toolchain::preferences::SwiftToolchainPreferences;
use crate::scripting::toolchain::resolution::SwiftToolchainError;

static TOOLCHAIN_CHANGE: Mutex<()> = Mutex::new(());

pub enum RustToolchainRequest {
    Select(Option<String>),
    Install { channel: String, confirmed: bool },
    Remove { channel: String, confirmed: bool },
}

#[derive(Clone)]
pub struct RustToolchainJob {
    cancelled: Arc<AtomicBool>,
}

impl RustToolchainJob {
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }
}

impl EditorApplication {
    /// Starts a toolchain operation on a worker. The completion handler may
    /// publish to observable state and does not run on the editor thread.
    pub fn run_rust_toolchain_job(
        &self,
        request: RustToolchainRequest,
        on_finish: impl FnOnce(Result<(), String>) + Send + 'static,
    ) -> Result<RustToolchainJob, String> {
        if !self.is_active() {
            return Err("The editor is closing.".into());
        }
        match &request {
            RustToolchainRequest::Install {
                confirmed: false, ..
            } => {
                return Err(SwiftToolchainError::ConfirmationRequired.to_string());
            }
            RustToolchainRequest::Remove {
                confirmed: false, ..
            } => {
                return Err("Confirm before removing the Rust toolchain.".into());
            }
            _ => {}
        }
        if self.plugin_session.is_updating() {
            return Err("A plugin update is already in progress.".into());
        }
        let scripts = self.workstation.scripts.clone();
        let active_job = self.plugin_session.rust_toolchain_job.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        {
            let mut active = active_job
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if active.is_some() || scripts.snapshot().toolchain_activity.is_busy() {
                return Err(SwiftToolchainError::InstallationInProgress.to_string());
            }
            *active = Some(cancelled.clone());
        }
        let initial = match request {
            RustToolchainRequest::Install { .. } => {
                ScriptToolchainActivity::Installation(SwiftToolchainInstallProgress::Downloading {
                    received_bytes: 0,
                    total_bytes: None,
                })
            }
            _ => ScriptToolchainActivity::Selecting,
        };
        let generation = scripts.begin_toolchain_activity(initial);
        let service = scripts.manager().language_plugin.clone();
        let manager = self.plugin_session.manager.clone();
        let projection_pending = self.plugin_session.runtime_projection_pending.clone();
        let runtime = self.plugin_session.runtime.clone();
        let wake = self.background_display_waker();
        let worker = std::thread::Builder::new()
            .name("diffuse-rust-toolchain".into())
            .spawn({
                let scripts = scripts.clone();
                let active_job = active_job.clone();
                let cancelled = cancelled.clone();
                move || {
                    let result = (|| {
                        let _guard = match TOOLCHAIN_CHANGE.try_lock() {
                            Ok(guard) => guard,
                            Err(TryLockError::Poisoned(error)) => error.into_inner(),
                            Err(TryLockError::WouldBlock) => {
                                return Err(SwiftToolchainError::InstallationInProgress.to_string());
                            }
                        };
                        let active_plugin = runtime
                            .script_language()
                            .filter(|language| {
                                manager.active_binding(&language.plugin_id).is_some()
                            })
                            .map(|language| language.plugin_id);
                        let remount = Arc::new(LanguageServerRemount {
                            manager,
                            service,
                            active_plugin,
                        });
                        toolchain_change(&scripts, request, &generation, cancelled.clone(), remount)
                    })();

                    scripts.begin_toolchain_activity(match &result {
                        Ok(()) => ScriptToolchainActivity::Idle,
                        Err(error) if error == &SwiftToolchainError::Cancelled.to_string() => {
                            ScriptToolchainActivity::Installation(
                                SwiftToolchainInstallProgress::Cancelled,
                            )
                        }
                        Err(error) => ScriptToolchainActivity::Failed(error.clone()),
                    });
                    projection_pending.store(true, Ordering::Release);
                    on_finish(result);
                    clear_job(&active_job, &cancelled);
                    wake();
                }
            });
        if let Err(error) = worker {
            clear_job(&active_job, &cancelled);
            let error = format!("Could not start the Rust toolchain operation: {error}");
            scripts.begin_toolchain_activity(ScriptToolchainActivity::Failed(error.clone()));
            return Err(error);
        }
        Ok(RustToolchainJob { cancelled })
    }
}

fn clear_job(active_job: &Mutex<Option<Arc<AtomicBool>>>, cancelled: &Arc<AtomicBool>) {
    let mut active = active_job
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if active
        .as_ref()
        .is_some_and(|job| Arc::ptr_eq(job, cancelled))
    {
        active.take();
    }
}

struct LanguageServerRemount {
    manager: Arc<PluginManager>,
    service: PluginLanguageService,
    active_plugin: Option<String>,
}

impl LanguageServerRemount {
    fn reload(&self) -> Result<(), SwiftToolchainError> {
        let Some(id) = &self.active_plugin else {
            return Ok(());
        };
        self.service.bind(None, None);
        if !self.manager.enabled_manifests().contains_key(id) {
            return Ok(());
        }
        if self.manager.active_binding(id).is_some() {
            self.manager
                .reload(id)
                .map_err(|error| SwiftToolchainError::Unavailable(error.to_string()))?;
        }
        self.service
            .activate_if_needed()
            .map_err(SwiftToolchainError::Unavailable)
    }
}

fn toolchain_change(
    scripts: &Arc<ScriptWorkspaceModel>,
    request: RustToolchainRequest,
    generation: &str,
    cancelled: Arc<AtomicBool>,
    remount: Arc<LanguageServerRemount>,
) -> Result<(), String> {
    check_cancellation(&cancelled).map_err(|error| error.to_string())?;
    let directory = SwiftToolchainPreferences::directory();
    let installation = SwiftToolchainInstallation::new(directory.clone());
    let (path, channel) = match request {
        RustToolchainRequest::Select(path) => (path, None),
        RustToolchainRequest::Install { channel, confirmed } => {
            let candidate = installation
                .install_candidate(&channel, confirmed, &cancelled, |progress| {
                    if matches!(
                        progress,
                        SwiftToolchainInstallProgress::Downloading { .. }
                            | SwiftToolchainInstallProgress::Verifying
                            | SwiftToolchainInstallProgress::Installing
                    ) {
                        scripts.report_toolchain_activity(
                            ScriptToolchainActivity::Installation(progress),
                            generation,
                        );
                    }
                })
                .map_err(|error| error.to_string())?;
            (
                Some(candidate.root_url.to_string_lossy().into_owned()),
                Some(channel),
            )
        }
        RustToolchainRequest::Remove { channel, .. } => {
            return installation
                .remove_unselected(&channel, scripts.snapshot().swift_toolchain.as_ref())
                .map_err(|error| error.to_string());
        }
    };
    check_cancellation(&cancelled).map_err(|error| error.to_string())?;
    let activate = Arc::new({
        let remount = remount.clone();
        move || {
            check_cancellation(&cancelled)?;
            remount.reload()?;
            check_cancellation(&cancelled)
        }
    });
    let recover = Arc::new(move || remount.reload());
    scripts
        .configure_rust_toolchain(
            path.as_deref(),
            &directory,
            channel.as_deref(),
            activate,
            recover,
        )
        .map_err(|error| error.to_string())
}

fn check_cancellation(cancelled: &AtomicBool) -> Result<(), SwiftToolchainError> {
    if cancelled.load(Ordering::Acquire) {
        Err(SwiftToolchainError::Cancelled)
    } else {
        Ok(())
    }
}

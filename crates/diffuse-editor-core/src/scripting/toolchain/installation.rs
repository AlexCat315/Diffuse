//! Translation of Editor/Sources/EditorCore/Scripting/Toolchain/Installation.swift
//! (MIGRATION.md §4 d1: installation is delegated to rustup instead of
//! downloading and verifying an Apple-signed Swift package).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use cove_system::command::{ProcessBudget, ProcessCommand, ProcessError, ProcessEvent};
use cove_system::event_buffer::ProcessFailure;
use cove_system::paths::PathIdentity;
use cove_system::session::ProcessSession;

use super::preferences::SwiftToolchainPreferences;
use super::resolution::{SwiftToolchain, SwiftToolchainError, SwiftToolchainResolver};

/// One `rustup` toolchain name (`stable`, `beta`, `nightly`, or a pinned version).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SwiftToolchainRelease {
    pub version: String,
}

impl SwiftToolchainRelease {
    pub fn new(version: impl Into<String>) -> Self {
        SwiftToolchainRelease {
            version: version.into(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SwiftToolchainInstallProgress {
    Downloading {
        received_bytes: i64,
        total_bytes: Option<i64>,
    },
    Verifying,
    Installing,
    Completed(PathBuf),
    Cancelled,
    Failed(String),
}

pub struct SwiftToolchainInstallation {
    directory: PathBuf,
}

static RUSTUP_MUTATION: Mutex<()> = Mutex::new(());
const RUSTUP_TIMEOUT: Duration = Duration::from_secs(900);

impl Default for SwiftToolchainInstallation {
    fn default() -> Self {
        Self::new(SwiftToolchainPreferences::directory())
    }
}

impl SwiftToolchainInstallation {
    /// Swift listed fixed download URLs; rustup resolves releases itself, so the
    /// editor only offers the three channels.
    pub fn releases() -> Vec<SwiftToolchainRelease> {
        ["stable", "beta", "nightly"]
            .into_iter()
            .map(SwiftToolchainRelease::new)
            .collect()
    }

    pub fn new(directory: PathBuf) -> Self {
        SwiftToolchainInstallation { directory }
    }

    pub fn install(
        &self,
        version: &str,
        confirmed: bool,
        on_progress: impl Fn(SwiftToolchainInstallProgress) + Send + Sync,
    ) -> Result<SwiftToolchain, SwiftToolchainError> {
        self.finish_installation(version, confirmed, None, true, on_progress)
    }

    /// Installs the binaries so the editor can activate the toolchain before
    /// switching its persisted selection.
    pub fn install_candidate(
        &self,
        version: &str,
        confirmed: bool,
        cancelled: &AtomicBool,
        on_progress: impl Fn(SwiftToolchainInstallProgress) + Send + Sync,
    ) -> Result<SwiftToolchain, SwiftToolchainError> {
        self.finish_installation(version, confirmed, Some(cancelled), false, on_progress)
    }

    fn finish_installation(
        &self,
        version: &str,
        confirmed: bool,
        cancelled: Option<&AtomicBool>,
        select: bool,
        on_progress: impl Fn(SwiftToolchainInstallProgress) + Send + Sync,
    ) -> Result<SwiftToolchain, SwiftToolchainError> {
        if !confirmed {
            return Err(SwiftToolchainError::ConfirmationRequired);
        }
        if !Self::releases()
            .iter()
            .any(|release| release.version == version)
        {
            return Err(SwiftToolchainError::UnsupportedPlatform);
        }
        let guard = lock_rustup_mutation()?;
        if select {
            std::fs::create_dir_all(&self.directory).map_err(|error| {
                SwiftToolchainError::InvalidInstallation(format!(
                    "Could not create the toolchain directory: {error}"
                ))
            })?;
        }
        let environment: BTreeMap<String, String> = std::env::vars().collect();
        let result = Self::install_rustup(version, &environment, cancelled, &on_progress).and_then(
            |toolchain| {
                if select {
                    let mut preferences = SwiftToolchainPreferences::load(&self.directory);
                    preferences.selected_path =
                        Some(toolchain.root_url.to_string_lossy().into_owned());
                    preferences.save(&self.directory).map_err(|error| {
                        SwiftToolchainError::InvalidInstallation(format!(
                            "Could not store the selected toolchain: {error}"
                        ))
                    })?;
                }
                Ok(toolchain)
            },
        );
        drop(guard);
        on_progress(match &result {
            Ok(toolchain) => SwiftToolchainInstallProgress::Completed(toolchain.root_url.clone()),
            Err(SwiftToolchainError::Cancelled) => SwiftToolchainInstallProgress::Cancelled,
            Err(error) => SwiftToolchainInstallProgress::Failed(error.to_string()),
        });
        result
    }

    fn install_rustup(
        version: &str,
        environment: &BTreeMap<String, String>,
        cancelled: Option<&AtomicBool>,
        on_progress: &(impl Fn(SwiftToolchainInstallProgress) + Send + Sync),
    ) -> Result<SwiftToolchain, SwiftToolchainError> {
        check_cancelled(cancelled)?;
        let rustup = locate_rustup(environment)?;

        on_progress(SwiftToolchainInstallProgress::Downloading {
            received_bytes: 0,
            total_bytes: None,
        });
        Self::run_rustup(
            &rustup,
            &["toolchain", "install", version, "--no-self-update"],
            environment,
            cancelled,
        )?;

        on_progress(SwiftToolchainInstallProgress::Verifying);
        let compiler_path = Self::run_rustup(
            &rustup,
            &["which", "--toolchain", version, "rustc"],
            environment,
            cancelled,
        )?;
        let compiler_path = compiler_path.trim();
        if compiler_path.is_empty() {
            return Err(SwiftToolchainError::InvalidInstallation(format!(
                "rustup did not report a rustc path for toolchain {version}."
            )));
        }

        on_progress(SwiftToolchainInstallProgress::Installing);
        Self::run_rustup(
            &rustup,
            &["component", "add", "rust-analyzer", "--toolchain", version],
            environment,
            cancelled,
        )?;

        let toolchain = SwiftToolchainResolver::inspect(Path::new(compiler_path), environment)?;
        check_cancelled(cancelled)?;
        Ok(toolchain)
    }

    pub fn remove(&self, version: &str) -> Result<(), SwiftToolchainError> {
        self.remove_unselected(version, None)
    }

    /// The current session can use an automatically detected toolchain even
    /// when preferences omit its path.
    pub fn remove_unselected(
        &self,
        version: &str,
        active: Option<&SwiftToolchain>,
    ) -> Result<(), SwiftToolchainError> {
        if !Self::releases()
            .iter()
            .any(|release| release.version == version)
        {
            return Err(SwiftToolchainError::UnsupportedPlatform);
        }
        let _guard = lock_rustup_mutation()?;
        let environment: BTreeMap<String, String> = std::env::vars().collect();
        let rustup = locate_rustup(&environment)?;
        let compiler = Self::run_rustup(
            &rustup,
            &["which", "--toolchain", version, "rustc"],
            &environment,
            None,
        )?;
        let compiler = Path::new(compiler.trim());
        if !compiler.is_absolute() || !compiler.is_file() {
            return Err(SwiftToolchainError::InvalidInstallation(
                "rustup did not report an installed toolchain.".into(),
            ));
        }
        let compiler = PathIdentity::canonical_url(compiler);
        let root = compiler.parent().and_then(Path::parent).ok_or_else(|| {
            SwiftToolchainError::InvalidInstallation(
                "rustup did not report an installed toolchain.".into(),
            )
        })?;
        let preferences = SwiftToolchainPreferences::load(&self.directory);
        let detected = active
            .is_none()
            .then(|| SwiftToolchainResolver::resolve(None, &environment, &preferences).ok())
            .flatten();
        let active = active.or(detected.as_ref());
        let selected = preferences.selected_path.as_deref().map(Path::new);
        let used = selected
            .into_iter()
            .chain(active.map(|toolchain| toolchain.root_url.as_path()))
            .any(|path| PathIdentity::contains(&PathIdentity::canonical_url(path), root, true));
        if used {
            return Err(SwiftToolchainError::InvalidInstallation(
                "Select another toolchain before removing the active toolchain.".into(),
            ));
        }
        Self::run_rustup(
            &rustup,
            &["toolchain", "uninstall", version],
            &environment,
            None,
        )?;
        Ok(())
    }

    pub fn installed_versions(&self) -> Vec<String> {
        let environment: BTreeMap<String, String> = std::env::vars().collect();
        let Ok(rustup) = locate_rustup(&environment) else {
            return Vec::new();
        };
        Self::releases()
            .into_iter()
            .map(|release| release.version)
            .filter(|version| {
                Self::run_rustup(
                    &rustup,
                    &["which", "--toolchain", version, "rustc"],
                    &environment,
                    None,
                )
                .is_ok_and(|path| Path::new(path.trim()).is_file())
            })
            .collect()
    }

    fn run_rustup(
        rustup: &Path,
        arguments: &[&str],
        environment: &BTreeMap<String, String>,
        cancelled: Option<&AtomicBool>,
    ) -> Result<String, SwiftToolchainError> {
        check_cancelled(cancelled)?;
        let mut command = ProcessCommand::new(rustup.to_owned(), std::env::temp_dir());
        command.arguments = arguments
            .iter()
            .map(|argument| (*argument).to_owned())
            .collect();
        command.environment = environment.clone();
        command.environment.insert("LC_ALL".into(), "C".into());
        command.environment.insert("LANG".into(), "C".into());
        let budget = ProcessBudget {
            lifetime_milliseconds: None,
            ..ProcessBudget::default()
        };
        let fail = |detail: String| {
            SwiftToolchainError::InvalidInstallation(format!(
                "Could not run rustup {}: {detail}",
                arguments.join(" ")
            ))
        };
        let max_output = budget.output_bytes;
        let session =
            ProcessSession::new(&command, budget).map_err(|error| fail(error.to_string()))?;
        session.close_input();
        let deadline = Instant::now() + RUSTUP_TIMEOUT;
        let mut stdout = Vec::new();
        let mut stderr = Vec::new();
        loop {
            if let Err(error) = check_cancelled(cancelled) {
                session.cancel();
                return Err(error);
            }
            let now = Instant::now();
            if now >= deadline {
                session.cancel();
                return Err(fail("operation timed out".into()));
            }
            match session.next_event(Some((now + Duration::from_millis(100)).min(deadline))) {
                Ok(Some(ProcessEvent::Stdout(data))) => stdout.extend(data),
                Ok(Some(ProcessEvent::Stderr(data))) => stderr.extend(data),
                Ok(Some(ProcessEvent::Exited(0))) => {
                    check_cancelled(cancelled)?;
                    return Ok(String::from_utf8_lossy(&stdout).into_owned());
                }
                Ok(Some(ProcessEvent::Exited(status))) => {
                    stderr.extend_from_slice(&stdout);
                    let detail = String::from_utf8_lossy(&stderr);
                    return Err(fail(if detail.trim().is_empty() {
                        format!("process exited with status {status}")
                    } else {
                        detail.into_owned()
                    }));
                }
                Ok(Some(ProcessEvent::StdoutClosed | ProcessEvent::StderrClosed)) => {}
                Ok(None) => return Err(fail("process closed without an exit status".into())),
                Err(error)
                    if matches!(
                        error.as_ref(),
                        ProcessFailure::Process(ProcessError::TimedOut)
                    ) => {}
                Err(error) => return Err(fail(error.to_string())),
            }
            if stdout.len() + stderr.len() > max_output {
                session.cancel();
                return Err(fail("process output exceeded its limit".into()));
            }
        }
    }
}

fn locate_rustup(environment: &BTreeMap<String, String>) -> Result<PathBuf, SwiftToolchainError> {
    diffuse_script::dynamic_script::script_compiler::ScriptCompiler::resolve_executable_url(
        "rustup",
        environment,
    )
    .map_err(|error| SwiftToolchainError::Unavailable(error.to_string()))
}

fn lock_rustup_mutation() -> Result<MutexGuard<'static, ()>, SwiftToolchainError> {
    match RUSTUP_MUTATION.try_lock() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(error)) => Ok(error.into_inner()),
        Err(TryLockError::WouldBlock) => Err(SwiftToolchainError::InstallationInProgress),
    }
}

fn check_cancelled(cancelled: Option<&AtomicBool>) -> Result<(), SwiftToolchainError> {
    if cancelled.is_some_and(|cancelled| cancelled.load(Ordering::Acquire)) {
        Err(SwiftToolchainError::Cancelled)
    } else {
        Ok(())
    }
}

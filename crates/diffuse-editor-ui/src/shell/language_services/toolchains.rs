//! Rust toolchain selection and confirmed rustup actions.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cove_ui_compose::prelude::*;
use cove_ui_compose::primitives::text::text_field::text_field_options::TextFieldBehavior;
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost, primary, secondary};
use cove_ui_compose::{HorizontalAlignment, LayoutDebugExt};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::application::plugins::toolchain::{
    RustToolchainJob, RustToolchainRequest,
};
use diffuse_editor_core::scripting::assets::script_workspace_model::ScriptWorkspaceSnapshot;
use diffuse_editor_core::scripting::toolchain::activity::ScriptToolchainActivity;
use diffuse_editor_core::scripting::toolchain::installation::{
    SwiftToolchainInstallProgress, SwiftToolchainInstallation,
};
use diffuse_editor_core::scripting::toolchain::preferences::SwiftToolchainPreferences;
use diffuse_editor_core::scripting::toolchain::resolution::{
    SwiftToolchain, SwiftToolchainResolver,
};

use crate::localization::localized;
use crate::shell::status_bar::{caption, row};

#[derive(Clone)]
enum Confirmation {
    Install(String),
    Remove(String),
}

#[derive(Clone, Default)]
struct Installed {
    toolchains: Vec<SwiftToolchain>,
    channels: Vec<String>,
}

pub(crate) struct LanguageToolchainSession {
    app: Rc<EditorApplication>,
    path: State<TextBuffer>,
    channel: State<String>,
    may_cancel: State<bool>,
    confirmation: State<Option<Confirmation>>,
    installed: State<Installed>,
    scan_generation: Arc<AtomicU64>,
    message: State<Option<(String, bool)>>,
    job: RefCell<Option<RustToolchainJob>>,
}

impl LanguageToolchainSession {
    pub(crate) fn new(app: Rc<EditorApplication>) -> Rc<Self> {
        let preferences = SwiftToolchainPreferences::load_with_default();
        let releases = SwiftToolchainInstallation::releases();
        let channel = releases
            .iter()
            .find(|release| release.version == preferences.release_version)
            .unwrap_or(&releases[0])
            .version
            .clone();
        let session = Rc::new(Self {
            app,
            path: State::new(TextBuffer::new(
                preferences.selected_path.as_deref().unwrap_or_default(),
            )),
            channel: State::new(channel),
            may_cancel: State::new(false),
            confirmation: State::new(None),
            installed: State::new(Installed::default()),
            scan_generation: Arc::new(AtomicU64::new(0)),
            message: State::new(None),
            job: RefCell::new(None),
        });
        refresh_installed(session.installed.clone(), session.scan_generation.clone());
        session
    }

    fn run(&self, request: RustToolchainRequest) {
        self.confirmation.set(None);
        self.message.set(None);
        let installed = self.installed.clone();
        let scan_generation = self.scan_generation.clone();
        let message = self.message.clone();
        let path = self.path.clone();
        let can_cancel = !matches!(&request, RustToolchainRequest::Remove { .. });
        match self.app.run_rust_toolchain_job(request, move |result| {
            match result {
                Ok(()) => {
                    let prefs = SwiftToolchainPreferences::load_with_default();
                    path.set(TextBuffer::new(
                        prefs.selected_path.as_deref().unwrap_or_default(),
                    ));
                    message.set(Some(("Rust toolchain updated".into(), false)));
                }
                Err(error) if error == "cancelled" => {
                    message.set(Some(("Installation cancelled".into(), false)));
                }
                Err(error) => message.set(Some((error, true))),
            }
            refresh_installed(installed, scan_generation);
        }) {
            Ok(job) => {
                self.may_cancel.set(can_cancel);
                self.job.replace(Some(job));
            }
            Err(error) => self.message.set(Some((error, true))),
        }
    }

    fn confirm(&self) {
        match self.confirmation.get() {
            Some(Confirmation::Install(channel)) => {
                self.run(RustToolchainRequest::Install {
                    channel,
                    confirmed: true,
                });
            }
            Some(Confirmation::Remove(channel)) => {
                self.run(RustToolchainRequest::Remove {
                    channel,
                    confirmed: true,
                });
            }
            None => {}
        }
    }

    fn cancel(&self) {
        if let Some(job) = self.job.borrow().as_ref() {
            job.cancel();
            self.may_cancel.set(false);
        }
    }
}

fn refresh_installed(installed: State<Installed>, generation: Arc<AtomicU64>) {
    let scan = generation.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
    std::thread::spawn(move || {
        let toolchains = SwiftToolchainResolver::installed(&std::env::vars().collect());
        let channels = SwiftToolchainInstallation::default().installed_versions();
        installed.update(|value| {
            if generation.load(Ordering::Acquire) == scan {
                *value = Installed {
                    toolchains,
                    channels,
                };
            }
        });
    });
}

pub(crate) struct LanguageToolchainPanel {
    pub(crate) session: Rc<LanguageToolchainSession>,
    pub(crate) snapshot: ScriptWorkspaceSnapshot,
}

impl LanguageToolchainPanel {
    fn actions(&self, busy: bool, path: &TextBuffer) -> AnyView {
        row(
            6.0,
            vec![
                Button::new(Text::new(localized("Use Path")), {
                    let session = self.session.clone();
                    move || {
                        session.run(RustToolchainRequest::Select(Some(
                            session.path.get().string_value(),
                        )))
                    }
                })
                .enabled(!busy && !path.string_value().trim().is_empty())
                .button_style(secondary())
                .debug_name("language-toolchain-use-path")
                .erased(),
                Button::new(Text::new(localized("Auto Detect")), {
                    let session = self.session.clone();
                    move || session.run(RustToolchainRequest::Select(None))
                })
                .enabled(!busy)
                .button_style(secondary())
                .debug_name("language-toolchain-auto-detect")
                .erased(),
            ],
        )
        .erased()
    }

    fn manage(&self, installed: &Installed, busy: bool) -> AnyView {
        let channel = self.session.channel.binding().get();
        let options = SwiftToolchainInstallation::releases()
            .into_iter()
            .map(|release| {
                SelectOption::new(
                    release.version.clone(),
                    format!("Rust {}", release.version),
                    true,
                )
            })
            .collect();
        row(
            6.0,
            vec![
                Select::new(self.session.channel.binding(), options)
                    .width(150.0)
                    .debug_name("language-toolchain-channel")
                    .erased(),
                Button::new(Text::new(localized("Download…")), {
                    let session = self.session.clone();
                    let channel = channel.clone();
                    move || {
                        session
                            .confirmation
                            .set(Some(Confirmation::Install(channel.clone())))
                    }
                })
                .enabled(!busy)
                .button_style(secondary())
                .debug_name("language-toolchain-install")
                .erased(),
                Button::new(Text::new(localized("Remove…")), {
                    let session = self.session.clone();
                    let channel = channel.clone();
                    move || {
                        session
                            .confirmation
                            .set(Some(Confirmation::Remove(channel.clone())))
                    }
                })
                .enabled(!busy && installed.channels.contains(&channel))
                .button_style(ghost())
                .debug_name("language-toolchain-remove")
                .erased(),
            ],
        )
        .erased()
    }

    fn confirmation(&self, action: &Confirmation, busy: bool) -> [AnyView; 2] {
        let (prompt, channel) = match action {
            Confirmation::Install(channel) => {
                ("Download the Rust %@ toolchain with rustup?", channel)
            }
            Confirmation::Remove(channel) => ("Remove the Rust %@ toolchain?", channel),
        };
        [
            Text::new(localized(prompt).replace("%@", channel))
                .line_limit(Some(3))
                .semantic_font(SemanticFontRef::caption())
                .semantic_foreground(SemanticColorRef::warning())
                .erased(),
            row(
                6.0,
                vec![
                    Button::new(Text::new(localized("Confirm")), {
                        let session = self.session.clone();
                        move || session.confirm()
                    })
                    .enabled(!busy)
                    .button_style(primary())
                    .debug_name("language-toolchain-confirm")
                    .erased(),
                    Button::new(Text::new(localized("Cancel")), {
                        let session = self.session.clone();
                        move || session.confirmation.set(None)
                    })
                    .button_style(secondary())
                    .debug_name("language-toolchain-dismiss-confirmation")
                    .erased(),
                ],
            )
            .erased(),
        ]
    }

    fn activity(&self) -> AnyView {
        let phase = match &self.snapshot.toolchain_activity {
            ScriptToolchainActivity::Installation(SwiftToolchainInstallProgress::Downloading {
                ..
            }) => "Downloading Rust…",
            ScriptToolchainActivity::Installation(SwiftToolchainInstallProgress::Verifying) => {
                "Verifying Rust…"
            }
            ScriptToolchainActivity::Installation(SwiftToolchainInstallProgress::Installing) => {
                "Installing Rust…"
            }
            _ => "Checking Rust Toolchain…",
        };
        let mut controls = vec![
            Spinner::new().size(12.0).erased(),
            caption(localized(phase), SemanticColorRef::on_surface_variant()).erased(),
        ];
        if self.session.may_cancel.binding().get() {
            controls.push(
                Button::new(Text::new(localized("Cancel")), {
                    let session = self.session.clone();
                    move || session.cancel()
                })
                .button_style(ghost())
                .debug_name("language-toolchain-cancel-operation")
                .erased(),
            );
        }
        row(6.0, controls).erased()
    }
}

impl View for LanguageToolchainPanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        let installed = self.session.installed.binding().get();
        let path = self.session.path.binding().get();
        let busy = self.snapshot.toolchain_activity.is_busy();
        let mut sections = vec![
            Text::new(localized("Rust Toolchains"))
                .semantic_font(SemanticFontRef::label())
                .semantic_foreground(SemanticColorRef::on_surface())
                .erased(),
        ];
        if let Some(current) = &self.snapshot.swift_toolchain {
            sections.push(
                Text::new(current.compiler_url.to_string_lossy())
                    .line_limit(Some(3))
                    .semantic_font(SemanticFontRef::mono())
                    .semantic_foreground(SemanticColorRef::on_surface_muted())
                    .erased(),
            );
        }
        sections.extend([
            TextField::new(
                localized("Toolchain directory or rustc path"),
                self.session.path.binding(),
            )
            .behavior(TextFieldBehavior {
                disabled: busy,
                ..TextFieldBehavior::default()
            })
            .debug_name("language-toolchain-path")
            .erased(),
            self.actions(busy, &path),
        ]);
        sections.extend(installed.toolchains.iter().map(|toolchain| {
            let session = self.session.clone();
            let path = toolchain.root_url.to_string_lossy().into_owned();
            Button::new(Text::new(&toolchain.version), {
                let path = path.clone();
                move || session.run(RustToolchainRequest::Select(Some(path.clone())))
            })
            .enabled(!busy)
            .tooltip(path)
            .button_style(ghost())
            .erased()
        }));
        sections.push(self.manage(&installed, busy));
        if let Some(confirmation) = self.session.confirmation.binding().get() {
            sections.extend(self.confirmation(&confirmation, busy));
        }
        if busy {
            sections.push(self.activity());
        }
        let message = self.session.message.binding().get().or_else(|| {
            if let ScriptToolchainActivity::Failed(message) = &self.snapshot.toolchain_activity {
                Some((message.clone(), true))
            } else {
                None
            }
        });
        if let Some((message, error)) = message {
            let tone = if error {
                SemanticColorRef::error()
            } else {
                SemanticColorRef::on_surface_variant()
            };
            sections.push(
                Text::new(localized(&message))
                    .line_limit(Some(5))
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(tone)
                    .debug_name("language-toolchain-message")
                    .erased(),
            );
        }

        Column::new(
            HorizontalAlignment::Leading,
            8.0,
            TupleView::new(sections).erased(),
        )
        .padding(12.0)
        .fill_width()
        .debug_name("language-toolchain-panel")
        .erased()
    }
}

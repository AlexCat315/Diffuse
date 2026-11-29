//! Language service status and controls for the Rust workspace.

use std::rc::Rc;

use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::prelude::*;
use cove_ui_compose::primitives::media::ui_icons;
use cove_ui_compose::theme::styles::buttons::{
    ButtonStyleViewExt, ToggleButtonStyle, primary, secondary,
};
use cove_ui_compose::{HorizontalAlignment, LayoutDebugExt, Spacer};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::scripting::assets::script_workspace_model::ScriptWorkspaceSnapshot;
use diffuse_editor_core::scripting::rust_analyzer::language::details::ScriptAnalysisHealth;
use diffuse_editor_core::scripting::rust_analyzer::language::script_language_models::ScriptLanguageServiceState;
use diffuse_editor_core::scripting::toolchain::activity::ScriptToolchainActivity;
use diffuse_editor_core::scripting::toolchain::installation::SwiftToolchainInstallProgress;

use super::language_services::log_view::LanguageServerLogView;
use super::language_services::toolchains::{LanguageToolchainPanel, LanguageToolchainSession};
use super::status_bar::{caption, dot, row};
use crate::localization::localized;
use crate::panels::documents::kind::FileIcon;
use crate::panels::shared::editor_panel_components::EditorPanelIconButton;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Overview,
    Logs,
    Toolchains,
}

pub(super) struct LanguageServerStatus {
    app: Rc<EditorApplication>,
    snapshot: ScriptWorkspaceSnapshot,
    on_settings: Rc<dyn Fn()>,
}

impl LanguageServerStatus {
    pub(super) fn new(
        app: Rc<EditorApplication>,
        snapshot: ScriptWorkspaceSnapshot,
        on_settings: impl Fn() + 'static,
    ) -> Self {
        Self {
            app,
            snapshot,
            on_settings: Rc::new(on_settings),
        }
    }

    fn enabled(&self) -> bool {
        self.app.language_catalog().has_script_language_service()
    }

    fn state_title(&self) -> String {
        localized(match self.snapshot.language_service_state {
            ScriptLanguageServiceState::Ready => "Running",
            ScriptLanguageServiceState::Starting => "Starting",
            ScriptLanguageServiceState::Inactive => "Stopped",
            ScriptLanguageServiceState::Unavailable(_) => "Unavailable",
        })
    }

    fn activity_title(&self) -> String {
        let name = match self.snapshot.toolchain_activity {
            ScriptToolchainActivity::Selecting => "Checking Rust Toolchain…",
            ScriptToolchainActivity::Installation(SwiftToolchainInstallProgress::Downloading {
                ..
            }) => "Downloading Rust…",
            ScriptToolchainActivity::Installation(SwiftToolchainInstallProgress::Verifying) => {
                "Verifying Rust…"
            }
            ScriptToolchainActivity::Installation(SwiftToolchainInstallProgress::Installing) => {
                "Installing Rust…"
            }
            _ if self.snapshot.swift_toolchain.is_none() => "Rust Toolchain Not Installed",
            _ => "Language Server",
        };
        localized(name)
    }

    fn tone(&self) -> SemanticColorRef {
        if self.snapshot.toolchain_activity.is_busy() {
            return SemanticColorRef::warning();
        }
        let health = self
            .snapshot
            .language_service_details
            .as_ref()
            .map(|details| &details.health);
        if matches!(health, Some(ScriptAnalysisHealth::Degraded(_))) {
            return SemanticColorRef::error();
        }
        match self.snapshot.language_service_state {
            ScriptLanguageServiceState::Ready if health == Some(&ScriptAnalysisHealth::Healthy) => {
                SemanticColorRef::success()
            }
            ScriptLanguageServiceState::Ready | ScriptLanguageServiceState::Starting => {
                SemanticColorRef::warning()
            }
            ScriptLanguageServiceState::Unavailable(_) => SemanticColorRef::error(),
            ScriptLanguageServiceState::Inactive => SemanticColorRef::on_surface_muted(),
        }
    }

    fn reason(&self) -> Option<(String, bool)> {
        if let ScriptLanguageServiceState::Unavailable(reason) =
            &self.snapshot.language_service_state
        {
            return Some((reason.clone(), true));
        }
        if self.snapshot.swift_toolchain.is_none() {
            return Some((
                localized("No Rust toolchain was found. Install one with rustup."),
                true,
            ));
        }
        if !self.enabled() {
            return Some((
                localized("No language service is enabled. Turn one on in Settings › Extensions."),
                true,
            ));
        }
        if let Some(ScriptAnalysisHealth::Degraded(reason)) = self
            .snapshot
            .language_service_details
            .as_ref()
            .map(|details| &details.health)
        {
            return Some((
                format!("{} · {reason}", localized("Semantic analysis unavailable")),
                true,
            ));
        }
        if self.snapshot.documents.is_empty() {
            return Some((
                localized("Open a Rust file to start the language service."),
                false,
            ));
        }
        if self.snapshot.language_service_state == ScriptLanguageServiceState::Inactive {
            return Some((localized("The language service is stopped."), false));
        }
        None
    }

    fn header(&self) -> AnyView {
        row(
            10.0,
            vec![
                FileIcon::new("language.rs", 18.0)
                    .frame_width(34.0)
                    .frame_height(34.0)
                    .semantic_background(SemanticColorRef::surface_variant())
                    .corner_radius(9.0)
                    .erased(),
                column(
                    2.0,
                    vec![
                        Text::new(localized("Rust Language Service"))
                            .semantic_font(SemanticFontRef::body_strong())
                            .semantic_foreground(SemanticColorRef::on_surface())
                            .erased(),
                        caption(
                            self.snapshot.swift_toolchain.as_ref().map_or_else(
                                || localized("No Rust toolchain"),
                                |toolchain| toolchain.version.clone(),
                            ),
                            SemanticColorRef::on_surface_muted(),
                        )
                        .erased(),
                    ],
                )
                .flex(1.0)
                .frame_min_width(0.0)
                .erased(),
                row(
                    5.0,
                    vec![
                        dot(6.0, self.tone()).erased(),
                        caption(self.state_title(), self.tone()).erased(),
                    ],
                )
                .erased(),
            ],
        )
        .padding_edges(14.0, 10.0)
        .fill_width()
        .erased()
    }

    fn overview(&self) -> AnyView {
        let mut facts = Vec::new();
        if let Some((reason, problem)) = self.reason() {
            let (icon, color) = if problem {
                (
                    ui_icons::status::alert_triangle(),
                    SemanticColorRef::warning(),
                )
            } else {
                (
                    ui_icons::status::info(),
                    SemanticColorRef::on_surface_variant(),
                )
            };
            facts.push(
                row(
                    8.0,
                    vec![
                        Icon::with_semantic(icon, 12.0, color).erased(),
                        Text::new(reason)
                            .line_limit(Some(5))
                            .semantic_font(SemanticFontRef::caption())
                            .semantic_foreground(SemanticColorRef::on_surface_variant())
                            .flex(1.0)
                            .frame_min_width(0.0)
                            .erased(),
                    ],
                )
                .padding(10.0)
                .fill_width()
                .semantic_background(SemanticColorRef::surface_variant())
                .corner_radius(8.0)
                .erased(),
            );
        }
        let script_count = self
            .snapshot
            .documents
            .iter()
            .filter(|document| !document.is_project_source)
            .count();
        let file_count = self.snapshot.documents.len() - script_count;
        facts.push(fact(
            "Analyzes",
            if file_count + script_count == 0 {
                localized("No open Rust files")
            } else {
                localized("%1$d open Rust file(s), %2$d game script(s)")
                    .replace("%1$d", &file_count.to_string())
                    .replace("%2$d", &script_count.to_string())
            },
        ));
        if let Some(details) = &self.snapshot.language_service_details
            && self.snapshot.language_service_state != ScriptLanguageServiceState::Inactive
        {
            facts.push(fact(
                "Semantic Analysis",
                match &details.health {
                    ScriptAnalysisHealth::Checking => localized("Checking semantic analysis…"),
                    ScriptAnalysisHealth::Healthy => localized("Semantic analysis healthy"),
                    ScriptAnalysisHealth::Degraded(reason) => {
                        format!("{} · {reason}", localized("Semantic analysis unavailable"))
                    }
                },
            ));
            if let Some(indexing) = &details.indexing {
                let value = indexing.percentage.map_or_else(
                    || indexing.title.clone(),
                    |percentage| format!("{} · {percentage}%", indexing.title),
                );
                facts.push(fact("Indexing", value));
            }
            if let Some(bytes) = details.resident_memory_bytes {
                facts.push(fact(
                    "Memory",
                    format!("rust-analyzer · {} MB", bytes / 1_048_576),
                ));
            }
        }
        facts.push(fact(
            "Language Service",
            localized(if self.enabled() {
                "Enabled"
            } else {
                "Disabled"
            }),
        ));
        column(10.0, facts)
            .padding_edges(14.0, 4.0)
            .fill_width()
            .erased()
    }

    fn footer(&self, open: Signal<bool>) -> AnyView {
        let busy = self.snapshot.toolchain_activity.is_busy();
        let running = self.snapshot.language_service_state != ScriptLanguageServiceState::Inactive;
        let can_start = self.enabled()
            && !busy
            && !self.snapshot.documents.is_empty()
            && self.snapshot.swift_toolchain.is_some();
        let mut controls = vec![
            Button::new(
                Text::new(localized(if running {
                    "Restart Server"
                } else {
                    "Start Server"
                })),
                {
                    let scripts = self.app.workstation.scripts.clone();
                    move || {
                        open.set(false);
                        scripts.stop_language_service();
                        scripts.retry_language_service();
                    }
                },
            )
            .enabled(can_start)
            .button_style(primary())
            .debug_name("language-server-restart")
            .erased(),
        ];
        if running {
            controls.push(
                Button::new(Text::new(localized("Stop Server")), {
                    let scripts = self.app.workstation.scripts.clone();
                    move || {
                        open.set(false);
                        scripts.stop_language_service();
                    }
                })
                .enabled(self.enabled() && !busy)
                .button_style(secondary())
                .debug_name("language-server-stop")
                .erased(),
            );
        }
        controls.push(Spacer::default().erased());
        let settings = self.on_settings.clone();
        controls.push(
            EditorPanelIconButton::enabled(
                ui_icons::action::settings(),
                localized("Settings..."),
                move || {
                    open.set(false);
                    settings();
                },
            )
            .debug_name("language-server-settings")
            .erased(),
        );
        row(8.0, controls)
            .padding_edges(14.0, 10.0)
            .fill_width()
            .erased()
    }
}

impl View for LanguageServerStatus {
    fn body(&self, scope: &Scope) -> AnyView {
        let open = scope.state(|| false);
        let page = scope.state(Page::default);
        let toolchains = scope.state(|| None::<Rc<LanguageToolchainSession>>);
        let current = page.get();
        let tabs = [
            (Page::Overview, "Overview", "overview"),
            (Page::Logs, "Logs", "logs"),
            (Page::Toolchains, "Toolchains", "toolchains"),
        ]
        .into_iter()
        .map(|(option, title, id)| {
            let app = self.app.clone();
            Button::new(Text::new(localized(title)), move || {
                if option == Page::Toolchains && toolchains.get().is_none() {
                    toolchains.set(Some(LanguageToolchainSession::new(app.clone())));
                }
                page.set(option);
            })
            .selected(current == option)
            .button_style(ToggleButtonStyle::new(0.0, 24.0))
            .debug_name(&format!("language-server-page-{id}"))
            .erased()
        })
        .collect();
        let body = match current {
            Page::Overview => self.overview(),
            Page::Logs => {
                LanguageServerLogView(self.snapshot.language_service_details.clone()).erased()
            }
            Page::Toolchains => {
                let session = toolchains
                    .get()
                    .unwrap_or_else(|| LanguageToolchainSession::new(self.app.clone()));
                ScrollView::vertical(LanguageToolchainPanel {
                    session,
                    snapshot: self.snapshot.clone(),
                })
                .frame_height(320.0)
                .erased()
            }
        };
        let menu = column(
            0.0,
            vec![
                self.header(),
                row(4.0, tabs)
                    .padding_edges(14.0, 3.0)
                    .fill_width()
                    .erased(),
                body,
                self.footer(open),
            ],
        )
        .fill_width()
        .frame_min_width(0.0)
        .semantic_background(SemanticColorRef::surface())
        .corner_radius(12.0)
        .semantic_border(SemanticColorRef::divider(), 1.0);
        let trigger = row(
            5.0,
            vec![
                dot(6.0, self.tone()).erased(),
                caption(self.activity_title(), SemanticColorRef::on_surface_muted()).erased(),
            ],
        )
        .padding_edges(6.0, 0.0)
        .frame_height(20.0);
        Popover::new(trigger, menu)
            .trigger_description(PopoverTriggerDescription {
                label: format!(
                    "{} · Rust · {}",
                    localized("Language Server"),
                    self.state_title()
                ),
                ..Default::default()
            })
            .is_presented(open.binding())
            .width(420.0)
            .placement(PopoverPlacement::TopTrailing)
            .surface(PopoverSurface::Content)
            .overflow(PopoverOverflow::Flip)
            .debug_name("editor-status-language-server")
            .erased()
    }
}

fn fact(label: &str, value: String) -> AnyView {
    row(
        8.0,
        vec![
            caption(localized(label), SemanticColorRef::on_surface_muted())
                .frame_width(96.0)
                .erased(),
            Text::new(value)
                .line_limit(Some(2))
                .semantic_font(SemanticFontRef::caption())
                .semantic_foreground(SemanticColorRef::on_surface_variant())
                .flex(1.0)
                .frame_min_width(0.0)
                .erased(),
        ],
    )
    .fill_width()
    .erased()
}

fn column(spacing: f32, views: Vec<AnyView>) -> Column {
    Column::new(
        HorizontalAlignment::Leading,
        spacing,
        TupleView::new(views).erased(),
    )
}

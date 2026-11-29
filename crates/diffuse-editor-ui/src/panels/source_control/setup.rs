//! Version control bootstrap from Setup.swift.

use std::sync::Arc;

use cove_ui_compose::modifiers::layout::{LayoutFrameExt, PaddingExt};
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::feedback::Spinner;
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::text::{Text, text_buffer::TextBuffer, text_field::TextField};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, primary, secondary};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{AnyView, LayoutDebugExt, Scope, ScrollbarGutter, View};
use diffuse_editor_core::version_control::model::{
    VersionControlAvailability, VersionControlSnapshot, VersionControlSystem,
};
use diffuse_editor_core::version_control::workspace::EditorVersionControl;

use crate::localization::localized;

use super::panel::{caption, column, start_operation};

pub struct SourceControlSetup {
    pub model: Arc<EditorVersionControl>,
    pub snapshot: VersionControlSnapshot,
}

impl View for SourceControlSetup {
    fn body(&self, scope: &Scope) -> AnyView {
        let busy = self.snapshot.operation.is_some();
        let mut views = Vec::new();
        if let VersionControlAvailability::ToolMissing(system) = &self.snapshot.availability {
            views.push(AnyView::new(
                Text::new(localized("%@ is not installed").replace("%@", &system.title()))
                    .semantic_font(SemanticFontRef::body_strong()),
            ));
            views.push(caption(install_hint(system)));
            views.push(AnyView::new(
                Button::title(localized("Check Again"), {
                    let model = self.model.clone();
                    move || {
                        start_operation({
                            let model = model.clone();
                            move || model.refresh()
                        });
                    }
                })
                .enabled(!busy)
                .button_style(secondary()),
            ));
        } else {
            let git = VersionControlSystem::git();
            let lore = VersionControlSystem::lore();
            views.push(AnyView::new(
                Text::new(localized("Initialize Version Control"))
                    .semantic_font(SemanticFontRef::body_strong()),
            ));
            if self.snapshot.installed_systems.contains(&git) {
                views.push(AnyView::new(
                    Button::title(localized("Initialize Git Repository"), {
                        let model = self.model.clone();
                        move || {
                            start_operation({
                                let model = model.clone();
                                let system = git.clone();
                                move || model.initialize(system, None)
                            });
                        }
                    })
                    .enabled(!busy)
                    .button_style(primary())
                    .debug_name("source-control-init-git"),
                ));
            } else {
                views.push(caption(install_hint(&git)));
            }
            if self.snapshot.installed_systems.contains(&lore) {
                let remote = scope.state(|| TextBuffer::new("lore://127.0.0.1:41337/"));
                let address = remote.get().string_value();
                views.push(AnyView::new(
                    TextField::new(localized("Repository URL"), remote.into()).fill_width(),
                ));
                views.push(AnyView::new(
                    Button::title(localized("Create Lore Repository"), {
                        let model = self.model.clone();
                        move || {
                            start_operation({
                                let model = model.clone();
                                let system = lore.clone();
                                let address = address.trim().to_owned();
                                move || model.initialize(system, Some(&address))
                            });
                        }
                    })
                    .enabled(!busy && !remote.get().string_value().trim().is_empty())
                    .button_style(secondary())
                    .debug_name("source-control-init-lore"),
                ));
            } else {
                views.push(caption(install_hint(&lore)));
            }
        }
        if let Some(error) = &self.snapshot.error {
            views.push(AnyView::new(
                Text::new(error)
                    .line_limit(Some(6))
                    .semantic_foreground(SemanticColorRef::error()),
            ));
        }
        if busy {
            views.push(AnyView::new(Spinner::new().size(12.0)));
        }
        AnyView::new(
            ScrollView::vertical(column(10.0, views).padding(16.0).fill_width())
                .scrollbar_gutter(ScrollbarGutter::Stable)
                .debug_name("source-control-setup"),
        )
    }
}

fn install_hint(system: &VersionControlSystem) -> String {
    match system.raw_value() {
        "git" => localized("Install Git (on macOS: xcode-select --install), then check again."),
        "lore" => localized(
            "Install the Lore CLI from github.com/EpicGames/lore (it installs to ~/.local/bin), then check again.",
        ),
        _ => localized("%@ is not installed").replace("%@", &system.title()),
    }
}

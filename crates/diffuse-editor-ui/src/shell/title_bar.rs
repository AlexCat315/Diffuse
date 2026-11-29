//! Window controls, project selection and playback from TitleBar.swift.

use std::rc::Rc;

use cove_ui::hosts::desktop::window::chrome_views::ImmersiveWindowTitleBar;
use cove_ui_compose::modifiers::layout::{FlexExt, PaddingExt};
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::controls::fields::select::{Select, SelectOption};
use cove_ui_compose::primitives::media::ui_icons;
use cove_ui_compose::scene_core::Binding;
use cove_ui_compose::theme::styles::buttons::ButtonStyleViewExt;
use cove_ui_compose::{
    AnyView, DynamicField, Observed, Row, Scope, Spacer, TupleView, VerticalAlignment, View,
};
use diffuse_editor_core::state::editor_state::PlaybackState;
use diffuse_editor_core::state::workspace::content::EditorContent;
use diffuse_editor_core::state::workspace::editor_workbench_state::EditorViewportMode;

use super::appearance::EditorChromeButtonStyle;
use super::canvas_chrome::EditorCanvasChrome;
use crate::ai::surface::{EditorAssistantSurface, EditorAssistantSurfaceState, EditorStudioView};
use crate::ai::view_switch::EditorViewSwitch;
use crate::commands::command::EditorCommand;
use crate::commands::dispatcher::EditorCommandDispatcher;
use crate::localization::localized;
use crate::panels::plugins::host::ObservedWorkbenchCatalog;
use crate::panels::shared::editor_panel_components::EditorPanelIconButton;
use crate::projects::editor_launch_context::{
    EditorLaunchBundle, EditorLaunchContext, EditorProjectEntry,
};
use crate::toolbar::contributed::PluginToolbar;

pub struct EditorTitleBar {
    context: Rc<EditorLaunchContext>,
    bundle: Rc<EditorLaunchBundle>,
    projects: Observed<EditorLaunchContext, Vec<EditorProjectEntry>>,
    workbench: ObservedWorkbenchCatalog,
    studio: Observed<EditorAssistantSurface, EditorAssistantSurfaceState>,
    view_switch: AnyView,
}

impl EditorTitleBar {
    pub fn new(context: Rc<EditorLaunchContext>, bundle: Rc<EditorLaunchBundle>) -> Self {
        let projects = Observed::new(context.clone(), EditorLaunchContext::projects);
        let workbench = ObservedWorkbenchCatalog::new(bundle.app.workbench());
        let studio = Observed::new(bundle.studio.clone(), EditorAssistantSurface::state);
        let view_switch = AnyView::new(EditorViewSwitch::new(
            bundle.app.clone(),
            bundle.studio.clone(),
        ));
        Self {
            context,
            bundle,
            projects,
            workbench,
            studio,
            view_switch,
        }
    }

    fn region_toggle(&self, leading: bool) -> AnyView {
        let label = if leading {
            "Toggle Leading Panel"
        } else {
            "Toggle Trailing Panel"
        };
        let studio = self.bundle.studio.clone();
        AnyView::new(EditorPanelIconButton::enabled(
            ui_icons::layout::columns_2(),
            localized(label),
            move || studio.toggle_region(leading),
        ))
    }

    fn command_button(&self, title: &str, command: EditorCommand, selected: bool) -> AnyView {
        let context = self.context.clone();
        let bundle = self.bundle.clone();
        AnyView::new(
            Button::title(localized(title), move || {
                EditorCommandDispatcher::handle(command.clone(), &bundle, &context)
            })
            .selected(selected)
            .button_style(EditorChromeButtonStyle::new(28.0)),
        )
    }
}

impl View for EditorTitleBar {
    fn body(&self, _scope: &Scope) -> AnyView {
        let app = &self.bundle.app;
        self.studio.get();
        let workbench_visible = self.bundle.studio.view() == EditorStudioView::make();
        let content = app.store.content();
        let mode = app.store.viewport_mode();
        let state = app.store.playback_state();
        let projects = self.projects.get();
        let mut views = Vec::new();
        if workbench_visible {
            if !projects.is_empty() {
                let selection = Binding::new(
                    {
                        let context = self.context.clone();
                        move || context.active_directory().unwrap_or_default()
                    },
                    {
                        let context = self.context.clone();
                        let bundle = self.bundle.clone();
                        move |path| {
                            EditorCommandDispatcher::handle(
                                EditorCommand::ActivateProject(path),
                                &bundle,
                                &context,
                            )
                        }
                    },
                );
                views.push(AnyView::new(
                    Select::new(
                        selection,
                        projects
                            .into_iter()
                            .map(|project| SelectOption::new(project.directory, project.name, true))
                            .collect(),
                    )
                    .width(174.0),
                ));
            }
            views.push(self.command_button("Open Folder...", EditorCommand::OpenFolder, false));
            views.push(self.command_button(
                "Scene",
                EditorCommand::ShowContent(EditorContent::Scene),
                content == EditorContent::Scene,
            ));
            views.push(self.command_button(
                "Code",
                EditorCommand::ShowContent(EditorContent::Files),
                content == EditorContent::Files,
            ));
            if content == EditorContent::Scene {
                views.push(self.command_button("New Scene", EditorCommand::NewScene, false));
                views.push(self.command_button("Open Scene...", EditorCommand::OpenScene, false));
                views.push(self.command_button("Save Scene", EditorCommand::SaveScene, false));
            }
        } else {
            views.push(self.region_toggle(true));
        }
        views.push(self.view_switch.clone());
        views.push(AnyView::new(Spacer::new(8.0)));
        let toolbar = self.workbench.snapshot().toolbar_items;
        if workbench_visible && !toolbar.is_empty() {
            views.push(AnyView::new(PluginToolbar::new(toolbar, {
                let context = self.context.clone();
                let bundle = self.bundle.clone();
                move |command| EditorCommandDispatcher::handle(command, &bundle, &context)
            })));
        }

        if workbench_visible && content == EditorContent::Scene {
            let app = app.clone();
            let next = if mode == EditorViewportMode::Scene {
                EditorViewportMode::Game
            } else {
                EditorViewportMode::Scene
            };
            views.push(AnyView::new(
                Button::title(localized("Game"), move || app.set_viewport_mode(next))
                    .selected(mode == EditorViewportMode::Game)
                    .button_style(EditorChromeButtonStyle::new(28.0)),
            ));
            views.push(self.command_button(
                if state == PlaybackState::Playing {
                    "Pause"
                } else {
                    "Play"
                },
                EditorCommand::TogglePlayback,
                state == PlaybackState::Playing,
            ));
            if state != PlaybackState::Stopped {
                views.push(self.command_button(
                    "Stop",
                    EditorCommand::SetPlaybackState(PlaybackState::Stopped),
                    false,
                ));
            }
        }
        if !workbench_visible {
            views.push(self.region_toggle(false));
        }
        views.push(self.command_button("Settings", EditorCommand::OpenSettings, false));
        let bar = AnyView::new(
            Row::new(
                VerticalAlignment::Center,
                6.0,
                AnyView::new(TupleView::new(views)),
            )
            .padding_edges(6.0, 0.0)
            .flex(1.0),
        );
        AnyView::new(EditorCanvasChrome::new(move || {
            AnyView::new(ImmersiveWindowTitleBar::new(bar.clone()).height(40.0))
        }))
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![
            self.projects.dynamic_field("projects"),
            self.studio.dynamic_field("studio"),
        ]
    }
}

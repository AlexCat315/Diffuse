//! Desktop workbench composition from RootView.swift.

use std::rc::Rc;

use cove_ui_addons::workspace::{WorkspaceTheme, WorkspaceThemeEnvironment, WorkspaceView};
use cove_ui_compose::modifiers::layout::{EdgeInsets, FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::primitives::overlays::{LayerRoot, PortalHost, ShortcutHost};
use cove_ui_compose::scene_core::{Align, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::{SemanticColorRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, DynamicField, LayoutDebugExt, Observed, Scope, TupleView, View, ViewExt,
};
use diffuse_editor_core::state::editor_state::EditorThemeMode;

use super::chrome::editor_presentation_boundary::EditorPresentationBoundary;
use super::chrome::shortcut_handler::EditorShortcutHandler;
use super::chrome::unsaved_changes_dialog::UnsavedChangesDialog;
use crate::ai::agent_review::AgentReview;
use crate::ai::command_palette_overlay::CommandPaletteOverlay;
use crate::ai::surface::{EditorAssistantSurface, EditorAssistantSurfaceState, EditorStudioView};
use crate::commands::catalog::{EditorCommandCatalog, EditorCommandContext};
use crate::commands::dispatcher::EditorCommandDispatcher;
use crate::panels::plugins::host::ObservedWorkbenchCatalog;
use crate::panels::plugins::plugin_surface::PluginSurface;
use crate::projects::editor_launch_context::{EditorLaunchBundle, EditorLaunchContext};
use crate::shell::activity_rail::EditorActivityRail;
use crate::shell::notifications::{EditorNotificationHost, EditorNotifications};
use crate::shell::status_bar::EditorStatusBar;
use crate::shell::title_bar::EditorTitleBar;

pub struct EditorRootView {
    context: Rc<EditorLaunchContext>,
    bundle: Rc<EditorLaunchBundle>,
    studio: Observed<EditorAssistantSurface, EditorAssistantSurfaceState>,
    catalog: ObservedWorkbenchCatalog,
}

impl EditorRootView {
    pub fn new(context: Rc<EditorLaunchContext>, bundle: Rc<EditorLaunchBundle>) -> Self {
        let studio = Observed::new(bundle.studio.clone(), EditorAssistantSurface::state);
        let catalog = ObservedWorkbenchCatalog::new(bundle.app.workbench());
        Self {
            context,
            bundle,
            studio,
            catalog,
        }
    }
}

impl View for EditorRootView {
    fn body(&self, _scope: &Scope) -> AnyView {
        let app = &self.bundle.app;
        self.studio.get();
        let selected = self.bundle.studio.view();
        let panel = self
            .catalog
            .snapshot()
            .panels
            .into_iter()
            .find(|panel| EditorStudioView::for_panel(panel).as_ref() == Some(&selected));
        let presentation = app.store.presentation();
        let theme = app.resolved_theme(presentation.theme_mode == EditorThemeMode::Dark);
        let shortcut = ShortcutHost::new({
            let bundle = self.bundle.clone();
            let context = self.context.clone();
            move |key| {
                let model = EditorCommandContext::from_application(&bundle.app);
                let catalog = EditorCommandCatalog::make(&model);
                if !catalog
                    .entry(key)
                    .is_some_and(|entry| EditorCommandDispatcher::is_wired(&entry.command))
                {
                    return false;
                }
                EditorShortcutHandler::handle_default(
                    key,
                    &catalog,
                    false,
                    &mut || {},
                    &mut |command| {
                        EditorCommandDispatcher::handle(command, &bundle, &context);
                    },
                )
            }
        });
        let content_view = if let Some(panel) = panel {
            let id = panel.id.clone();
            AnyView::new(PluginSurface::new(app.clone(), panel, self.bundle.studio.clone()).id(id))
        } else {
            self.bundle.registry_revision.binding().get();
            let workspace = WorkspaceView::with_registry(
                self.bundle.controller.clone(),
                &self.bundle.registry.borrow(),
            )
            .flex(1.0)
            .frame(None, None, Some(0.0), Some(0.0), None, None)
            .padding_insets(EdgeInsets::new(0.0, 0.0, 0.0, 6.0))
            .composition_local(
                WorkspaceThemeEnvironment::key(),
                WorkspaceTheme {
                    tab_bar_height: 32.0,
                    animates_layout: true,
                    shows_collapsed_rails: false,
                    ..WorkspaceTheme::default()
                },
            )
            .layout_role("editor-workspace")
            .debug_name("editor-workspace");
            let rail = EditorActivityRail::new(self.bundle.clone(), {
                let context = self.context.clone();
                let bundle = self.bundle.clone();
                move |command| EditorCommandDispatcher::handle(command, &bundle, &context)
            });
            AnyView::new(
                BoxView::new(
                    FlexDirection::Row,
                    Align::Stretch,
                    Justify::FlexStart,
                    Wrap::NoWrap,
                    0.0,
                    AnyView::new(TupleView::new(vec![
                        AnyView::new(rail),
                        AnyView::new(workspace),
                    ])),
                )
                .frame(None, None, Some(0.0), Some(0.0), None, None),
            )
        };
        let mut chrome = vec![
            AnyView::new(shortcut),
            AnyView::new(EditorTitleBar::new(
                self.context.clone(),
                self.bundle.clone(),
            )),
            AnyView::new(content_view.flex(1.0)),
        ];
        if selected == EditorStudioView::make() {
            let bundle = self.bundle.clone();
            let context = self.context.clone();
            chrome.push(AnyView::new(EditorStatusBar::new(
                self.bundle.clone(),
                move |command| EditorCommandDispatcher::handle(command, &bundle, &context),
            )));
        }
        let content = BoxView::new(
            FlexDirection::Column,
            Align::Stretch,
            Justify::FlexStart,
            Wrap::NoWrap,
            0.0,
            AnyView::new(TupleView::new(chrome)),
        )
        .semantic_background(SemanticColorRef::background())
        .flex(1.0);
        let mut portals = vec![
            AnyView::new(PortalHost::new()),
            AnyView::new(EditorNotificationHost(EditorNotifications::of(app))),
        ];
        if let Some(request) = app.store.pending_close_request() {
            portals.push(AnyView::new(UnsavedChangesDialog::new(
                app.clone(),
                request,
            )));
        } else if let Some(request) = app.store.pending_confirmation_request() {
            portals.push(AnyView::new(AgentReview::new(app.clone(), request)));
        } else if app.store.command_palette_visible() {
            portals.push(AnyView::new(CommandPaletteOverlay::presentation(
                self.context.clone(),
                self.bundle.clone(),
            )));
        }
        AnyView::new(EditorPresentationBoundary::new(
            presentation,
            Some(theme),
            AnyView::new(LayerRoot::with_portals(content, TupleView::new(portals))),
        ))
    }
    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![self.studio.dynamic_field("studio")]
    }
}

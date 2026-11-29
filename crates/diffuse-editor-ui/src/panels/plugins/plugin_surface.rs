//! A contributed workbench view with independently selected regions.

use std::rc::Rc;

use cove_ui_compose::modifiers::layout::{FlexExt, FrameDimension, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::scene_core::{Align, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::styles::buttons::ButtonStyleViewExt;
use cove_ui_compose::theme::{SemanticColorRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, DynamicField, LayoutDebugExt, Observed, Row, Scope, TupleView,
    VerticalAlignment, View, ViewExt,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::contributions::workbench::contributed::ContributedPanel;

use crate::ai::surface::{EditorAssistantSurface, EditorAssistantSurfaceState, EditorStudioView};
use crate::shell::appearance::EditorChromeButtonStyle;

use super::host::{ObservedWorkbenchCatalog, PluginPanelView};

pub(crate) struct PluginSurface {
    app: Rc<EditorApplication>,
    panel: ContributedPanel,
    layout: Rc<EditorAssistantSurface>,
    observed: Observed<EditorAssistantSurface, EditorAssistantSurfaceState>,
    catalog: ObservedWorkbenchCatalog,
}

impl PluginSurface {
    pub fn new(
        app: Rc<EditorApplication>,
        panel: ContributedPanel,
        layout: Rc<EditorAssistantSurface>,
    ) -> Self {
        Self {
            observed: Observed::new(layout.clone(), EditorAssistantSurface::state),
            catalog: ObservedWorkbenchCatalog::new(app.workbench()),
            app,
            panel,
            layout,
        }
    }

    fn panel_content(&self, panel: &ContributedPanel) -> PluginPanelView {
        PluginPanelView {
            app: self.app.clone(),
            id: panel.id.clone(),
        }
    }

    fn region(
        &self,
        panels: &[&ContributedPanel],
        slot: &str,
        width: Option<f32>,
        selected: Option<&str>,
    ) -> Option<AnyView> {
        let available: Vec<_> = panels
            .iter()
            .copied()
            .filter(|panel| panel.slot == slot)
            .collect();
        let first = *available.first()?;
        let active = available
            .iter()
            .copied()
            .find(|panel| Some(panel.id.as_str()) == selected)
            .unwrap_or(first);
        let mut children = Vec::new();
        if available.len() > 1 {
            let tabs = available
                .into_iter()
                .map(|panel| {
                    let selected = panel.id == active.id;
                    let button = Button::title(&panel.title, {
                        let layout = self.layout.clone();
                        let id = panel.id.clone();
                        let slot = slot.to_owned();
                        move || layout.select_region_panel(id.clone(), slot.clone())
                    })
                    .selected(selected)
                    .button_style(EditorChromeButtonStyle::new(28.0))
                    .semantic_background(if selected {
                        SemanticColorRef::surface_raised()
                    } else {
                        SemanticColorRef::clear()
                    })
                    .corner_radius(6.0)
                    .debug_name(&format!("plugin-region-tab-{}", panel.id));
                    AnyView::new(button)
                })
                .collect();
            children.push(AnyView::new(
                ScrollView::horizontal(
                    Row::new(
                        VerticalAlignment::Center,
                        4.0,
                        AnyView::new(TupleView::new(tabs)),
                    )
                    .padding(8.0),
                )
                .frame_height(44.0),
            ));
        }
        children.push(AnyView::new(
            self.panel_content(active)
                .id(active.id.clone())
                .flex(1.0)
                .frame(None, None, Some(0.0), Some(0.0), None, None)
                .debug_name(&format!("plugin-region-content-{}", active.id)),
        ));
        Some(AnyView::new(
            column(children)
                .frame(
                    width.map(FrameDimension::Points),
                    None,
                    Some(0.0),
                    Some(0.0),
                    None,
                    None,
                )
                .flex_with(0.0, 0.0, Some(width.unwrap_or(160.0)))
                .semantic_background(SemanticColorRef::surface())
                .debug_name(&format!("plugin-region-{slot}")),
        ))
    }
}

impl View for PluginSurface {
    fn body(&self, _scope: &Scope) -> AnyView {
        self.observed.get();
        let catalog = self.catalog.snapshot();
        let identity = EditorStudioView::for_panel(&self.panel);
        let regions = self.layout.regions();
        let panels: Vec<_> = catalog
            .panels
            .iter()
            .filter(|panel| {
                identity
                    .as_ref()
                    .is_some_and(|view| panel.in_surface.as_deref() == Some(&view.id))
            })
            .collect();
        let chosen = |slot| regions.selected_panels.get(slot).map(String::as_str);
        let mut children = Vec::new();
        if regions.leading {
            children.extend(self.region(&panels, "leading", Some(280.0), chosen("leading")));
        }
        let mut center = vec![AnyView::new(
            self.panel_content(&self.panel)
                .id(self.panel.id.clone())
                .flex(1.0)
                .frame(None, None, Some(0.0), Some(0.0), None, None)
                .debug_name("plugin-main"),
        )];
        center.extend(self.region(&panels, "bottom", None, chosen("bottom")));
        children.push(AnyView::new(column(center).flex(1.0).frame(
            None,
            None,
            Some(0.0),
            Some(0.0),
            None,
            None,
        )));
        if regions.trailing {
            children.extend(self.region(&panels, "trailing", Some(320.0), chosen("trailing")));
        }
        AnyView::new(
            BoxView::new(
                FlexDirection::Row,
                Align::Stretch,
                Justify::FlexStart,
                Wrap::NoWrap,
                0.0,
                AnyView::new(TupleView::new(children)),
            )
            .flex(1.0)
            .frame(None, None, Some(0.0), Some(0.0), None, None)
            .debug_name(&format!("plugin-surface-{}", self.panel.id)),
        )
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![self.observed.dynamic_field("layout")]
    }
}

fn column(children: Vec<AnyView>) -> BoxView {
    BoxView::new(
        FlexDirection::Column,
        Align::Stretch,
        Justify::FlexStart,
        Wrap::NoWrap,
        0.0,
        AnyView::new(TupleView::new(children)),
    )
}

//! Switches between the editor workbench and the views contributed by packages.

use std::path::PathBuf;
use std::rc::Rc;

use cove_ui_compose::core_exports::cove_imaging::BundleImageResource;
use cove_ui_compose::modifiers::interaction::AccessibilityExt;
use cove_ui_compose::modifiers::layout::{LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::feedback::Spinner;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::theme::styles::buttons::ButtonStyleViewExt;
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, DynamicField, EmptyView, LayoutDebugExt, Observed, Row, Scope, TupleView,
    VerticalAlignment, View,
};
use diffuse_editor_core::ai::chat::ai_chat_message::AIChatAssistantState;
use diffuse_editor_core::ai::chat::editor_agent_task_service::EditorAgentTaskPhase;
use diffuse_editor_core::application::editor_application::EditorApplication;

use crate::localization::localized;
use crate::panels::plugins::host::ObservedWorkbenchCatalog;
use crate::resources_support::EditorAppResourceBundle;
use crate::shell::appearance::EditorChromeButtonStyle;

use super::assistant_hosting::EditorStudioViewSegment;
use super::surface::{EditorAssistantSurface, EditorAssistantSurfaceState, EditorStudioView};

pub(crate) struct EditorViewSwitch {
    app: Rc<EditorApplication>,
    layout: Rc<EditorAssistantSurface>,
    observed: Observed<EditorAssistantSurface, EditorAssistantSurfaceState>,
    catalog: ObservedWorkbenchCatalog,
}

impl EditorViewSwitch {
    pub fn new(app: Rc<EditorApplication>, layout: Rc<EditorAssistantSurface>) -> Self {
        Self {
            observed: Observed::new(layout.clone(), EditorAssistantSurface::state),
            catalog: ObservedWorkbenchCatalog::new(app.workbench()),
            app,
            layout,
        }
    }
}

impl View for EditorViewSwitch {
    fn body(&self, _scope: &Scope) -> AnyView {
        self.observed.get();
        let catalog = self.catalog.snapshot();
        let mut segments = vec![EditorStudioViewSegment::new(
            EditorStudioView::make(),
            localized("Workbench"),
            None,
        )];
        for panel in catalog.panels {
            if let Some(view) = EditorStudioView::for_panel(&panel) {
                segments.push(EditorStudioViewSegment::new(view, panel.title, panel.icon));
            }
        }
        if segments.len() == 1 {
            return AnyView::new(EmptyView);
        }
        let current = self.layout.view();
        let working = self
            .app
            .store
            .agent_tasks()
            .iter()
            .any(|task| task.phase == EditorAgentTaskPhase::Planning)
            || self.app.store.chat_messages().iter().any(|message| {
                matches!(
                    message.assistant_state,
                    Some(AIChatAssistantState::Thinking | AIChatAssistantState::Streaming(_))
                )
            });
        let reviews = self
            .app
            .store
            .pending_confirmation_request()
            .map_or(0, |request| request.questions.len());
        let buttons = segments
            .into_iter()
            .map(|segment| {
                let selected = segment.view == current;
                let agent = segment.view == EditorStudioView::agent();
                let leading = if agent && working && reviews == 0 {
                    AnyView::new(Spinner::new().size(11.0))
                } else {
                    let color = if agent && self.app.is_agent_enabled() {
                        SemanticColorRef::accent()
                    } else {
                        SemanticColorRef::on_surface_muted()
                    };
                    AnyView::new(Icon::with_semantic(icon(&segment, agent), 12.0, color))
                };
                let mut label = vec![
                    leading,
                    AnyView::new(Text::new(segment.title).semantic_font(SemanticFontRef::label())),
                ];
                if agent && reviews > 0 {
                    label.push(AnyView::new(
                        Text::new(reviews.to_string())
                            .semantic_font(SemanticFontRef::caption())
                            .semantic_foreground(SemanticColorRef::on_accent())
                            .padding_edges(5.0, 0.0)
                            .frame_height(16.0)
                            .semantic_background(SemanticColorRef::accent())
                            .corner_radius(8.0)
                            .accessibility(move |semantic| {
                                semantic.label =
                                    format!("{reviews} {}", localized("Awaiting Review"))
                            }),
                    ));
                }
                let name = format!("editor-view-{}", segment.view.id);
                let layout = self.layout.clone();
                AnyView::new(
                    Button::new(row(6.0, label).padding_edges(12.0, 0.0), move || {
                        layout.show(segment.view.clone())
                    })
                    .selected(selected)
                    .button_style(EditorChromeButtonStyle::new(26.0))
                    .semantic_background(if selected {
                        SemanticColorRef::surface_raised()
                    } else {
                        SemanticColorRef::clear()
                    })
                    .corner_radius(7.0)
                    .accessibility(move |semantic| semantic.state.is_selected = selected)
                    .debug_name(&name),
                )
            })
            .collect();
        AnyView::new(
            row(2.0, buttons)
                .padding(2.0)
                .semantic_background(SemanticColorRef::surface_sunken())
                .corner_radius(9.0)
                .debug_name("editor-view-switch"),
        )
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![self.observed.dynamic_field("layout")]
    }
}

fn icon(segment: &EditorStudioViewSegment, agent: bool) -> BundleImageResource {
    if agent {
        return ui_icons::status::sparkles();
    }
    if let (Some(name), Some(bundle)) = (
        &segment.icon,
        EditorAppResourceBundle::bundle_if_available(),
    ) {
        return BundleImageResource::svg(
            name,
            bundle.root().to_path_buf(),
            Some(PathBuf::from("PanelIcons")),
        );
    }
    ui_icons::layout::columns_2()
}

fn row(spacing: f32, children: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(children)),
    )
}

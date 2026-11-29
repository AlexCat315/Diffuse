//! Workbench sidebar controls from `Editor/Sources/EditorUI/Shell/ActivityRail.swift`.

use std::rc::Rc;

use cove_ui_compose::core_exports::cove_imaging::BundleImageResource;
use cove_ui_compose::modifiers::animation_value::AnimationValueExt;
use cove_ui_compose::modifiers::layout::{EdgeInsets, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::{Button, ButtonIconSource};
use cove_ui_compose::primitives::media::ui_icons;
use cove_ui_compose::scene_core::{Align, Color, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::SemanticMotionRef;
use cove_ui_compose::theme::styles::buttons::{
    ButtonStyle, ButtonStyleConfiguration, ButtonStyleViewExt,
};
use cove_ui_compose::{
    AnyView, BoxView, Column, DynamicField, EmptyView, HorizontalAlignment, LayoutDebugExt,
    Observed, Row, Scope, Spacer, TupleView, VerticalAlignment, View,
};

use crate::commands::command::EditorCommand;
use crate::localization::localized;
use crate::projects::editor_launch_context::EditorLaunchBundle;
use crate::shell::sidebar::EditorSidebar;

pub struct EditorActivityRail {
    bundle: Rc<EditorLaunchBundle>,
    selection: Observed<EditorSidebar, cove_ui_addons::workspace::WorkspacePanelID>,
    on_command: Rc<dyn Fn(EditorCommand)>,
}

impl EditorActivityRail {
    pub fn new(
        bundle: Rc<EditorLaunchBundle>,
        on_command: impl Fn(EditorCommand) + 'static,
    ) -> Self {
        Self {
            selection: Observed::new(bundle.sidebar.clone(), EditorSidebar::selection),
            bundle,
            on_command: Rc::new(on_command),
        }
    }
}

impl View for EditorActivityRail {
    fn body(&self, _scope: &Scope) -> AnyView {
        let selection = self.selection.get();
        let controller = self.bundle.controller.borrow();
        let document = controller.document();
        let sidebar_visible = controller.maximized_panel_id().is_none()
            && document
                .group_containing(&EditorSidebar::PANEL_ID.into())
                .is_some_and(|group| !group.is_collapsed);
        let mut controls = vec![
            self.panel(
                "hierarchy",
                "Outline",
                ui_icons::text::list(),
                sidebar_visible && selection.as_str() == "hierarchy",
            ),
            self.panel(
                "files",
                "Files",
                ui_icons::file::folder(),
                sidebar_visible && selection.as_str() == "files",
            ),
            self.panel(
                "source-control",
                "Source Control",
                ui_icons::editor::git_branch(),
                sidebar_visible && selection.as_str() == "source-control",
            ),
        ];
        if self.bundle.app.workstation.tasks.snapshot().is_available() {
            controls.push(self.panel(
                "tasks",
                "Tasks",
                ui_icons::editor::box_(),
                sidebar_visible && selection.as_str() == "tasks",
            ));
        }
        controls.push(AnyView::new(Spacer::default()));
        controls.push(AnyView::new(
            self.button(
                "Settings",
                ui_icons::action::settings(),
                false,
                EditorCommand::OpenSettings,
            )
            .debug_name("editor-rail-settings"),
        ));
        AnyView::new(
            Column::new(
                HorizontalAlignment::Center,
                0.0,
                AnyView::new(TupleView::new(controls)),
            )
            .padding_edges(0.0, 8.0)
            .frame_width(44.0)
            .debug_name("editor-activity-rail"),
        )
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![self.selection.dynamic_field("selection")]
    }
}

impl EditorActivityRail {
    fn panel(&self, id: &str, title: &str, icon: BundleImageResource, selected: bool) -> AnyView {
        AnyView::new(
            self.button(title, icon, selected, EditorCommand::TogglePanel(id.into()))
                .debug_name(&format!("editor-rail-{id}")),
        )
    }

    fn button(
        &self,
        title: &str,
        icon: BundleImageResource,
        selected: bool,
        command: EditorCommand,
    ) -> impl View + 'static {
        let title = localized(title);
        let on_command = self.on_command.clone();
        Button::icon(ButtonIconSource::resource(icon), 17.0, move || {
            on_command(command.clone())
        })
        .selected(selected)
        .tooltip(title.clone())
        .accessibility_text(title)
        .button_style(ActivityButtonStyle)
    }
}

struct ActivityButtonStyle;

impl ButtonStyle for ActivityButtonStyle {
    fn make_body(&self, configuration: ButtonStyleConfiguration) -> AnyView {
        let colors = configuration.theme.colors;
        let marker = AnyView::new(
            EmptyView
                .frame_size(2.0, 16.0)
                .background_color(if configuration.is_selected {
                    colors.accent
                } else {
                    Color::CLEAR
                })
                .corner_radius(1.0),
        );
        let background = if configuration.is_pressed {
            colors.state_layer_pressed
        } else if configuration.is_selected {
            colors.surface_variant
        } else if configuration.is_hovered {
            colors.state_layer_hover
        } else {
            Color::CLEAR
        };
        let label = AnyView::new(
            BoxView::new(
                FlexDirection::Row,
                Align::Center,
                Justify::Center,
                Wrap::NoWrap,
                0.0,
                AnyView::new(configuration.label.clone().foreground_color(
                    if configuration.is_selected {
                        colors.on_surface
                    } else {
                        colors.on_surface_variant
                    },
                )),
            )
            .frame_size(32.0, 32.0)
            .background_color(background)
            .corner_radius(8.0)
            .border_color(
                if configuration.is_focused {
                    colors.focus_ring
                } else {
                    Color::CLEAR
                },
                1.0,
            ),
        );
        AnyView::new(
            Row::new(
                VerticalAlignment::Center,
                4.0,
                AnyView::new(TupleView::new(vec![marker, label])),
            )
            .padding_insets(EdgeInsets::new(0.0, 0.0, 0.0, 6.0))
            .frame_size(44.0, 36.0)
            .animation_motion(SemanticMotionRef::fast(), configuration.interaction_key()),
        )
    }
}

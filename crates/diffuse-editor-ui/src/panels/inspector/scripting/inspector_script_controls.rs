//! Status, enable toggle and menu for a script behavior card.

use std::rc::Rc;

use cove_ui_compose::modifiers::interaction::AccessibilityExt;
use cove_ui_compose::modifiers::layout::{LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Toggle;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::{
    Menu, MenuEntry, MenuItem, MenuItemRole, Popover, PopoverOverflow, PopoverSurface,
    PopoverTriggerDescription,
};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::scene_core::Binding;
use cove_ui_compose::theme::tokens::{ControlSize, ControlSizeViewExt};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, EmptyView, LayoutDebugExt, Row, Scope, Signal, TupleView, VerticalAlignment, View,
};
use diffuse_editor_core::scene::editor_inspector_schema::{
    EditorInspectorField, EditorInspectorFieldGroup, EditorInspectorFieldValue,
};
use diffuse_editor_core::scripting::assets::script_workspace_model::ScriptWorkspaceDocument;

use crate::localization::localized;

pub struct InspectorScriptHeaderActions {
    pub group: EditorInspectorFieldGroup,
    pub fields: Vec<EditorInspectorField>,
    pub document: Option<ScriptWorkspaceDocument>,
    pub is_editable: bool,
    pub is_paused: bool,
    pub on_open: Option<Rc<dyn Fn()>>,
    pub is_on: Option<Binding<bool>>,
}

impl InspectorScriptHeaderActions {
    fn status(&self) -> (String, SemanticColorRef) {
        if let Some(document) = &self.document {
            if document.external_change.requires_resolution() {
                return (localized("Source Changed"), SemanticColorRef::warning());
            }
            if document.build_state.is_failed() {
                return (localized("Build failed"), SemanticColorRef::error());
            }
            if document.build_state.is_building() {
                return (localized("Building"), SemanticColorRef::accent());
            }
            if document.is_dirty
                || document
                    .loaded_revision
                    .is_some_and(|loaded| loaded != document.edit_revision)
            {
                return (localized("Not Applied"), SemanticColorRef::warning());
            }
        }
        let label = match self.field(&self.group.status_field_id) {
            Some(EditorInspectorFieldValue::ReadOnly(label)) => label.clone(),
            _ => String::new(),
        };
        if self.is_paused && label == localized("Running") {
            return (localized("Paused"), SemanticColorRef::on_surface_muted());
        }
        let color = if label == localized("Missing script") {
            SemanticColorRef::error()
        } else if label == localized("Reload Pending") || label == localized("Not Built") {
            SemanticColorRef::warning()
        } else {
            SemanticColorRef::on_surface_muted()
        };
        (label, color)
    }

    fn field(&self, id: &str) -> Option<&EditorInspectorFieldValue> {
        self.fields
            .iter()
            .find(|field| field.id == id)
            .map(|field| &field.value)
    }

    fn action_entries(&self, open: &Signal<bool>, choosing: &Signal<bool>) -> Vec<MenuEntry> {
        let mut entries = Vec::new();
        if let Some(action) = self.on_open.clone() {
            let open = open.clone();
            let choosing = choosing.clone();
            entries.push(MenuEntry::Item(MenuItem::new(
                0,
                localized("Open Script"),
                move || {
                    choosing.set(false);
                    open.set(false);
                    action();
                },
            )));
        }
        entries.push(MenuEntry::Item(
            MenuItem::new(1, localized("Change Script…"), {
                let choosing = choosing.clone();
                move || choosing.set(true)
            })
            .enabled(self.is_editable && self.field(&self.group.selector_field_id).is_some()),
        ));
        for (index, field_id) in self.group.action_field_ids.iter().enumerate() {
            if let Some(EditorInspectorFieldValue::Action {
                title,
                is_destructive,
                action,
            }) = self.field(field_id)
            {
                let action = action.clone();
                let open = open.clone();
                let choosing = choosing.clone();
                entries.push(MenuEntry::Item(
                    MenuItem::new(2 + index as u64, title, move || {
                        choosing.set(false);
                        open.set(false);
                        action();
                    })
                    .enabled(self.is_editable)
                    .role(if *is_destructive {
                        MenuItemRole::Destructive
                    } else {
                        MenuItemRole::Normal
                    }),
                ));
            }
        }
        entries
    }

    fn script_entries(&self, open: &Signal<bool>, choosing: &Signal<bool>) -> Vec<MenuEntry> {
        let Some(EditorInspectorFieldValue::StringOptions { binding, options }) =
            self.field(&self.group.selector_field_id)
        else {
            return Vec::new();
        };
        let mut entries = vec![MenuEntry::Item(MenuItem::new(0, localized("Back"), {
            let choosing = choosing.clone();
            move || choosing.set(false)
        }))];
        let current = binding.get();
        entries.extend(options.iter().enumerate().map(|(index, option)| {
            let active = option.value == current;
            let value = option.value.clone();
            let binding = binding.clone();
            let open = open.clone();
            let choosing = choosing.clone();
            MenuEntry::Item(
                MenuItem::new(1 + index as u64, &option.label, move || {
                    binding.set(value.clone());
                    choosing.set(false);
                    open.set(false);
                })
                .enabled(self.is_editable)
                .selected(active),
            )
        }));
        entries
    }
}

impl View for InspectorScriptHeaderActions {
    fn body(&self, scope: &Scope) -> AnyView {
        let open = scope.state(|| false);
        let choosing = scope.state(|| false);
        let mut views = Vec::new();
        let (label, color) = self.status();
        if !label.is_empty() {
            views.push(AnyView::new(
                Row::new(
                    VerticalAlignment::Center,
                    5.0,
                    AnyView::new(TupleView::new(vec![
                        AnyView::new(
                            EmptyView
                                .frame_size(6.0, 6.0)
                                .semantic_background(color)
                                .corner_radius(3.0),
                        ),
                        AnyView::new(
                            Text::new(label)
                                .truncating_tail()
                                .semantic_font(SemanticFontRef::caption())
                                .semantic_foreground(SemanticColorRef::on_surface_muted()),
                        ),
                    ])),
                )
                .frame(None, None, None, None, Some(96.0), None)
                .clipped()
                .debug_name(&format!("inspector-script-status-{}", self.group.id)),
            ));
        }
        if let Some(is_on) = self.is_on.clone() {
            views.push(AnyView::new(
                Toggle::new(is_on)
                    .enabled(self.is_editable)
                    .accessibility(|semantics| semantics.label = localized("Enabled"))
                    .control_size(ControlSize::Small)
                    .debug_name(&format!("inspector-script-enabled-{}", self.group.id)),
            ));
        }
        let entries = if choosing.get() {
            self.script_entries(&open, &choosing)
        } else {
            self.action_entries(&open, &choosing)
        };
        let menu = Menu::new(entries)
            .width(220.0)
            .max_visible_rows(12)
            .on_dismiss({
                let open = open.clone();
                let choosing = choosing.clone();
                move || {
                    choosing.set(false);
                    open.set(false);
                }
            });
        let presented = Binding::new(
            move || open.get(),
            move |value| {
                if !value {
                    choosing.set(false);
                }
                open.set(value);
            },
        );
        views.push(AnyView::new(
            Popover::new(
                Icon::with_semantic(
                    ui_icons::action::more_horizontal(),
                    13.0,
                    SemanticColorRef::on_surface_muted(),
                )
                .frame_size(24.0, 24.0),
                menu,
            )
            .trigger_description(PopoverTriggerDescription {
                label: localized("More"),
                value: String::new(),
                help: None,
            })
            .is_presented(presented)
            .width(220.0)
            .surface(PopoverSurface::Content)
            .overflow(PopoverOverflow::Flip)
            .debug_name(&format!("inspector-script-menu-{}", self.group.id)),
        ));
        AnyView::new(
            Row::new(
                VerticalAlignment::Center,
                4.0,
                AnyView::new(TupleView::new(views)),
            )
            .padding_edges(0.0, 1.0),
        )
    }
}

//! Selection properties and scene settings from InspectorPanel.swift.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::rc::Rc;

use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::fields::json_field_model::JsonFieldLabels;
use cove_ui_compose::primitives::controls::fields::{
    AssetRef, AssetRefField, ColorField, NumberField, NumberFieldOptions, Select, SelectOption,
    Vec3Field,
};
use cove_ui_compose::primitives::controls::{Button, ButtonRole, Checkbox};
use cove_ui_compose::primitives::data::{
    PropertyGrid, PropertyGridRow, PropertyGridRowLayout, PropertyGridRowSizing,
    PropertyGridScrollAxes, PropertyGridSection,
};
use cove_ui_compose::primitives::layout::DisclosureGroup;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::asset_drop_target::AssetDropPayload;
use cove_ui_compose::primitives::overlays::{
    Menu, MenuEntry, MenuItem, Popover, PopoverOverflow, PopoverPlacement, PopoverSurface,
    PopoverTriggerDescription,
};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::primitives::text::text_field::TextFieldSize;
use cove_ui_compose::scene_core::Binding;
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, destructive, ghost, secondary};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, Column, EmptyView, HorizontalAlignment, LayoutDebugExt, Row, Scope, State, TupleView,
    VerticalAlignment, View, ViewExt,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::assets::asset_catalog::EditorAssetCatalog;
use diffuse_editor_core::scene::editor_inspector_schema::{
    EditorInspectorAssetRef, EditorInspectorField, EditorInspectorFieldGroup,
    EditorInspectorFieldPresentation, EditorInspectorFieldValue, EditorInspectorSection,
    EditorInspectorSectionLayout, EditorInspectorStringOption,
};
use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::editor_state::{
    EditorAssetDragPayload, EditorConsoleSeverity, PlaybackState,
};
use diffuse_scene::components::core::registry::{ComponentCategory, ComponentSchema};

use crate::commands::policy::EditorSceneAuthoringPolicy;
use crate::localization::localized;
use crate::panels::documents::swift::ObservedScriptWorkspace;
use crate::panels::shared::commit_on_blur_text_field::CommitOnBlurTextField;
use crate::panels::shared::editor_panel_components::{
    EditorPanelBadge, EditorPanelEmptyState, EditorPanelIconButton, EditorPanelSearchBar,
};

use super::component_menu::InspectorComponentMenu;
use super::controls::field_control_registry::{
    EditorInspectorFieldControlContext, EditorInspectorFieldControlRegistry,
};
use super::inspector_json_input::InspectorJSONInput;
use super::particle_controls::inspector_particle_property_layout::InspectorParticlePropertyLayout;
use super::physics::inspector_collider_shape_instances_view::InspectorColliderShapeEditorState;

use super::scripting::inspector_script_section_layout::{
    InspectorScriptSectionContext, script_sections,
};

#[derive(Clone)]
pub struct InspectorPanel {
    app: Rc<EditorApplication>,
    section_filter: Option<BTreeSet<String>>,
    search: State<TextBuffer>,
    advanced: State<BTreeSet<String>>,
    expanded_sections: State<BTreeSet<String>>,
    add_open: State<bool>,
    add_query: State<TextBuffer>,
    collider_sessions: Rc<RefCell<HashMap<String, InspectorColliderShapeEditorState>>>,
    scripts: Rc<ObservedScriptWorkspace>,
}

impl InspectorPanel {
    pub fn new(app: Rc<EditorApplication>) -> Self {
        Self {
            scripts: Rc::new(ObservedScriptWorkspace::new(
                app.workstation.scripts.clone(),
            )),
            app,
            section_filter: None,
            search: State::new(TextBuffer::default()),
            advanced: State::new(BTreeSet::new()),
            expanded_sections: State::new(BTreeSet::new()),
            add_open: State::new(false),
            add_query: State::new(TextBuffer::default()),
            collider_sessions: Rc::default(),
        }
    }

    pub fn animation(app: Rc<EditorApplication>) -> Self {
        Self {
            section_filter: Some(BTreeSet::from([
                "animation-player".into(),
                "animation-graph-player".into(),
            ])),
            ..Self::new(app)
        }
    }

    fn collapse_all(&self, sections: &[EditorInspectorSection], collapsed: bool) {
        let mut ids = BTreeSet::new();
        let mut advanced = self.advanced.get();
        for section in sections {
            let layout = self.section_layout(section);
            ids.extend(
                section_states(section, layout)
                    .into_iter()
                    .map(|(id, _)| id),
            );
            for field in &section.fields {
                if field.presentation == EditorInspectorFieldPresentation::Advanced {
                    let owner = if layout == EditorInspectorSectionLayout::ParticleModules {
                        InspectorParticlePropertyLayout::owner_id(section, &field.id)
                    } else {
                        section
                            .groups
                            .iter()
                            .find(|group| group.field_ids.contains(&field.id))
                            .map(|group| group.id.clone())
                    }
                    .unwrap_or_else(|| section.id.clone());
                    let id = format!("{owner}/{}", field.id);
                    if collapsed {
                        advanced.remove(&id);
                    } else {
                        advanced.insert(id);
                    }
                }
            }
        }
        self.advanced.set(advanced);
        self.expanded_sections.update(|expanded| {
            if collapsed {
                expanded.retain(|id| !ids.contains(id));
            } else {
                expanded.extend(ids.iter().cloned());
            }
        });
        self.app
            .store
            .dispatch(EditorAction::SetInspectorSectionsCollapsed {
                ids,
                is_collapsed: collapsed,
            });
    }

    fn search_bar(
        &self,
        sections: Vec<EditorInspectorSection>,
        query: &str,
        field_count: usize,
        visible_count: usize,
    ) -> AnyView {
        let collapsed = self.app.store.inspector_collapsed_section_ids();
        let explicitly_expanded = self.expanded_sections.binding().get();
        let has_expanded = sections
            .iter()
            .flat_map(|section| section_states(section, self.section_layout(section)))
            .any(|(id, starts_collapsed)| {
                !collapsed.contains(&id) && (!starts_collapsed || explicitly_expanded.contains(&id))
            });
        AnyView::new(EditorPanelSearchBar::with_actions(
            localized("Search Properties"),
            self.search.binding(),
            (!query.is_empty()).then(|| format!("{visible_count} / {field_count}")),
            None,
            Some(Rc::new({
                let search = self.search.clone();
                move || search.set(TextBuffer::default())
            })),
            None,
            AnyView::new(EditorPanelIconButton::new(
                ui_icons::navigation::chevrons_up_down(),
                localized(if has_expanded {
                    "Collapse All"
                } else {
                    "Expand All"
                }),
                query.is_empty(),
                {
                    let panel = self.clone();
                    move || panel.collapse_all(&sections, has_expanded)
                },
            )),
        ))
    }

    fn section_layout(&self, section: &EditorInspectorSection) -> EditorInspectorSectionLayout {
        section
            .component_type_id
            .as_ref()
            .map_or(EditorInspectorSectionLayout::Standard, |id| {
                self.app.scene.inspector_renderers.borrow().layout_for(id)
            })
    }

    fn property_sections(
        &self,
        sections: &[EditorInspectorSection],
        selected: &BTreeSet<u64>,
        editable: bool,
        query: &str,
        identity: &str,
    ) -> Vec<PropertyGridSection> {
        let collapsed = if query.is_empty() {
            self.app.store.inspector_collapsed_section_ids()
        } else {
            BTreeSet::new()
        };
        let scripts = self.scripts.snapshot();
        let needle = query.to_lowercase();
        let script_context = InspectorScriptSectionContext {
            app: &self.app,
            collapsed: &collapsed,
            documents: &scripts.documents,
            editable,
            paused: self.app.store.playback_state() == PlaybackState::Paused,
        };
        let mut cards = Vec::new();
        for section in sections {
            let layout = self.section_layout(section);
            if layout == EditorInspectorSectionLayout::ScriptBindings {
                cards.extend(script_sections(section, &script_context, |field, owner| {
                    let direct = !query.is_empty() && inspector_field_matches(field, &needle);
                    self.property_row(field, owner, identity, editable, direct)
                }));
                continue;
            }
            let mut built = if layout == EditorInspectorSectionLayout::ParticleModules {
                InspectorParticlePropertyLayout::sections(section, |field, owner| {
                    self.property_row(field, owner, identity, editable, !query.is_empty())
                })
            } else {
                let owned: BTreeSet<&str> = section.groups.iter().flat_map(group_fields).collect();
                let rows = section
                    .fields
                    .iter()
                    .filter(|field| !owned.contains(field.id.as_str()))
                    .map(|field| {
                        self.property_row(field, &section.id, identity, editable, !query.is_empty())
                    })
                    .collect();
                let groups = section
                    .groups
                    .iter()
                    .map(|group| {
                        let ids: BTreeSet<&str> = group_fields(group).collect();
                        let rows = section
                            .fields
                            .iter()
                            .filter(|field| ids.contains(field.id.as_str()))
                            .map(|field| {
                                self.property_row(
                                    field,
                                    &group.id,
                                    identity,
                                    editable,
                                    !query.is_empty(),
                                )
                            })
                            .collect();
                        PropertyGridSection::new(&group.id, &group.title, rows).collapsible(true)
                    })
                    .collect();
                let grid = PropertyGridSection::new(&section.id, &section.title, rows)
                    .children(groups)
                    .collapsible(true);
                vec![grid]
            };
            if editable
                && !selected.is_empty()
                && let Some(type_id) = &section.component_type_id
                && self
                    .app
                    .scene
                    .component_schema(type_id)
                    .is_some_and(|schema| !schema.is_structural)
                && let Some(grid) = built.first_mut()
            {
                grid.header_trailing = Some(AnyView::new(InspectorComponentMenu {
                    type_id: type_id.clone(),
                    title: section.title.clone(),
                    entity_ids: selected.clone(),
                    scene: self.app.scene.clone(),
                    store: self.app.store.clone(),
                }));
            }
            cards.extend(built);
        }
        cards
    }

    fn property_row(
        &self,
        field: &EditorInspectorField,
        owner: &str,
        selection: &str,
        editable: bool,
        searching: bool,
    ) -> PropertyGridRow {
        let id = format!("{owner}/{}", field.id);
        let identity = format!("{selection}/{id}");
        let is_advanced = field.presentation == EditorInspectorFieldPresentation::Advanced;
        let control = if !editable && field.is_mixed {
            read_only(localized("Mixed value"))
        } else {
            let value = self.field_value(field, &identity, editable);
            let intrinsic_mixed = matches!(
                field.value,
                EditorInspectorFieldValue::ReadOnly(_)
                    | EditorInspectorFieldValue::Text(_)
                    | EditorInspectorFieldValue::Number(_)
                    | EditorInspectorFieldValue::ConstrainedNumber { .. }
                    | EditorInspectorFieldValue::Vector3 { .. }
            );
            if editable && field.is_mixed && !intrinsic_mixed {
                AnyView::new(InspectorMixedValue {
                    value,
                    apply_primary: field.apply_primary_value.clone(),
                })
            } else {
                value
            }
        };
        let control = control
            .id(identity)
            .debug_name(&format!("inspector-field-{id}"));
        if is_advanced {
            let expanded = Binding::new(
                {
                    let advanced = self.advanced.clone();
                    let id = id.clone();
                    move || searching || advanced.binding().get().contains(&id)
                },
                {
                    let advanced = self.advanced.clone();
                    let id = id.clone();
                    move |is_expanded| {
                        advanced.update(|ids| {
                            if is_expanded {
                                ids.insert(id.clone());
                            } else {
                                ids.remove(&id);
                            }
                        })
                    }
                },
            );
            let disclosure = DisclosureGroup::title(expanded, &field.label, control)
                .debug_name(&format!("inspector-advanced-{id}"));
            return PropertyGridRow::new(id, "", disclosure)
                .layout(PropertyGridRowLayout::FullWidth)
                .sizing(PropertyGridRowSizing::Intrinsic);
        }
        let row = PropertyGridRow::new(id, &field.label, control);
        let registry = EditorInspectorFieldControlRegistry::built_in();
        if let Some(metrics) = registry.metrics(&field.value) {
            // Cove 0.3.2 passes the fixed full-width row height to Frame's width
            // parameter. The particle controls already supply their own height.
            if metrics.layout == PropertyGridRowLayout::FullWidth
                && metrics.sizing == PropertyGridRowSizing::Fixed
            {
                return row
                    .layout(metrics.layout)
                    .sizing(PropertyGridRowSizing::Intrinsic);
            }
            return row
                .layout(metrics.layout)
                .sizing(metrics.sizing)
                .row_height(metrics.height(&field.value, 24.0));
        }
        match field.value {
            EditorInspectorFieldValue::Json { .. } => row.layout(PropertyGridRowLayout::FullWidth),
            EditorInspectorFieldValue::Vector3 { .. } => row.row_height(Some(30.0)),
            EditorInspectorFieldValue::Asset { .. } => row.row_height(Some(34.0)),
            _ => row.sizing(PropertyGridRowSizing::Fixed),
        }
    }

    fn field_value(&self, field: &EditorInspectorField, identity: &str, editable: bool) -> AnyView {
        use EditorInspectorFieldValue::*;
        if !editable {
            return read_only(read_only_description(&field.value));
        }
        let registry = EditorInspectorFieldControlRegistry::built_in();
        if registry.metrics(&field.value).is_some() {
            let context = EditorInspectorFieldControlContext {
                identity: identity.to_owned(),
                collider_state: if matches!(field.value, ColliderShapeInstances(_)) {
                    self.collider_sessions
                        .borrow_mut()
                        .entry(identity.to_owned())
                        .or_default()
                        .clone()
                } else {
                    InspectorColliderShapeEditorState::default()
                },
                entity_options: field.value.entity_options().unwrap_or_default(),
            };
            if let Some(view) = registry.view(&field.value, context) {
                return view;
            }
        }
        let mixed = localized("Mixed value");
        match &field.value {
            ReadOnly(value) => read_only(value),
            Text(binding) => {
                let mut control = CommitOnBlurTextField::new(identity, binding.clone())
                    .size(TextFieldSize::Small);
                if field.is_mixed {
                    control = control.mixed_value_label(mixed);
                }
                AnyView::new(control)
            }
            StringOptions { binding, options } => AnyView::new(
                Select::new(
                    binding.clone(),
                    options
                        .iter()
                        .map(|option| SelectOption::new(option.value.clone(), &option.label, true))
                        .collect(),
                )
                .width(230.0)
                .max_visible_rows(12)
                .placeholder(format!(
                    "{} · {}",
                    localized("Missing"),
                    binding.get()
                )),
            ),
            Action {
                title,
                is_destructive,
                action,
            } => {
                let action = action.clone();
                let button = Button::title(title, move || action());
                if *is_destructive {
                    AnyView::new(
                        button
                            .role(ButtonRole::Destructive)
                            .button_style(destructive()),
                    )
                } else {
                    AnyView::new(button.button_style(secondary()))
                }
            }
            Bool(binding) => AnyView::new(Checkbox::labeled_from_boolean(
                localized(if binding.get() { "On" } else { "Off" }),
                binding.clone(),
            )),
            Number(binding) => number(binding.clone(), None, None, None, false, field.is_mixed),
            ConstrainedNumber {
                binding,
                min,
                max,
                step,
                shows_stepper,
            } => number(
                binding.clone(),
                *min,
                *max,
                *step,
                *shows_stepper,
                field.is_mixed,
            ),
            Vector3 { x, y, z } => AnyView::new(
                Vec3Field::new(x.clone(), y.clone(), z.clone())
                    .options(NumberFieldOptions {
                        size: TextFieldSize::Small,
                        ..Default::default()
                    })
                    .minimum_axis_width(55.0)
                    .mixed_axes(field.mixed_axes.iter().cloned().collect())
                    .mixed_value_label(mixed),
            ),
            Color(binding) => AnyView::new(
                ColorField::new(binding.clone())
                    .show_alpha(false)
                    .shows_inline_values(true)
                    .shows_inline_channels(false),
            ),
            Json {
                binding,
                min_height,
            } => AnyView::new(
                InspectorJSONInput::new(
                    binding.clone(),
                    *min_height,
                    JsonFieldLabels {
                        format: localized("Format"),
                        revert: localized("Revert"),
                        valid: localized("Valid JSON"),
                        empty: localized("Empty saves as {}"),
                        expand: localized("Expand JSON Editor"),
                        apply: localized("Apply"),
                        cancel: localized("Cancel"),
                        resize: localized("Editor height"),
                    },
                )
                .debug_name(&format!("inspector-json-{identity}")),
            ),
            Asset {
                binding,
                accepted_kinds,
                placeholder,
            } => self.asset_field(binding, accepted_kinds, placeholder),
            ColliderShapeInstances(_)
            | EntityReference { .. }
            | ParticleCurve(_)
            | ParticleSubEmitters(_)
            | ParticleModuleStack(_) => read_only(read_only_description(&field.value)),
        }
    }

    fn asset_field(
        &self,
        binding: &Binding<Option<EditorInspectorAssetRef>>,
        accepted_kinds: &BTreeSet<String>,
        placeholder: &str,
    ) -> AnyView {
        let mut entries = EditorAssetCatalog::entries();
        entries.sort_by_cached_key(|asset| asset.relative_path.to_lowercase());
        let options = entries
            .into_iter()
            .filter_map(|asset| {
                let kind = asset.kind.scene_kind_label();
                (accepted_kinds.is_empty() || accepted_kinds.contains(kind)).then(|| AssetRef {
                    id: asset.id,
                    name: asset.name,
                    subtitle: Some(asset.relative_path),
                    kind: kind.to_owned(),
                    preview_path: asset.kind.is_texture().then_some(asset.absolute_path),
                })
            })
            .collect();
        let value = Binding::new(
            {
                let binding = binding.clone();
                move || {
                    binding.get().map(|asset| AssetRef {
                        id: asset.id,
                        name: asset.name,
                        subtitle: asset.subtitle,
                        kind: asset.kind,
                        preview_path: asset.preview_path,
                    })
                }
            },
            {
                let binding = binding.clone();
                move |value: Option<AssetRef>| {
                    binding.set(value.map(|asset| EditorInspectorAssetRef {
                        id: asset.id,
                        name: asset.name,
                        subtitle: asset.subtitle,
                        kind: asset.kind,
                        preview_path: asset.preview_path,
                    }))
                }
            },
        );
        let active_payload =
            Binding::new(
                {
                    let store = self.app.store.clone();
                    move || {
                        store.active_asset_drag().map(|payload| {
                            let mut result = AssetDropPayload::new(
                                &payload.asset_id,
                                payload.display_name,
                                payload.kind_label,
                            );
                            if let Some(asset) = EditorAssetCatalog::asset_for(&payload.asset_id) {
                                result.subtitle = Some(asset.relative_path);
                                result.preview_path =
                                    asset.kind.is_texture().then_some(asset.absolute_path);
                            }
                            result
                        })
                    }
                },
                {
                    let store = self.app.store.clone();
                    move |value: Option<AssetDropPayload>| {
                        store.dispatch(match value {
                            Some(payload) => EditorAction::BeginAssetDrag(
                                EditorAssetDragPayload::new(payload.id, payload.name, payload.kind),
                            ),
                            None => EditorAction::EndAssetDrag,
                        })
                    }
                },
            );
        AnyView::new(
            AssetRefField::new(value)
                .active_payload(active_payload)
                .accepted_kinds(accepted_kinds.clone())
                .picker_options(options)
                .placeholder(placeholder),
        )
    }

    fn component_actions(&self, selected: &BTreeSet<u64>, editable: bool) -> AnyView {
        let registry = self.app.scene.inspector_renderers.borrow();
        let schemas = self
            .app
            .scene
            .addable_component_schemas_on_selection(selected)
            .into_iter()
            .filter(|schema| {
                registry.layout_for(&schema.type_id) != EditorInspectorSectionLayout::ScriptBindings
            })
            .collect::<Vec<_>>();
        drop(registry);
        let scripts = if selected.len() == 1 {
            self.app.scene.available_script_options()
        } else {
            Vec::new()
        };
        let label = localized("Add Component");
        if !editable || (schemas.is_empty() && scripts.is_empty()) {
            return AnyView::new(
                Button::title(label, || {})
                    .enabled(false)
                    .button_style(ghost())
                    .padding(6.0),
            );
        }
        let width = 280.0;
        AnyView::new(
            Popover::new(
                Row::new(
                    VerticalAlignment::Center,
                    4.0,
                    AnyView::new(TupleView::new(vec![
                        AnyView::new(Icon::with_semantic(
                            ui_icons::action::plus(),
                            12.0,
                            SemanticColorRef::on_surface(),
                        )),
                        AnyView::new(
                            Text::new(label.clone()).semantic_font(SemanticFontRef::caption()),
                        ),
                    ])),
                )
                .frame_height(26.0)
                .padding_edges(6.0, 0.0),
                ComponentPicker {
                    app: self.app.clone(),
                    schemas,
                    scripts,
                    selected: selected.clone(),
                    query: self.add_query.clone(),
                    presented: self.add_open.clone(),
                },
            )
            .trigger_description(PopoverTriggerDescription {
                label,
                value: String::new(),
                help: None,
            })
            .is_presented(self.add_open.binding())
            .width(width)
            .surface(PopoverSurface::Content)
            .placement(PopoverPlacement::TopLeading)
            .overflow(PopoverOverflow::Flip)
            .padding(6.0)
            .debug_name("inspector-add-component"),
        )
    }
}

impl View for InspectorPanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        let store = &self.app.store;
        store.scene_revision();
        store.ui_refresh_revision();
        store.geometry_revision();
        let primary = store.selected_entity_id();
        let selected = store.selected_entity_ids();
        let showing_settings =
            self.section_filter.is_none() && store.inspector_scene_settings_visible();
        let entity = self.app.scene.entity_summary(primary);
        let editable = EditorSceneAuthoringPolicy::can_edit_scene(store.playback_state())
            && (showing_settings
                || (!selected.is_empty()
                    && selected
                        .iter()
                        .all(|id| !self.app.scene.is_entity_locked(*id))));
        let sections = if showing_settings {
            self.app.scene.scene_settings_sections()
        } else {
            self.app
                .scene
                .inspector_sections_for_selection(&selected, primary)
        };
        let registry = self.app.scene.inspector_renderers.borrow();
        let mut sections = sections
            .into_iter()
            .filter(|section| {
                (matches!(
                    section.id.as_str(),
                    "physics-settings" | "particle-scalability"
                ) == showing_settings)
                    && self
                        .section_filter
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&section.id))
            })
            .map(|section| registry.presented_section(section))
            .collect::<Vec<_>>();
        drop(registry);
        sections.sort_by_key(|section| section_priority(&section.id));

        let mut views = Vec::new();
        if showing_settings {
            views.push(AnyView::new(
                Row::new(
                    VerticalAlignment::Center,
                    6.0,
                    AnyView::new(TupleView::new(vec![
                        AnyView::new(
                            Text::new(localized("Scene Settings"))
                                .semantic_font(SemanticFontRef::body_strong())
                                .flex(1.0),
                        ),
                        AnyView::new(
                            Button::title(localized("Return to Inspector"), {
                                let store = store.clone();
                                move || {
                                    store.dispatch(EditorAction::SetInspectorSceneSettingsVisible(
                                        false,
                                    ))
                                }
                            })
                            .button_style(ghost()),
                        ),
                    ])),
                )
                .padding(6.0),
            ));
        } else if let Some(entity) = &entity {
            let locked = selected
                .iter()
                .any(|id| self.app.scene.is_entity_locked(*id));
            let mut badges = Vec::new();
            if selected.len() > 1 {
                badges.push(AnyView::new(EditorPanelBadge::new(
                    format!("{} {}", selected.len(), localized("selected")),
                    SemanticColorRef::accent(),
                )));
            }
            if locked || !editable {
                badges.push(AnyView::new(EditorPanelBadge::new(
                    localized(if locked { "Locked" } else { "Read Only" }),
                    SemanticColorRef::warning(),
                )));
            }
            let mut summary = vec![AnyView::new(
                Row::new(
                    VerticalAlignment::Center,
                    8.0,
                    AnyView::new(TupleView::new(vec![
                        AnyView::new(
                            Icon::with_semantic(
                                ui_icons::editor::box_(),
                                17.0,
                                SemanticColorRef::accent(),
                            )
                            .frame_size(29.0, 29.0)
                            .semantic_background(SemanticColorRef::accent_muted())
                            .corner_radius(6.0),
                        ),
                        AnyView::new(
                            Column::new(
                                HorizontalAlignment::Leading,
                                2.0,
                                AnyView::new(TupleView::new(vec![
                                        AnyView::new(
                                            Text::new(&entity.name)
                                                .truncating_tail()
                                                .semantic_font(SemanticFontRef::body_strong()),
                                        ),
                                        AnyView::new(
                                            Text::new(format!(
                                                "{} · {} {}",
                                                entity.kind,
                                                self.app.scene.component_type_ids(entity.id).len(),
                                                localized("Components")
                                            ))
                                            .truncating_tail()
                                            .semantic_font(SemanticFontRef::caption())
                                            .semantic_foreground(
                                                SemanticColorRef::on_surface_variant(),
                                            ),
                                        ),
                                    ])),
                            )
                            .flex_with(1.0, 1.0, Some(0.0)),
                        ),
                        AnyView::new(EditorPanelBadge::new(
                            format!("ID {}", entity.id),
                            SemanticColorRef::on_surface_variant(),
                        )),
                    ])),
                )
                .fill_width(),
            )];
            if !badges.is_empty() {
                summary.push(AnyView::new(Row::new(
                    VerticalAlignment::Center,
                    6.0,
                    AnyView::new(TupleView::new(badges)),
                )));
            }
            views.push(AnyView::new(
                Column::new(
                    HorizontalAlignment::Leading,
                    6.0,
                    AnyView::new(TupleView::new(summary)),
                )
                .padding(8.0)
                .fill_width(),
            ));
        }

        let search = self.search.binding().get().string_value();
        let query = search.trim();
        let filtered = InspectorSectionFilter::filter(&sections, query);
        if !sections.is_empty() {
            let visible_fields = filtered.iter().map(|section| section.fields.len()).sum();
            let total_fields = sections.iter().map(|section| section.fields.len()).sum();
            views.push(AnyView::new(
                self.search_bar(sections, query, total_fields, visible_fields)
                    .fill_width(),
            ));
        }

        let properties = if filtered.is_empty() {
            AnyView::new(EditorPanelEmptyState::without_detail(localized(
                if entity.is_none() && !showing_settings {
                    "Select an entity"
                } else {
                    "No matching properties"
                },
            )))
        } else {
            let selection = if showing_settings {
                "scene".to_owned()
            } else {
                selected
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let searching = !query.is_empty();
            let grid = self.property_sections(&filtered, &selected, editable, query, &selection);
            let collapsed = if searching {
                Default::default()
            } else {
                let expanded = self.expanded_sections.binding().get();
                let mut collapsed: std::collections::HashSet<_> = store
                    .inspector_collapsed_section_ids()
                    .into_iter()
                    .collect();
                collapsed.extend(
                    grid.iter()
                        .filter(|section| {
                            section.starts_collapsed && !expanded.contains(&section.id)
                        })
                        .map(|section| section.id.clone()),
                );
                collapsed
            };
            AnyView::new(
                PropertyGrid::new(grid)
                    .label_width(84.0)
                    .min_value_width(132.0)
                    .row_height(24.0)
                    .row_spacing(3.0)
                    .section_spacing(8.0)
                    .content_padding(8.0)
                    .scroll_axes(PropertyGridScrollAxes::Vertical)
                    .controlled_collapsed(collapsed)
                    .on_section_collapse_changed({
                        let store = store.clone();
                        let expanded = self.expanded_sections.clone();
                        move |id, is_collapsed| {
                            if !searching {
                                expanded.update(|ids| {
                                    if is_collapsed {
                                        ids.remove(id);
                                    } else {
                                        ids.insert(id.to_owned());
                                    }
                                });
                                store.dispatch(EditorAction::SetInspectorSectionCollapsed {
                                    id: id.to_owned(),
                                    is_collapsed,
                                });
                            }
                        }
                    }),
            )
        };
        views.push(AnyView::new(properties.fill_width().flex(1.0)));
        if let Some(entity) = entity
            && !showing_settings
        {
            if self.section_filter.is_none() {
                views.push(self.component_actions(&selected, editable));
            } else if !self.app.scene.has_component("animationPlayer", entity.id) {
                let scene = self.app.scene.clone();
                views.push(AnyView::new(
                    Button::title(localized("Add Animation Player"), move || {
                        scene.add_component_to_selection("animationPlayer", &selected);
                    })
                    .enabled(editable)
                    .button_style(ghost())
                    .padding(6.0),
                ));
            }
        }
        AnyView::new(
            Column::new(
                HorizontalAlignment::Leading,
                0.0,
                AnyView::new(TupleView::new(views)),
            )
            .debug_name("editor-inspector"),
        )
    }
}

struct InspectorMixedValue {
    value: AnyView,
    apply_primary: Option<Rc<dyn Fn()>>,
}

impl View for InspectorMixedValue {
    fn body(&self, scope: &Scope) -> AnyView {
        let presented = scope.state(|| false);
        let label = localized("Mixed value");
        let trigger = Row::new(
            VerticalAlignment::Center,
            4.0,
            AnyView::new(TupleView::new(vec![
                AnyView::new(
                    Text::new(&label)
                        .semantic_font(SemanticFontRef::caption())
                        .semantic_foreground(SemanticColorRef::on_surface_variant())
                        .flex(1.0),
                ),
                AnyView::new(Icon::with_semantic(
                    ui_icons::navigation::chevron_down(),
                    8.0,
                    SemanticColorRef::on_surface_muted(),
                )),
            ])),
        )
        .padding_edges(6.0, 4.0)
        .semantic_background(SemanticColorRef::surface_sunken());
        let mut content = vec![self.value.clone()];
        if let Some(apply) = self.apply_primary.clone() {
            content.push(AnyView::new(
                Button::title(localized("Use primary value for all"), move || {
                    apply();
                    presented.set(false);
                })
                .button_style(ghost()),
            ));
        }
        let content = Column::new(
            HorizontalAlignment::Leading,
            8.0,
            AnyView::new(TupleView::new(content)),
        )
        .padding(8.0)
        .fill_width();
        AnyView::new(
            Popover::new(trigger, content)
                .width(300.0)
                .is_presented(Binding::new(
                    move || presented.get(),
                    move |value| presented.set(value),
                ))
                .trigger_description(PopoverTriggerDescription {
                    label,
                    value: String::new(),
                    help: None,
                })
                .surface(PopoverSurface::Content)
                .overflow(PopoverOverflow::Flip),
        )
    }
}

struct ComponentPicker {
    app: Rc<EditorApplication>,
    schemas: Vec<ComponentSchema>,
    scripts: Vec<EditorInspectorStringOption>,
    selected: BTreeSet<u64>,
    query: State<TextBuffer>,
    presented: State<bool>,
}

impl View for ComponentPicker {
    fn body(&self, _scope: &Scope) -> AnyView {
        let query = self
            .query
            .binding()
            .get()
            .string_value()
            .trim()
            .to_lowercase();
        let schemas = InspectorComponentFilter::filter(&self.schemas, &query);
        let scripts = self
            .scripts
            .iter()
            .filter(|option| option.label.to_lowercase().contains(&query))
            .collect::<Vec<_>>();
        let mut entries = Vec::new();
        for category in ComponentCategory::ALL {
            let mut members = schemas
                .iter()
                .filter(|schema| schema.category == category)
                .peekable();
            if members.peek().is_none() {
                continue;
            }
            if !entries.is_empty() {
                entries.push(MenuEntry::separator(entries.len() as u64));
            }
            entries.push(MenuEntry::label(
                entries.len() as u64,
                localized(category.display_name()),
            ));
            for schema in members {
                let app = self.app.clone();
                let selected = self.selected.clone();
                let schema = (*schema).clone();
                entries.push(MenuEntry::Item(MenuItem::new(
                    entries.len() as u64,
                    localized(&schema.display_name),
                    move || {
                        if !app
                            .scene
                            .add_component_to_selection(&schema.type_id, &selected)
                        {
                            app.log_console(
                                "Could not add component",
                                EditorConsoleSeverity::Error,
                                Some(schema.display_name.clone()),
                                None,
                                None,
                            );
                        }
                    },
                )));
            }
        }
        if let Some(entity) = self.selected.first().copied()
            && !scripts.is_empty()
        {
            if !entries.is_empty() {
                entries.push(MenuEntry::separator(entries.len() as u64));
            }
            entries.push(MenuEntry::label(entries.len() as u64, localized("Scripts")));
            for option in &scripts {
                let app = self.app.clone();
                let identifier = option.value.clone();
                entries.push(MenuEntry::Item(MenuItem::new(
                    entries.len() as u64,
                    &option.label,
                    move || {
                        if !app
                            .scene
                            .add_script_binding_with_identifier(entity, Some(&identifier))
                        {
                            app.log_console(
                                "Could not add script",
                                EditorConsoleSeverity::Error,
                                Some(identifier.clone()),
                                None,
                                None,
                            );
                        }
                    },
                )));
            }
        }
        let search = EditorPanelSearchBar::with_actions(
            localized("Search Components"),
            self.query.binding(),
            (!query.is_empty()).then(|| (schemas.len() + scripts.len()).to_string()),
            None,
            Some(Rc::new({
                let query = self.query.clone();
                let presented = self.presented.clone();
                move || {
                    if query.get().is_empty() {
                        presented.set(false);
                    } else {
                        query.set(TextBuffer::default());
                    }
                }
            })),
            None,
            AnyView::new(EmptyView),
        );
        let results = if entries.is_empty() {
            AnyView::new(
                EditorPanelEmptyState::without_detail(localized("No matching components"))
                    .frame_height(110.0),
            )
        } else {
            AnyView::new(
                Menu::new(entries)
                    .width(280.0)
                    .max_visible_rows(15)
                    .on_item_activated({
                        let presented = self.presented.clone();
                        let query = self.query.clone();
                        move || {
                            presented.set(false);
                            query.set(TextBuffer::default());
                        }
                    }),
            )
        };
        AnyView::new(Column::new(
            HorizontalAlignment::Leading,
            0.0,
            AnyView::new(TupleView::new(vec![
                AnyView::new(search.fill_width()),
                results,
            ])),
        ))
    }
}

pub struct InspectorComponentFilter;

impl InspectorComponentFilter {
    pub fn filter<'a>(schemas: &'a [ComponentSchema], query: &str) -> Vec<&'a ComponentSchema> {
        let query = query.trim().to_lowercase();
        schemas
            .iter()
            .filter(|schema| {
                query.is_empty()
                    || [
                        schema.display_name.as_str(),
                        schema.type_id.as_str(),
                        schema.category.display_name(),
                    ]
                    .iter()
                    .any(|value| value.to_lowercase().contains(&query))
            })
            .collect()
    }
}

pub struct InspectorSectionFilter;

impl InspectorSectionFilter {
    pub fn filter(sections: &[EditorInspectorSection], query: &str) -> Vec<EditorInspectorSection> {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return sections.to_vec();
        }
        let matches = |value: &str| value.to_lowercase().contains(&query);
        sections
            .iter()
            .filter_map(|section| {
                if matches(&section.title) {
                    return Some(section.clone());
                }
                let matching_groups = section
                    .groups
                    .iter()
                    .filter(|group| matches(&group.title))
                    .collect::<Vec<_>>();
                let matching_group_fields: BTreeSet<&str> = matching_groups
                    .iter()
                    .flat_map(|group| group_fields(group))
                    .collect();
                let mut filtered = section.clone();
                filtered.fields.retain(|field| {
                    matching_group_fields.contains(field.id.as_str())
                        || inspector_field_matches(field, &query)
                });
                if filtered.fields.is_empty() {
                    return None;
                }
                let visible: BTreeSet<&str> = filtered
                    .fields
                    .iter()
                    .map(|field| field.id.as_str())
                    .collect();
                filtered.groups.retain(|group| {
                    matches(&group.title)
                        || group
                            .field_ids
                            .iter()
                            .any(|id| visible.contains(id.as_str()))
                        || visible.contains(group.selector_field_id.as_str())
                        || visible.contains(group.status_field_id.as_str())
                });
                let controls: BTreeSet<&str> = filtered
                    .groups
                    .iter()
                    .flat_map(group_control_fields)
                    .collect();
                let extra = section
                    .fields
                    .iter()
                    .filter(|field| {
                        controls.contains(field.id.as_str()) && !visible.contains(field.id.as_str())
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                filtered.fields.extend(extra);
                Some(filtered)
            })
            .collect()
    }
}

fn inspector_field_matches(field: &EditorInspectorField, query: &str) -> bool {
    field.label.to_lowercase().contains(query)
        || read_only_description(&field.value)
            .to_lowercase()
            .contains(query)
}

fn group_control_fields(group: &EditorInspectorFieldGroup) -> impl Iterator<Item = &str> {
    [
        &group.enabled_field_id,
        &group.status_field_id,
        &group.selector_field_id,
    ]
    .into_iter()
    .chain(&group.action_field_ids)
    .map(String::as_str)
}

fn group_fields(group: &EditorInspectorFieldGroup) -> impl Iterator<Item = &str> {
    group
        .field_ids
        .iter()
        .map(String::as_str)
        .chain(group_control_fields(group))
}

fn section_states(
    section: &EditorInspectorSection,
    layout: EditorInspectorSectionLayout,
) -> Vec<(String, bool)> {
    if layout == EditorInspectorSectionLayout::ParticleModules {
        return InspectorParticlePropertyLayout::section_states(section).collect();
    }
    let mut ids = section
        .groups
        .iter()
        .map(|group| (group.id.clone(), false))
        .collect::<Vec<_>>();
    if layout != EditorInspectorSectionLayout::ScriptBindings || ids.is_empty() {
        ids.push((section.id.clone(), false));
    }
    ids
}

fn section_priority(id: &str) -> i32 {
    match id {
        "mesh-edit-selection" => -1,
        "transform" => 0,
        "render-mesh" => 1,
        "render-material" => 2,
        "geometry-source" | "scripts" => 3,
        _ if id.starts_with("geometry-modifier-") => 4,
        "geometry-modifiers" => 5,
        _ if id.starts_with("geometry-material-") => 6,
        "general" => 90,
        "hierarchy" => 91,
        _ => 10,
    }
}

fn read_only(value: impl Into<String>) -> AnyView {
    AnyView::new(Text::new(value.into()).semantic_foreground(SemanticColorRef::on_surface_muted()))
}

fn number(
    binding: Binding<f32>,
    min: Option<f32>,
    max: Option<f32>,
    step: Option<f32>,
    stepper: bool,
    mixed: bool,
) -> AnyView {
    let options = NumberFieldOptions {
        size: TextFieldSize::Small,
        min_value: min,
        max_value: max,
        step,
        ..Default::default()
    }
    .decimals(if step == Some(1.0) { 0 } else { 2 });
    let mut field = NumberField::new(binding)
        .options(options)
        .shows_stepper(stepper);
    if mixed {
        field = field.mixed_value_label(localized("Mixed value"));
    }
    AnyView::new(field)
}

fn read_only_description(value: &EditorInspectorFieldValue) -> String {
    use EditorInspectorFieldValue::*;
    match value {
        ReadOnly(value) => value.clone(),
        Text(binding) | Json { binding, .. } => binding.get(),
        StringOptions { binding, options } => {
            let value = binding.get();
            options
                .iter()
                .find(|option| option.value == value)
                .map_or(value, |option| option.label.clone())
        }
        Action { title, .. } => format!(
            "{title} · {}",
            localized("Unavailable while scene editing is disabled")
        ),
        Bool(binding) => localized(if binding.get() { "On" } else { "Off" }),
        Number(binding) | ConstrainedNumber { binding, .. } => binding.get().to_string(),
        Vector3 { x, y, z } => format!("{}, {}, {}", x.get(), y.get(), z.get()),
        Color(binding) => {
            let color = binding.get();
            format!(
                "RGBA {:.2}, {:.2}, {:.2}, {:.2}",
                color.r, color.g, color.b, color.a
            )
        }
        ColliderShapeInstances(binding) => binding.get().len().to_string(),
        EntityReference { binding, options } => {
            let id = binding.get();
            options
                .iter()
                .find(|option| option.id == id)
                .map_or_else(|| id.to_string(), |option| option.name.clone())
        }
        ParticleCurve(binding) => format!("{:?}", binding.get()),
        ParticleSubEmitters(binding) => binding.get().len().to_string(),
        ParticleModuleStack(binding) => binding.get().modules.len().to_string(),
        Asset {
            binding,
            placeholder,
            ..
        } => binding
            .get()
            .map_or_else(|| placeholder.clone(), |asset| asset.name),
    }
}

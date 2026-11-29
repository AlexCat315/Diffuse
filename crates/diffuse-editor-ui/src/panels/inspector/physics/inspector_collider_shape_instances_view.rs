//! Collider shape editing from InspectorColliderShapeInstancesView.swift.

use std::collections::BTreeSet;

use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::controls::fields::{
    NumberField, NumberFieldOptions, Select, SelectOption, Vec3Field,
};
use cove_ui_compose::primitives::layout::DisclosureGroup;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::text::{Text, text_field::TextFieldSize};
use cove_ui_compose::scene_core::Binding;
use cove_ui_compose::scene_core::{Align, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, LayoutDebugExt, Row, Scope, Spacer, State, TupleView, VerticalAlignment,
    View, ViewExt,
};
use diffuse_math::simd::simd_compat::Float3;
use diffuse_scene::physics::collider::{ColliderShape, ColliderShapeInstance, ColliderShapeKind};

use crate::localization::localized;
use crate::panels::shared::commit_on_blur_text_field::CommitOnBlurTextField;
use crate::panels::shared::editor_panel_components::EditorPanelIconButton;

#[derive(Clone)]
pub struct InspectorColliderShapeEditorState {
    selected_index: State<Option<usize>>,
    expanded_transforms: State<BTreeSet<usize>>,
}

impl Default for InspectorColliderShapeEditorState {
    fn default() -> Self {
        Self {
            selected_index: State::new(Some(0)),
            expanded_transforms: State::new(BTreeSet::new()),
        }
    }
}

#[derive(Clone)]
pub struct InspectorColliderShapeInstancesValue {
    pub binding: Binding<Vec<ColliderShapeInstance>>,
    pub session: InspectorColliderShapeEditorState,
    pub identity: String,
}

impl InspectorColliderShapeInstancesValue {
    fn selection(&self, count: usize) -> Option<usize> {
        self.session
            .selected_index
            .binding()
            .get()
            .filter(|_| count > 0)
            .map(|index| index.min(count - 1))
    }

    fn add_box(&self) {
        let mut shapes = self.binding.get();
        let index = shapes.len();
        shapes.push(ColliderShapeInstance::new(default_shape(
            ColliderShapeKind::Box,
            Float3::ZERO,
        )));
        self.binding.set(shapes);
        if self.binding.get().len() > index {
            self.session.selected_index.set(Some(index));
        }
    }

    fn reorder(&self, index: usize, destination: usize) {
        let mut shapes = self.binding.get();
        let count = shapes.len();
        if index >= count || destination >= count || index == destination {
            return;
        }
        shapes.swap(index, destination);
        self.binding.set(shapes.clone());
        if self.binding.get() != shapes {
            return;
        }
        let remap = |position| {
            if position == index {
                destination
            } else if position == destination {
                index
            } else {
                position
            }
        };
        self.session
            .selected_index
            .set(self.selection(count).map(remap));
        self.session.expanded_transforms.update(|indices| {
            *indices = indices.iter().copied().map(remap).collect();
        });
    }

    fn remove(&self, index: usize) {
        let mut shapes = self.binding.get();
        let count = shapes.len();
        if count <= 1 || index >= count {
            return;
        }
        shapes.remove(index);
        self.binding.set(shapes);
        if self.binding.get().len() != count - 1 {
            return;
        }
        self.session
            .selected_index
            .set(self.selection(count).map(|selection| {
                if selection == index {
                    index.min(count - 2)
                } else {
                    selection - usize::from(selection > index)
                }
            }));
        self.session.expanded_transforms.update(|indices| {
            *indices = indices
                .iter()
                .copied()
                .filter(|value| *value != index)
                .map(|value| value - usize::from(value > index))
                .collect();
        });
    }

    fn row(&self, index: usize, shape: &ColliderShapeInstance, count: usize) -> AnyView {
        let expanded = self.selection(count) == Some(index);
        let title = format!("#{}  {}", index + 1, shape_label(shape.shape.kind()));
        let prefix = format!("collider-shape-{index}");
        let toggle = Button::new(
            row(
                5.0,
                vec![
                    AnyView::new(Icon::with_semantic(
                        if expanded {
                            ui_icons::navigation::chevron_down()
                        } else {
                            ui_icons::navigation::chevron_right()
                        },
                        10.0,
                        SemanticColorRef::on_surface_variant(),
                    )),
                    AnyView::new(
                        Text::new(title)
                            .truncating_tail()
                            .semantic_font(SemanticFontRef::caption()),
                    ),
                ],
            ),
            {
                let selected = self.session.selected_index.clone();
                move || selected.set((!expanded).then_some(index))
            },
        )
        .button_style(ghost())
        .flex(1.0)
        .debug_name(&format!("{prefix}-disclosure"));
        let header = row(
            2.0,
            vec![
                AnyView::new(toggle),
                AnyView::new(
                    EditorPanelIconButton::new(
                        ui_icons::navigation::chevron_up(),
                        localized("Move shape up"),
                        index > 0,
                        {
                            let editor = self.clone();
                            move || {
                                if let Some(destination) = index.checked_sub(1) {
                                    editor.reorder(index, destination);
                                }
                            }
                        },
                    )
                    .debug_name(&format!("{prefix}-up")),
                ),
                AnyView::new(
                    EditorPanelIconButton::new(
                        ui_icons::navigation::chevron_down(),
                        localized("Move shape down"),
                        index + 1 < count,
                        {
                            let editor = self.clone();
                            move || editor.reorder(index, index + 1)
                        },
                    )
                    .debug_name(&format!("{prefix}-down")),
                ),
                AnyView::new(
                    EditorPanelIconButton::new(
                        ui_icons::action::x(),
                        localized("Remove shape"),
                        count > 1,
                        {
                            let editor = self.clone();
                            move || editor.remove(index)
                        },
                    )
                    .debug_name(&format!("{prefix}-remove")),
                ),
            ],
        )
        .frame_height(24.0)
        .semantic_background(if expanded {
            SemanticColorRef::state_layer_selected()
        } else {
            SemanticColorRef::surface_variant()
        });
        let mut views = vec![AnyView::new(header)];
        if expanded {
            views.extend(self.fields(index, shape.shape.kind()));
        }
        AnyView::new(column(4.0, views).id(index))
    }

    fn field<T: Clone + 'static>(
        &self,
        index: usize,
        fallback: T,
        get: impl Fn(&ColliderShapeInstance) -> T + 'static,
        set: impl Fn(&mut ColliderShapeInstance, T) + 'static,
    ) -> Binding<T> {
        let read = self.binding.clone();
        let write = self.binding.clone();
        Binding::new(
            move || {
                read.get()
                    .get(index)
                    .map(&get)
                    .unwrap_or_else(|| fallback.clone())
            },
            move |value| {
                let mut shapes = write.get();
                if let Some(shape) = shapes.get_mut(index) {
                    let previous = shape.clone();
                    set(shape, value);
                    if *shape != previous {
                        write.set(shapes);
                    }
                }
            },
        )
    }

    fn vector(
        &self,
        index: usize,
        get: impl Fn(&ColliderShapeInstance) -> Float3 + Copy + 'static,
        set: impl Fn(&mut ColliderShapeInstance, Float3) + Copy + 'static,
        minimum: Option<f32>,
    ) -> Vec3Field {
        let make_axis = |axis: usize| {
            self.field(
                index,
                0.0_f32,
                move |shape| {
                    let vector = get(shape);
                    [vector.x, vector.y, vector.z][axis]
                },
                move |shape, value| {
                    let mut vector = get(shape);
                    *[&mut vector.x, &mut vector.y, &mut vector.z][axis] =
                        minimum.map_or(value, |minimum| value.max(minimum));
                    set(shape, vector);
                },
            )
        };
        Vec3Field::new(make_axis(0), make_axis(1), make_axis(2)).minimum_axis_width(54.0)
    }

    fn fields(&self, index: usize, kind: ColliderShapeKind) -> Vec<AnyView> {
        let kind_binding = self.field(
            index,
            ColliderShapeKind::Box,
            |shape| shape.shape.kind(),
            |shape, kind| {
                if shape.shape.kind() != kind {
                    shape.shape = default_shape(kind, shape.shape.center());
                }
            },
        );
        let mut fields = vec![labeled(
            "Shape",
            Select::new(
                kind_binding,
                ColliderShapeKind::ALL
                    .into_iter()
                    .map(|kind| SelectOption::new(kind, shape_label(kind), true))
                    .collect(),
            ),
        )];
        let radius = || {
            geometry_number(self.field(
                index,
                0.5,
                |shape| match shape.shape {
                    ColliderShape::Sphere { radius, .. }
                    | ColliderShape::Capsule { radius, .. }
                    | ColliderShape::Cylinder { radius, .. } => radius,
                    _ => 0.5,
                },
                |shape, value| match &mut shape.shape {
                    ColliderShape::Sphere { radius, .. }
                    | ColliderShape::Capsule { radius, .. }
                    | ColliderShape::Cylinder { radius, .. } => *radius = value.max(0.01),
                    _ => {}
                },
            ))
        };
        match kind {
            ColliderShapeKind::Box => fields.push(labeled(
                "Half Extents",
                self.vector(
                    index,
                    |shape| match &shape.shape {
                        ColliderShape::Box { half_extents, .. } => *half_extents,
                        _ => Float3::splat(0.5),
                    },
                    |shape, value| {
                        if let ColliderShape::Box { half_extents, .. } = &mut shape.shape {
                            *half_extents = value;
                        }
                    },
                    Some(0.01),
                ),
            )),
            ColliderShapeKind::Sphere => fields.push(labeled("Radius", radius())),
            ColliderShapeKind::Capsule | ColliderShapeKind::Cylinder => {
                let height = geometry_number(self.field(
                    index,
                    0.5,
                    |shape| match shape.shape {
                        ColliderShape::Capsule { half_height, .. }
                        | ColliderShape::Cylinder { half_height, .. } => half_height,
                        _ => 0.5,
                    },
                    |shape, value| {
                        if let ColliderShape::Capsule { half_height, .. }
                        | ColliderShape::Cylinder { half_height, .. } = &mut shape.shape
                        {
                            *half_height = value.max(0.01);
                        }
                    },
                ));
                fields.push(AnyView::new(row(
                    8.0,
                    vec![compact("Radius", radius()), compact("Half Height", height)],
                )));
            }
            ColliderShapeKind::HeightField
            | ColliderShapeKind::Mesh
            | ColliderShapeKind::Convex => {
                let binding = self.field(
                    index,
                    String::new(),
                    |shape| shape.shape.resource_id().unwrap_or_default().to_owned(),
                    |shape, value| {
                        if let ColliderShape::HeightField { resource_id, .. }
                        | ColliderShape::Mesh { resource_id, .. }
                        | ColliderShape::Convex { resource_id, .. } = &mut shape.shape
                        {
                            let value = value.trim();
                            *resource_id = (!value.is_empty()).then(|| value.to_owned());
                        }
                    },
                );
                fields.push(labeled(
                    "Resource",
                    CommitOnBlurTextField::new(
                        format!("{}/collider-shape-{index}-resource", self.identity),
                        binding,
                    )
                    .size(TextFieldSize::Small),
                ));
            }
        }
        fields.push(labeled(
            "Center",
            self.vector(
                index,
                |shape| shape.shape.center(),
                |shape, center| shape.shape = shape.shape.replacing_center(center),
                None,
            ),
        ));
        fields.push(self.transform(index));
        fields
    }

    fn transform(&self, index: usize) -> AnyView {
        let expanded = Binding::new(
            {
                let state = self.session.expanded_transforms.clone();
                move || state.binding().get().contains(&index)
            },
            {
                let state = self.session.expanded_transforms.clone();
                move |expanded| {
                    state.update(|indices| {
                        if expanded {
                            indices.insert(index);
                        } else {
                            indices.remove(&index);
                        }
                    })
                }
            },
        );
        let quaternion = |label, axis: usize| {
            let field = self.field(
                index,
                if axis == 3 { 1.0_f32 } else { 0.0 },
                move |shape| {
                    let value = shape.local_rotation;
                    [value.x, value.y, value.z, value.w][axis]
                },
                move |shape, next| {
                    let value = &mut shape.local_rotation;
                    *[&mut value.x, &mut value.y, &mut value.z, &mut value.w][axis] =
                        next.clamp(-1.0, 1.0);
                },
            );
            let options = NumberFieldOptions {
                size: TextFieldSize::Small,
                min_value: Some(-1.0),
                max_value: Some(1.0),
                step: Some(0.05),
                ..Default::default()
            }
            .decimals(3);
            AnyView::new(
                row(
                    3.0,
                    vec![
                        caption(label),
                        AnyView::new(NumberField::new(field).options(options).flex(1.0)),
                    ],
                )
                .flex(1.0),
            )
        };
        let controls = column(
            4.0,
            vec![
                labeled(
                    "Position",
                    self.vector(
                        index,
                        |shape| shape.local_position,
                        |shape, value| shape.local_position = value,
                        None,
                    )
                    .debug_name(&format!("collider-shape-{index}-position")),
                ),
                labeled(
                    "Scale",
                    self.vector(
                        index,
                        |shape| shape.local_scale,
                        |shape, value| shape.local_scale = value,
                        Some(0.001),
                    ),
                ),
                caption(&localized("Rotation (Quaternion)")),
                AnyView::new(row(6.0, vec![quaternion("X", 0), quaternion("Y", 1)])),
                AnyView::new(row(6.0, vec![quaternion("Z", 2), quaternion("W", 3)])),
            ],
        );
        AnyView::new(
            DisclosureGroup::title(expanded, localized("Local Transform"), controls)
                .debug_name(&format!("collider-shape-{index}-transform")),
        )
    }
}

impl View for InspectorColliderShapeInstancesValue {
    fn body(&self, _scope: &Scope) -> AnyView {
        let shapes = self.binding.get();
        let count = shapes.len();
        let editor = self.clone();
        let mut rows = vec![AnyView::new(
            row(
                6.0,
                vec![
                    caption(&format!("{count} {}", localized("Shapes"))),
                    AnyView::new(Spacer::default()),
                    AnyView::new(
                        Button::title(localized("Add Box"), move || editor.add_box())
                            .button_style(ghost())
                            .debug_name("collider-add-shape"),
                    ),
                ],
            )
            .frame_height(24.0),
        )];
        if shapes.is_empty() {
            rows.push(caption(&localized(
                "A Collider requires at least one shape.",
            )));
        }
        rows.extend(
            shapes
                .iter()
                .enumerate()
                .map(|(index, shape)| self.row(index, shape, count)),
        );
        AnyView::new(
            column(4.0, rows)
                .clipped()
                .debug_name("collider-shapes-editor"),
        )
    }
}

fn geometry_number(binding: Binding<f32>) -> NumberField {
    NumberField::new(binding)
        .size(TextFieldSize::Small)
        .range(Some(0.01), None)
        .step(0.1)
}

fn caption(title: &str) -> AnyView {
    AnyView::new(
        Text::new(title)
            .truncating_tail()
            .semantic_font(SemanticFontRef::caption())
            .semantic_foreground(SemanticColorRef::on_surface_muted()),
    )
}

fn labeled(title: &str, control: impl View + 'static) -> AnyView {
    AnyView::new(row(
        8.0,
        vec![
            AnyView::new(caption(&localized(title)).frame_width(72.0)),
            AnyView::new(control.flex(1.0)),
        ],
    ))
}

fn compact(title: &str, control: impl View + 'static) -> AnyView {
    AnyView::new(column(3.0, vec![caption(&localized(title)), AnyView::new(control)]).flex(1.0))
}

fn row(spacing: f32, views: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(views)),
    )
}

fn column(spacing: f32, views: Vec<AnyView>) -> BoxView {
    BoxView::new(
        FlexDirection::Column,
        Align::Stretch,
        Justify::FlexStart,
        Wrap::NoWrap,
        spacing,
        AnyView::new(TupleView::new(views)),
    )
}

fn default_shape(kind: ColliderShapeKind, center: Float3) -> ColliderShape {
    match kind {
        ColliderShapeKind::Box => ColliderShape::Box {
            half_extents: Float3::splat(0.5),
            center,
        },
        ColliderShapeKind::Sphere => ColliderShape::Sphere {
            radius: 0.5,
            center,
        },
        ColliderShapeKind::Capsule => ColliderShape::Capsule {
            radius: 0.5,
            half_height: 0.5,
            center,
        },
        ColliderShapeKind::Cylinder => ColliderShape::Cylinder {
            radius: 0.5,
            half_height: 0.5,
            center,
        },
        ColliderShapeKind::HeightField => ColliderShape::HeightField {
            resource_id: None,
            center,
        },
        ColliderShapeKind::Mesh => ColliderShape::Mesh {
            resource_id: None,
            center,
        },
        ColliderShapeKind::Convex => ColliderShape::Convex {
            resource_id: None,
            center,
        },
    }
}

fn shape_label(kind: ColliderShapeKind) -> String {
    localized(match kind {
        ColliderShapeKind::Box => "Box",
        ColliderShapeKind::Sphere => "Sphere",
        ColliderShapeKind::Capsule => "Capsule",
        ColliderShapeKind::Cylinder => "Cylinder",
        ColliderShapeKind::HeightField => "Height Field",
        ColliderShapeKind::Mesh => "Mesh",
        ColliderShapeKind::Convex => "Convex",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compound_shape_reordering_and_removal_follow_selected_shape() {
        let shapes = State::new(vec![
            ColliderShapeInstance::new(default_shape(ColliderShapeKind::Box, Float3::ZERO)),
            ColliderShapeInstance::new(default_shape(ColliderShapeKind::Sphere, Float3::ZERO)),
            ColliderShapeInstance::new(default_shape(ColliderShapeKind::Capsule, Float3::ZERO)),
        ]);
        let editor = InspectorColliderShapeInstancesValue {
            binding: shapes.binding(),
            session: InspectorColliderShapeEditorState::default(),
            identity: "collider".into(),
        };
        editor.session.expanded_transforms.set(BTreeSet::from([0]));
        editor.reorder(0, 1);
        assert_eq!(shapes.get()[1].shape.kind(), ColliderShapeKind::Box);
        assert_eq!(editor.selection(3), Some(1));
        assert_eq!(
            editor.session.expanded_transforms.get(),
            BTreeSet::from([1])
        );

        editor.remove(0);
        assert_eq!(shapes.get()[0].shape.kind(), ColliderShapeKind::Box);
        assert_eq!(editor.selection(2), Some(0));
        assert_eq!(
            editor.session.expanded_transforms.get(),
            BTreeSet::from([0])
        );

        editor.remove(0);
        editor.remove(0);
        assert_eq!(shapes.get().len(), 1);
        assert!(editor.session.expanded_transforms.get().is_empty());
        editor.add_box();
        assert_eq!(shapes.get()[1].shape.kind(), ColliderShapeKind::Box);
        assert_eq!(editor.selection(2), Some(1));
    }
}

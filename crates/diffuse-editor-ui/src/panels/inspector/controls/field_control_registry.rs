//! Typed compound property editors from FieldControlRegistry.swift.

use std::collections::HashMap;
use std::rc::Rc;

use cove_ui_compose::AnyView;
use cove_ui_compose::primitives::data::{PropertyGridRowLayout, PropertyGridRowSizing};
use cove_ui_compose::scene_core::Binding;
use diffuse_editor_core::scene::editor_inspector_schema::{
    EditorInspectorEntityOption, EditorInspectorFieldValue,
};
use diffuse_editor_core::scene::inspector::field_controls::{
    EditorInspectorControlID, ErasedBinding,
};

use crate::panels::inspector::physics::inspector_collider_shape_instances_view::InspectorColliderShapeEditorState;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorInspectorFieldControlError {
    DuplicateControl(EditorInspectorControlID),
}

#[derive(Clone, Default)]
pub struct EditorInspectorFieldControlContext {
    pub identity: String,
    pub collider_state: InspectorColliderShapeEditorState,
    pub entity_options: Vec<EditorInspectorEntityOption>,
}

type Height = Rc<dyn Fn(ErasedBinding, f32) -> Option<f32>>;
type Control = Rc<dyn Fn(ErasedBinding, EditorInspectorFieldControlContext) -> AnyView>;
type TypedHeight<T> = fn(&Binding<T>, f32) -> Option<f32>;

pub struct EditorInspectorFieldMetrics {
    pub layout: PropertyGridRowLayout,
    pub sizing: PropertyGridRowSizing,
    height: Option<Height>,
}

impl EditorInspectorFieldMetrics {
    pub fn height(&self, value: &EditorInspectorFieldValue, row_height: f32) -> Option<f32> {
        self.height.as_ref()?(value.erased_binding()?, row_height)
    }
}

struct Registration {
    control: Control,
    metrics: EditorInspectorFieldMetrics,
}

#[derive(Default)]
pub struct EditorInspectorFieldControlRegistry {
    registrations: HashMap<EditorInspectorControlID, Registration>,
}

impl EditorInspectorFieldControlRegistry {
    pub fn control_ids(&self) -> Vec<EditorInspectorControlID> {
        let mut ids = self.registrations.keys().cloned().collect::<Vec<_>>();
        ids.sort_by(|lhs, rhs| lhs.raw_value.cmp(&rhs.raw_value));
        ids
    }

    pub fn view(
        &self,
        value: &EditorInspectorFieldValue,
        context: EditorInspectorFieldControlContext,
    ) -> Option<AnyView> {
        let registration = self.registrations.get(&value.control_id()?)?;
        Some((registration.control)(value.erased_binding()?, context))
    }

    pub fn metrics(
        &self,
        value: &EditorInspectorFieldValue,
    ) -> Option<&EditorInspectorFieldMetrics> {
        Some(&self.registrations.get(&value.control_id()?)?.metrics)
    }

    pub fn register<T: Clone + 'static>(
        &mut self,
        id: EditorInspectorControlID,
        fallback: T,
        layout: PropertyGridRowLayout,
        sizing: PropertyGridRowSizing,
        height: Option<TypedHeight<T>>,
        control: impl Fn(Binding<T>, EditorInspectorFieldControlContext) -> AnyView + 'static,
    ) -> Result<(), EditorInspectorFieldControlError> {
        use std::collections::hash_map::Entry;
        match self.registrations.entry(id) {
            Entry::Occupied(occupied) => Err(EditorInspectorFieldControlError::DuplicateControl(
                occupied.key().clone(),
            )),
            Entry::Vacant(vacant) => {
                let height = height.map({
                    let fallback = fallback.clone();
                    move |height| {
                        let callback: Height = Rc::new(move |binding, row_height| {
                            height(&typed_binding(binding, fallback.clone()), row_height)
                        });
                        callback
                    }
                });
                vacant.insert(Registration {
                    control: Rc::new(move |binding, context| {
                        control(typed_binding(binding, fallback.clone()), context)
                    }),
                    metrics: EditorInspectorFieldMetrics {
                        layout,
                        sizing,
                        height,
                    },
                });
                Ok(())
            }
        }
    }

    pub fn remove(&mut self, id: &EditorInspectorControlID) -> bool {
        self.registrations.remove(id).is_some()
    }
}

pub fn typed_binding<T: Clone + 'static>(binding: ErasedBinding, fallback: T) -> Binding<T> {
    let reader = binding.clone();
    Binding::new(
        move || {
            reader
                .get()
                .downcast::<T>()
                .map_or_else(|_| fallback.clone(), |value| *value)
        },
        move |value| binding.set(Box::new(value)),
    )
}

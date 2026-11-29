//! Registration for the compound collider property.

use cove_ui_compose::AnyView;
use cove_ui_compose::primitives::data::{PropertyGridRowLayout, PropertyGridRowSizing};
use diffuse_editor_core::scene::inspector::field_controls::EditorInspectorControlID;

use crate::panels::inspector::physics::inspector_collider_shape_instances_view::InspectorColliderShapeInstancesValue;

use super::field_control_registry::{
    EditorInspectorFieldControlError, EditorInspectorFieldControlRegistry,
};

impl EditorInspectorFieldControlRegistry {
    pub fn register_physics_controls(&mut self) -> Result<(), EditorInspectorFieldControlError> {
        self.register(
            EditorInspectorControlID::collider_shape_instances(),
            Vec::new(),
            PropertyGridRowLayout::FullWidth,
            PropertyGridRowSizing::Intrinsic,
            None,
            |binding, context| {
                AnyView::new(InspectorColliderShapeInstancesValue {
                    binding,
                    session: context.collider_state,
                    identity: context.identity,
                })
            },
        )
    }
}

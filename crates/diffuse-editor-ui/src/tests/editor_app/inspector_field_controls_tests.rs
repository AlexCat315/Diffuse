//! Registry and binding cases from InspectorFieldControlsTests.swift.

use cove_ui_compose::AnyView;
use cove_ui_compose::primitives::data::{PropertyGridRowLayout, PropertyGridRowSizing};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::scene_core::{Binding, State};
use diffuse_editor_core::scene::editor_inspector_schema::EditorInspectorFieldValue;
use diffuse_editor_core::scene::inspector::field_controls::EditorInspectorControlID;
use diffuse_math::simd::simd_compat::Float3;
use diffuse_scene::physics::collider::{ColliderShape, ColliderShapeInstance};

use crate::panels::inspector::controls::field_control_registry::{
    EditorInspectorFieldControlContext, EditorInspectorFieldControlError,
    EditorInspectorFieldControlRegistry, typed_binding,
};

#[test]
fn collider_and_entity_reference_controls_resolve_with_row_metrics() {
    use EditorInspectorFieldValue::*;
    let registry = EditorInspectorFieldControlRegistry::built_in();
    let context = EditorInspectorFieldControlContext::default();
    let shapes = ColliderShapeInstances(Binding::constant(Vec::new()));
    let metrics = registry.metrics(&shapes).unwrap();
    assert_eq!(metrics.layout, PropertyGridRowLayout::FullWidth);
    assert_eq!(metrics.sizing, PropertyGridRowSizing::Intrinsic);
    assert_eq!(metrics.height(&shapes, 28.0), None);
    assert!(registry.view(&shapes, context.clone()).is_some());

    let reference = EntityReference {
        binding: Binding::constant(7),
        options: Vec::new(),
    };
    let metrics = registry.metrics(&reference).unwrap();
    assert_eq!(metrics.sizing, PropertyGridRowSizing::Fixed);
    assert!(registry.view(&reference, context.clone()).is_some());

    let number = Number(Binding::constant(1.0));
    assert!(registry.view(&number, context).is_none());
    assert!(registry.metrics(&number).is_none());
}

#[test]
fn erased_binding_round_trip_updates_collider_shapes() {
    let shapes: State<Vec<ColliderShapeInstance>> = State::new(Vec::new());
    let field = EditorInspectorFieldValue::ColliderShapeInstances(shapes.binding());
    let erased = field.erased_binding().unwrap();
    let typed = typed_binding(erased.clone(), Vec::<ColliderShapeInstance>::new());
    let sphere = ColliderShapeInstance::new(ColliderShape::Sphere {
        center: Float3::ZERO,
        radius: 0.75,
    });
    typed.set(vec![sphere.clone()]);
    erased.set(Box::new(4_u64));
    assert_eq!(shapes.get(), [sphere]);
}

#[test]
fn registry_rejects_duplicates_and_allows_explicit_replacement() {
    let mut registry = EditorInspectorFieldControlRegistry::default();
    let id = EditorInspectorControlID::entity_reference();
    let reference = EditorInspectorFieldValue::EntityReference {
        binding: Binding::constant(7),
        options: Vec::new(),
    };
    let context = EditorInspectorFieldControlContext::default();
    assert!(registry.view(&reference, context.clone()).is_none());
    registry.register_entity_controls().unwrap();
    assert_eq!(registry.control_ids(), [id.clone()]);
    assert!(registry.view(&reference, context.clone()).is_some());
    assert_eq!(
        registry.register_entity_controls(),
        Err(EditorInspectorFieldControlError::DuplicateControl(
            id.clone()
        ))
    );
    assert!(registry.remove(&id));
    assert!(registry.view(&reference, context.clone()).is_none());
    registry
        .register(
            id,
            0_u64,
            PropertyGridRowLayout::FullWidth,
            PropertyGridRowSizing::Fixed,
            Some(|binding, height| Some(height + binding.get() as f32)),
            |_, _| AnyView::new(Text::new("Replacement")),
        )
        .unwrap();
    assert!(registry.view(&reference, context).is_some());
    assert_eq!(
        registry
            .metrics(&reference)
            .unwrap()
            .height(&reference, 24.0),
        Some(31.0)
    );
}

#[test]
fn built_in_particle_controls_use_content_height() {
    use crate::panels::inspector::particle_controls::inspector_particle_controls_view::{
        ParticleCurveEditorLayout, ParticleModuleStackEditorLayout, ParticleSubEmitterEditorLayout,
    };
    use cove_ui_compose::primitives::data::PropertyGridRowSizing;
    use diffuse_scene::particles::particle_curve::{ParticleCurve, ParticleCurveKeyframe};
    use diffuse_scene::particles::particle_modules::ParticleModuleStack;

    let registry = EditorInspectorFieldControlRegistry::built_in();
    let controls = registry.control_ids();
    let expected = [
        EditorInspectorControlID::collider_shape_instances(),
        EditorInspectorControlID::entity_reference(),
        EditorInspectorControlID::particle_curve(),
        EditorInspectorControlID::particle_module_stack(),
        EditorInspectorControlID::particle_sub_emitters(),
    ];
    assert_eq!(controls, expected);

    let keys = vec![
        ParticleCurveKeyframe::new(0.0, 0.0),
        ParticleCurveKeyframe::new(1.0, 1.0),
    ];
    let stack = ParticleModuleStack::default();
    for (value, height) in [
        (
            EditorInspectorFieldValue::ParticleCurve(Binding::constant(ParticleCurve::Linear)),
            ParticleCurveEditorLayout::LINEAR_ROW_HEIGHT,
        ),
        (
            EditorInspectorFieldValue::ParticleCurve(Binding::constant(ParticleCurve::Keyframes(
                keys,
            ))),
            ParticleCurveEditorLayout::row_height(2),
        ),
        (
            EditorInspectorFieldValue::ParticleSubEmitters(Binding::constant(Vec::new())),
            ParticleSubEmitterEditorLayout::row_height(0),
        ),
        (
            EditorInspectorFieldValue::ParticleModuleStack(Binding::constant(stack.clone())),
            ParticleModuleStackEditorLayout::row_height(&stack),
        ),
    ] {
        assert!(
            registry
                .view(&value, EditorInspectorFieldControlContext::default())
                .is_some()
        );
        let metrics = registry.metrics(&value).unwrap();
        assert_eq!(metrics.layout, PropertyGridRowLayout::FullWidth);
        assert_eq!(metrics.sizing, PropertyGridRowSizing::Fixed);
        assert_eq!(metrics.height(&value, 24.0), Some(height));
        assert_eq!(metrics.height(&value, height + 12.0), Some(height + 12.0));
    }
}

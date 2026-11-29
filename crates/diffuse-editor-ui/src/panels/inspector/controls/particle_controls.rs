//! Registrations and row metrics for editable particle properties.

use cove_ui_compose::AnyView;
use cove_ui_compose::primitives::data::{PropertyGridRowLayout, PropertyGridRowSizing};
use diffuse_editor_core::scene::inspector::field_controls::EditorInspectorControlID;
use diffuse_scene::particles::particle_curve::ParticleCurve;
use diffuse_scene::particles::particle_modules::ParticleModuleStack;

use crate::panels::inspector::particle_controls::inspector_particle_controls_view::{
    InspectorParticleCurveValue, InspectorParticleModuleStackValue,
    InspectorParticleSubEmittersValue, ParticleCurveEditorLayout, ParticleModuleStackEditorLayout,
    ParticleSubEmitterEditorLayout,
};

use super::field_control_registry::{
    EditorInspectorFieldControlError, EditorInspectorFieldControlRegistry,
};

impl EditorInspectorFieldControlRegistry {
    pub fn register_particle_controls(&mut self) -> Result<(), EditorInspectorFieldControlError> {
        let layout = PropertyGridRowLayout::FullWidth;
        let sizing = PropertyGridRowSizing::Fixed;
        self.register(
            EditorInspectorControlID::particle_curve(),
            ParticleCurve::Linear,
            layout,
            sizing,
            Some(|binding, minimum| {
                let height = match binding.get() {
                    ParticleCurve::Keyframes(keys) => {
                        ParticleCurveEditorLayout::row_height(keys.len())
                    }
                    _ => ParticleCurveEditorLayout::LINEAR_ROW_HEIGHT,
                };
                Some(height.max(minimum))
            }),
            |binding, _| {
                AnyView::new(InspectorParticleCurveValue {
                    binding,
                    is_enabled: true,
                })
            },
        )?;
        self.register(
            EditorInspectorControlID::particle_sub_emitters(),
            Vec::new(),
            layout,
            sizing,
            Some(|binding, minimum| {
                Some(ParticleSubEmitterEditorLayout::row_height(binding.get().len()).max(minimum))
            }),
            |binding, _| AnyView::new(InspectorParticleSubEmittersValue(binding)),
        )?;
        self.register(
            EditorInspectorControlID::particle_module_stack(),
            ParticleModuleStack::default(),
            layout,
            sizing,
            Some(|binding, minimum| {
                Some(ParticleModuleStackEditorLayout::row_height(&binding.get()).max(minimum))
            }),
            |binding, _| AnyView::new(InspectorParticleModuleStackValue(binding)),
        )
    }
}

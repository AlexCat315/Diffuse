//! Built-in compound inspector registrations.

use std::rc::Rc;

use super::field_control_registry::EditorInspectorFieldControlRegistry;

thread_local! {
    static BUILT_IN: Rc<EditorInspectorFieldControlRegistry> = {
        let mut registry = EditorInspectorFieldControlRegistry::default();
        registry.register_entity_controls().expect("unique built-in entity control");
        registry.register_physics_controls().expect("unique built-in physics control");
        registry.register_particle_controls().expect("unique built-in particle controls");
        Rc::new(registry)
    };
}

impl EditorInspectorFieldControlRegistry {
    pub fn built_in() -> Rc<Self> {
        BUILT_IN.with(Rc::clone)
    }
}

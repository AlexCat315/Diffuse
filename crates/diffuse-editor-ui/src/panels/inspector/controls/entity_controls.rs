//! Registration for scene entity references.

use cove_ui_compose::AnyView;
use cove_ui_compose::primitives::controls::fields::{Select, SelectOption};
use cove_ui_compose::primitives::data::{PropertyGridRowLayout, PropertyGridRowSizing};
use diffuse_editor_core::scene::inspector::field_controls::EditorInspectorControlID;

use crate::localization::localized;

use super::field_control_registry::{
    EditorInspectorFieldControlError, EditorInspectorFieldControlRegistry,
};

impl EditorInspectorFieldControlRegistry {
    pub fn register_entity_controls(&mut self) -> Result<(), EditorInspectorFieldControlError> {
        self.register(
            EditorInspectorControlID::entity_reference(),
            0_u64,
            PropertyGridRowLayout::TwoColumn,
            PropertyGridRowSizing::Fixed,
            None,
            |binding, context| {
                let selected = binding.get();
                let placeholder = format!("{} · {selected}", localized("Missing Entity"));
                let options = context
                    .entity_options
                    .into_iter()
                    .map(|option| {
                        SelectOption::new(
                            option.id,
                            format!("{} · {}", option.name, option.id),
                            true,
                        )
                    })
                    .collect();
                AnyView::new(
                    Select::new(binding, options)
                        .width(220.0)
                        .max_visible_rows(10)
                        .placeholder(placeholder),
                )
            },
        )
    }
}

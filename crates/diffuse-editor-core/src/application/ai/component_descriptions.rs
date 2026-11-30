//! `Editor/Sources/EditorCore/Application/AI/ComponentDescriptions.swift`.

use std::rc::Rc;

use diffuse_ai::session::session::ComponentDescriptionProvider;

use crate::application::editor_application::EditorApplication;

impl EditorApplication {
    /// `makeComponentDescriptionProvider()` — reads the scene's component
    /// descriptions for the session's context builder.
    pub fn make_component_description_provider(
        self: &Rc<Self>,
    ) -> ComponentDescriptionProvider {
        let host = self.agent_host_calls.dispatcher(self.background_display_waker());
        std::sync::Arc::new(move |type_id: Option<&str>| {
            let type_id = type_id.map(str::to_owned);
            host.call(move |app| app.scene.component_descriptions(type_id.as_deref()))
                .unwrap_or_default()
        })
    }
}

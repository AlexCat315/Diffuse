//! Starter Rust source for project scripts created by the editor.

pub struct ScriptTemplate;

impl ScriptTemplate {
    pub const DEFAULT: &'static str = r#"use std::sync::OnceLock;

use diffuse_script_api::{
    ScriptAuthoring, ScriptBehavior, ScriptContext, ScriptDefinition, ScriptProperty,
    ScriptPropertyValue, diffuse_scripts,
};

#[derive(Default)]
struct GameScript;

impl ScriptAuthoring for GameScript {
    fn definition() -> &'static ScriptDefinition {
        static DEFINITION: OnceLock<ScriptDefinition> = OnceLock::new();
        DEFINITION.get_or_init(|| {
            let mut speed = ScriptProperty::new("speed", ScriptPropertyValue::Number(1.0));
            speed.label = "Speed".into();
            speed.minimum = Some(0.0);
            ScriptDefinition::new(vec![speed])
        })
    }
}

impl ScriptBehavior for GameScript {
    fn on_update(&mut self, context: &ScriptContext) {
        let speed = context.float_parameter("speed").unwrap_or(1.0);
        let _distance = f64::from(speed) * context.delta_time();
    }
}

diffuse_scripts!(GameScript);
"#;

    pub fn default_template() -> &'static str {
        Self::DEFAULT
    }
}

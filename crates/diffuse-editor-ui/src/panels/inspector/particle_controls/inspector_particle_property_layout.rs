//! Fixed groups in the particle emitter property grid.

use cove_ui_compose::primitives::data::{PropertyGridRow, PropertyGridSection};
use diffuse_editor_core::scene::editor_inspector_schema::{
    EditorInspectorField, EditorInspectorSection,
};

use crate::localization::localized;

pub struct InspectorParticlePropertyLayout;

impl InspectorParticlePropertyLayout {
    pub fn sections(
        section: &EditorInspectorSection,
        row: impl Fn(&EditorInspectorField, &str) -> PropertyGridRow,
    ) -> Vec<PropertyGridSection> {
        GROUPS
            .iter()
            .filter_map(|group| {
                let id = format!("{}.{}", section.id, group.id);
                let rows = group
                    .field_ids
                    .iter()
                    .filter_map(|field_id| {
                        section.fields.iter().find(|field| field.id == *field_id)
                    })
                    .map(|field| row(field, &id))
                    .collect::<Vec<_>>();
                (!rows.is_empty()).then(|| {
                    PropertyGridSection::new(id, localized(group.title), rows)
                        .collapsible(true)
                        .starts_collapsed(group.starts_collapsed)
                })
            })
            .collect()
    }

    pub fn section_states(
        section: &EditorInspectorSection,
    ) -> impl Iterator<Item = (String, bool)> + '_ {
        GROUPS
            .iter()
            .filter(|group| {
                section
                    .fields
                    .iter()
                    .any(|field| group.field_ids.contains(&field.id.as_str()))
            })
            .map(|group| {
                (
                    format!("{}.{}", section.id, group.id),
                    group.starts_collapsed,
                )
            })
    }
    pub fn owner_id(section: &EditorInspectorSection, field_id: &str) -> Option<String> {
        GROUPS
            .iter()
            .find(|group| group.field_ids.contains(&field_id))
            .map(|group| format!("{}.{}", section.id, group.id))
    }
}

struct Group {
    id: &'static str,
    title: &'static str,
    starts_collapsed: bool,
    field_ids: &'static [&'static str],
}

const GROUPS: &[Group] = &[
    Group {
        id: "modules",
        title: "Modules",
        starts_collapsed: false,
        field_ids: &["particle-module-stack"],
    },
    Group {
        id: "overview",
        title: "Particle Emitter",
        starts_collapsed: false,
        field_ids: &[
            "particle-emitting",
            "particle-looping",
            "particle-duration",
            "particle-simulation-speed",
            "particle-simulation-space",
            "particle-prewarm-time",
            "particle-prewarm-step",
        ],
    },
    Group {
        id: "emission",
        title: "Emission",
        starts_collapsed: false,
        field_ids: &[
            "particle-rate",
            "particle-rate-curve",
            "particle-distance-rate",
            "particle-distance-rate-curve",
            "particle-burst-count",
            "particle-burst-interval",
            "particle-max",
            "particle-max-spawned-per-frame",
            "particle-max-rendered",
            "particle-lifetime",
        ],
    },
    Group {
        id: "shape",
        title: "Shape",
        starts_collapsed: false,
        field_ids: &[
            "particle-shape",
            "particle-spawn-radius",
            "particle-box-extents",
            "particle-cone-radius",
            "particle-cone-height",
        ],
    },
    Group {
        id: "motion",
        title: "Velocity & Forces",
        starts_collapsed: false,
        field_ids: &[
            "particle-velocity-inheritance",
            "particle-gravity",
            "particle-noise-strength",
            "particle-noise-scale",
            "particle-noise-speed",
            "particle-force-mode",
            "particle-force-center",
            "particle-force-axis",
            "particle-force-radius",
            "particle-force-strength",
            "particle-force-falloff",
            "particle-vector-field-mode",
            "particle-vector-field-direction",
            "particle-vector-field-strength",
            "particle-vector-field-scale",
            "particle-vector-field-scroll",
        ],
    },
    Group {
        id: "appearance",
        title: "Appearance",
        starts_collapsed: false,
        field_ids: &[
            "particle-start-size",
            "particle-end-size",
            "particle-size-randomness",
            "particle-size-curve",
            "particle-rotation",
            "particle-rotation-randomness",
            "particle-angular-velocity",
            "particle-angular-velocity-randomness",
            "particle-start-color",
            "particle-end-color",
            "particle-color-curve",
        ],
    },
    Group {
        id: "rendering",
        title: "Rendering",
        starts_collapsed: false,
        field_ids: &[
            "particle-blend-mode",
            "particle-render-mode",
            "particle-sort-mode",
            "particle-render-alignment",
            "particle-velocity-stretch-scale",
            "particle-velocity-stretch-max",
            "particle-max-render-distance",
            "particle-render-distance-fade",
            "particle-render-lod-start",
            "particle-render-lod-end",
            "particle-render-lod-min-scale",
            "particle-render-bounds-mode",
            "particle-render-bounds-radius",
            "particle-render-bounds-estimate",
        ],
    },
    Group {
        id: "collision",
        title: "Collision",
        starts_collapsed: true,
        field_ids: &[
            "particle-collision-mode",
            "particle-collision-plane-y",
            "particle-collision-restitution",
            "particle-collision-damping",
        ],
    },
    Group {
        id: "texture",
        title: "Texture Sheet",
        starts_collapsed: true,
        field_ids: &[
            "particle-texture",
            "particle-texture-sheet-columns",
            "particle-texture-sheet-rows",
            "particle-texture-sheet-frames",
            "particle-texture-sheet-fps",
            "particle-texture-sheet-playback",
            "particle-texture-sheet-start-frame",
            "particle-texture-sheet-random",
        ],
    },
    Group {
        id: "trails",
        title: "Trails & Ribbons",
        starts_collapsed: true,
        field_ids: &[
            "particle-trail-length",
            "particle-trail-segments",
            "particle-trail-end-size",
            "particle-trail-end-alpha",
            "particle-ribbon-width-scale",
            "particle-ribbon-tail-width",
            "particle-ribbon-tail-alpha",
            "particle-ribbon-max-segment",
            "particle-ribbon-join-overlap",
            "particle-ribbon-smoothing",
            "particle-ribbon-uv-tiling",
            "particle-ribbon-uv-offset",
        ],
    },
    Group {
        id: "sub-emitters",
        title: "Sub Emitters",
        starts_collapsed: true,
        field_ids: &[
            "particle-sub-emitter-trigger",
            "particle-sub-emitter-burst",
            "particle-sub-emitter-probability",
            "particle-sub-emitter-depth",
            "particle-sub-emitter-inherit",
            "particle-sub-emitter-lifetime",
            "particle-sub-emitter-velocity",
            "particle-sub-emitter-velocity-random",
            "particle-sub-emitter-start-size",
            "particle-sub-emitter-end-size",
            "particle-sub-emitter-start-color",
            "particle-sub-emitter-end-color",
            "particle-sub-emitters",
        ],
    },
    Group {
        id: "gpu",
        title: "GPU Simulation",
        starts_collapsed: true,
        field_ids: &[
            "particle-simulation-backend",
            "particle-gpu-workgroup-size",
            "particle-gpu-status",
        ],
    },
];

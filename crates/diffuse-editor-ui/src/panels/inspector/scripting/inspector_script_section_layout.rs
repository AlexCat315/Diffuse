//! One property-grid card per script binding from InspectorScriptSectionLayout.swift.

use std::collections::BTreeSet;
use std::rc::Rc;

use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::data::{
    PropertyGridRow, PropertyGridRowLayout, PropertyGridRowSizing, PropertyGridSection,
};
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, plain};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{AnyView, LayoutDebugExt, Row, TupleView, VerticalAlignment};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::scene::editor_inspector_schema::{
    EditorInspectorField, EditorInspectorFieldGroup, EditorInspectorFieldValue,
    EditorInspectorSection,
};
use diffuse_editor_core::scripting::assets::script_workspace_model::ScriptWorkspaceDocument;

use crate::localization::localized;

use super::inspector_script_controls::InspectorScriptHeaderActions;

pub struct InspectorScriptSectionContext<'a> {
    pub app: &'a Rc<EditorApplication>,
    pub collapsed: &'a BTreeSet<String>,
    pub documents: &'a [ScriptWorkspaceDocument],
    pub editable: bool,
    pub paused: bool,
}

pub fn script_sections(
    section: &EditorInspectorSection,
    context: &InspectorScriptSectionContext<'_>,
    row: impl Fn(&EditorInspectorField, &str) -> PropertyGridRow,
) -> Vec<PropertyGridSection> {
    if section.groups.is_empty() {
        vec![
            PropertyGridSection::new(
                &section.id,
                &section.title,
                section
                    .fields
                    .iter()
                    .map(|field| row(field, &section.id))
                    .collect(),
            )
            .collapsible(true)
            .starts_collapsed(context.collapsed.contains(&section.id))
            .row_count(false),
        ]
    } else {
        section
            .groups
            .iter()
            .map(|group| card(section, group, context, &row))
            .collect()
    }
}

fn card(
    section: &EditorInspectorSection,
    group: &EditorInspectorFieldGroup,
    context: &InspectorScriptSectionContext<'_>,
    row: &impl Fn(&EditorInspectorField, &str) -> PropertyGridRow,
) -> PropertyGridSection {
    let mut rows = Vec::new();
    let document = group.source_identifier.as_deref().and_then(|identifier| {
        context.documents.iter().find(|document| {
            document.file.identifier == identifier
                || document
                    .file
                    .legacy_identifiers
                    .iter()
                    .any(|value| value == identifier)
        })
    });
    let path = document.and_then(|document| {
        context
            .app
            .workstation
            .document_path_for(&document.file.url)
    });
    let open: Option<Rc<dyn Fn()>> = path.map(|path| {
        let app = context.app.clone();
        Rc::new(move || app.open_document(&path)) as Rc<dyn Fn()>
    });
    if let Some(identifier) = &group.source_identifier {
        let file = document
            .and_then(|document| document.file.url.file_name())
            .and_then(|name| name.to_str())
            .unwrap_or(identifier);
        rows.push(PropertyGridRow::new(
            "source",
            localized("Source"),
            source_reference(file, open.clone())
                .debug_name(&format!("inspector-script-source-{}", group.id)),
        ));
    }
    let mut previous_group = None;
    for id in &group.field_ids {
        let Some(field) = section.fields.iter().find(|field| &field.id == id) else {
            continue;
        };
        if let Some(label) = field
            .group
            .as_deref()
            .filter(|label| Some(*label) != previous_group)
        {
            rows.push(
                PropertyGridRow::new(
                    format!("group-{label}"),
                    "",
                    Text::new(label)
                        .semantic_font(SemanticFontRef::caption())
                        .semantic_foreground(SemanticColorRef::on_surface_muted()),
                )
                .layout(PropertyGridRowLayout::FullWidth)
                .sizing(PropertyGridRowSizing::Intrinsic)
                .row_height(Some(22.0)),
            );
        }
        previous_group = field.group.as_deref();
        if (id.ends_with("-issues") || id.ends_with("-interface"))
            && let EditorInspectorFieldValue::ReadOnly(message) = &field.value
        {
            rows.push(
                PropertyGridRow::new(
                    &field.id,
                    "",
                    notice(message, id.ends_with("-issues")).debug_name(&format!(
                        "inspector-script-message-{}/{}",
                        group.id, field.id
                    )),
                )
                .layout(PropertyGridRowLayout::FullWidth)
                .sizing(PropertyGridRowSizing::Intrinsic),
            );
        } else {
            rows.push(row(field, &group.id));
        }
    }
    let is_on = section
        .fields
        .iter()
        .find(|field| field.id == group.enabled_field_id)
        .and_then(|field| match &field.value {
            EditorInspectorFieldValue::Bool(binding) => Some(binding.clone()),
            _ => None,
        });
    PropertyGridSection::new(&group.id, &group.title, rows)
        .collapsible(true)
        .starts_collapsed(context.collapsed.contains(&group.id))
        .row_count(false)
        .header_leading(Icon::with_semantic(
            ui_icons::file::file_code(),
            13.0,
            SemanticColorRef::accent(),
        ))
        .header_trailing(InspectorScriptHeaderActions {
            group: group.clone(),
            fields: section.fields.clone(),
            document: document.cloned(),
            is_editable: context.editable,
            is_paused: context.paused,
            on_open: open,
            is_on,
        })
}

fn source_reference(file: &str, open: Option<Rc<dyn Fn()>>) -> AnyView {
    let enabled = open.is_some();
    AnyView::new(
        Button::new(
            Row::new(
                VerticalAlignment::Center,
                5.0,
                AnyView::new(TupleView::new(vec![
                    AnyView::new(Icon::with_semantic(
                        ui_icons::file::file_code(),
                        12.0,
                        SemanticColorRef::on_surface_muted(),
                    )),
                    AnyView::new(
                        Text::new(file)
                            .truncating_tail()
                            .semantic_font(SemanticFontRef::caption())
                            .flex(1.0),
                    ),
                    AnyView::new(Icon::with_semantic(
                        ui_icons::navigation::arrow_up_right(),
                        10.0,
                        SemanticColorRef::on_surface_muted(),
                    )),
                ])),
            )
            .frame_height(26.0)
            .padding_edges(8.0, 0.0)
            .semantic_background(SemanticColorRef::surface_sunken())
            .corner_radius(6.0),
            move || {
                if let Some(open) = &open {
                    open();
                }
            },
        )
        .enabled(enabled)
        .button_style(plain())
        .fill_width(),
    )
}

fn notice(message: &str, warning: bool) -> AnyView {
    let color = if warning {
        SemanticColorRef::warning()
    } else {
        SemanticColorRef::on_surface_variant()
    };
    AnyView::new(
        Row::new(
            VerticalAlignment::Top,
            8.0,
            AnyView::new(TupleView::new(vec![
                AnyView::new(Icon::with_semantic(
                    if warning {
                        ui_icons::status::alert_triangle()
                    } else {
                        ui_icons::status::info()
                    },
                    12.0,
                    color.clone(),
                )),
                AnyView::new(
                    Text::new(message)
                        .semantic_font(SemanticFontRef::caption())
                        .semantic_foreground(color)
                        .flex(1.0),
                ),
            ])),
        )
        .padding_edges(10.0, 8.0)
        .fill_width()
        .semantic_background(SemanticColorRef::surface_sunken())
        .corner_radius(8.0),
    )
}

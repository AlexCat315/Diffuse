//! Renders workbench contributions with the editor's native controls.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use cove_ui_compose::core_exports::cove_imaging::BundleImageResource;
use cove_ui_compose::modifiers::layout::{EdgeInsets, FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::fields::select::{Select, SelectOption};
use cove_ui_compose::primitives::controls::{Button, ButtonIconSource, Toggle};
use cove_ui_compose::primitives::feedback::{ProgressView, Spinner};
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::text::{Text, text_buffer::TextBuffer, text_field::TextField};
use cove_ui_compose::scene_core::{Align, Binding, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::styles::buttons::{
    ButtonStyleViewExt, ToggleButtonStyle, destructive, ghost, plain, primary, secondary,
};
use cove_ui_compose::theme::{
    ControlSize, SemanticColorRef, SemanticFontRef, SemanticStyleViewExt,
};
use cove_ui_compose::{
    AnyView, BoxView, LayoutDebugExt, Row, ScrollbarGutter, Spacer, TupleView, VerticalAlignment,
    ViewExt,
};
use diffuse_editor_core::contributions::workbench::view_session::PluginViewSession;
use diffuse_plugin::contract::plugin_json::PluginJSON;
use diffuse_plugin::contribution::workbench::tree::{
    self, Background, ButtonStyle, TextStyle, Tone, UINode, UINodeKind,
};

use crate::panels::shared::editor_panel_components::EditorPanelBadge;
use crate::resources_support::EditorAppResourceBundle;

pub(super) struct PluginNodeRenderer(pub Arc<PluginViewSession>);

impl PluginNodeRenderer {
    pub fn render(&self, node: &UINode) -> AnyView {
        let mut view = self.content(&node.kind);
        if let Some(flex) = node.flex {
            view = AnyView::new(view.flex(flex as f32).frame_min_width(0.0));
        }
        if let Some(width) = node.width {
            let width = width as f32;
            view = AnyView::new(view.frame_width(width).flex_with(0.0, 0.0, Some(width)));
        }
        if node.fill_width == Some(true) {
            view = AnyView::new(view.fill_width());
        }
        if let Some(max_width) = node.max_width {
            view = AnyView::new(view.frame(None, None, None, None, Some(max_width as f32), None));
        }
        if let Some(min_height) = node.min_height {
            view = AnyView::new(view.frame(None, None, None, Some(min_height as f32), None, None));
        }
        if let Some(background) = node.background {
            let color = match background {
                Background::Canvas => SemanticColorRef::background(),
                Background::Surface => SemanticColorRef::surface(),
                Background::Raised => SemanticColorRef::surface_raised(),
            };
            view = AnyView::new(view.semantic_background(color));
        }
        if let Some(radius) = node.corner_radius {
            view = AnyView::new(view.corner_radius(radius as f32));
        }
        if let Some(key) = &node.key {
            view = AnyView::new(view.id(key.clone()));
        }
        view
    }

    fn content(&self, kind: &UINodeKind) -> AnyView {
        match kind {
            UINodeKind::Column(stack) => self.stack(stack, FlexDirection::Column),
            UINodeKind::Row(stack) => self.stack(stack, FlexDirection::Row),
            UINodeKind::Scroll(child) => AnyView::new(
                ScrollView::vertical(self.render(child).fill_width().frame_min_width(0.0))
                    .scrollbar_gutter(ScrollbarGutter::Stable)
                    .flex(1.0)
                    .frame(None, None, Some(0.0), Some(0.0), None, None),
            ),
            UINodeKind::Section { title, children } => {
                let title = title.iter().map(|title| {
                    AnyView::new(
                        Text::new(title.to_uppercase())
                            .line_limit(Some(1))
                            .semantic_font(SemanticFontRef::caption())
                            .semantic_foreground(SemanticColorRef::on_surface_muted()),
                    )
                });
                let children = title.chain(children.iter().map(|child| self.render(child)));
                AnyView::new(column(4.0, children.collect()).padding_edges(0.0, 4.0))
            }
            UINodeKind::Spacer => AnyView::new(Spacer::default()),
            UINodeKind::Text(text) => AnyView::new(
                Text::new(&text.text)
                    .semantic_font(font(text.style))
                    .semantic_foreground(color(text.tone))
                    .frame_min_width(0.0),
            ),
            UINodeKind::Badge { text, tone } => {
                AnyView::new(EditorPanelBadge::new(text, color(*tone)))
            }
            UINodeKind::Icon { name, tone } => {
                AnyView::new(Icon::with_semantic(icon(name), 12.0, color(*tone)))
            }
            UINodeKind::Progress(Some(percent)) => {
                AnyView::new(ProgressView::new(Some(*percent as f64 / 100.0)).frame_min_width(0.0))
            }
            UINodeKind::Progress(None) => AnyView::new(Spinner::new().size(12.0)),
            UINodeKind::Button(button) => self.button(button),
            UINodeKind::TextField(field) => self.text_field(field),
            UINodeKind::Toggle(toggle) => self.toggle(toggle),
            UINodeKind::Select(select) => self.select(select),
            UINodeKind::Disclosure(disclosure) => self.disclosure(disclosure),
            UINodeKind::Table(table) => self.table(table),
        }
    }

    fn stack(&self, stack: &tree::Stack, direction: FlexDirection) -> AnyView {
        let align = match stack.align {
            tree::Align::Start => Align::FlexStart,
            tree::Align::Center => Align::Center,
            tree::Align::End => Align::FlexEnd,
            tree::Align::Stretch => Align::Stretch,
        };
        let children = stack
            .children
            .iter()
            .map(|child| self.render(child))
            .collect();
        AnyView::new(
            BoxView::new(
                direction,
                align,
                Justify::FlexStart,
                Wrap::NoWrap,
                stack.spacing as f32,
                AnyView::new(TupleView::new(children)),
            )
            .padding(stack.padding as f32)
            .frame_min_width(0.0),
        )
    }

    fn button(&self, button: &tree::Button) -> AnyView {
        let action = self.action(&button.action, button.arguments.clone());
        let debug_name = format!("plugin-button-{}", button.action);
        let resource = button.icon.as_deref().map(icon);
        let Some(title) = &button.title else {
            return AnyView::new(
                Button::icon(
                    ButtonIconSource::resource(
                        resource.unwrap_or_else(ui_icons::action::more_horizontal),
                    ),
                    12.0,
                    action,
                )
                .enabled(!button.disabled)
                .button_style(ToggleButtonStyle::new(0.0, 24.0))
                .debug_name(&debug_name),
            );
        };
        let mut children = Vec::with_capacity(3);
        if button.align == tree::Align::End {
            children.push(AnyView::new(Spacer::default()));
        }
        if let Some(resource) = resource {
            children.push(AnyView::new(Icon::with_semantic(
                resource,
                12.0,
                SemanticColorRef::on_surface(),
            )));
        }
        children.push(AnyView::new(Text::new(title).line_limit(Some(1))));
        if button.align == tree::Align::Start {
            children.push(AnyView::new(Spacer::default()));
        }
        let button_view = Button::new(row(6.0, children), action).enabled(!button.disabled);
        let styled = match button.style {
            ButtonStyle::Primary => AnyView::new(button_view.button_style(primary())),
            ButtonStyle::Secondary => AnyView::new(button_view.button_style(secondary())),
            ButtonStyle::Ghost => AnyView::new(button_view.button_style(ghost())),
            ButtonStyle::Danger => AnyView::new(button_view.button_style(destructive())),
        };
        cove_ui_compose::theme::control_size_environment(
            styled.debug_name(&debug_name),
            ControlSize::Small,
        )
    }

    fn text_field(&self, field: &tree::TextField) -> AnyView {
        let read = self.0.clone();
        let write = self.0.clone();
        let id = field.id.clone();
        let write_id = id.clone();
        let change = field.change.clone();
        let binding = Binding::new(
            move || {
                TextBuffer::new(
                    read.value(&id)
                        .as_ref()
                        .and_then(PluginJSON::string_value)
                        .unwrap_or_default(),
                )
            },
            move |text: TextBuffer| {
                write.set_value(
                    PluginJSON::String(text.string_value()),
                    &write_id,
                    change.as_deref(),
                )
            },
        );
        let mut editor = TextField::new(field.placeholder.as_deref().unwrap_or_default(), binding);
        editor.behavior.secure = field.secure;
        if field.multiline {
            editor = editor.multiline();
            editor.layout.max_visible_lines = 6;
        }
        if let Some(submit) = &field.submit {
            let session = self.0.clone();
            let action = submit.clone();
            let id = field.id.clone();
            editor.events.on_submit = Some(Rc::new(move || {
                session.send(&action, None, session.value(&id))
            }));
        }
        AnyView::new(
            editor
                .frame_min_width(0.0)
                .debug_name(&format!("plugin-field-{}", field.id)),
        )
    }

    fn toggle(&self, toggle: &tree::Toggle) -> AnyView {
        let read = self.0.clone();
        let id = toggle.id.clone();
        let fallback = toggle.value;
        let binding = Binding::new(
            move || {
                read.value(&id)
                    .as_ref()
                    .and_then(PluginJSON::bool_value)
                    .unwrap_or(fallback)
            },
            self.selection_action(toggle.id.clone(), toggle.action.clone(), PluginJSON::Bool),
        );
        let control = match &toggle.label {
            Some(label) => Toggle::labeled(label, binding),
            None => Toggle::new(binding),
        };
        AnyView::new(control.debug_name(&format!("plugin-toggle-{}", toggle.id)))
    }

    fn select(&self, select: &tree::Select) -> AnyView {
        let read = self.0.clone();
        let id = select.id.clone();
        let fallback = select.value.clone();
        let binding = Binding::new(
            move || {
                read.value(&id)
                    .as_ref()
                    .and_then(PluginJSON::string_value)
                    .unwrap_or(&fallback)
                    .to_owned()
            },
            self.selection_action(select.id.clone(), select.action.clone(), PluginJSON::String),
        );
        let options = select
            .options
            .iter()
            .map(|option| SelectOption::new(option.value.clone(), &option.label, true))
            .collect();
        AnyView::new(
            Select::new(binding, options)
                .width(200.0)
                .frame_width(200.0)
                .debug_name(&format!("plugin-select-{}", select.id)),
        )
    }

    fn disclosure(&self, disclosure: &tree::Disclosure) -> AnyView {
        let label = row(
            6.0,
            vec![
                AnyView::new(Icon::with_semantic(
                    if disclosure.expanded {
                        ui_icons::navigation::chevron_down()
                    } else {
                        ui_icons::navigation::chevron_right()
                    },
                    9.0,
                    SemanticColorRef::on_surface_muted(),
                )),
                AnyView::new(
                    Text::new(&disclosure.title)
                        .line_limit(Some(1))
                        .semantic_font(SemanticFontRef::label()),
                ),
                AnyView::new(Spacer::default()),
            ],
        )
        .fill_width()
        .frame_height(24.0);
        let button = Button::new(
            label,
            self.action(&disclosure.action, disclosure.arguments.clone()),
        )
        .button_style(plain())
        .fill_width()
        .debug_name(&format!("plugin-disclosure-{}", disclosure.action));
        let mut children = vec![AnyView::new(button)];
        if disclosure.expanded {
            children.push(AnyView::new(
                column(
                    2.0,
                    disclosure
                        .children
                        .iter()
                        .map(|child| self.render(child))
                        .collect(),
                )
                .padding_insets(EdgeInsets {
                    leading: 15.0,
                    ..EdgeInsets::default()
                })
                .fill_width(),
            ));
        }
        AnyView::new(column(2.0, children))
    }

    fn table(&self, table: &tree::Table) -> AnyView {
        let mut rows = vec![table_cells(&table.columns, true)];
        rows.extend(table.rows.iter().map(|item| {
            let cells = table_cells(&item.cells, false);
            if let Some(action) = &item.action {
                AnyView::new(
                    Button::new(cells, self.action(action, item.arguments.clone()))
                        .button_style(plain())
                        .fill_width()
                        .debug_name("plugin-row"),
                )
            } else {
                AnyView::new(cells.debug_name("plugin-row"))
            }
        }));
        AnyView::new(column(0.0, rows))
    }

    fn action(&self, action: &str, arguments: Option<PluginJSON>) -> impl Fn() + use<> {
        let session = self.0.clone();
        let action = action.to_owned();
        move || session.send(&action, arguments.clone(), None)
    }

    fn selection_action<T>(
        &self,
        id: String,
        action: Option<String>,
        value_json: fn(T) -> PluginJSON,
    ) -> impl Fn(T) + use<T> {
        let session = self.0.clone();
        move |value| {
            let value = value_json(value);
            session.set_value(value.clone(), &id, None);
            if let Some(action) = &action {
                session.send(action, None, Some(value));
            }
        }
    }
}

fn column(spacing: f32, children: Vec<AnyView>) -> AnyView {
    AnyView::new(
        BoxView::new(
            FlexDirection::Column,
            Align::Stretch,
            Justify::FlexStart,
            Wrap::NoWrap,
            spacing,
            AnyView::new(TupleView::new(children)),
        )
        .frame_min_width(0.0),
    )
}

fn row(spacing: f32, children: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(children)),
    )
}

fn table_cells(values: &[String], header: bool) -> AnyView {
    let (font, color) = if header {
        (
            SemanticFontRef::caption(),
            SemanticColorRef::on_surface_muted(),
        )
    } else {
        (SemanticFontRef::body(), SemanticColorRef::on_surface())
    };
    let children = values
        .iter()
        .map(|value| {
            AnyView::new(
                Text::new(value)
                    .truncating_tail()
                    .line_limit(Some(1))
                    .semantic_font(font.clone())
                    .semantic_foreground(color.clone())
                    .flex_with(1.0, 1.0, Some(0.0))
                    .frame_min_width(0.0),
            )
        })
        .collect();
    AnyView::new(
        row(8.0, children)
            .padding_edges(8.0, 0.0)
            .fill_width()
            .frame_height(24.0)
            .frame_min_width(0.0),
    )
}

fn font(style: TextStyle) -> SemanticFontRef {
    match style {
        TextStyle::Body => SemanticFontRef::body(),
        TextStyle::Caption => SemanticFontRef::caption(),
        TextStyle::Label => SemanticFontRef::label(),
        TextStyle::Strong => SemanticFontRef::body_strong(),
        TextStyle::Mono => SemanticFontRef::mono(),
        TextStyle::Title => SemanticFontRef::title(),
    }
}

fn color(tone: Tone) -> SemanticColorRef {
    match tone {
        Tone::Normal => SemanticColorRef::on_surface(),
        Tone::Muted => SemanticColorRef::on_surface_muted(),
        Tone::Accent => SemanticColorRef::accent(),
        Tone::Success => SemanticColorRef::success(),
        Tone::Warning => SemanticColorRef::warning(),
        Tone::Danger => SemanticColorRef::error(),
    }
}

fn icon(name: &str) -> BundleImageResource {
    EditorAppResourceBundle::bundle_if_available().map_or_else(
        ui_icons::action::more_horizontal,
        |bundle| {
            BundleImageResource::svg(
                name,
                bundle.root().to_path_buf(),
                Some(PathBuf::from("ToolbarIcons")),
            )
        },
    )
}

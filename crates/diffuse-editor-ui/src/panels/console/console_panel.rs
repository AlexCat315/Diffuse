//! Searchable editor logs from `Editor/Sources/EditorUI/Panels/Console/ConsolePanel.swift`.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use cove_ui::hosts::desktop::application::composition::AppDisplayHandleHolder;
use cove_ui_compose::adaptive::ContainerSizeReader;
use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::{Button, ButtonIconSource};
use cove_ui_compose::primitives::feedback::StatusTone;
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::{
    Menu, MenuEntry, MenuItem, Popover, PopoverOverflow, PopoverPlacement, PopoverSurface,
    PopoverTriggerDescription,
};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::scene_core::{ClipboardHolder, LayoutNode, Node, Point};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost, plain};
use cove_ui_compose::theme::tokens::{ControlSize, ControlSizeViewExt};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, Column, DynamicField, EmptyView, HorizontalAlignment, LayoutDebugExt, PrimitiveView,
    Row, Scope, ScrollbarGutter, State, TupleView, VerticalAlignment, View, ViewExt,
    impl_primitive_view,
};
use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::editor_state::{EditorConsoleEntry, EditorConsoleSeverity};
use diffuse_editor_core::state::editor_store::EditorStore;
use diffuse_editor_core::state::workspace::editor_workbench_state::EditorIssueTarget;

use crate::localization::localized;
use crate::panels::shared::editor_panel_components::{EditorPanelEmptyState, EditorPanelSearchBar};
use crate::shell::appearance::EditorChromeButtonStyle;

type IssueNavigation = Rc<dyn Fn(&EditorIssueTarget)>;
type Notify = Rc<dyn Fn(String, StatusTone)>;

#[derive(Clone)]
pub struct ConsolePanel {
    store: Rc<EditorStore>,
    on_navigate: Option<IssueNavigation>,
    output_selector: Option<AnyView>,
    notify: Notify,
    search: State<TextBuffer>,
    severities: State<HashSet<EditorConsoleSeverity>>,
    selection: State<Option<u64>>,
    follows_latest: State<bool>,
    actions_presented: State<bool>,
}

impl ConsolePanel {
    pub fn new(
        store: Rc<EditorStore>,
        on_navigate: Option<IssueNavigation>,
        output_selector: Option<AnyView>,
        notify: Notify,
    ) -> Self {
        Self {
            store,
            on_navigate,
            output_selector,
            notify,
            search: State::new(TextBuffer::default()),
            severities: State::new(EditorConsoleSeverity::ALL.into_iter().collect()),
            selection: State::new(None),
            follows_latest: State::new(true),
            actions_presented: State::new(false),
        }
    }

    fn toggle_severity(&self, severity: EditorConsoleSeverity) {
        let mut severities = self.severities.get();
        if !severities.remove(&severity) {
            severities.insert(severity);
        }
        self.severities.set(severities);
        self.selection.set(None);
    }

    fn toggle_follow(&self) {
        self.follows_latest.set(!self.follows_latest.get());
    }

    fn clear(&self) {
        self.store.dispatch(EditorAction::ClearConsole);
        self.selection.set(None);
    }

    fn copy(&self, entries: &[EditorConsoleEntry]) {
        // The desktop host installs its clipboard writer with the display.
        if AppDisplayHandleHolder::current().is_none() {
            (self.notify)(localized("Clipboard is unavailable"), StatusTone::Warning);
            return;
        }
        ClipboardHolder::write(&ConsoleEntryExport::formatted(entries));
        let message = localized("Copied %lld messages").replace("%lld", &entries.len().to_string());
        (self.notify)(message, StatusTone::Success);
    }

    fn action_items(
        &self,
        entries: &[EditorConsoleEntry],
        visible: &[EditorConsoleEntry],
        width: f32,
    ) -> AnyView {
        let follows_latest = self.follows_latest.get();
        let follow_title = localized(if follows_latest {
            "Pause following new messages"
        } else {
            "Follow newest message"
        });
        let selected = self
            .selection
            .get()
            .and_then(|id| visible.iter().find(|entry| entry.id == id));
        let to_copy = selected
            .map(|entry| vec![entry.clone()])
            .unwrap_or_else(|| visible.to_vec());
        let mut counts = HashMap::new();
        for entry in entries {
            *counts.entry(entry.severity).or_insert(0usize) += 1;
        }
        let controls =
            EditorConsoleSeverity::ALL
                .into_iter()
                .enumerate()
                .map(|(index, severity)| {
                    let label = severity_title(severity);
                    let count = counts.get(&severity).copied().unwrap_or(0);
                    let selected = self.severities.get().contains(&severity);
                    (index as u64, severity, label, count, selected)
                });
        if width < 600.0 {
            let mut items: Vec<_> = controls
                .map(|(index, severity, title, count, selected)| {
                    let panel = self.clone();
                    MenuEntry::Item(
                        MenuItem::new(index, format!("{title} {count}"), move || {
                            panel.toggle_severity(severity)
                        })
                        .selected(selected),
                    )
                })
                .collect();
            items.push(MenuEntry::separator(3));
            items.push(MenuEntry::Item(
                MenuItem::new(4, follow_title, {
                    let panel = self.clone();
                    move || panel.toggle_follow()
                })
                .selected(follows_latest),
            ));
            let can_copy = !to_copy.is_empty();
            items.push(MenuEntry::Item(
                MenuItem::new(5, localized("Copy visible messages"), {
                    let panel = self.clone();
                    move || panel.copy(&to_copy)
                })
                .enabled(can_copy),
            ));
            items.push(MenuEntry::Item(
                MenuItem::new(6, localized("Clear"), {
                    let panel = self.clone();
                    move || panel.clear()
                })
                .enabled(!entries.is_empty()),
            ));
            let menu = Menu::new(items).width(220.0).on_dismiss({
                let presented = self.actions_presented.clone();
                move || presented.set(false)
            });
            return AnyView::new(
                Popover::new(
                    Icon::with_semantic(
                        ui_icons::action::more_horizontal(),
                        14.0,
                        SemanticColorRef::on_surface_variant(),
                    )
                    .frame_size(26.0, 26.0),
                    menu,
                )
                .trigger_description(PopoverTriggerDescription {
                    label: localized("Console"),
                    value: String::new(),
                    help: None,
                })
                .is_presented(self.actions_presented.binding())
                .width(220.0)
                .placement(PopoverPlacement::BottomTrailing)
                .surface(PopoverSurface::Content)
                .overflow(PopoverOverflow::Flip)
                .debug_name("editor-console-actions"),
            );
        }
        let mut items: Vec<_> = controls
            .map(|(_, severity, title, count, selected)| {
                let swatch = EmptyView
                    .frame_size(5.0, 5.0)
                    .semantic_background(severity_color(severity))
                    .corner_radius(3.0);
                let label = Text::new(format!("{title} {count}"))
                    .line_limit(Some(1))
                    .semantic_font(SemanticFontRef::caption());
                let panel = self.clone();
                AnyView::new(
                    Button::new(
                        Row::new(
                            VerticalAlignment::Center,
                            4.0,
                            AnyView::new(TupleView::new(vec![
                                AnyView::new(swatch),
                                AnyView::new(label),
                            ])),
                        ),
                        move || panel.toggle_severity(severity),
                    )
                    .selected(selected)
                    .tooltip(localized("Toggle %@ messages").replace("%@", &title))
                    .button_style(EditorChromeButtonStyle::new(22.0)),
                )
            })
            .collect();
        items.push(AnyView::new(
            Button::icon(
                ButtonIconSource::resource(ui_icons::navigation::arrow_down()),
                12.0,
                {
                    let panel = self.clone();
                    move || panel.toggle_follow()
                },
            )
            .selected(follows_latest)
            .tooltip(follow_title)
            .button_style(EditorChromeButtonStyle::new(22.0)),
        ));
        let can_copy = !to_copy.is_empty();
        items.push(AnyView::new(
            Button::icon(
                ButtonIconSource::resource(ui_icons::action::copy()),
                12.0,
                {
                    let panel = self.clone();
                    move || panel.copy(&to_copy)
                },
            )
            .enabled(can_copy)
            .tooltip(localized("Copy visible messages"))
            .button_style(EditorChromeButtonStyle::new(22.0)),
        ));
        items.push(AnyView::new(
            Button::icon(
                ButtonIconSource::resource(ui_icons::action::trash()),
                12.0,
                {
                    let panel = self.clone();
                    move || panel.clear()
                },
            )
            .enabled(!entries.is_empty())
            .tooltip(localized("Clear"))
            .button_style(EditorChromeButtonStyle::new(22.0)),
        ));
        AnyView::new(TupleView::new(items))
    }

    fn entry_row(&self, entry: &EditorConsoleEntry) -> AnyView {
        let is_selected = self.selection.get() == Some(entry.id);
        let color = severity_color(entry.severity);
        let prefix = match entry.severity {
            EditorConsoleSeverity::Info => "INFO",
            EditorConsoleSeverity::Warning => "WARN",
            EditorConsoleSeverity::Error => "ERR",
        };
        let heading = AnyView::new(
            Text::new(prefix)
                .semantic_font(SemanticFontRef::caption())
                .semantic_foreground(color.clone())
                .frame_width(44.0),
        );
        let mut content = vec![AnyView::new(
            Text::new(localized(&entry.message))
                .line_limit((!is_selected).then_some(1))
                .semantic_font(SemanticFontRef::caption())
                .semantic_foreground(color),
        )];
        if is_selected
            && let Some(detail) = entry.detail.as_ref().filter(|detail| !detail.is_empty())
        {
            content.push(AnyView::new(
                Text::new(detail.clone())
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::on_surface_muted()),
            ));
        }
        let content = Column::new(
            HorizontalAlignment::Leading,
            2.0,
            AnyView::new(TupleView::new(content)),
        )
        .flex(1.0);
        let background = if is_selected {
            SemanticColorRef::accent().opacity(0.12)
        } else if entry.severity == EditorConsoleSeverity::Error {
            SemanticColorRef::error().opacity(0.08)
        } else {
            SemanticColorRef::clear()
        };
        let cell = Row::new(
            VerticalAlignment::Top,
            8.0,
            AnyView::new(TupleView::new(vec![heading, AnyView::new(content)])),
        )
        .padding_edges(4.0, 3.0)
        .semantic_background(background)
        .corner_radius(3.0)
        .semantic_border(
            if is_selected {
                SemanticColorRef::accent()
            } else {
                SemanticColorRef::clear()
            },
            1.0,
        );
        let selection = self.selection.clone();
        let id = entry.id;
        let mut rows = vec![AnyView::new(
            Button::new(cell, move || selection.set(Some(id))).button_style(plain()),
        )];
        if is_selected && let Some(next_step) = &entry.next_step {
            rows.push(AnyView::new(
                Text::new(localized(next_step))
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::warning())
                    .padding_edges(4.0, 3.0),
            ));
        }
        if let (Some(target), Some(navigate)) = (entry.target.clone(), self.on_navigate.clone()) {
            rows.push(AnyView::new(
                Button::title(localized("Go to source"), move || navigate(&target))
                    .button_style(ghost())
                    .control_size(ControlSize::Small),
            ));
        }
        AnyView::new(
            Column::new(
                HorizontalAlignment::Leading,
                2.0,
                AnyView::new(TupleView::new(rows)),
            )
            .id(id),
        )
    }
}

impl View for ConsolePanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        let entries = self.store.console_entries();
        let query = self.search.get().string_value();
        let visible = ConsoleEntryFilter::filter(&entries, &self.severities.get(), &query);
        let content = if entries.is_empty() {
            AnyView::new(
                EditorPanelEmptyState::new(
                    localized("No console messages"),
                    Some(localized(
                        "Runtime, import, build, and editor diagnostics appear here.",
                    )),
                )
                .flex(1.0),
            )
        } else if visible.is_empty() {
            let query = query.trim();
            let detail = if query.is_empty() {
                localized("Enable a severity filter to show messages.")
            } else {
                format!("\"{query}\"")
            };
            AnyView::new(
                EditorPanelEmptyState::new(localized("No matching console messages"), Some(detail))
                    .flex(1.0),
            )
        } else {
            let mut rows: Vec<_> = visible
                .iter()
                .skip(visible.len().saturating_sub(200))
                .map(|entry| self.entry_row(entry))
                .collect();
            rows.push(AnyView::new(ConsoleTailAnchor {
                entry_id: visible.last().map(|entry| entry.id),
                follows_latest: self.follows_latest.get(),
            }));
            AnyView::new(
                ScrollView::vertical(
                    Column::new(
                        HorizontalAlignment::Leading,
                        1.0,
                        AnyView::new(TupleView::new(rows)),
                    )
                    .padding_edges(10.0, 6.0),
                )
                .scrollbar_gutter(ScrollbarGutter::Stable)
                .flex_with(1.0, 1.0, None),
            )
        };
        let panel = self.clone();
        let toolbar = ContainerSizeReader::new(move |size| {
            EditorPanelSearchBar::with_actions(
                localized("Search Console"),
                panel.search.binding(),
                (size.width >= 600.0).then(|| format!("{} / {}", visible.len(), entries.len())),
                None,
                None,
                panel.output_selector.clone(),
                panel.action_items(&entries, &visible, size.width),
            )
        })
        .frame_height(32.0);
        AnyView::new(
            Column::new(
                HorizontalAlignment::Leading,
                0.0,
                AnyView::new(TupleView::new(vec![AnyView::new(toolbar), content])),
            )
            .frame(None, None, None, Some(140.0), None, None),
        )
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![
            DynamicField::state("search", &self.search),
            DynamicField::state("severities", &self.severities),
            DynamicField::state("selection", &self.selection),
            DynamicField::state("follows_latest", &self.follows_latest),
            DynamicField::state("actions_presented", &self.actions_presented),
        ]
    }
}

pub struct ConsoleEntryFilter;

impl ConsoleEntryFilter {
    pub fn filter(
        entries: &[EditorConsoleEntry],
        severities: &HashSet<EditorConsoleSeverity>,
        query: &str,
    ) -> Vec<EditorConsoleEntry> {
        let needle = query.trim().to_lowercase();
        entries
            .iter()
            .filter(|entry| {
                severities.contains(&entry.severity)
                    && (needle.is_empty()
                        || entry.message.to_lowercase().contains(&needle)
                        || entry
                            .detail
                            .as_ref()
                            .is_some_and(|detail| detail.to_lowercase().contains(&needle)))
            })
            .cloned()
            .collect()
    }
}

pub struct ConsoleEntryExport;

impl ConsoleEntryExport {
    pub fn formatted(entries: &[EditorConsoleEntry]) -> String {
        entries
            .iter()
            .map(|entry| {
                let severity = match entry.severity {
                    EditorConsoleSeverity::Info => "INFO",
                    EditorConsoleSeverity::Warning => "WARNING",
                    EditorConsoleSeverity::Error => "ERROR",
                };
                let mut text = format!("[{severity}] {}", entry.message);
                if let Some(detail) = entry
                    .detail
                    .as_deref()
                    .map(str::trim)
                    .filter(|detail| !detail.is_empty())
                {
                    text.push('\n');
                    text.push_str(detail);
                }
                text
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}

fn severity_title(severity: EditorConsoleSeverity) -> String {
    localized(match severity {
        EditorConsoleSeverity::Info => "Info",
        EditorConsoleSeverity::Warning => "Warnings",
        EditorConsoleSeverity::Error => "Errors",
    })
}

pub(super) fn severity_color(severity: EditorConsoleSeverity) -> SemanticColorRef {
    match severity {
        EditorConsoleSeverity::Info => SemanticColorRef::on_surface_muted(),
        EditorConsoleSeverity::Warning => SemanticColorRef::warning(),
        EditorConsoleSeverity::Error => SemanticColorRef::error(),
    }
}

pub struct ConsoleScrollGeometry;

impl ConsoleScrollGeometry {
    pub fn bottom_offset(current_offset: f32, anchor_max_y: f32, viewport_max_y: f32) -> f32 {
        current_offset + (anchor_max_y - viewport_max_y).max(0.0)
    }
}

struct ConsoleTailAnchor {
    entry_id: Option<u64>,
    follows_latest: bool,
}

impl PrimitiveView for ConsoleTailAnchor {
    fn make_node(&self) -> Node {
        let node = Node::new();
        node.set_is_hit_testable(false);
        node
    }

    fn update_node(&self, node: &Node) {
        const ENTRY_ID: &str = "console.tail.entryID";
        const FOLLOW: &str = "console.tail.followsLatest";
        let old = node.attachment::<Option<u64>>(ENTRY_ID).flatten();
        let was_following = node.attachment::<bool>(FOLLOW).unwrap_or_default();
        let scroll = self.follows_latest && (old != self.entry_id || !was_following);
        if self.follows_latest && !was_following && old == self.entry_id {
            Self::scroll_to_bottom(node);
        }
        node.set_attachment(ENTRY_ID, self.entry_id);
        node.set_attachment(FOLLOW, self.follows_latest);
        node.set_layout_did_update(
            scroll.then(|| Rc::new(Self::scroll_to_bottom) as Rc<dyn Fn(&Node)>),
        );
    }

    fn make_layout_node(&self) -> Option<LayoutNode> {
        let layout = LayoutNode::new();
        layout.set_width(Some(1.0));
        layout.set_height(Some(1.0));
        Some(layout)
    }
}

impl_primitive_view!(ConsoleTailAnchor);

impl ConsoleTailAnchor {
    fn scroll_to_bottom(anchor: &Node) {
        let mut parent = anchor.parent();
        while let Some(node) = parent {
            if node.clips_to_bounds() {
                let offset = node.content_offset();
                let y = ConsoleScrollGeometry::bottom_offset(
                    offset.y,
                    anchor.absolute_frame().max_y(),
                    node.absolute_frame().max_y(),
                );
                if y != offset.y {
                    node.set_content_offset(Point::new(offset.x, y));
                }
                return;
            }
            parent = node.parent();
        }
    }
}

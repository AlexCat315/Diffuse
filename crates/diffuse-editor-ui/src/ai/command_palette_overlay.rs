//! Local commands, resources, and workspace symbols from the command palette.

use std::cell::RefCell;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cove_ui_compose::adaptive::SurfaceReader;
use cove_ui_compose::animation::{AnimatedVisibility, Transition, TransitionEdge};
use cove_ui_compose::modifiers::layout::{FlexExt, FrameDimension, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::primitives::text::text_field::text_field::TextFieldEvents;
use cove_ui_compose::primitives::text::{Text, text_field::TextField};
use cove_ui_compose::scene_core::{Align, Binding, FlexDirection, Justify, Point, Wrap};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, EmptyView, LayoutDebugExt, Row, Scancode, Scope, ScrollbarGutter, State,
    TupleView, VerticalAlignment, View, ViewExt,
};
use diffuse_editor_core::assets::asset_catalog::EditorAssetCatalog;
use diffuse_editor_core::scripting::rust_analyzer::language::assistance::ScriptWorkspaceSymbol;
use diffuse_editor_core::scripting::rust_analyzer::language::editing::file_url_path;
use diffuse_editor_core::scripting::rust_analyzer::language::script_language_models::{
    ScriptDefinitionLocation, ScriptLanguageServiceState,
};
use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::workspace::editor_workbench_state::EditorIssueTarget;

use crate::ai::surface::EditorStudioView;
use crate::commands::command::{EditorCommand, EditorPaletteScope};
use crate::commands::dispatcher::EditorCommandDispatcher;
use crate::localization::localized;
use crate::panels::hierarchy::hierarchy_panel_model::HierarchyPanelModel;
use crate::panels::shared::editor_panel_components::EditorPanelIconButton;
use crate::projects::editor_launch_context::{EditorLaunchBundle, EditorLaunchContext};
use crate::root::chrome::modal_barrier::ModalBarrier;
use crate::shell::focus::{EditorFocusChip, EditorWorkFocus};

use super::editor_command_search::{commands, score};

const ROW_HEIGHT: f32 = 44.0;

#[derive(Default)]
pub(crate) struct EditorRecentCommands(RefCell<Vec<String>>);

impl EditorRecentCommands {
    fn record(&self, id: &str) {
        let mut ids = self.0.borrow_mut();
        ids.retain(|other| other != id);
        ids.insert(0, id.to_owned());
        ids.truncate(5);
    }
}

#[derive(Clone)]
pub(crate) struct CommandPaletteOverlay {
    context: Rc<EditorLaunchContext>,
    bundle: Rc<EditorLaunchBundle>,
    results_height: f32,
}

#[derive(Clone)]
enum Target {
    Command(EditorCommand),
    File(String),
    Resource(EditorIssueTarget),
    Entity(u64),
    Symbol(ScriptDefinitionLocation),
    Assistant(Option<String>),
}

#[derive(Clone)]
struct SearchResult {
    id: String,
    title: String,
    detail: String,
    shortcut: Option<String>,
    searchable: String,
    enabled: bool,
    target: Target,
}

impl SearchResult {
    fn resource(
        id: String,
        title: String,
        detail: String,
        searchable: String,
        target: Target,
    ) -> Self {
        Self {
            id,
            title,
            detail,
            searchable,
            shortcut: None,
            enabled: true,
            target,
        }
    }
}

struct SymbolSearch {
    serial: Arc<AtomicU64>,
    results: State<Option<(String, Vec<ScriptWorkspaceSymbol>)>>,
}

impl SymbolSearch {
    fn new() -> Self {
        Self {
            serial: Arc::default(),
            results: State::new(None),
        }
    }

    fn search(
        &self,
        app: &diffuse_editor_core::application::editor_application::EditorApplication,
        raw: &str,
    ) {
        let serial = self.serial.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        self.results.set(None);
        let (scope, query) = search_query(raw);
        if matches!(
            scope,
            EditorPaletteScope::Commands | EditorPaletteScope::Entities
        ) || query.chars().count() < 2
            || app.workstation.scripts.snapshot().language_service_state
                != ScriptLanguageServiceState::Ready
        {
            return;
        }
        let query = query.to_owned();
        let search = app.workstation.workspace_symbol_query();
        let current = Arc::downgrade(&self.serial);
        let results = self.results.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            if !current
                .upgrade()
                .is_some_and(|value| value.load(Ordering::Acquire) == serial)
            {
                return;
            }
            let symbols = search(&query);
            results.update(|value| {
                if current
                    .upgrade()
                    .is_some_and(|request| request.load(Ordering::Acquire) == serial)
                {
                    *value = Some((query, symbols));
                }
            });
        });
    }
}

impl CommandPaletteOverlay {
    pub fn presentation(
        context: Rc<EditorLaunchContext>,
        bundle: Rc<EditorLaunchBundle>,
    ) -> impl View {
        SurfaceReader::new(move |surface| {
            let height = surface.viewport.height - surface.safe_area.top - surface.safe_area.bottom;
            AnimatedVisibility::new(
                true,
                Transition::opacity().combined(Transition::move_edge(TransitionEdge::Top, 12.0)),
                None,
                true,
                None,
                Self {
                    context: context.clone(),
                    bundle: bundle.clone(),
                    results_height: (height - 168.0).clamp(80.0, 320.0),
                },
            )
            .frame(
                Some(FrameDimension::Percent(100.0)),
                Some(FrameDimension::Percent(100.0)),
                None,
                None,
                None,
                None,
            )
        })
    }

    fn execute(&self, item: &SearchResult) {
        let app = &self.bundle.app;
        if !item.enabled
            || app.store.pending_close_request().is_some()
            || app.store.pending_confirmation_request().is_some()
        {
            return;
        }
        self.dismiss();
        match &item.target {
            Target::Command(command) => {
                self.bundle.recent_commands.record(&item.id);
                EditorCommandDispatcher::from_palette(command.clone(), &self.bundle, &self.context);
            }
            Target::File(path) => app.open_document(path),
            Target::Resource(target) => app.navigate_to_issue(target),
            Target::Entity(id) => app
                .store
                .dispatch(EditorAction::SetSelectedEntity(Some(*id))),
            Target::Symbol(location) => {
                app.open_swift_location(location);
            }
            Target::Assistant(prompt) => {
                self.bundle.studio.show(EditorStudioView::agent());
                if let Some(prompt) = prompt {
                    if app.is_ai_available() {
                        app.submit_natural_language_intent(prompt);
                    } else {
                        EditorCommandDispatcher::from_palette(
                            EditorCommand::OpenSettings,
                            &self.bundle,
                            &self.context,
                        );
                    }
                }
            }
        }
    }

    fn dismiss(&self) {
        self.bundle
            .app
            .store
            .dispatch(EditorAction::SetCommandPaletteVisible(false));
    }

    fn matches(
        &self,
        scope: EditorPaletteScope,
        query: &str,
        files: &[String],
        symbols: &[ScriptWorkspaceSymbol],
    ) -> Vec<SearchResult> {
        let app = &self.bundle.app;
        let recent = self.bundle.recent_commands.0.borrow();
        let mut items = Vec::new();
        if matches!(
            scope,
            EditorPaletteScope::Intent | EditorPaletteScope::Commands
        ) {
            items.extend(
                commands(app)
                    .into_iter()
                    .filter(|entry| EditorCommandDispatcher::is_wired(&entry.command))
                    .map(|entry| SearchResult {
                        searchable: format!("{} {} {}", entry.title, entry.keywords, entry.id),
                        detail: localized(if recent.contains(&entry.id) {
                            "Recently used"
                        } else {
                            "Command"
                        }),
                        shortcut: entry.shortcut.map(|shortcut| shortcut.label()),
                        id: entry.id,
                        title: entry.title,
                        enabled: entry.is_enabled,
                        target: Target::Command(entry.command),
                    }),
            );
        }
        if matches!(
            scope,
            EditorPaletteScope::Intent | EditorPaletteScope::Resources
        ) {
            items.extend(files.iter().map(|path| {
                let (parent, title) = path.rsplit_once('/').unwrap_or(("", path));
                SearchResult::resource(
                    format!("file/{path}"),
                    title.to_owned(),
                    parent.to_owned(),
                    path.clone(),
                    Target::File(path.clone()),
                )
            }));
            items.extend(
                app.workstation
                    .scripts
                    .snapshot()
                    .scripts()
                    .into_iter()
                    .map(|document| {
                        let id = document.file.identifier;
                        let name = document.file.display_name;
                        let path = app.workstation.document_path_for(&document.file.url);
                        SearchResult::resource(
                            format!("script/{id}"),
                            format!("{name}.rs"),
                            path.unwrap_or_default(),
                            format!("{name} {id}"),
                            Target::Resource(EditorIssueTarget::Script {
                                id,
                                line: 0,
                                column: 0,
                            }),
                        )
                    }),
            );
            items.extend(EditorAssetCatalog::entries().into_iter().map(|asset| {
                SearchResult::resource(
                    format!("asset/{}", asset.id),
                    asset.name.clone(),
                    asset.relative_path.clone(),
                    format!(
                        "{} {} {}",
                        asset.name,
                        asset.relative_path,
                        asset.kind.scene_kind_label()
                    ),
                    Target::Resource(EditorIssueTarget::Asset { id: asset.id }),
                )
            }));
            items.extend(symbols.iter().enumerate().map(|(index, symbol)| {
                let path = file_url_path(&symbol.location.document_uri)
                    .and_then(|path| app.workstation.document_path_for(&path));
                let detail = [symbol.container_name.as_deref(), path.as_deref()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(" · ");
                SearchResult {
                    id: format!("symbol/{index}/{}", symbol.name),
                    title: symbol.name.clone(),
                    detail,
                    shortcut: None,
                    searchable: symbol.name.clone(),
                    enabled: true,
                    target: Target::Symbol(symbol.location.clone()),
                }
            }));
        }
        if scope == EditorPaletteScope::Entities {
            items.extend(
                HierarchyPanelModel::all_entity_ids(&app.scene.roots())
                    .into_iter()
                    .filter_map(|id| {
                        let entity = app.scene.entity_summary(Some(id))?;
                        Some(SearchResult::resource(
                            format!("entity/{id}"),
                            entity.name.clone(),
                            entity.kind.clone(),
                            format!("{} {}", entity.name, entity.kind),
                            Target::Entity(id),
                        ))
                    }),
            );
        }

        let mut ranked = items
            .into_iter()
            .filter_map(|item| score(query, &item.searchable).map(|score| (item, score)))
            .collect::<Vec<_>>();
        ranked.sort_by(|(left, a), (right, b)| {
            let position = |id: &str| {
                recent
                    .iter()
                    .position(|recent| recent == id)
                    .unwrap_or(usize::MAX)
            };
            let recency = if query.is_empty() {
                position(&left.id).cmp(&position(&right.id))
            } else {
                std::cmp::Ordering::Equal
            };
            recency
                .then_with(|| b.cmp(a))
                .then_with(|| left.id.cmp(&right.id))
        });
        let mut results: Vec<_> = ranked.into_iter().take(60).map(|(item, _)| item).collect();
        if scope == EditorPaletteScope::Intent && app.is_agent_enabled() {
            let prompt = (!query.is_empty()).then(|| query.to_owned());
            results.insert(
                0,
                SearchResult {
                    id: "agent.intent".into(),
                    title: prompt.as_ref().map_or_else(
                        || localized("Open Assistant"),
                        |text| format!("{} · {text}", localized("Ask Cove")),
                    ),
                    detail: localized(if app.is_ai_available() {
                        "Work with the assistant in this context"
                    } else {
                        "Set an AI provider in Settings to enable."
                    }),
                    shortcut: Some("↵".into()),
                    searchable: String::new(),
                    enabled: true,
                    target: Target::Assistant(prompt),
                },
            );
        }
        results
    }

    fn result_row(&self, item: &SearchResult, selected: bool) -> AnyView {
        let mut details = vec![AnyView::new(
            Text::new(&item.title)
                .line_limit(Some(1))
                .truncating_tail()
                .semantic_font(SemanticFontRef::label()),
        )];
        if !item.detail.is_empty() {
            details.push(AnyView::new(
                Text::new(&item.detail)
                    .line_limit(Some(1))
                    .truncating_tail()
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::on_surface_muted()),
            ));
        }
        let mut contents = vec![AnyView::new(
            column(2.0, details).flex(1.0).frame_min_width(0.0),
        )];
        if let Some(shortcut) = &item.shortcut {
            contents.push(AnyView::new(
                Text::new(shortcut)
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::on_surface_variant())
                    .padding_edges(4.0, 0.0)
                    .corner_radius(3.0),
            ));
        }
        let panel = self.clone();
        let owned = item.clone();
        AnyView::new(
            Button::new(
                row(8.0, contents).padding_edges(10.0, 5.0).fill_width(),
                move || panel.execute(&owned),
            )
            .enabled(item.enabled)
            .selected(selected)
            .button_style(ghost())
            .semantic_background(if selected {
                SemanticColorRef::surface_variant()
            } else {
                SemanticColorRef::clear()
            })
            .corner_radius(5.0)
            .fill_width()
            .frame_height(ROW_HEIGHT)
            .debug_name(&format!("command-palette-result-{}", item.id))
            .id(item.id.clone()),
        )
    }
}

impl View for CommandPaletteOverlay {
    fn body(&self, scope: &Scope) -> AnyView {
        let app = &self.bundle.app;
        let selected = scope.state(|| 0usize);
        let offset = scope.state(|| Point::new(0.0, 0.0));
        let files = scope
            .state(|| Rc::new(app.workstation.documents.files()))
            .get();
        let symbol = scope.state(|| Rc::new(SymbolSearch::new())).get();
        let initial_position = scope
            .state(|| app.store.command_palette_query().character_count())
            .get();
        let raw = app.store.command_palette_query().string_value();
        let (kind, query) = search_query(&raw);
        let returned = symbol.results.binding().get();
        let symbols = returned
            .as_ref()
            .filter(|(current, _)| current == query)
            .map_or(&[][..], |(_, symbols)| symbols.as_slice());
        let matches = Rc::new(self.matches(kind, query, &files, symbols));
        let active = selected.get().min(matches.len().saturating_sub(1));
        let mut input = TextField::new(
            localized("Search (> commands, @ files, # entities)"),
            Binding::new(
                {
                    let app = app.clone();
                    move || app.store.command_palette_query()
                },
                {
                    let app = app.clone();
                    let symbol = symbol.clone();
                    move |query: TextBuffer| {
                        selected.set(0);
                        offset.set(Point::new(0.0, 0.0));
                        symbol.search(&app, &query.string_value());
                        app.store
                            .dispatch(EditorAction::SetCommandPaletteQuery(query));
                    }
                },
            ),
        );
        input.navigation.focus_request_id = Some(1);
        if initial_position > 0 {
            input.navigation.caret_request_id = Some(1);
            input.navigation.caret_request_index = Some(initial_position);
        }
        input.events = TextFieldEvents {
            on_submit: Some(Rc::new({
                let panel = self.clone();
                let matches = matches.clone();
                move || {
                    if let Some(item) =
                        matches.get(selected.get().min(matches.len().saturating_sub(1)))
                    {
                        panel.execute(item);
                    }
                }
            })),
            on_key_down: Some(Rc::new({
                let last = matches.len().saturating_sub(1);
                let height = self.results_height;
                move |event| {
                    let next = match event.scancode {
                        Scancode::ARROW_UP => selected.get().saturating_sub(1),
                        Scancode::ARROW_DOWN => selected.get().saturating_add(1).min(last),
                        _ => return false,
                    };
                    selected.set(next);
                    let y = offset.get().y;
                    let top = 4.0 + next as f32 * (ROW_HEIGHT + 2.0);
                    if top < y {
                        offset.set(Point::new(0.0, top));
                    } else if top + ROW_HEIGHT > y + height {
                        offset.set(Point::new(0.0, top + ROW_HEIGHT - height));
                    }
                    true
                }
            })),
            on_cancel: Some(Rc::new({
                let panel = self.clone();
                move || panel.dismiss()
            })),
            ..TextFieldEvents::default()
        };
        let icon = match kind {
            EditorPaletteScope::Intent => ui_icons::status::sparkles(),
            EditorPaletteScope::Commands => ui_icons::layout::columns_2(),
            EditorPaletteScope::Resources => ui_icons::file::folder(),
            EditorPaletteScope::Entities => ui_icons::editor::box_(),
        };
        let close = EditorPanelIconButton::enabled(ui_icons::action::x(), localized("Close"), {
            let panel = self.clone();
            move || panel.dismiss()
        });
        let mut children = vec![AnyView::new(
            row(
                8.0,
                vec![
                    AnyView::new(Icon::with_semantic(
                        icon,
                        16.0,
                        SemanticColorRef::on_surface_variant(),
                    )),
                    AnyView::new(input.flex(1.0).debug_name("command-palette-search")),
                    AnyView::new(close),
                ],
            )
            .padding(12.0),
        )];
        let focus = EditorWorkFocus::new(app, &app.workstation.documents.snapshot());
        if focus.leaf.is_some() {
            children.push(AnyView::new(
                row(
                    6.0,
                    vec![
                        AnyView::new(
                            Text::new(localized("Context"))
                                .semantic_font(SemanticFontRef::caption()),
                        ),
                        AnyView::new(EditorFocusChip { focus }),
                    ],
                )
                .padding_edges(14.0, 7.0),
            ));
        }
        let results = if matches.is_empty() {
            vec![AnyView::new(
                Text::new(localized("No matching commands or resources")).padding(12.0),
            )]
        } else {
            matches
                .iter()
                .enumerate()
                .map(|(index, item)| self.result_row(item, index == active))
                .collect()
        };
        children.extend([
            divider(),
            AnyView::new(
                ScrollView::vertical(column(2.0, results).padding(4.0))
                    .scroll_offset(offset.into())
                    .scrollbar_gutter(ScrollbarGutter::Stable)
                    .frame_height(self.results_height)
                    .debug_name("command-palette-results"),
            ),
            divider(),
            AnyView::new(
                Text::new(localized("↑ ↓ to select · Enter to run · Escape to close"))
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::on_surface_muted())
                    .padding(10.0),
            ),
        ]);
        let card = AnyView::new(
            column(0.0, children)
                .frame(
                    Some(FrameDimension::Percent(92.0)),
                    None,
                    Some(0.0),
                    None,
                    Some(620.0),
                    None,
                )
                .semantic_background(SemanticColorRef::surface_raised())
                .corner_radius(12.0)
                .semantic_border(SemanticColorRef::border_strong(), 1.0)
                .clipped()
                .debug_name("command-palette-card"),
        );
        AnyView::new(ModalBarrier::new(card).on_background_tap({
            let panel = self.clone();
            move || panel.dismiss()
        }))
    }
}

fn search_query(raw: &str) -> (EditorPaletteScope, &str) {
    let raw = raw.trim();
    let scope = EditorPaletteScope::from_query(raw);
    (
        scope,
        raw.strip_prefix(scope.prefix()).unwrap_or(raw).trim(),
    )
}

fn row(spacing: f32, content: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(content)),
    )
}

fn column(spacing: f32, content: Vec<AnyView>) -> BoxView {
    BoxView::new(
        FlexDirection::Column,
        Align::Stretch,
        Justify::FlexStart,
        Wrap::NoWrap,
        spacing,
        AnyView::new(TupleView::new(content)),
    )
}

fn divider() -> AnyView {
    AnyView::new(
        EmptyView
            .fill_width()
            .frame_height(1.0)
            .semantic_background(SemanticColorRef::divider()),
    )
}

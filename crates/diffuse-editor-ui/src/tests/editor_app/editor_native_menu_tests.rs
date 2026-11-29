//! `Editor/Tests/EditorAppTests/EditorNativeMenuTests.swift`.

use std::cell::Cell;
use std::rc::Rc;

use cove_ui::{NativeMenuAction, NativeMenuItem, NativeMenuKeyModifiers};
use cove_ui_compose::scene_core::{
    FocusChain, Node, TextEditActions, TextEditCommand, TextInputAttachmentKey,
};
use diffuse_editor_core::state::editor_state::PlaybackState;
use diffuse_editor_core::state::workspace::content::EditorContent;

use crate::commands::catalog::{EditorCommandCatalog, EditorCommandContext};
use crate::commands::command::EditorCommand;
use crate::commands::dispatcher::EditorCommandDispatcher;
use crate::localization::localized;
use crate::shell::menu::native::EditorNativeMenuBuilder;

fn actions(items: &[NativeMenuItem]) -> Vec<&NativeMenuAction> {
    items
        .iter()
        .flat_map(|item| match item {
            NativeMenuItem::Action(action) => vec![action],
            NativeMenuItem::Submenu(menu) => actions(&menu.items),
            NativeMenuItem::Separator => Vec::new(),
        })
        .collect()
}

fn catalog(playback: PlaybackState) -> EditorCommandCatalog {
    let mut context = EditorCommandContext::with_defaults(EditorContent::Scene);
    context.playback_state = playback;
    context.can_undo = true;
    context.can_redo = true;
    context.has_selection = true;
    EditorCommandCatalog::make(&context)
}

#[test]
fn exposes_editor_commands_and_invokes_the_dispatcher_callback() {
    let built = Rc::new(Cell::new(false));
    let bar = EditorNativeMenuBuilder::make(
        "Diffuse",
        &catalog(PlaybackState::Stopped),
        Rc::new({
            let built = built.clone();
            move |command| {
                if command == EditorCommand::BuildProject {
                    built.set(true);
                }
            }
        }),
    );
    assert!(!bar.menus.is_empty());
    let all: Vec<_> = bar
        .menus
        .iter()
        .flat_map(|menu| actions(&menu.items))
        .collect();
    let build = all
        .iter()
        .find(|action| action.key_equivalent == "b")
        .unwrap();
    assert!(build.is_enabled);
    (build.action)();
    assert!(built.get());
    let deletion = all
        .iter()
        .find(|action| action.key_equivalent == "\u{8}")
        .unwrap();
    assert_eq!(deletion.key_modifiers, NativeMenuKeyModifiers::default());
    assert!(deletion.is_enabled);
}

#[test]
fn application_items_keep_their_native_placement() {
    let bar =
        EditorNativeMenuBuilder::make("Diffuse", &catalog(PlaybackState::Stopped), Rc::new(|_| {}));
    let application = actions(&bar.application_items);
    assert_eq!(
        application
            .iter()
            .map(|item| item.title.clone())
            .collect::<Vec<_>>(),
        [localized("About Cove"), localized("Settings...")]
    );
    assert_eq!(application.last().unwrap().key_equivalent, ",");
    assert!(
        !bar.menus
            .iter()
            .flat_map(|menu| actions(&menu.items))
            .any(|action| action.key_equivalent == ",")
    );
    assert!(bar.application_titles.quit.contains("Diffuse"));
}

#[test]
fn view_nests_layout_and_panels_with_key_equivalents() {
    let bar =
        EditorNativeMenuBuilder::make("Diffuse", &catalog(PlaybackState::Stopped), Rc::new(|_| {}));
    let view = bar
        .menus
        .iter()
        .find(|menu| menu.title == localized("View"))
        .unwrap();
    let submenus: Vec<_> = view
        .items
        .iter()
        .filter_map(|item| match item {
            NativeMenuItem::Submenu(menu) => Some(menu.title.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(submenus, [localized("Layout"), localized("Panels")]);
    assert_eq!(
        actions(&view.items)
            .into_iter()
            .take(3)
            .map(|action| action.key_equivalent.as_str())
            .collect::<Vec<_>>(),
        ["1", "2", "3"]
    );
}

#[test]
fn playback_disables_authoring_commands() {
    let bar =
        EditorNativeMenuBuilder::make("Diffuse", &catalog(PlaybackState::Playing), Rc::new(|_| {}));
    for action in bar.menus.iter().flat_map(|menu| actions(&menu.items)) {
        if ["n", "o", "z", "d", "\u{8}"].contains(&action.key_equivalent.as_str()) {
            assert!(!action.is_enabled, "{}", action.title);
        }
    }
}

#[test]
fn focused_text_availability_changes_without_rebuilding_the_menu() {
    let focus = Rc::new(FocusChain::new());
    let catalog = EditorCommandCatalog::make(&EditorCommandContext {
        playback_state: PlaybackState::Playing,
        ..EditorCommandContext::with_defaults(EditorContent::Scene)
    });
    let bar = EditorNativeMenuBuilder::make_with_availability(
        "Diffuse",
        &catalog,
        Rc::new(|_| {}),
        Rc::new({
            let focus = focus.clone();
            move |entry| {
                EditorCommandDispatcher::is_enabled_with_focus(
                    &entry.command,
                    entry.is_enabled,
                    Some(&focus),
                )
            }
        }),
    );
    let all: Vec<_> = bar
        .menus
        .iter()
        .flat_map(|menu| actions(&menu.items))
        .collect();
    let undo = all
        .iter()
        .find(|action| {
            action.key_equivalent == "z"
                && !action.key_modifiers.contains(NativeMenuKeyModifiers::SHIFT)
        })
        .unwrap();
    let redo = all
        .iter()
        .find(|action| {
            action.key_equivalent == "z"
                && action.key_modifiers.contains(NativeMenuKeyModifiers::SHIFT)
        })
        .unwrap();
    assert!(!undo.resolved_is_enabled());

    let can_undo = Rc::new(Cell::new(true));
    let input = Node::new();
    input.set_is_focusable(true);
    input.set_attachment(
        TextInputAttachmentKey::EDIT_ACTIONS,
        TextEditActions::new(
            {
                let can_undo = can_undo.clone();
                move |command| (command == TextEditCommand::Undo) == can_undo.get()
            },
            move |_| can_undo.set(!can_undo.get()),
        ),
    );
    focus.focus(Some(&input), true);
    assert!(undo.resolved_is_enabled());
    assert!(!redo.resolved_is_enabled());
    assert!(focus.perform_text_edit(TextEditCommand::Undo));
    assert!(!undo.resolved_is_enabled());
    assert!(redo.resolved_is_enabled());
    focus.begin_modal(&input);
    assert!(!EditorCommandDispatcher::is_enabled_with_focus(
        &EditorCommand::SaveScene,
        true,
        Some(&focus)
    ));
    assert!(redo.resolved_is_enabled());
    focus.end_modal(&input);
    focus.clear();
    assert!(!redo.resolved_is_enabled());
}

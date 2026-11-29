//! Unified diffs and change actions from Comparison.swift.

use std::rc::Rc;
use std::sync::Arc;

use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::feedback::Spinner;
use cove_ui_compose::primitives::layout::virtualization::virtual_stack::VirtualStack;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::scene_core::{Align, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, LayoutDebugExt, Row, Scope, Spacer, State, TupleView, VerticalAlignment,
    View,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::version_control::model::{
    VersionControlChange, VersionControlComparison, VersionControlFileState, VersionControlSnapshot,
};
use diffuse_editor_core::version_control::workspace::EditorVersionControl;

use crate::localization::localized;
use crate::panels::shared::editor_panel_components::{EditorPanelBadge, EditorPanelIconButton};
use crate::panels::source_control::panel::{DiscardButton, start_operation};
use crate::panels::source_control::toolbar::change_presentation;

use super::writing::bar::DocumentPathCrumbs;

pub struct ObservedComparison {
    model: Arc<EditorVersionControl>,
    revision: State<u64>,
    observer: u64,
}

impl ObservedComparison {
    pub fn new(model: Arc<EditorVersionControl>) -> Self {
        let revision = State::new(0);
        let observer = model.register_observer(Arc::new({
            let revision = revision.clone();
            move || revision.update(|revision: &mut u64| *revision = revision.wrapping_add(1))
        }));
        Self {
            model,
            revision,
            observer,
        }
    }

    pub fn snapshot(&self) -> VersionControlSnapshot {
        self.revision.binding().get();
        self.model.snapshot()
    }
}

impl Drop for ObservedComparison {
    fn drop(&mut self) {
        self.model.unregister_observer(self.observer);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffLineKind,
    pub old: Option<usize>,
    pub new: Option<usize>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffLineKind {
    Context,
    Added,
    Removed,
    Hunk,
    Note,
}

impl DiffLine {
    pub fn parse(diff: &str) -> Vec<Self> {
        let mut lines = Vec::new();
        let mut old = 0;
        let mut new = 0;
        let mut in_hunk = false;
        for line in diff.split_terminator('\n') {
            let line = line.strip_suffix('\r').unwrap_or(line);
            if line.starts_with("diff --git ") {
                in_hunk = false;
                continue;
            }
            let (kind, from, to, text) = if let Some(hunk) = line.strip_prefix("@@ ") {
                let mut fields = hunk.split_whitespace();
                old = fields
                    .next()
                    .and_then(|start| hunk_start(start, '-'))
                    .unwrap_or(0);
                new = fields
                    .next()
                    .and_then(|start| hunk_start(start, '+'))
                    .unwrap_or(0);
                in_hunk = true;
                (DiffLineKind::Hunk, None, None, line)
            } else if !in_hunk {
                if line.starts_with("Binary files") {
                    (DiffLineKind::Note, None, None, line)
                } else {
                    continue;
                }
            } else if let Some(text) = line.strip_prefix('+') {
                let number = new;
                new = new.saturating_add(1);
                (DiffLineKind::Added, None, Some(number), text)
            } else if let Some(text) = line.strip_prefix('-') {
                let number = old;
                old = old.saturating_add(1);
                (DiffLineKind::Removed, Some(number), None, text)
            } else if line.starts_with('\\') {
                (DiffLineKind::Note, None, None, line)
            } else {
                let (from, to) = (old, new);
                old = old.saturating_add(1);
                new = new.saturating_add(1);
                (
                    DiffLineKind::Context,
                    Some(from),
                    Some(to),
                    line.strip_prefix(' ').unwrap_or(line),
                )
            };
            lines.push(Self {
                kind,
                old: from,
                new: to,
                text: text.to_owned(),
            });
        }
        lines
    }
}

fn hunk_start(field: &str, prefix: char) -> Option<usize> {
    field.strip_prefix(prefix)?.split(',').next()?.parse().ok()
}

pub struct DocumentComparisonSurface {
    pub app: Rc<EditorApplication>,
    pub comparison: Option<VersionControlComparison>,
    pub busy: bool,
}

impl View for DocumentComparisonSurface {
    fn body(&self, scope: &Scope) -> AnyView {
        let cached = scope
            .state(|| Rc::new(std::cell::RefCell::new(None::<(String, Rc<Vec<DiffLine>>)>)))
            .get();
        let mut rows = Vec::new();
        let lines = self
            .comparison
            .as_ref()
            .and_then(|comparison| comparison.diff.as_ref())
            .map(|diff| {
                let mut cache = cached.borrow_mut();
                if let Some((previous, lines)) = &*cache
                    && previous == diff
                {
                    return lines.clone();
                }
                let lines = Rc::new(DiffLine::parse(diff));
                *cache = Some((diff.clone(), lines.clone()));
                lines
            });
        if let Some(comparison) = &self.comparison {
            rows.push(self.bar(
                comparison,
                lines.as_deref().map(Vec::as_slice).unwrap_or_default(),
            ));
            if !comparison.is_current {
                rows.push(AnyView::new(
                    comparison_row(
                        8.0,
                        vec![
                            AnyView::new(Icon::with_semantic(
                                ui_icons::status::check_circle(),
                                12.0,
                                SemanticColorRef::success(),
                            )),
                            caption(
                                localized("This file has no changes now."),
                                SemanticColorRef::on_surface_variant(),
                            ),
                        ],
                    )
                    .padding_edges(12.0, 6.0)
                    .semantic_background(SemanticColorRef::surface_variant()),
                ));
            }
        }
        let body = match lines {
            None => centered(Spinner::new().size(14.0)),
            Some(lines) if lines.is_empty() => centered(
                Text::new(localized("No textual changes"))
                    .semantic_foreground(SemanticColorRef::on_surface_muted()),
            ),
            Some(lines) => {
                let max = lines
                    .iter()
                    .filter_map(|line| line.old.max(line.new))
                    .max()
                    .unwrap_or(0);
                let gutter = max.to_string().len() as f32 * 7.5 + 14.0;
                let ids = (0..lines.len()).collect();
                let stack = VirtualStack::fixed(20.0)
                    .build(ids, move |index| diff_row(&lines[*index], gutter));
                AnyView::new(
                    stack
                        .fill_width()
                        .padding_edges(0.0, 4.0)
                        .debug_name("document-comparison-lines"),
                )
            }
        };
        rows.push(AnyView::new(body.flex(1.0)));
        AnyView::new(
            BoxView::new(
                FlexDirection::Column,
                Align::Stretch,
                Justify::FlexStart,
                Wrap::NoWrap,
                0.0,
                AnyView::new(TupleView::new(rows)),
            )
            .debug_name("document-comparison"),
        )
    }
}

impl DocumentComparisonSurface {
    fn bar(&self, comparison: &VersionControlComparison, lines: &[DiffLine]) -> AnyView {
        let change = &comparison.change;
        let (title, tone) = change_presentation(change.state);
        let area = localized(if change.is_staged {
            "Staged"
        } else {
            "Working Tree"
        });
        let mut rows = vec![
            AnyView::new(
                DocumentPathCrumbs(change.path.clone())
                    .flex_with(0.0, 1.0, None)
                    .frame_min_width(0.0)
                    .clipped(),
            ),
            AnyView::new(EditorPanelBadge::new(
                area,
                if change.is_staged {
                    SemanticColorRef::success()
                } else {
                    SemanticColorRef::on_surface_variant()
                },
            )),
            caption(localized(title), tone),
        ];
        let added = lines
            .iter()
            .filter(|line| line.kind == DiffLineKind::Added)
            .count();
        let removed = lines
            .iter()
            .filter(|line| line.kind == DiffLineKind::Removed)
            .count();
        if added != 0 || removed != 0 {
            rows.push(caption(format!("+{added}"), SemanticColorRef::success()));
            rows.push(caption(format!("−{removed}"), SemanticColorRef::error()));
        }
        rows.push(AnyView::new(Spacer::default()));
        if comparison.is_current {
            let model = self.app.workstation.version_control.clone();
            if change.state != VersionControlFileState::Deleted
                && let Some(path) = model.project_path(&change.path)
            {
                let app = self.app.clone();
                rows.push(AnyView::new(EditorPanelIconButton::enabled(
                    ui_icons::action::external_link(),
                    localized("Open File"),
                    move || app.open_document(&path),
                )));
            }
            if !change.is_staged {
                rows.push(AnyView::new(DiscardButton {
                    title: localized("Discard Changes"),
                    model: model.clone(),
                    changes: vec![change.clone()],
                    enabled: !self.busy,
                }));
            }
            let (icon, label, operation): (
                _,
                _,
                fn(&EditorVersionControl, &[VersionControlChange]),
            ) = if change.is_staged {
                (
                    ui_icons::action::minus(),
                    "Unstage",
                    EditorVersionControl::unstage,
                )
            } else {
                (
                    ui_icons::action::plus(),
                    "Stage",
                    EditorVersionControl::stage,
                )
            };
            let change = change.clone();
            rows.push(AnyView::new(EditorPanelIconButton::new(
                icon,
                localized(label),
                !self.busy,
                move || {
                    run_change(model.clone(), change.clone(), operation);
                },
            )));
        }
        AnyView::new(
            comparison_row(8.0, rows)
                .padding_edges(10.0, 0.0)
                .frame_height(32.0)
                .debug_name("document-comparison-bar"),
        )
    }
}

fn run_change(
    model: Arc<EditorVersionControl>,
    change: VersionControlChange,
    execute: fn(&EditorVersionControl, &[VersionControlChange]),
) {
    start_operation(move || execute(&model, &[change]));
}

pub struct ComparisonTab {
    pub app: Rc<EditorApplication>,
    pub change: Option<VersionControlChange>,
    pub selected: bool,
}

impl View for ComparisonTab {
    fn body(&self, _scope: &Scope) -> AnyView {
        let name = if let Some(change) = &self.change {
            let name = change.path.rsplit('/').next().unwrap_or(&change.path);
            let area = localized(if change.is_staged {
                "Staged"
            } else {
                "Working Tree"
            });
            format!("{name} · {area}")
        } else {
            localized("Changes")
        };
        let icon = Icon::with_semantic(
            ui_icons::editor::git_compare(),
            12.0,
            if self.selected {
                SemanticColorRef::accent()
            } else {
                SemanticColorRef::on_surface_variant()
            },
        );
        let title = comparison_row(
            6.0,
            vec![
                AnyView::new(icon),
                AnyView::new(
                    Text::new(name)
                        .truncating_tail()
                        .semantic_font(SemanticFontRef::caption()),
                ),
            ],
        )
        .padding_edges(6.0, 0.0);
        AnyView::new(
            comparison_row(
                2.0,
                vec![
                    AnyView::new(
                        Button::new(title, {
                            let model = self.app.workstation.documents.clone();
                            move || model.show_comparison()
                        })
                        .selected(self.selected)
                        .button_style(ghost()),
                    ),
                    AnyView::new(EditorPanelIconButton::enabled(
                        ui_icons::action::x(),
                        localized("Close"),
                        {
                            let app = self.app.clone();
                            move || app.close_comparison()
                        },
                    )),
                ],
            )
            .frame_height(26.0)
            .debug_name("document-tab-comparison"),
        )
    }
}

fn centered(view: impl View + 'static) -> AnyView {
    AnyView::new(BoxView::new(
        FlexDirection::Column,
        Align::Center,
        Justify::Center,
        Wrap::NoWrap,
        0.0,
        AnyView::new(view),
    ))
}

fn caption(value: String, tone: SemanticColorRef) -> AnyView {
    AnyView::new(
        Text::new(value)
            .truncating_tail()
            .semantic_font(SemanticFontRef::caption())
            .semantic_foreground(tone),
    )
}

fn diff_row(line: &DiffLine, gutter: f32) -> AnyView {
    let (tone, background, marker) = match line.kind {
        DiffLineKind::Added => (
            SemanticColorRef::on_surface(),
            Some(SemanticColorRef::success().opacity(0.12)),
            "+",
        ),
        DiffLineKind::Removed => (
            SemanticColorRef::on_surface(),
            Some(SemanticColorRef::error().opacity(0.12)),
            "−",
        ),
        DiffLineKind::Hunk => (
            SemanticColorRef::on_surface_muted(),
            Some(SemanticColorRef::surface_variant().opacity(0.6)),
            "",
        ),
        DiffLineKind::Note => (SemanticColorRef::on_surface_muted(), None, ""),
        DiffLineKind::Context => (SemanticColorRef::on_surface_variant(), None, ""),
    };
    let number = |value: Option<usize>| {
        AnyView::new(
            Text::new(value.map(|number| number.to_string()).unwrap_or_default())
                .semantic_font(SemanticFontRef::mono())
                .semantic_foreground(SemanticColorRef::on_surface_muted())
                .padding_edges(5.0, 0.0)
                .frame_width(gutter),
        )
    };
    let row = comparison_row(
        0.0,
        vec![
            number(line.old),
            number(line.new),
            AnyView::new(
                Text::new(marker)
                    .semantic_font(SemanticFontRef::mono())
                    .frame_width(16.0)
                    .semantic_foreground(if line.kind == DiffLineKind::Added {
                        SemanticColorRef::success()
                    } else {
                        SemanticColorRef::error()
                    }),
            ),
            AnyView::new(
                Text::new(&line.text)
                    .truncating_tail()
                    .semantic_font(SemanticFontRef::mono())
                    .semantic_foreground(tone)
                    .flex_with(1.0, 1.0, Some(0.0)),
            ),
        ],
    )
    .frame_height(20.0)
    .fill_width();
    if let Some(background) = background {
        AnyView::new(row.semantic_background(background))
    } else {
        AnyView::new(row)
    }
}

fn comparison_row(spacing: f32, rows: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(rows)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unified_diff_numbers_both_sides_and_preserves_git_notes() {
        let lines = DiffLine::parse(concat!(
            "diff --git a/file b/file\n",
            "--- a/file\n",
            "+++ b/file\n",
            "@@ -6,3 +9,3 @@ second paragraph\n",
            " unchanged\n",
            "-removed\n",
            "+added\n",
            " \n",
            "\\ No newline at end of file\n",
            "diff --git a/image b/image\n",
            "Binary files a/image and b/image differ\n",
            "diff --git a/new b/new\n",
            "@@ -0,0 +1 @@\n",
            "+text\n",
        ));
        assert_eq!(
            lines
                .iter()
                .map(|line| (line.kind, line.old, line.new))
                .collect::<Vec<_>>(),
            [
                (DiffLineKind::Hunk, None, None),
                (DiffLineKind::Context, Some(6), Some(9)),
                (DiffLineKind::Removed, Some(7), None),
                (DiffLineKind::Added, None, Some(10)),
                (DiffLineKind::Context, Some(8), Some(11)),
                (DiffLineKind::Note, None, None),
                (DiffLineKind::Note, None, None),
                (DiffLineKind::Hunk, None, None),
                (DiffLineKind::Added, None, Some(1)),
            ]
        );
        assert_eq!(lines[2].text, "removed");
        assert!(lines[4].text.is_empty());
    }
}

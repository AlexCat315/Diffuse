//! Particle property editors from InspectorParticleControlsView.swift.

use std::cmp::Ordering;
use std::rc::Rc;

use cove_platform::{MouseButton, SystemCursor};
use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::fields::{
    ColorField, NumberField, NumberFieldOptions, Select, SelectOption, Vec3Field,
};
use cove_ui_compose::primitives::controls::{Button, Checkbox, CheckboxState};
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::media::ui_icons;
use cove_ui_compose::primitives::text::{Text, text_field::TextFieldSize};
use cove_ui_compose::scene_core::{
    Align, Binding, Color, DrawList, EventPhase, EventResult, FlexDirection, InputHandlerRoute,
    InteractionRegistryHolder, Justify, LayoutNode, Node, Point, PointerCaptureHolder,
    PointerPhase, Rect, ScrollConsumePolicy, Wrap,
};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost, secondary};
use cove_ui_compose::theme::{
    SemanticColorRef, SemanticFontRef, SemanticStyleViewExt, theme_for_node,
};
use cove_ui_compose::{
    AnyView, BoxView, LayoutDebugExt, PrimitiveView, Row, Scope, ScrollbarGutter, Spacer,
    TupleView, VerticalAlignment, View, ViewExt, impl_primitive_view,
};
use diffuse_math::simd::simd_compat::{Float3, Float4};
use diffuse_scene::particles::particle_curve::{ParticleCurve, ParticleCurveKeyframe};
use diffuse_scene::particles::particle_events::ParticleSubEmitter;
use diffuse_scene::particles::particle_modules::{
    ParticleEmitterModule, ParticleModuleIssue, ParticleModuleIssueSeverity, ParticleModuleStack,
    ParticleModuleStage,
};
use diffuse_scene::particles::particle_types::ParticleSubEmitterTrigger;

use crate::localization::localized;
use crate::panels::shared::editor_panel_components::EditorPanelIconButton;

// The full-width PropertyGrid adds its label, a gap and two vertical insets.
const GRID_LABEL_AND_PADDING: f32 = 18.0 + 6.0 + 6.0 * 2.0;

pub struct ParticleCurveEditorLayout;

impl ParticleCurveEditorLayout {
    pub const CARD_PADDING: f32 = 8.0;
    pub const CONTENT_GAP: f32 = 7.0;
    pub const TOOLBAR_HEIGHT: f32 = 32.0;
    pub const PREVIEW_HEIGHT: f32 = 72.0;
    pub const HEADER_HEIGHT: f32 = 20.0;
    pub const ENTRY_HEIGHT: f32 = 24.0;
    pub const ENTRY_GAP: f32 = 4.0;
    pub const LINEAR_VALUE_HEIGHT: f32 = Self::CARD_PADDING * 2.0 + Self::TOOLBAR_HEIGHT;
    pub const LINEAR_ROW_HEIGHT: f32 = Self::LINEAR_VALUE_HEIGHT + GRID_LABEL_AND_PADDING;

    pub fn entries_height(count: usize) -> f32 {
        count as f32 * Self::ENTRY_HEIGHT + count.saturating_sub(1) as f32 * Self::ENTRY_GAP
    }

    pub fn value_height(count: usize) -> f32 {
        Self::LINEAR_VALUE_HEIGHT
            + Self::PREVIEW_HEIGHT
            + Self::CONTENT_GAP * 2.0
            + Self::HEADER_HEIGHT
            + Self::ENTRY_GAP
            + Self::entries_height(count)
    }

    pub fn row_height(count: usize) -> f32 {
        Self::value_height(count) + GRID_LABEL_AND_PADDING
    }
}

pub struct InspectorParticleCurveValue {
    pub binding: Binding<ParticleCurve>,
    pub is_enabled: bool,
}

impl View for InspectorParticleCurveValue {
    fn body(&self, scope: &Scope) -> AnyView {
        let selected = scope.state(|| None::<usize>);
        let selection = Binding::new(move || selected.get(), move |index| selected.set(index));
        let editor = CurveEditor {
            curve: self.binding.clone(),
            selection,
            enabled: self.is_enabled,
        };
        let curve = editor.curve.get();
        let mut views = vec![editor.toolbar(&curve)];
        let height = if let ParticleCurve::Keyframes(keys) = curve {
            views.push(AnyView::new(
                CurvePreview(editor.clone())
                    .frame_min_width(120.0)
                    .frame_height(ParticleCurveEditorLayout::PREVIEW_HEIGHT),
            ));
            views.push(editor.keyframe_rows(keys.len()));
            ParticleCurveEditorLayout::value_height(keys.len())
        } else {
            ParticleCurveEditorLayout::LINEAR_VALUE_HEIGHT
        };
        AnyView::new(
            curve_column(ParticleCurveEditorLayout::CONTENT_GAP, views)
                .padding(ParticleCurveEditorLayout::CARD_PADDING)
                .semantic_background(SemanticColorRef::surface_sunken())
                .corner_radius(6.0)
                .frame_height(height)
                .clipped()
                .debug_name("inspector-particle-curve"),
        )
    }
}

#[derive(Clone)]
struct CurveEditor {
    curve: Binding<ParticleCurve>,
    selection: Binding<Option<usize>>,
    enabled: bool,
}

impl CurveEditor {
    fn toolbar(&self, curve: &ParticleCurve) -> AnyView {
        let mut options = [
            (ParticleCurve::Constant(1.0), "Constant"),
            (ParticleCurve::Linear, "Linear"),
            (ParticleCurve::EaseIn, "Ease In"),
            (ParticleCurve::EaseOut, "Ease Out"),
            (ParticleCurve::EaseInOut, "Ease In-Out"),
        ]
        .into_iter()
        .map(|(value, label)| SelectOption::new(value, localized(label), true))
        .collect::<Vec<_>>();
        if let ParticleCurve::Constant(value) = curve
            && *value != 1.0
        {
            options.push(SelectOption::new(
                curve.clone(),
                format!("{} {value}", localized("Constant")),
                true,
            ));
        }
        let default = ParticleCurve::Keyframes(default_keyframes());
        let keyframed = if let ParticleCurve::Keyframes(keys) = curve {
            options.push(SelectOption::new(
                curve.clone(),
                format!("{} ({})", localized("Keyframes"), keys.len()),
                true,
            ));
            true
        } else {
            options.push(SelectOption::new(
                default.clone(),
                localized("Keyframes"),
                true,
            ));
            false
        };
        let selection = Binding::new(
            {
                let curve = self.curve.clone();
                move || curve.get()
            },
            {
                let editor = self.clone();
                move |value| {
                    editor.curve.set(value);
                    editor.selection.set(None);
                }
            },
        );
        let mut items = vec![AnyView::new(
            Select::new(selection, options)
                .width(170.0)
                .enabled(self.enabled),
        )];
        if keyframed {
            let editor = self.clone();
            items.push(AnyView::new(
                Button::title(localized("Add"), move || editor.append())
                    .enabled(self.enabled)
                    .button_style(secondary())
                    .frame_size(52.0, 24.0),
            ));
            let editor = self.clone();
            items.push(AnyView::new(
                Button::title(localized("Reset"), move || {
                    editor.curve.set(default.clone());
                    editor.selection.set(None);
                })
                .enabled(self.enabled)
                .button_style(ghost())
                .frame_size(58.0, 24.0),
            ));
        }
        items.push(AnyView::new(Spacer::default()));
        AnyView::new(curve_row(8.0, items).frame_height(ParticleCurveEditorLayout::TOOLBAR_HEIGHT))
    }

    fn keyframe_rows(&self, count: usize) -> AnyView {
        let caption = |label| {
            AnyView::new(
                Text::new(localized(label))
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::on_surface_muted())
                    .frame_width(74.0),
            )
        };
        let header = curve_row(
            6.0,
            vec![
                AnyView::new(Spacer::default().frame_width(30.0)),
                caption("Time"),
                caption("Value"),
                AnyView::new(Spacer::default()),
            ],
        )
        .frame_height(ParticleCurveEditorLayout::HEADER_HEIGHT);
        let mut items = vec![AnyView::new(header)];
        for index in 0..count {
            let item = curve_row(
                6.0,
                vec![
                    AnyView::new(
                        Button::title((index + 1).to_string(), {
                            let selection = self.selection.clone();
                            move || selection.set(Some(index))
                        })
                        .enabled(self.enabled)
                        .selected(self.selection.get() == Some(index))
                        .tooltip(localized("Select keyframe"))
                        .button_style(ghost())
                        .frame_size(30.0, 22.0),
                    ),
                    AnyView::new(
                        NumberField::new(self.numeric_binding(index, true))
                            .enabled(self.enabled)
                            .size(TextFieldSize::Small)
                            .range(Some(0.0), Some(1.0))
                            .step(0.01)
                            .frame_width(74.0),
                    ),
                    AnyView::new(
                        NumberField::new(self.numeric_binding(index, false))
                            .enabled(self.enabled)
                            .size(TextFieldSize::Small)
                            .range(Some(-4.0), Some(4.0))
                            .step(0.05)
                            .frame_width(74.0),
                    ),
                    AnyView::new(
                        EditorPanelIconButton::new(
                            ui_icons::action::x(),
                            localized("Remove keyframe"),
                            self.enabled && count > 2,
                            {
                                let editor = self.clone();
                                move || editor.remove(index)
                            },
                        )
                        .frame_size(22.0, 22.0),
                    ),
                    AnyView::new(Spacer::default()),
                ],
            )
            .frame_height(ParticleCurveEditorLayout::ENTRY_HEIGHT);
            items.push(AnyView::new(item));
        }
        AnyView::new(curve_column(ParticleCurveEditorLayout::ENTRY_GAP, items).clipped())
    }

    fn numeric_binding(&self, index: usize, time: bool) -> Binding<f32> {
        let lookup = self.curve.clone();
        let editor = self.clone();
        Binding::new(
            move || match lookup.get() {
                ParticleCurve::Keyframes(keys) => keys
                    .get(index)
                    .map_or(0.0, |key| if time { key.time } else { key.value }),
                _ => 0.0,
            },
            move |value| {
                editor.update(index, |key| {
                    if time {
                        key.time = value.clamp(0.0, 1.0);
                    } else {
                        key.value = value;
                    }
                });
            },
        )
    }

    fn update(
        &self,
        index: usize,
        change: impl FnOnce(&mut ParticleCurveKeyframe),
    ) -> Option<usize> {
        if !self.enabled {
            return None;
        }
        let ParticleCurve::Keyframes(mut keys) = self.curve.get() else {
            return None;
        };
        let key = keys.get_mut(index)?;
        change(key);
        let edited = *key;
        Some(self.write_keys(keys, edited))
    }

    fn write_keys(
        &self,
        mut keys: Vec<ParticleCurveKeyframe>,
        selected: ParticleCurveKeyframe,
    ) -> usize {
        sort_keys(&mut keys);
        let index = keys
            .iter()
            .enumerate()
            .min_by(|(_, left), (_, right)| {
                key_distance(left, &selected).total_cmp(&key_distance(right, &selected))
            })
            .map_or(0, |(index, _)| index);
        self.curve.set(ParticleCurve::Keyframes(keys));
        self.selection.set(Some(index));
        index
    }

    fn append(&self) {
        let ParticleCurve::Keyframes(mut keys) = self.curve.get() else {
            return;
        };
        sort_keys(&mut keys);
        let mut widest: Option<&[ParticleCurveKeyframe]> = None;
        for pair in keys.windows(2) {
            if widest.is_none_or(|candidate| {
                pair[1].time - pair[0].time > candidate[1].time - candidate[0].time
            }) {
                widest = Some(pair);
            }
        }
        let insert = widest.map_or_else(
            || ParticleCurveKeyframe::new(0.5, 0.5),
            |pair| {
                ParticleCurveKeyframe::new(
                    (pair[0].time + pair[1].time) * 0.5,
                    (pair[0].value + pair[1].value) * 0.5,
                )
            },
        );
        keys.push(insert);
        self.write_keys(keys, insert);
    }

    fn remove(&self, index: usize) {
        let ParticleCurve::Keyframes(mut keys) = self.curve.get() else {
            return;
        };
        if !self.enabled || index >= keys.len() || keys.len() <= 2 {
            return;
        }
        keys.remove(index);
        sort_keys(&mut keys);
        self.selection.set(Some(index.min(keys.len() - 1)));
        self.curve.set(ParticleCurve::Keyframes(keys));
    }

    fn move_nearest_or_insert(&self, graph: Rect, point: Point) -> Option<usize> {
        let ParticleCurve::Keyframes(mut keys) = self.curve.get() else {
            return None;
        };
        let nearest = keys
            .iter()
            .enumerate()
            .filter_map(|(index, key)| {
                let key = plotted_key(graph, key.time, key.value);
                let distance = (point.x - key.x).powi(2) + (point.y - key.y).powi(2);
                (distance <= 64.0).then_some((index, distance))
            })
            .min_by(|left, right| left.1.total_cmp(&right.1))
            .map(|(index, _)| index);
        let next = key_at(graph, point);
        if let Some(index) = nearest {
            keys[index] = next;
        } else {
            keys.push(next);
        }
        Some(self.write_keys(keys, next))
    }
}

struct CurvePreview(CurveEditor);

const ACTIVE_KEY: &str = "inspector.particle-curve.active-key";

impl PrimitiveView for CurvePreview {
    fn make_node(&self) -> Node {
        let node = Node::new();
        node.set_is_hit_testable(self.0.enabled);
        node
    }

    fn make_layout_node(&self) -> Option<LayoutNode> {
        Some(LayoutNode::new())
    }

    fn update_node(&self, node: &Node) {
        node.set_is_hit_testable(self.0.enabled);
        node.set_cursor(Some(if self.0.enabled {
            SystemCursor::Pointer
        } else {
            SystemCursor::NotAllowed
        }));
        let draw_editor = self.0.clone();
        let owner = node.downgrade();
        node.set_draw(Some(Rc::new(move |list, origin| {
            if let Some(node) = Node::upgrade(&owner) {
                draw_preview(&node, &draw_editor, list, origin);
            }
        })));

        let Some(registry) = InteractionRegistryHolder::current() else {
            return;
        };
        let editor = self.0.clone();
        let owner = node.downgrade();
        registry.set_pointer(
            node,
            InputHandlerRoute::control(),
            Rc::new(move |event, phase, propagation| {
                if propagation == EventPhase::Capture
                    || event.button != MouseButton::Left
                    || !editor.enabled
                {
                    return EventResult::Ignored;
                }
                let Some(node) = Node::upgrade(&owner) else {
                    return EventResult::Ignored;
                };
                match phase {
                    PointerPhase::Down => {
                        let point = Point::new(event.x, event.y);
                        let Some(index) = editor
                            .move_nearest_or_insert(graph_inset(node.absolute_frame()), point)
                        else {
                            return EventResult::Ignored;
                        };
                        node.set_attachment(ACTIVE_KEY, index);
                        if let Some(capture) = PointerCaptureHolder::current() {
                            capture.acquire(&node, true);
                        }
                        EventResult::Handled
                    }
                    PointerPhase::Up => {
                        if node.attachment::<usize>(ACTIVE_KEY).is_none() {
                            return EventResult::Ignored;
                        }
                        node.remove_attachment(ACTIVE_KEY);
                        if let Some(capture) = PointerCaptureHolder::current()
                            && capture.target().as_ref() == Some(&node)
                        {
                            capture.release();
                        }
                        EventResult::Handled
                    }
                }
            }),
        );
        let editor = self.0.clone();
        let owner = node.downgrade();
        registry.set_motion(
            node,
            InputHandlerRoute::control(),
            Rc::new(move |event, propagation| {
                if propagation == EventPhase::Capture || !editor.enabled {
                    return EventResult::Ignored;
                }
                let Some(node) = Node::upgrade(&owner) else {
                    return EventResult::Ignored;
                };
                let Some(index) = node.attachment::<usize>(ACTIVE_KEY) else {
                    return EventResult::Ignored;
                };
                if !PointerCaptureHolder::current()
                    .is_some_and(|capture| capture.target().as_ref() == Some(&node))
                {
                    node.remove_attachment(ACTIVE_KEY);
                    return EventResult::Ignored;
                }
                let key = key_at(
                    graph_inset(node.absolute_frame()),
                    Point::new(event.x, event.y),
                );
                if let Some(next) = editor.update(index, |value| *value = key) {
                    node.set_attachment(ACTIVE_KEY, next);
                }
                EventResult::Handled
            }),
        );
    }
}

impl_primitive_view!(CurvePreview);

fn draw_preview(node: &Node, editor: &CurveEditor, list: &mut DrawList, origin: Point) {
    let frame = node.frame();
    if frame.width <= 2.0 || frame.height <= 2.0 {
        return;
    }
    let colors = &theme_for_node(node).colors;
    let rect = Rect::new(origin.x, origin.y, frame.width, frame.height);
    let _ = list.add_rounded_rect(rect, 5.0, colors.surface_sunken);
    for edge in [
        Rect::new(rect.x, rect.y, rect.width, 1.0),
        Rect::new(rect.x, rect.max_y() - 1.0, rect.width, 1.0),
        Rect::new(rect.x, rect.y, 1.0, rect.height),
        Rect::new(rect.max_x() - 1.0, rect.y, 1.0, rect.height),
    ] {
        let _ = list.add_rect(edge, colors.border);
    }
    let graph = graph_inset(rect);
    for fraction in [0.25, 0.5, 0.75] {
        let _ = list.add_rect(
            Rect::new(graph.x + graph.width * fraction, graph.y, 1.0, graph.height),
            colors.divider,
        );
        let _ = list.add_rect(
            Rect::new(graph.x, graph.y + graph.height * fraction, graph.width, 1.0),
            colors.divider,
        );
    }
    let curve = editor.curve.get();
    let mut previous = plotted_key(graph, 0.0, curve.evaluate(0.0));
    for sample in 1..=28 {
        let time = sample as f32 / 28.0;
        let point = plotted_key(graph, time, curve.evaluate(time));
        let _ = list.add_line(previous, point, 2.0, colors.accent);
        previous = point;
    }
    if let ParticleCurve::Keyframes(keys) = curve {
        let active = node
            .attachment::<usize>(ACTIVE_KEY)
            .or_else(|| editor.selection.get());
        for (index, key) in keys.iter().enumerate() {
            let selected = active == Some(index);
            let radius = if selected { 3.5 } else { 2.5 };
            let point = plotted_key(graph, key.time, key.value);
            let marker = Rect::new(
                point.x - radius,
                point.y - radius,
                radius * 2.0,
                radius * 2.0,
            );
            let _ = list.add_rounded_rect(
                marker,
                radius,
                if selected {
                    colors.warning
                } else {
                    colors.accent_secondary
                },
            );
        }
    }
}

fn graph_inset(frame: Rect) -> Rect {
    Rect::new(
        frame.x + 6.0,
        frame.y + 6.0,
        (frame.width - 12.0).max(1.0),
        (frame.height - 12.0).max(1.0),
    )
}

fn plotted_key(graph: Rect, time: f32, value: f32) -> Point {
    Point::new(
        graph.x + graph.width * time,
        graph.max_y() - graph.height * value.clamp(0.0, 1.0),
    )
}

fn key_at(graph: Rect, point: Point) -> ParticleCurveKeyframe {
    let time = (point.x - graph.x) / graph.width;
    let value = ((graph.max_y() - point.y) / graph.height).clamp(0.0, 1.0);
    ParticleCurveKeyframe::new(time, value)
}

fn sort_keys(keys: &mut [ParticleCurveKeyframe]) {
    keys.sort_by(|lhs, rhs| lhs.time.partial_cmp(&rhs.time).unwrap_or(Ordering::Equal));
}

fn key_distance(a: &ParticleCurveKeyframe, b: &ParticleCurveKeyframe) -> f32 {
    (a.time - b.time).powi(2) + (a.value - b.value).powi(2)
}

fn default_keyframes() -> Vec<ParticleCurveKeyframe> {
    vec![
        ParticleCurveKeyframe::new(0.0, 0.0),
        ParticleCurveKeyframe::new(1.0, 1.0),
    ]
}

fn curve_row(spacing: f32, children: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(children)),
    )
}

fn curve_column(spacing: f32, children: Vec<AnyView>) -> BoxView {
    BoxView::new(
        FlexDirection::Column,
        Align::Stretch,
        Justify::FlexStart,
        Wrap::NoWrap,
        spacing,
        AnyView::new(TupleView::new(children)),
    )
}

pub struct ParticleModuleStackEditorLayout;

impl ParticleModuleStackEditorLayout {
    const TOOLBAR_HEIGHT: f32 = 28.0;
    const ROW_HEIGHT: f32 = 28.0;
    const DETAIL_HEIGHT: f32 = 30.0;
    const PADDING: f32 = 7.0;
    const GAP: f32 = 4.0;

    pub fn value_height(stack: &ParticleModuleStack) -> f32 {
        let issues = stack.validation_issues();
        let detail_rows: usize = stack
            .modules
            .iter()
            .filter(|module| module.is_expanded)
            .map(|module| {
                issues
                    .iter()
                    .filter(|issue| issue.module_id == module.id)
                    .count()
                    .max(1)
            })
            .sum();
        let modules = stack.modules.len();
        Self::TOOLBAR_HEIGHT
            + Self::PADDING * 2.0
            + modules as f32 * Self::ROW_HEIGHT
            + detail_rows as f32 * Self::DETAIL_HEIGHT
            + (modules + detail_rows) as f32 * Self::GAP
    }

    pub fn row_height(stack: &ParticleModuleStack) -> f32 {
        Self::value_height(stack) + GRID_LABEL_AND_PADDING
    }
}

#[derive(Clone)]
pub struct InspectorParticleModuleStackValue(pub Binding<ParticleModuleStack>);

impl InspectorParticleModuleStackValue {
    fn update(&self, edit: impl FnOnce(&mut ParticleModuleStack)) {
        let current = self.0.get();
        let mut next = current.clone();
        edit(&mut next);
        if current != next {
            self.0.set(next);
        }
    }

    fn toolbar(&self, count: usize, issues: usize) -> AnyView {
        let mut children = vec![AnyView::new(
            particle_caption(
                format!("{count} {}", localized("modules")),
                SemanticColorRef::on_surface_muted(),
            )
            .flex(1.0),
        )];
        if issues != 0 {
            children.push(AnyView::new(particle_caption(
                format!(
                    "{issues} {}",
                    localized(if issues == 1 { "issue" } else { "issues" })
                ),
                SemanticColorRef::warning(),
            )));
            let editor = self.clone();
            children.push(AnyView::new(
                Button::title(localized("Repair"), move || {
                    editor.update(ParticleModuleStack::repair_validation_issues);
                })
                .button_style(secondary()),
            ));
        }
        let editor = self.clone();
        children.push(AnyView::new(
            Button::title(localized("Reset All"), move || {
                editor.update(|stack| {
                    let ids: Vec<_> = stack
                        .modules
                        .iter()
                        .map(|module| module.id.clone())
                        .collect();
                    for id in ids {
                        stack.reset_module_settings(&id);
                    }
                    stack.reset_authoring_state();
                });
            })
            .button_style(secondary()),
        ));
        AnyView::new(
            curve_row(6.0, children).frame_height(ParticleModuleStackEditorLayout::TOOLBAR_HEIGHT),
        )
    }

    fn module_row(
        &self,
        index: usize,
        module: &ParticleEmitterModule,
        stack: &ParticleModuleStack,
        issues: &[&ParticleModuleIssue],
    ) -> Vec<AnyView> {
        let id = &module.id;
        let expanded = module.is_expanded;
        let toggle = EditorPanelIconButton::enabled(
            if expanded {
                ui_icons::navigation::chevron_down()
            } else {
                ui_icons::navigation::chevron_right()
            },
            localized(if expanded { "Collapse" } else { "Expand" }),
            {
                let editor = self.clone();
                let id = id.clone();
                move || {
                    editor.update(|stack| {
                        if let Some(module) =
                            stack.modules.iter_mut().find(|module| module.id == id)
                        {
                            module.is_expanded = !module.is_expanded;
                        }
                    })
                }
            },
        );
        let enabled = Binding::new(
            {
                let binding = self.0.clone();
                let id = id.clone();
                move || {
                    if binding
                        .get()
                        .modules
                        .iter()
                        .any(|module| module.id == id && module.is_enabled)
                    {
                        CheckboxState::On
                    } else {
                        CheckboxState::Off
                    }
                }
            },
            {
                let editor = self.clone();
                let id = id.clone();
                move |next| {
                    editor.update(|stack| {
                        if let Some(module) =
                            stack.modules.iter_mut().find(|module| module.id == id)
                        {
                            module.is_enabled = next == CheckboxState::On;
                        }
                    })
                }
            },
        );
        let stage = match module.stage {
            ParticleModuleStage::Spawn => "Spawn",
            ParticleModuleStage::Initialize => "Initialize",
            ParticleModuleStage::Update => "Update",
            ParticleModuleStage::Render => "Render",
            ParticleModuleStage::Event => "Event",
            ParticleModuleStage::Simulation => "Simulation",
        };
        let mut controls = vec![
            AnyView::new(toggle),
            AnyView::new(Checkbox::new(enabled)),
            AnyView::new(
                particle_caption(
                    localized(&module.display_name),
                    if module.is_enabled {
                        SemanticColorRef::on_surface()
                    } else {
                        SemanticColorRef::on_surface_muted()
                    },
                )
                .flex(1.0),
            ),
            AnyView::new(particle_caption(
                localized(stage),
                SemanticColorRef::on_surface_muted(),
            )),
        ];
        if !issues.is_empty() {
            let tone = if issues
                .iter()
                .any(|issue| issue.severity == ParticleModuleIssueSeverity::Error)
            {
                SemanticColorRef::error()
            } else {
                SemanticColorRef::warning()
            };
            controls.push(AnyView::new(
                Text::new(format!("!{}", issues.len()))
                    .semantic_font(SemanticFontRef::mono())
                    .semantic_foreground(tone),
            ));
        }
        for (up, icon, title, allowed) in [
            (
                true,
                ui_icons::navigation::chevron_up(),
                "Move module up",
                index > 0,
            ),
            (
                false,
                ui_icons::navigation::chevron_down(),
                "Move module down",
                index + 1 < stack.modules.len(),
            ),
        ] {
            let editor = self.clone();
            let id = id.clone();
            controls.push(AnyView::new(EditorPanelIconButton::new(
                icon,
                localized(title),
                allowed,
                move || {
                    editor.update(|stack| {
                        if let Some(index) = stack.modules.iter().position(|module| module.id == id)
                        {
                            let destination = if up {
                                index.checked_sub(1)
                            } else {
                                Some(index + 1)
                            };
                            if let Some(destination) =
                                destination.filter(|value| *value < stack.modules.len())
                            {
                                stack.move_module(index, destination);
                            }
                        }
                    })
                },
            )));
        }
        let editor = self.clone();
        let reset_id = id.clone();
        controls.push(AnyView::new(
            Button::title(localized("Reset"), move || {
                editor.update(|stack| stack.reset_module_settings(&reset_id));
            })
            .enabled(stack.module_settings_differ_from_default(id))
            .button_style(ghost()),
        ));
        let mut rows = vec![AnyView::new(
            curve_row(5.0, controls).frame_height(ParticleModuleStackEditorLayout::ROW_HEIGHT),
        )];
        if !expanded {
            return rows;
        }
        if issues.is_empty() {
            rows.push(AnyView::new(
                particle_caption(
                    localized("No validation issues"),
                    SemanticColorRef::success(),
                )
                .padding_edges(42.0, 2.0)
                .frame_height(ParticleModuleStackEditorLayout::DETAIL_HEIGHT),
            ));
        }
        for issue in issues {
            let editor = self.clone();
            let id = id.clone();
            let (symbol, tone) = if issue.severity == ParticleModuleIssueSeverity::Error {
                ("×", SemanticColorRef::error())
            } else {
                ("!", SemanticColorRef::warning())
            };
            rows.push(AnyView::new(
                curve_row(
                    5.0,
                    vec![
                        AnyView::new(
                            Text::new(symbol)
                                .semantic_font(SemanticFontRef::mono())
                                .semantic_foreground(tone.clone()),
                        ),
                        AnyView::new(
                            Text::new(&issue.message)
                                .line_limit(Some(2))
                                .semantic_font(SemanticFontRef::caption())
                                .semantic_foreground(tone)
                                .flex(1.0),
                        ),
                        AnyView::new(
                            Button::title(localized("Repair"), move || {
                                editor.update(|stack| stack.repair_validation_issues_for(&id));
                            })
                            .button_style(ghost()),
                        ),
                    ],
                )
                .padding_edges(42.0, 2.0)
                .frame_height(ParticleModuleStackEditorLayout::DETAIL_HEIGHT),
            ));
        }
        rows
    }
}

impl View for InspectorParticleModuleStackValue {
    fn body(&self, _scope: &Scope) -> AnyView {
        let stack = self.0.get();
        let issues = stack.validation_issues();
        let mut rows = vec![self.toolbar(stack.modules.len(), issues.len())];
        for (index, module) in stack.modules.iter().enumerate() {
            let owned = issues
                .iter()
                .filter(|issue| issue.module_id == module.id)
                .collect::<Vec<_>>();
            rows.extend(self.module_row(index, module, &stack, &owned));
        }
        AnyView::new(
            curve_column(ParticleModuleStackEditorLayout::GAP, rows)
                .padding(ParticleModuleStackEditorLayout::PADDING)
                .semantic_background(SemanticColorRef::surface_sunken())
                .corner_radius(6.0)
                .frame_height(ParticleModuleStackEditorLayout::value_height(&stack))
                .clipped()
                .debug_name("inspector-particle-modules"),
        )
    }
}

fn particle_caption(text: impl Into<String>, color: SemanticColorRef) -> impl View {
    Text::new(text)
        .truncating_tail()
        .semantic_font(SemanticFontRef::caption())
        .semantic_foreground(color)
}

pub struct ParticleSubEmitterEditorLayout;

impl ParticleSubEmitterEditorLayout {
    const PADDING: f32 = 8.0;
    const TOOLBAR_HEIGHT: f32 = 24.0;
    const EMPTY_HEIGHT: f32 = 42.0;
    const RULE_HEIGHT: f32 = 306.0;
    const RULE_GAP: f32 = 8.0;
    const MAX_VISIBLE_RULES: usize = 2;

    pub fn list_height(count: usize) -> f32 {
        if count == 0 {
            return Self::EMPTY_HEIGHT;
        }
        let visible = count.min(Self::MAX_VISIBLE_RULES);
        visible as f32 * Self::RULE_HEIGHT + visible.saturating_sub(1) as f32 * Self::RULE_GAP
    }

    pub fn value_height(count: usize) -> f32 {
        Self::PADDING * 2.0 + Self::TOOLBAR_HEIGHT + Self::RULE_GAP + Self::list_height(count)
    }

    pub fn row_height(count: usize) -> f32 {
        Self::value_height(count) + GRID_LABEL_AND_PADDING
    }
}

pub struct InspectorParticleSubEmittersValue(pub Binding<Vec<ParticleSubEmitter>>);

impl View for InspectorParticleSubEmittersValue {
    fn body(&self, _scope: &Scope) -> AnyView {
        let count = self.0.get().len();
        let toolbar = curve_row(
            8.0,
            vec![
                AnyView::new(particle_caption(
                    format!("{count} {}", localized("Rules")),
                    SemanticColorRef::on_surface_muted(),
                )),
                AnyView::new(Spacer::default()),
                AnyView::new(
                    Button::title(localized("Add"), {
                        let binding = self.0.clone();
                        move || {
                            let mut rules = binding.get();
                            rules.push(ParticleSubEmitter::new(
                                ParticleSubEmitterTrigger::Death,
                                8,
                                1.0,
                                1,
                                0.25,
                                0.45,
                                Float3::new(0.0, 1.5, 0.0),
                                Float3::splat(0.5),
                                0.25,
                                0.0,
                                Float4::ONE,
                                Float4::new(1.0, 1.0, 1.0, 0.0),
                            ));
                            binding.set(rules);
                        }
                    })
                    .button_style(secondary())
                    .frame_size(56.0, 24.0),
                ),
            ],
        )
        .frame_height(ParticleSubEmitterEditorLayout::TOOLBAR_HEIGHT);
        let list = if count == 0 {
            AnyView::new(
                BoxView::new(
                    FlexDirection::Column,
                    Align::Center,
                    Justify::Center,
                    Wrap::NoWrap,
                    0.0,
                    AnyView::new(particle_caption(
                        localized("No sub-emitter rules"),
                        SemanticColorRef::on_surface_muted(),
                    )),
                )
                .frame_height(ParticleSubEmitterEditorLayout::EMPTY_HEIGHT)
                .semantic_background(SemanticColorRef::surface())
                .corner_radius(6.0),
            )
        } else {
            let cards = (0..count)
                .map(|index| {
                    AnyView::new(
                        SubEmitterRuleCard {
                            binding: self.0.clone(),
                            index,
                        }
                        .id(index),
                    )
                })
                .collect();
            AnyView::new(
                ScrollView::vertical(curve_column(
                    ParticleSubEmitterEditorLayout::RULE_GAP,
                    cards,
                ))
                .consume_policy(ScrollConsumePolicy::Always)
                .scrollbar_gutter(ScrollbarGutter::Stable)
                .frame_height(ParticleSubEmitterEditorLayout::list_height(count)),
            )
        };
        AnyView::new(
            curve_column(
                ParticleSubEmitterEditorLayout::RULE_GAP,
                vec![AnyView::new(toolbar), list],
            )
            .padding(ParticleSubEmitterEditorLayout::PADDING)
            .semantic_background(SemanticColorRef::surface_sunken())
            .corner_radius(6.0)
            .frame_height(ParticleSubEmitterEditorLayout::value_height(count))
            .clipped()
            .debug_name("inspector-particle-sub-emitters"),
        )
    }
}

#[derive(Clone)]
struct SubEmitterRuleCard {
    binding: Binding<Vec<ParticleSubEmitter>>,
    index: usize,
}

impl SubEmitterRuleCard {
    fn field<T: Clone + 'static>(
        &self,
        fallback: T,
        read: impl Fn(&ParticleSubEmitter) -> T + 'static,
        write: impl Fn(&mut ParticleSubEmitter, T) + 'static,
    ) -> Binding<T> {
        let index = self.index;
        let read_binding = self.binding.clone();
        let write_binding = self.binding.clone();
        Binding::new(
            move || {
                read_binding
                    .get()
                    .get(index)
                    .map(&read)
                    .unwrap_or_else(|| fallback.clone())
            },
            move |value| {
                let mut rules = write_binding.get();
                if let Some(rule) = rules.get_mut(index) {
                    let before = rule.clone();
                    write(rule, value);
                    *rule = ParticleSubEmitter::new(
                        rule.trigger,
                        rule.burst_count,
                        rule.probability,
                        rule.max_depth,
                        rule.inherit_velocity,
                        rule.lifetime,
                        rule.start_velocity,
                        rule.velocity_randomness,
                        rule.start_size,
                        rule.end_size,
                        rule.start_color,
                        rule.end_color,
                    );
                    if *rule != before {
                        write_binding.set(rules);
                    }
                }
            },
        )
    }

    fn vector(
        &self,
        read: fn(&ParticleSubEmitter) -> Float3,
        write: fn(&mut ParticleSubEmitter) -> &mut Float3,
    ) -> Vec3Field {
        let axis = |index: usize| {
            self.field(
                0.0,
                move |rule| {
                    let vector = read(rule);
                    [vector.x, vector.y, vector.z][index]
                },
                move |rule, next| {
                    let vector = write(rule);
                    *[&mut vector.x, &mut vector.y, &mut vector.z][index] = next;
                },
            )
        };
        Vec3Field::new(axis(0), axis(1), axis(2)).minimum_axis_width(46.0)
    }

    fn color(&self, start: bool) -> ColorField {
        ColorField::new(self.field(
            Color::WHITE,
            move |value| {
                let rgba = if start {
                    value.start_color
                } else {
                    value.end_color
                };
                Color {
                    r: rgba.x,
                    g: rgba.y,
                    b: rgba.z,
                    a: rgba.w,
                }
            },
            move |value, color| {
                let rgba = Float4::new(
                    color.r.clamp(0.0, 1.0),
                    color.g.clamp(0.0, 1.0),
                    color.b.clamp(0.0, 1.0),
                    color.a.clamp(0.0, 1.0),
                );
                if start {
                    value.start_color = rgba;
                } else {
                    value.end_color = rgba;
                }
            },
        ))
        .show_alpha(true)
        .shows_inline_values(false)
    }

    fn number(
        &self,
        min: f32,
        max: f32,
        get: impl Fn(&ParticleSubEmitter) -> f32 + 'static,
        set: impl Fn(&mut ParticleSubEmitter, f32) + 'static,
    ) -> NumberField {
        NumberField::new(self.field(0.0, get, set))
            .size(TextFieldSize::Small)
            .range(Some(min), Some(max))
            .step(0.05)
    }

    fn integer(
        &self,
        max: f32,
        get: impl Fn(&ParticleSubEmitter) -> i64 + 'static,
        set: impl Fn(&mut ParticleSubEmitter, i64) + 'static,
    ) -> NumberField {
        NumberField::new(self.field(
            0.0,
            move |value| get(value) as f32,
            move |rule, value: f32| {
                set(rule, value.round() as i64);
            },
        ))
        .options(
            NumberFieldOptions {
                size: TextFieldSize::Small,
                min_value: Some(0.0),
                max_value: Some(max),
                step: Some(1.0),
                ..Default::default()
            }
            .decimals(0),
        )
    }
}

impl View for SubEmitterRuleCard {
    fn body(&self, _scope: &Scope) -> AnyView {
        let header = curve_row(
            8.0,
            vec![
                AnyView::new(
                    Text::new(format!("#{}", self.index + 1))
                        .semantic_font(SemanticFontRef::body_strong()),
                ),
                AnyView::new(Spacer::default()),
                AnyView::new(
                    EditorPanelIconButton::enabled(
                        ui_icons::action::x(),
                        localized("Remove rule"),
                        {
                            let editor = self.clone();
                            move || {
                                let mut rules = editor.binding.get();
                                if editor.index < rules.len() {
                                    rules.remove(editor.index);
                                    editor.binding.set(rules);
                                }
                            }
                        },
                    )
                    .frame_size(24.0, 24.0),
                ),
            ],
        )
        .frame_height(24.0);
        let trigger = self.field(
            ParticleSubEmitterTrigger::None,
            |rule| rule.trigger,
            |rule, value| rule.trigger = value,
        );
        let options = ParticleSubEmitterTrigger::ALL
            .into_iter()
            .map(|trigger| {
                let label = match trigger {
                    ParticleSubEmitterTrigger::None => "None",
                    ParticleSubEmitterTrigger::Death => "Death",
                    ParticleSubEmitterTrigger::Collision => "Collision",
                };
                SelectOption::new(trigger, localized(label), true)
            })
            .collect();
        let timing = curve_row(
            8.0,
            vec![
                compact_particle_field("Trigger", Select::new(trigger, options).width(112.0), 24.0),
                compact_particle_field(
                    "Count",
                    self.integer(
                        10_000.0,
                        |rule| rule.burst_count,
                        |rule, value| rule.burst_count = value,
                    ),
                    24.0,
                ),
                compact_particle_field(
                    "Chance",
                    self.number(
                        0.0,
                        1.0,
                        |rule| rule.probability,
                        |rule, value| rule.probability = value,
                    ),
                    24.0,
                ),
            ],
        );
        let motion = curve_row(
            8.0,
            vec![
                compact_particle_field(
                    "Depth",
                    self.integer(
                        16.0,
                        |rule| rule.max_depth,
                        |rule, value| rule.max_depth = value,
                    ),
                    24.0,
                ),
                compact_particle_field(
                    "Inherit",
                    self.number(
                        0.0,
                        10.0,
                        |rule| rule.inherit_velocity,
                        |rule, value| rule.inherit_velocity = value,
                    ),
                    24.0,
                ),
                compact_particle_field(
                    "Life",
                    self.number(
                        0.0001,
                        60.0,
                        |rule| rule.lifetime,
                        |rule, value| rule.lifetime = value,
                    ),
                    24.0,
                ),
            ],
        );
        let sizes = curve_row(
            8.0,
            vec![
                compact_particle_field(
                    "Start Size",
                    self.number(
                        0.0,
                        100.0,
                        |rule| rule.start_size,
                        |rule, value| rule.start_size = value,
                    ),
                    24.0,
                ),
                compact_particle_field(
                    "End Size",
                    self.number(
                        0.0,
                        100.0,
                        |rule| rule.end_size,
                        |rule, value| rule.end_size = value,
                    ),
                    24.0,
                ),
            ],
        );
        let colors = curve_row(
            8.0,
            vec![
                compact_particle_field("Start Color", self.color(true), 26.0),
                compact_particle_field("End Color", self.color(false), 26.0),
            ],
        );
        AnyView::new(
            curve_column(
                7.0,
                vec![
                    AnyView::new(header),
                    AnyView::new(timing),
                    AnyView::new(motion),
                    vector_particle_field(
                        "Velocity",
                        self.vector(|rule| rule.start_velocity, |rule| &mut rule.start_velocity),
                    ),
                    vector_particle_field(
                        "Random",
                        self.vector(
                            |rule| rule.velocity_randomness,
                            |rule| &mut rule.velocity_randomness,
                        ),
                    ),
                    AnyView::new(sizes),
                    AnyView::new(colors),
                ],
            )
            .padding(8.0)
            .frame_height(ParticleSubEmitterEditorLayout::RULE_HEIGHT)
            .semantic_background(SemanticColorRef::surface())
            .corner_radius(6.0)
            .clipped(),
        )
    }
}

fn compact_particle_field(label: &str, control: impl View + 'static, height: f32) -> AnyView {
    AnyView::new(
        curve_column(
            3.0,
            vec![
                AnyView::new(particle_caption(
                    localized(label),
                    SemanticColorRef::on_surface_muted(),
                )),
                AnyView::new(control.frame_height(height).clipped()),
            ],
        )
        .flex_with(1.0, 1.0, Some(0.0)),
    )
}

fn vector_particle_field(label: &str, control: Vec3Field) -> AnyView {
    AnyView::new(
        curve_row(
            8.0,
            vec![
                AnyView::new(
                    particle_caption(localized(label), SemanticColorRef::on_surface_muted())
                        .frame_width(66.0),
                ),
                AnyView::new(control.flex_with(1.0, 1.0, Some(0.0)).clipped()),
            ],
        )
        .frame_height(28.0),
    )
}

#[cfg(test)]
mod tests {
    use cove_ui_compose::State;

    use super::*;

    #[test]
    fn selected_key_tracks_moved_keyframe_across_the_curve() {
        let curve = State::new(ParticleCurve::Keyframes(default_keyframes()));
        let selection = State::new(None);
        let editor = CurveEditor {
            curve: curve.binding(),
            selection: selection.binding(),
            enabled: true,
        };
        editor.append();
        assert_eq!(selection.get(), Some(1));
        let graph = Rect::new(0.0, 0.0, 100.0, 50.0);
        let key = key_at(graph, Point::new(10.0, 5.0));
        assert_eq!(editor.update(2, |current| *current = key), Some(1));
        assert_eq!(selection.get(), Some(1));
        let ParticleCurve::Keyframes(keys) = curve.get() else {
            panic!("curve should remain editable");
        };
        assert_eq!(
            keys.iter().map(|key| key.time).collect::<Vec<_>>(),
            [0.0, 0.1, 0.5]
        );
        assert_eq!(keys[1].value, 0.9);

        editor.remove(2);
        editor.remove(1);
        let ParticleCurve::Keyframes(keys) = curve.get() else {
            panic!("curve should remain editable");
        };
        assert_eq!(keys.len(), 2);
    }

    #[test]
    fn graph_selects_existing_keys_and_inserts_empty_points() {
        let curve = State::new(ParticleCurve::Keyframes(default_keyframes()));
        let selection = State::new(None);
        let editor = CurveEditor {
            curve: curve.binding(),
            selection: selection.binding(),
            enabled: true,
        };
        let graph = Rect::new(0.0, 0.0, 100.0, 50.0);
        assert_eq!(
            editor.move_nearest_or_insert(graph, Point::new(2.0, 48.0)),
            Some(0)
        );
        assert_eq!(
            editor.move_nearest_or_insert(graph, Point::new(40.0, 5.0)),
            Some(1)
        );
        let ParticleCurve::Keyframes(keys) = curve.get() else {
            panic!("curve should remain editable");
        };
        assert_eq!(keys.len(), 3);
        assert_eq!(keys[1], ParticleCurveKeyframe::new(0.4, 0.9));
        assert_eq!(selection.get(), Some(1));
    }
}

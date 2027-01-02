//! Compact fields for the editor. One edit changes the caller's typed value
//! only when Craft reports a new value, including when a scrub is cancelled.
use crate::theme::{T, Type, font};
use craft::ui::contract::{Bind, Props, Show};
use craft::ui::text::{NumberField, NumberFit, TextField};
use egui::{Response, Ui, Widget, emath::Numeric};
use std::ops::RangeInclusive;

pub const LIVE_EDITS: &str = "anicraft.live_edits";

type NumberParser = std::sync::Arc<dyn Fn(&str) -> Option<f64> + Send + Sync>;

pub struct Number<'a, N> {
    value: &'a mut N,
    range: Option<RangeInclusive<f64>>,
    prefix: String,
    suffix: String,
    decimals: Option<usize>,
    least: Option<usize>,
    fixed: bool,
    explicit_plus: bool,
    floor_text: Option<String>,
    parser: Option<NumberParser>,
    speed: f64,
    name: String,
    immediate: bool,
}

impl<'a, N: Numeric> Number<'a, N> {
    pub fn new(value: &'a mut N) -> Self {
        Self {
            value,
            range: None,
            prefix: String::new(),
            suffix: String::new(),
            decimals: None,
            least: None,
            fixed: false,
            explicit_plus: false,
            floor_text: None,
            parser: None,
            speed: if N::INTEGRAL { 0.25 } else { 1.0 },
            name: String::new(),
            immediate: false,
        }
    }
    /// Editors with immediate host-owned focus use the same gestures as their
    /// slider or dialog (including submitting a dialog on focus loss).
    pub fn live(mut self) -> Self {
        self.immediate = true;
        self
    }
    /// The value is set in the face and colour its scope gives text (`override_font_id`,
    /// `override_text_color`), as the timeline's current frame is in the accent data face.
    /// Craft's NumberField chooses its own face and ink from its look, so such a readout keeps
    /// egui's field, which draws with the scope's style and keeps a value outside the range.
    pub fn scope_text_style(mut self) -> Self {
        self.immediate = true;
        self
    }
    pub fn name(mut self, label: &str) -> Self {
        self.name = label.to_owned();
        self
    }
    pub fn range<R: Numeric>(mut self, range: RangeInclusive<R>) -> Self {
        self.range = Some(range.start().to_f64()..=range.end().to_f64());
        self
    }
    pub fn max_decimals(mut self, count: usize) -> Self {
        self.decimals = Some(count);
        self
    }
    pub fn fixed_decimals(mut self, count: usize) -> Self {
        self.fixed = true;
        self.max_decimals(count)
    }
    /// The fewest decimals the value shows, in place of the ones its drag speed implies:
    /// `least_decimals(0)` writes a whole value without ".0" ("100 %") and keeps up to the
    /// maximum decimals for any other ("33.3 %").
    pub fn least_decimals(mut self, count: usize) -> Self {
        self.least = Some(count);
        self
    }
    pub fn speed(mut self, step: impl Into<f64>) -> Self {
        self.speed = step.into();
        self
    }
    pub fn prefix(mut self, text: impl Into<String>) -> Self {
        self.prefix = text.into();
        self
    }
    pub fn suffix(mut self, text: impl Into<String>) -> Self {
        self.suffix = text.into();
        self
    }
    /// Show positive values with a leading `+` (offsets from zero) and parse `+n` as absolute.
    pub fn explicit_plus(mut self) -> Self {
        self.explicit_plus = true;
        self
    }
    /// Text shown at the range's lower bound while not being edited (e.g. `"Auto"` for `0`).
    pub fn floor_text(mut self, text: impl Into<String>) -> Self {
        self.floor_text = Some(text.into());
        self
    }
    /// Fallback parser for domain spellings such as `"29.97 fps"`.
    pub fn parser(mut self, parse: impl Fn(&str) -> Option<f64> + Send + Sync + 'static) -> Self {
        self.parser = Some(std::sync::Arc::new(parse));
        self
    }
}

/// Craft's inner text part holds egui focus. Release only that part, so a
/// subsequent Undo reaches the editor even when a form has several fields.
fn finish_edit(response: &Response) {
    if craft::ui::runtime::focus::is_focused(&response.ctx, response.id) {
        response.ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    }
}

/// A discrete step, such as an accessibility action, is a complete edit
/// even when the control stays focused for the next step.
pub fn number_committed(ctx: &egui::Context) -> bool {
    let key = egui::Id::unique(("anicraft_number_commit", ctx.viewport_id()));
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(key)) == Some(pass)
}

/// Whether `id`'s prefix drag updated or cancelled its value on the current pass.
pub fn prefix_scrubbed(ctx: &egui::Context, id: egui::Id) -> bool {
    let key = id.with(("anicraft_prefix_scrub_pass", ctx.viewport_id()));
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(key)) == Some(pass)
}

fn mark_prefix_scrub(ctx: &egui::Context, id: egui::Id) {
    let key = id.with(("anicraft_prefix_scrub_pass", ctx.viewport_id()));
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| d.insert_temp(key, pass));
}

fn prefix_press_origin(ui: &Ui, resp: &Response, fallback: egui::Pos2) -> egui::Pos2 {
    let from_global = ui.ctx().layer_transform_from_global(resp.layer_id);
    let to_local = |p: egui::Pos2| from_global.map_or(p, |t| t * p);
    let raw_origin = ui.input(|i| {
        i.pointer.press_origin().or_else(|| {
            i.events.iter().find_map(|e| match *e {
                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: true, .. } => Some(pos),
                _ => None,
            })
        })
    });
    raw_origin.map(to_local).or_else(|| resp.interact_pointer_pos()).unwrap_or(fallback)
}

/// Scrub state while the pointer drags on a [`Number`] prefix area.
#[derive(Clone, Copy, Default)]
struct PrefixScrub {
    start: f64,
    acc: f64,
    origin: egui::Pos2,
    last_pos: egui::Pos2,
    moved: bool,
}

/// Scrub state while the pointer drags on a [`Number`] field body.
#[derive(Clone, Copy, Default)]
struct FieldScrub {
    start: f64,
    origin_x: f32,
}

impl<N: Numeric> Widget for Number<'_, N> {
    fn ui(self, ui: &mut Ui) -> Response {
        // Array preview history observes egui's drag id and text focus on each
        // individual event. Keep those edits live, including the first motion.
        if self.immediate || ui.stack().iter().any(|node| node.tags().contains(LIVE_EDITS)) {
            use crate::a11y::Named;
            let digits = if N::INTEGRAL { 0 } else { self.decimals.unwrap_or(3) };
            let least = if self.fixed { digits } else { self.least.unwrap_or_else(|| (-self.speed.log10()).ceil() as usize).min(digits) };
            let floor = self.range.as_ref().map(|r| (*r.start()).min(*r.end()));
            let custom_fmt = self.floor_text.is_some() || self.explicit_plus;
            let mut field = egui::DragValue::new(self.value).speed(self.speed);
            if !custom_fmt {
                field = field.prefix(self.prefix.clone()).suffix(self.suffix.clone());
            }
            if let Some(range) = self.range.clone() {
                field = field.range(range).clamp_existing_to_range(false);
            }
            if let Some(d) = self.decimals {
                field = if self.fixed { field.fixed_decimals(d) } else { field.max_decimals(d) };
            }
            if let Some(l) = self.least.filter(|_| !self.fixed) {
                field = field.min_decimals(l);
            }
            if custom_fmt {
                let floor_text = self.floor_text.clone();
                let explicit_plus = self.explicit_plus;
                let prefix = self.prefix;
                let suffix = self.suffix;
                let fixed = self.fixed;
                field = field.custom_formatter(move |v, _| {
                    if let (Some(label), Some(lo)) = (&floor_text, floor)
                        && v <= lo
                    {
                        return format!("{prefix}{label}{suffix}");
                    }
                    let mut s = if fixed { format!("{v:.digits$}") } else { egui::emath::format_with_decimals_in_range(v, least..=digits) };
                    if explicit_plus && v > 0.0 && !s.starts_with(['+', '-']) && s.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
                        s.insert(0, '+');
                    }
                    format!("{prefix}{s}{suffix}")
                });
            }
            let floor_match = self.floor_text.zip(floor);
            if floor_match.is_some() || self.parser.is_some() {
                let parser = self.parser;
                field = field.custom_parser(move |s| {
                    if let Some((ref label, lo)) = floor_match
                        && s.trim().eq_ignore_ascii_case(label)
                    {
                        return Some(lo);
                    }
                    if let Some(ref p) = parser {
                        return p(s);
                    }
                    s.trim().parse::<f64>().ok()
                });
            }
            let response = ui.add(field);
            return if self.name.is_empty() { response } else { response.named(&self.name) };
        }
        let old = self.value.to_f64();
        let digits = if N::INTEGRAL { 0 } else { self.decimals.unwrap_or(3) };
        let minimum = if self.fixed { digits } else { self.least.unwrap_or_else(|| (-self.speed.log10()).ceil() as usize).min(digits) };
        let floor = self.range.as_ref().map(|r| (*r.start()).min(*r.end()));
        let mut number = if let (Some(label), Some(lo)) = (&self.floor_text, floor)
            && old <= lo
        {
            label.clone()
        } else {
            let mut s = if self.fixed { format!("{old:.digits$}") } else { egui::emath::format_with_decimals_in_range(old, minimum..=digits) };
            if self.explicit_plus && old > 0.0 && !s.starts_with(['+', '-']) && s.bytes().any(|b| b.is_ascii_digit() && b != b'0') {
                s.insert(0, '+');
            }
            s
        };
        number.push_str(&self.suffix);
        let width = |s: &str| ui.painter().layout_no_wrap(s.to_owned(), font(Type::Data), T.text).size().x;
        let prefix_width = if self.prefix.is_empty() { 0. } else { width(&self.prefix) };
        let size = egui::vec2(width(&number) + prefix_width + 2. * ui.spacing().button_padding.x, ui.spacing().interact_size.y);
        let (id, mut rect) = ui.allocate_space(size.max(ui.spacing().interact_size));
        let mut shown = old;
        let mut prefix_resp = None;
        let mut focus_from_prefix = false;
        let mut prefix_committed = false;
        let mut prefix_escaped = false;
        if prefix_width > 0. {
            let mut label = rect;
            label.max.x = label.left() + prefix_width;
            // In the flat palette a prefix shares the well with its value.
            // Keep it outside the outline when the palette outlines fields.
            let flat = !T.control_outline && !T.control_hairline;
            let (offset, ink) = if flat {
                ui.painter().rect_filled(rect, T.rc(), T.header);
                (ui.spacing().button_padding.x.min(ui.spacing().item_spacing.x), T.text)
            } else {
                (0.0, T.text_dim)
            };
            ui.painter().text(label.left_center() + egui::vec2(offset, 0.0), egui::Align2::LEFT_CENTER, self.prefix, font(Type::Data), ink);
            // Sense::drag without FOCUSABLE starts on primary press without adding a duplicate
            // Click/Focus node in AccessKit: horizontal travel scrubs the number, a stationary
            // click focuses the field.
            let resp = ui.interact(label, id.with("prefix"), egui::Sense::drag() - egui::Sense::FOCUSABLE);
            let state_key = id.with("prefix_scrub");
            let from_global = ui.ctx().layer_transform_from_global(resp.layer_id);
            let to_local = |p: egui::Pos2| from_global.map_or(p, |t| t * p);
            if resp.hovered() && ui.is_enabled() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            }
            if resp.drag_started_by(egui::PointerButton::Primary) {
                let origin = prefix_press_origin(ui, &resp, label.center());
                ui.data_mut(|d| d.insert_temp(state_key, PrefixScrub { start: old, acc: 0.0, origin, last_pos: origin, moved: false }));
            }
            if let Some(mut state) = ui.data(|d| d.get_temp::<PrefixScrub>(state_key)) {
                let escaped = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
                    || craft::ui::runtime::keys::with_window_intents(ui.ctx(), false, |queue| queue.take(craft::ui::runtime::keys::Intent::Cancel));
                let apply_move = |state: &mut PrefixScrub, pos: egui::Pos2, shown: &mut f64| {
                    if !state.moved && pos.distance(state.origin) >= 3.0 {
                        state.moved = true;
                    }
                    if !state.moved {
                        return false;
                    }
                    let dx = f64::from(pos.x - state.last_pos.x);
                    state.last_pos = pos;
                    if dx == 0.0 {
                        return false;
                    }
                    if craft::ui::runtime::focus::is_focused(ui.ctx(), id) {
                        ui.ctx().memory_mut(|m| {
                            if let Some(focused) = m.focused() {
                                m.surrender_focus(focused);
                            }
                        });
                    }
                    let mods = ui.input(|i| i.modifiers);
                    // Alt (fine) wins over Shift (coarse), matching Craft's ValueDrag.
                    let scale = if mods.alt {
                        0.1
                    } else if mods.shift {
                        10.0
                    } else {
                        1.0
                    };
                    state.acc += dx * self.speed * scale;
                    *shown = if state.acc.abs() <= 1e-9 {
                        state.start
                    } else {
                        let mut next = state.start + state.acc;
                        if let Some(range) = &self.range {
                            next = next.clamp(*range.start(), *range.end());
                        }
                        if N::INTEGRAL {
                            next = next.round();
                        } else {
                            let factor = 10_f64.powi(digits as i32);
                            next = (next * factor).round() / factor;
                        }
                        // Re-clamp after rounding so a fractional bound (e.g. 10.6 with 0 decimals)
                        // cannot round past the limit.
                        if let Some(range) = &self.range {
                            next = if N::INTEGRAL {
                                let (lo, hi) = (range.start().ceil(), range.end().floor());
                                if lo <= hi { next.clamp(lo, hi) } else { next.clamp(*range.start(), *range.end()) }
                            } else {
                                next.clamp(*range.start(), *range.end())
                            };
                        }
                        next
                    };
                    true
                };
                if escaped {
                    shown = state.start;
                    prefix_escaped = true;
                    mark_prefix_scrub(ui.ctx(), id);
                    ui.data_mut(|d| d.remove_temp::<PrefixScrub>(state_key));
                } else if resp.dragged_by(egui::PointerButton::Primary) {
                    if let Some(pos) = resp.interact_pointer_pos()
                        && apply_move(&mut state, pos, &mut shown)
                    {
                        mark_prefix_scrub(ui.ctx(), id);
                    }
                    ui.data_mut(|d| d.insert_temp(state_key, state));
                } else if resp.drag_stopped_by(egui::PointerButton::Primary) {
                    let release_pos = ui
                        .input(|i| {
                            i.events.iter().rev().find_map(|e| match *e {
                                egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. } => Some(pos),
                                _ => None,
                            })
                        })
                        .map(to_local)
                        .or_else(|| resp.interact_pointer_pos());
                    if let Some(pos) = release_pos
                        && apply_move(&mut state, pos, &mut shown)
                    {
                        mark_prefix_scrub(ui.ctx(), id);
                    }
                    ui.data_mut(|d| d.remove_temp::<PrefixScrub>(state_key));
                    if state.moved {
                        prefix_committed = true;
                    } else if release_pos.is_none_or(|p| label.contains(p)) {
                        focus_from_prefix = true;
                    }
                } else if resp.drag_stopped() || !ui.input(|i| i.pointer.button_down(egui::PointerButton::Primary)) {
                    ui.data_mut(|d| d.remove_temp::<PrefixScrub>(state_key));
                }
            }
            prefix_resp = Some(resp);
            rect.min.x = label.max.x;
        }
        let step = self.speed.max(10_f64.powf(-(digits as f64)));
        let range = self.range;
        let mut field = NumberField::named(self.name, Bind::bound(&mut shown))
            .id(id)
            .fit(NumberFit::Value)
            .step(step)
            .scrub_step(self.speed)
            .max_decimals(digits)
            .submits()
            .cancel_rejected_submit()
            .select_on_focus();
        if focus_from_prefix {
            field = field.request_focus(craft::ui::runtime::focus::FocusRequest::Take);
        }
        if let Some(range) = range.clone() {
            field = field.range(range);
        }
        if minimum > 0 && (self.fixed || format!("{old:.minimum$}").parse::<f64>() == Ok(old)) {
            field = field.fixed_decimals(minimum);
        }
        if N::INTEGRAL {
            field = field.whole_only(true);
        }
        if self.explicit_plus {
            field = field.explicit_plus();
        }
        if let Some(ref label) = self.floor_text {
            field = field.floor_text(label.clone());
        }
        let floor_match = self.floor_text.zip(floor);
        if self.parser.is_some() || floor_match.is_some() {
            let mut codec = craft::behavior::NumberCodec::new(craft::behavior::Reader::new(), digits);
            if self.fixed {
                codec = codec.fixed();
            } else if minimum > 0 {
                codec = codec.at_least(minimum);
            }
            let parser = self.parser;
            codec = codec.or_parse(move |s| {
                if let Some((ref label, lo)) = floor_match
                    && s.trim().eq_ignore_ascii_case(label)
                {
                    return Some(lo);
                }
                parser.as_ref().and_then(|p| p(s))
            });
            field = field.codec(codec);
        }
        if !self.suffix.is_empty() {
            field = field.unit(self.suffix.trim().to_owned());
        }
        let edit = field.show_at(ui, rect).edit;
        let mut r = edit.response;
        let scrub_key = id.with("field_scrub_start");
        let focused = craft::ui::runtime::focus::is_focused(ui.ctx(), id);
        if r.drag_started() && !focused {
            let origin = prefix_press_origin(ui, &r, rect.center());
            ui.data_mut(|d| d.insert_temp(scrub_key, FieldScrub { start: old, origin_x: origin.x }));
        }
        if let Some(scrub) = ui.data(|d| d.get_temp::<FieldScrub>(scrub_key)) {
            let from_global = ui.ctx().layer_transform_from_global(r.layer_id);
            let to_local = |p: egui::Pos2| from_global.map_or(p, |t| t * p);
            let current_pos = r.interact_pointer_pos().or_else(|| {
                ui.input(|i| {
                    i.events
                        .iter()
                        .rev()
                        .find_map(|e| match *e {
                            egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed: false, .. }
                            | egui::Event::PointerMoved(pos) => Some(pos),
                            _ => None,
                        })
                        .or_else(|| i.pointer.latest_pos())
                })
                .map(to_local)
            });
            let travel_zero = current_pos.is_some_and(|p| (p.x - scrub.origin_x).abs() <= 1e-3);
            if travel_zero {
                let scrub_decimals = digits.min(12).max(craft::behavior::decimals_for_step(step));
                let factor = 10_f64.powi(scrub_decimals as i32);
                let mut rounded_start = (scrub.start * factor).round() / factor;
                if let Some(range) = &range {
                    let (lo, hi) = (range.start().min(*range.end()), range.start().max(*range.end()));
                    if (lo..=hi).contains(&scrub.start) {
                        rounded_start = rounded_start.clamp(lo, hi);
                    }
                }
                if (shown - rounded_start).abs() <= 1e-9 {
                    shown = scrub.start;
                }
            }
            if !r.dragged() || focused || edit.events.committed().is_some() || edit.escaped {
                // Craft's field reports no drag stop of its own. The release is in this pass: a scrub left over from
                // a pass the field did not show in ends without one.
                if !r.dragged() && !focused && !edit.escaped && ui.input(|i| i.pointer.primary_released()) {
                    r.flags.insert(egui::response::Flags::DRAG_STOPPED);
                }
                ui.data_mut(|d| d.remove_temp::<FieldScrub>(scrub_key));
            }
        }
        if prefix_escaped || edit.escaped {
            // A scrub or draft Escape was handled by this field: consume any
            // Escape re-injected for window handlers so an enclosing window or
            // flyout does not also close on the same key press.
            ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
            let pass = ui.ctx().cumulative_pass_nr();
            ui.data_mut(|d| d.insert_temp(id.with("escaped"), pass));
        }
        if (edit.submitted && !edit.unparsed) || edit.rejected {
            finish_edit(&r);
            let pass = ui.ctx().cumulative_pass_nr();
            ui.data_mut(|d| d.insert_temp(r.id.with("submitted"), pass));
        }
        if edit.events.committed().is_some() || prefix_committed {
            let key = egui::Id::unique(("anicraft_number_commit", ui.ctx().viewport_id()));
            let pass = ui.ctx().cumulative_pass_nr();
            ui.data_mut(|d| d.insert_temp(key, pass));
        }
        if shown != old && shown.is_finite() {
            *self.value = N::from_f64(if N::INTEGRAL { shown.round() } else { shown });
            if self.value.to_f64() != old {
                r.mark_changed();
            }
        }
        if let Some(prefix) = prefix_resp {
            r = r.union(prefix);
        }
        r
    }
}

/// A single-line editor. Names, paths and search expressions have no implicit
/// length limit. A document field can supply its own limit.
pub struct Input<'a> {
    field: TextField<'a>,
    width: f32,
    height: Option<f32>,
    key: Option<egui::IdSalt>,
}

impl<'a> Input<'a> {
    pub fn new(value: &'a mut String) -> Self {
        Self {
            field: TextField::new("", Bind::bound(value)).look(craft::ui::text::FieldLook::Quiet).limit(None).keeps_on_escape().submits(),
            width: f32::INFINITY,
            height: None,
            key: None,
        }
    }
    /// A stable identity, so focus and the edit in progress survive the row being rebuilt.
    pub fn persistent_id(mut self, key: impl egui::AsIdSalt) -> Self {
        self.key = Some(egui::IdSalt::new(key));
        self
    }
    /// Give the editor the keyboard as it opens, before Craft processes the first edit.
    pub fn focus_once(mut self, pending: bool) -> Self {
        if pending {
            self.field = self.field.request_focus(craft::ui::runtime::focus::FocusRequest::Take);
        }
        self
    }
    /// When `once` is true, give the field focus and select its text. Typing replaces the offered name.
    pub fn focus_selected_once(mut self, once: bool) -> Self {
        self.field = self.field.select_all(once);
        self.focus_once(once)
    }
    /// Selects the whole text in a pass where `on` is true, before that pass's typing, without asking for focus: a field
    /// that replaces its text as focus arrives (the zoom's bare number, #1094) selects the new text in the next pass.
    pub fn select_all(mut self, on: bool) -> Self {
        self.field = self.field.select_all(on);
        self
    }
    pub fn name(mut self, name: &str) -> Self {
        self.field = self.field.label(name.to_owned());
        self
    }
    pub fn desired_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }
    pub fn hint_text(mut self, hint: impl Into<egui::WidgetText>) -> Self {
        self.field = self.field.placeholder(hint.into().text().to_owned());
        self
    }
    pub fn char_limit(mut self, limit: usize) -> Self {
        self.field = self.field.limit(limit);
        self
    }
    pub fn mono(mut self) -> Self {
        self.field = self.field.mono();
        self
    }
    /// A prominent field, as the command palette's: the heading's type, with room for its line.
    pub fn heading(mut self, height: f32) -> Self {
        self.field = self.field.role(craft::theme::TypeRole::Heading);
        self.height = Some(height);
        self
    }
    /// A field that fits a row `height` tall: an inline rename over a list row's name (the Library's), where the
    /// standard control height would spill onto the next row.
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }
    pub fn invalid(mut self, reason: &str) -> Self {
        self.field = self.field.unparsed(reason.to_owned());
        self
    }
}

impl Widget for Input<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let width = self.width.min(ui.available_width()).max(ui.spacing().interact_size.x);
        let (auto, rect) = ui.allocate_space(egui::vec2(width, self.height.unwrap_or(ui.spacing().interact_size.y)));
        let id = self.key.map_or(auto, |key| ui.make_persistent_id(key));
        let edit = self.field.id(id).show_at(ui, rect);
        let mut response = edit.response;
        if edit.events.landed().is_some() {
            response.mark_changed();
        }
        // Craft keeps the text on Escape (`keeps_on_escape`) and reports the Escape (`escaped`), which may come a pass
        // before the text part lets the focus go; the key itself reaches egui only in the next pass
        // (interface::EditorKeys). The fact is kept until the edit ends, so `escaped` answers in that pass.
        let seen = response.id.with("escape_seen");
        if edit.escaped {
            ui.data_mut(|d| d.insert_temp(seen, true));
        } else if response.gained_focus() {
            ui.data_mut(|d| d.remove_temp::<bool>(seen));
        }
        let menu_key = response.id.with("edit_menu_pending");
        let overlay = super::overlay_open(ui.ctx());
        let focused = craft::ui::runtime::focus::is_focused(ui.ctx(), response.id);
        let deferred_end = if edit.text_lost_focus && overlay && !edit.submitted {
            // Focus stays on the closing EditMenu until end_pass restores it to the field
            // (or drops it after an outside click). Wait one pass before reporting edit_ended.
            ui.data_mut(|d| d.insert_temp(menu_key, true));
            false
        } else if !overlay && ui.data(|d| d.get_temp::<bool>(menu_key)).unwrap_or(false) {
            ui.data_mut(|d| d.remove_temp::<bool>(menu_key));
            !focused
        } else {
            if focused {
                ui.data_mut(|d| d.remove_temp::<bool>(menu_key));
            }
            false
        };
        if edit.submitted || (edit.text_lost_focus && !overlay) || deferred_end {
            let pass = ui.ctx().cumulative_pass_nr();
            let by_escape = ui.data_mut(|d| d.remove_temp::<bool>(seen)).unwrap_or(false) && !edit.submitted;
            ui.data_mut(|d| {
                d.insert_temp(response.id.with("edit_ended"), pass);
                if by_escape {
                    d.insert_temp(response.id.with("escaped"), pass);
                }
            });
        }
        if edit.submitted {
            finish_edit(&response);
            let pass = ui.ctx().cumulative_pass_nr();
            ui.data_mut(|d| d.insert_temp(response.id.with("submitted"), pass));
        }
        response
    }
}

/// A single-line draft becomes final on submission or when its text part loses focus.
pub fn edit_ended(response: &Response) -> bool {
    let ctx = &response.ctx;
    ctx.data(|d| d.get_temp::<u64>(response.id.with("edit_ended"))) == Some(ctx.cumulative_pass_nr())
}

/// True if Escape ended the edit in this pass. The caller can discard its draft.
pub fn escaped(response: &Response) -> bool {
    let ctx = &response.ctx;
    ctx.data(|d| d.get_temp::<u64>(response.id.with("escaped"))) == Some(ctx.cumulative_pass_nr())
}

/// The editor also contains native single-line fields with custom selections.
pub fn entered(response: &Response) -> bool {
    let ctx = &response.ctx;
    let submitted = ctx.data(|d| d.get_temp::<u64>(response.id.with("submitted")));
    submitted == Some(ctx.cumulative_pass_nr()) || (response.lost_focus() && ctx.input(|i| i.key_pressed(egui::Key::Enter)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The command palette's field is the heading-height variant: it takes the room it was
    /// given, a plain `Input` keeps the row height, and both name themselves for assistive tech.
    #[test]
    fn the_heading_input_takes_its_own_height_and_a_plain_one_keeps_the_row() {
        let ctx = egui::Context::default();
        let (mut plain, mut big) = (String::new(), String::new());
        let (mut plain_rect, mut big_rect, mut row) = (egui::Rect::NOTHING, egui::Rect::NOTHING, 0.0);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            row = ui.spacing().interact_size.y;
            plain_rect = ui.add(Input::new(&mut plain).name("Plain")).rect;
            big_rect = ui.add(Input::new(&mut big).heading(row * 1.4).name("Command palette")).rect;
        });
        out.textures_delta.clear();
        assert!((plain_rect.height() - row).abs() < 0.5, "plain keeps the row height: {} vs {row}", plain_rect.height());
        assert!((big_rect.height() - row * 1.4).abs() < 0.5, "heading takes its height: {}", big_rect.height());
    }

    /// A salted field retains its identity when earlier controls change.
    #[test]
    fn a_salted_input_keeps_its_identity_when_its_row_is_rebuilt() {
        let ctx = egui::Context::default();
        let mut text = String::from("Layer 1");
        let (mut salted, mut auto) = (Vec::new(), Vec::new());
        for before in [0, 2] {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                for i in 0..before {
                    ui.label(format!("row {i}"));
                }
                salted.push(ui.add(Input::new(&mut text).persistent_id(("layer", 7)).name("Layer name")).id);
                auto.push(ui.add(Input::new(&mut text).name("Layer name")).id);
            });
            out.textures_delta.clear();
        }
        assert_eq!(salted[0], salted[1], "the salted field keeps its identity with widgets added before it");
        assert_ne!(auto[0], auto[1], "an unsalted field's identity follows its place in the row");
    }

    /// Clicking a number field's prefix focuses the field for typing, and dragging horizontally on
    /// the prefix scrubs the value and commits on release (Escape restores the starting value).
    #[test]
    fn number_prefix_clicks_to_focus_and_drags_to_scrub() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 120.));
        let mut value = 10.0_f32;
        let run = |value: &mut f32, events: Vec<egui::Event>| {
            let (mut whole_rect, mut committed) = (egui::Rect::NOTHING, false);
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                whole_rect = ui.add(Number::new(value).prefix("X ").speed(1.0).range(0.0..=500.0).max_decimals(1).name("Position X")).rect;
                committed = number_committed(ui.ctx());
            });
            out.textures_delta.clear();
            let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
            (whole_rect, committed, nodes)
        };
        let _ = run(&mut value, vec![]);
        let (whole_rect, _, nodes) = run(&mut value, vec![]);
        // The prefix itself must not add an unnamed clickable/focusable AccessKit node.
        let bad_nodes: Vec<_> = nodes
            .iter()
            .filter(|(_, n)| {
                (n.supports_action(egui::accesskit::Action::Click) || n.supports_action(egui::accesskit::Action::Focus))
                    && n.label().is_none_or(str::is_empty)
                    && n.role() == egui::accesskit::Role::Unknown
            })
            .collect();
        assert!(bad_nodes.is_empty(), "prefix must not add unnamed focus/click nodes: {bad_nodes:?}");
        // Click on the prefix ("X " at the left edge of whole_rect).
        let prefix_pt = egui::pos2(whole_rect.left() + 4.0, whole_rect.center().y);
        let press =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        run(&mut value, vec![egui::Event::PointerMoved(prefix_pt), press(prefix_pt, true)]);
        run(&mut value, vec![press(prefix_pt, false)]);
        run(&mut value, vec![]);
        // Typing replaces the focused, selected value and Enter submits it.
        run(&mut value, vec![egui::Event::Text("42".into())]);
        run(
            &mut value,
            vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        );
        run(&mut value, vec![]);
        assert!((value - 42.0).abs() < 0.01, "clicking the prefix focused the field for typing ({value})");
        // Dragging on the prefix scrubs the value and commits on release.
        let end_pt = prefix_pt + egui::vec2(25.0, 0.0);
        run(&mut value, vec![egui::Event::PointerMoved(prefix_pt), press(prefix_pt, true)]);
        run(&mut value, vec![egui::Event::PointerMoved(end_pt)]);
        assert!(value > 42.0, "dragging on the prefix increased the value ({value})");
        let (_, committed, _) = run(&mut value, vec![press(end_pt, false)]);
        assert!(committed, "releasing a prefix drag commits the edit");
        let after_drag = value;
        // Escape during a prefix drag cancels and restores the value.
        run(&mut value, vec![egui::Event::PointerMoved(prefix_pt), press(prefix_pt, true)]);
        run(&mut value, vec![egui::Event::PointerMoved(end_pt)]);
        assert!(value > after_drag, "second drag moved the value ({value} vs {after_drag})");
        run(
            &mut value,
            vec![egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        );
        run(&mut value, vec![press(end_pt, false)]);
        assert!((value - after_drag).abs() < 0.01, "Escape during prefix drag restored {after_drag} (got {value})");
    }

    /// Prefix drag gives Alt precedence over Shift, preserves the initial distance from the press
    /// origin on slow drags, and clamps again after rounding to fractional bounds.
    #[test]
    fn number_prefix_drag_alt_precedence_origin_travel_and_post_round_clamp() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 120.));
        let press = |pos, pressed, modifiers| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers };
        // 1. Slow drag crossing the 3 pt threshold counts total travel from the press origin (not losing first points).
        let mut value = 0.0_f32;
        let run = |value: &mut f32, range: RangeInclusive<f32>, decimals: usize, mut events: Vec<egui::Event>, modifiers: egui::Modifiers| {
            let mut whole_rect = egui::Rect::NOTHING;
            events.insert(0, egui::Event::ModifiersChanged(modifiers));
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                whole_rect = ui.add(Number::new(value).prefix("min ").speed(1.0).range(range.clone()).max_decimals(decimals).name("Limit")).rect;
            });
            out.textures_delta.clear();
            whole_rect
        };
        let rect = run(&mut value, -100.0..=500.0, 1, vec![], egui::Modifiers::NONE);
        let origin = egui::pos2(rect.left() + 6.0, rect.center().y);
        run(
            &mut value,
            -100.0..=500.0,
            1,
            vec![egui::Event::PointerMoved(origin), press(origin, true, egui::Modifiers::NONE)],
            egui::Modifiers::NONE,
        );
        // Move 2 pt (below threshold), then +2 pt (crosses 3 pt with total travel = 4 pt).
        run(&mut value, -100.0..=500.0, 1, vec![egui::Event::PointerMoved(origin + egui::vec2(2.0, 0.0))], egui::Modifiers::NONE);
        assert!((value - 0.0).abs() < 1e-4, "below 3 pt threshold does not scrub yet");
        run(&mut value, -100.0..=500.0, 1, vec![egui::Event::PointerMoved(origin + egui::vec2(4.0, 0.0))], egui::Modifiers::NONE);
        assert!((value - 4.0).abs() < 0.01, "first scrub uses total travel from press origin (got {value})");
        run(&mut value, -100.0..=500.0, 1, vec![press(origin + egui::vec2(4.0, 0.0), false, egui::Modifiers::NONE)], egui::Modifiers::NONE);
        // 2. Shift + Alt slows down (Alt wins, ×0.1), matching Craft's NumberField.
        let both = egui::Modifiers { alt: true, shift: true, ..egui::Modifiers::NONE };
        value = 10.0;
        run(&mut value, -100.0..=500.0, 1, vec![egui::Event::PointerMoved(origin), press(origin, true, both)], both);
        run(&mut value, -100.0..=500.0, 1, vec![egui::Event::PointerMoved(origin + egui::vec2(10.0, 0.0))], both);
        assert!((value - 11.0).abs() < 0.01, "Shift+Alt scales by 0.1 (10 + 10*0.1 = 11, got {value})");
        run(&mut value, -100.0..=500.0, 1, vec![press(origin + egui::vec2(10.0, 0.0), false, both)], both);
        // 3. Fractional upper bound 10.6 with max_decimals(0) does not round up to 11.
        value = 0.0;
        run(&mut value, -100.0..=10.6, 0, vec![egui::Event::PointerMoved(origin), press(origin, true, egui::Modifiers::NONE)], egui::Modifiers::NONE);
        run(&mut value, -100.0..=10.6, 0, vec![egui::Event::PointerMoved(origin + egui::vec2(50.0, 0.0))], egui::Modifiers::NONE);
        assert!(value <= 10.6 + 1e-5, "rounded value stayed clamped to 10.6 (got {value})");
        run(&mut value, -100.0..=10.6, 0, vec![press(origin + egui::vec2(50.0, 0.0), false, egui::Modifiers::NONE)], egui::Modifiers::NONE);
    }

    /// Returning a prefix drag to zero travel restores the exact starting value (even with
    /// decimals rounded for display), and fast drags capture movement arriving on the press or
    /// release frame.
    #[test]
    fn number_prefix_drag_keeps_exact_start_on_zero_travel_and_captures_fast_press_and_release() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 120.));
        let press =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let run = |value: &mut f32, speed: f64, decimals: usize, events: Vec<egui::Event>| {
            let (mut whole_rect, mut committed) = (egui::Rect::NOTHING, false);
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                whole_rect = ui.add(Number::new(value).prefix("max ").speed(speed).range(-360.0..=360.0).max_decimals(decimals).name("Max")).rect;
                committed = number_committed(ui.ctx());
            });
            out.textures_delta.clear();
            (whole_rect, committed)
        };
        let mut value = 90.4_f32;
        let (rect, _) = run(&mut value, 0.5, 0, vec![]);
        let origin = egui::pos2(rect.left() + 6.0, rect.center().y);

        // 1. Fractional starting value (90.4 with 0 decimals): dragging inward then back to zero
        // travel restores exact 90.4 rather than rounding to 90.
        run(&mut value, 0.5, 0, vec![egui::Event::PointerMoved(origin), press(origin, true)]);
        run(&mut value, 0.5, 0, vec![egui::Event::PointerMoved(origin - egui::vec2(20.0, 0.0))]);
        assert!((value - 80.0).abs() < 1e-4, "dragged inward to 80 (got {value})");
        run(&mut value, 0.5, 0, vec![egui::Event::PointerMoved(origin)]);
        assert!((value - 90.4).abs() < 1e-4, "returning to start restored exact 90.4 (got {value})");
        let (_, committed) = run(&mut value, 0.5, 0, vec![press(origin, false)]);
        assert!(committed);
        assert!((value - 90.4).abs() < 1e-4, "release kept exact 90.4 (got {value})");

        // 2. Press + initial movement in one RawInput, then final movement + release in one frame.
        // Craft's one-press hook splits events after a press onto the next pass, so run one empty
        // repaint pass to deliver any held movement before checking the live value.
        value = 10.0;
        let mid = origin + egui::vec2(12.0, 0.0);
        let end = origin + egui::vec2(18.0, 0.0);
        run(&mut value, 1.0, 1, vec![egui::Event::PointerMoved(origin), press(origin, true), egui::Event::PointerMoved(mid)]);
        run(&mut value, 1.0, 1, vec![]);
        assert!((value - 22.0).abs() < 0.01, "press+move applied full 12 pt travel (got {value})");
        let (_, committed) = run(&mut value, 1.0, 1, vec![egui::Event::PointerMoved(end), press(end, false)]);
        assert!(committed, "move+release committed");
        assert!((value - 28.0).abs() < 0.01, "move+release applied final 6 pt travel (got {value})");

        // 3. Quick flick: press on frame 1, move + release on frame 2.
        value = 10.0;
        let flick_end = origin + egui::vec2(8.0, 0.0);
        run(&mut value, 1.0, 1, vec![egui::Event::PointerMoved(origin), press(origin, true)]);
        let (_, committed) = run(&mut value, 1.0, 1, vec![egui::Event::PointerMoved(flick_end), press(flick_end, false)]);
        assert!(committed, "quick flick committed as drag");
        assert!((value - 18.0).abs() < 0.01, "quick flick applied 8 pt travel on release (got {value})");

        // 4. When press and initial movement arrive in a single unsplit egui pass, the scrub origin
        // is the press position (not the post-movement interact_pointer_pos).
        let raw_ctx = egui::Context::default();
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(40.0, 24.0));
        let p0 = egui::pos2(16.0, 22.0);
        let p1 = egui::pos2(28.0, 22.0);
        raw_ctx
            .run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                let _ = ui.interact(rect, egui::Id::unique("raw_prefix"), egui::Sense::drag() - egui::Sense::FOCUSABLE);
            })
            .textures_delta
            .clear();
        let (mut captured_origin, mut interact_pos) = (None, None);
        raw_ctx
            .run_ui(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events: vec![egui::Event::PointerMoved(p0), press(p0, true), egui::Event::PointerMoved(p1)],
                    ..Default::default()
                },
                |ui| {
                    let r = ui.interact(rect, egui::Id::unique("raw_prefix"), egui::Sense::drag() - egui::Sense::FOCUSABLE);
                    assert!(r.drag_started_by(egui::PointerButton::Primary));
                    captured_origin = Some(prefix_press_origin(ui, &r, rect.center()));
                    interact_pos = r.interact_pointer_pos();
                },
            )
            .textures_delta
            .clear();
        assert_eq!(interact_pos, Some(p1), "interact_pointer_pos reflects post-movement position");
        assert_eq!(captured_origin, Some(p0), "prefix_press_origin keeps the press position");
    }

    /// Dragging the NumberField itself (not its prefix) inward and back to its drag start returns
    /// the exact starting decimal value unchanged rather than rounding it to display decimals,
    /// while explicit typing still writes the typed rounded value.
    #[test]
    fn number_field_drag_preserves_exact_decimal_start_when_returned() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 120.));
        let press =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };

        // 1. Value 90.4 with 0 decimals and a prefix ("max "): drag on the number box itself.
        let mut max_val = 90.4_f32;
        let run_max = |value: &mut f32, events: Vec<egui::Event>| {
            let mut field_center = egui::Pos2::ZERO;
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let _ = ui.add(Number::new(value).prefix("max ").suffix("°").speed(0.5).range(-360.0..=360.0).max_decimals(0).name("Max limit"));
            });
            out.textures_delta.clear();
            if let Some(tree) = out.platform_output.accesskit_update
                && let Some(b) = tree.nodes.iter().find(|(_, n)| n.label() == Some("Max limit")).and_then(|(_, n)| n.bounds())
            {
                field_center = egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);
            }
            field_center
        };
        let mut pt = egui::Pos2::ZERO;
        for _ in 0..3 {
            pt = run_max(&mut max_val, vec![]);
        }
        run_max(&mut max_val, vec![egui::Event::PointerMoved(pt)]);
        run_max(&mut max_val, vec![press(pt, true)]);
        run_max(&mut max_val, vec![egui::Event::PointerMoved(pt - egui::vec2(20.0, 0.0))]);
        run_max(&mut max_val, vec![egui::Event::PointerMoved(pt - egui::vec2(40.0, 0.0))]);
        assert!(max_val < 80.0, "dragging the number inward moved max_val (got {max_val})");
        run_max(&mut max_val, vec![egui::Event::PointerMoved(pt)]);
        assert!((max_val - 90.4).abs() < 1e-4, "dragging number back to start restored exact 90.4 (got {max_val})");
        run_max(&mut max_val, vec![press(pt, false)]);
        run_max(&mut max_val, vec![]);
        assert!((max_val - 90.4).abs() < 1e-4, "releasing at start kept exact 90.4 (got {max_val})");

        // 2. Value 23.4567 with 1 decimal and no prefix (like Bone angle): drag inward and back.
        let mut angle = 23.4567_f32;
        let run_angle = |value: &mut f32, events: Vec<egui::Event>| {
            let mut field_center = egui::Pos2::ZERO;
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let _ = ui.add(Number::new(value).suffix("°").speed(0.5).max_decimals(1).name("Bone angle"));
            });
            out.textures_delta.clear();
            if let Some(tree) = out.platform_output.accesskit_update
                && let Some(b) = tree.nodes.iter().find(|(_, n)| n.label() == Some("Bone angle")).and_then(|(_, n)| n.bounds())
            {
                field_center = egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);
            }
            field_center
        };
        let mut apt = egui::Pos2::ZERO;
        for _ in 0..3 {
            apt = run_angle(&mut angle, vec![]);
        }
        run_angle(&mut angle, vec![egui::Event::PointerMoved(apt)]);
        run_angle(&mut angle, vec![press(apt, true)]);
        run_angle(&mut angle, vec![egui::Event::PointerMoved(apt - egui::vec2(20.0, 0.0))]);
        run_angle(&mut angle, vec![egui::Event::PointerMoved(apt - egui::vec2(40.0, 0.0))]);
        assert!(angle < 15.0, "dragging angle inward moved value (got {angle})");
        run_angle(&mut angle, vec![egui::Event::PointerMoved(apt)]);
        assert!((angle - 23.4567).abs() < 1e-4, "dragging angle back to start restored exact 23.4567 (got {angle})");
        run_angle(&mut angle, vec![press(apt, false)]);
        run_angle(&mut angle, vec![]);
        assert!((angle - 23.4567).abs() < 1e-4, "releasing angle at start kept exact 23.4567 (got {angle})");

        // 3. Clicking and explicitly typing "23.5" still writes 23.5 (typing is not overridden).
        run_angle(&mut angle, vec![egui::Event::PointerMoved(apt), press(apt, true)]);
        run_angle(&mut angle, vec![press(apt, false)]);
        run_angle(&mut angle, vec![egui::Event::Text("23.5".into())]);
        run_angle(
            &mut angle,
            vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }],
        );
        run_angle(&mut angle, vec![]);
        assert!((angle - 23.5).abs() < 1e-4, "typing 23.5 committed 23.5 (got {angle})");
    }

    /// A number close to a range limit (such as 99.7 % in 0..=100 with 0 decimals, which rounds
    /// to 100) still reaches the exact limit when dragged to the right, while returning to zero
    /// drag travel restores 99.7.
    #[test]
    fn number_field_close_to_limit_can_be_dragged_to_limit() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 120.));
        let press =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };

        let run = |value: &mut f32, events: Vec<egui::Event>| {
            let mut field_center = egui::Pos2::ZERO;
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let _ = ui.add(Number::new(value).suffix(" %").speed(0.5).range(0.0..=100.0).max_decimals(0).name("Stop position"));
            });
            out.textures_delta.clear();
            if let Some(tree) = out.platform_output.accesskit_update
                && let Some(b) = tree.nodes.iter().find(|(_, n)| n.label() == Some("Stop position")).and_then(|(_, n)| n.bounds())
            {
                field_center = egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);
            }
            field_center
        };

        let mut stop = 99.7_f32;
        let mut pt = egui::Pos2::ZERO;
        for _ in 0..3 {
            pt = run(&mut stop, vec![]);
        }
        // Drag far to the right: lands on 100 and stays 100 on release.
        run(&mut stop, vec![egui::Event::PointerMoved(pt)]);
        run(&mut stop, vec![press(pt, true)]);
        run(&mut stop, vec![egui::Event::PointerMoved(pt + egui::vec2(20.0, 0.0))]);
        run(&mut stop, vec![egui::Event::PointerMoved(pt + egui::vec2(80.0, 0.0))]);
        assert!((stop - 100.0).abs() < 1e-4, "dragging 99.7 far right reached 100 (got {stop})");
        run(&mut stop, vec![press(pt + egui::vec2(80.0, 0.0), false)]);
        run(&mut stop, vec![]);
        assert!((stop - 100.0).abs() < 1e-4, "releasing at right kept 100 (got {stop})");

        // Dragging right then returning to zero travel still restores exact 99.7.
        stop = 99.7;
        for _ in 0..2 {
            pt = run(&mut stop, vec![]);
        }
        run(&mut stop, vec![egui::Event::PointerMoved(pt)]);
        run(&mut stop, vec![press(pt, true)]);
        run(&mut stop, vec![egui::Event::PointerMoved(pt + egui::vec2(20.0, 0.0))]);
        run(&mut stop, vec![egui::Event::PointerMoved(pt + egui::vec2(60.0, 0.0))]);
        assert!((stop - 100.0).abs() < 1e-4, "mid-drag reached 100 (got {stop})");
        run(&mut stop, vec![egui::Event::PointerMoved(pt)]);
        assert!((stop - 99.7).abs() < 1e-4, "returning to zero travel restored exact 99.7 (got {stop})");
        run(&mut stop, vec![press(pt, false)]);
        run(&mut stop, vec![]);
        assert!((stop - 99.7).abs() < 1e-4, "releasing at zero travel kept exact 99.7 (got {stop})");

        // Symmetric check at the lower limit: 0.3 dragged far left reaches 0.
        stop = 0.3;
        for _ in 0..2 {
            pt = run(&mut stop, vec![]);
        }
        run(&mut stop, vec![egui::Event::PointerMoved(pt)]);
        run(&mut stop, vec![press(pt, true)]);
        run(&mut stop, vec![egui::Event::PointerMoved(pt - egui::vec2(20.0, 0.0))]);
        run(&mut stop, vec![egui::Event::PointerMoved(pt - egui::vec2(80.0, 0.0))]);
        assert!(stop.abs() < 1e-4, "dragging 0.3 far left reached 0 (got {stop})");
        run(&mut stop, vec![press(pt - egui::vec2(80.0, 0.0), false)]);
        run(&mut stop, vec![]);
        assert!(stop.abs() < 1e-4, "releasing at left kept 0 (got {stop})");
    }

    #[test]
    fn number_explicit_plus_and_floor_text_format_parse_and_escape() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 120.));
        let press =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };

        // 1. explicit_plus formats positive numbers with leading '+' and zero unsigned.
        for (val, expect) in [(20.0_f32, "+20"), (0.0, "0"), (-15.0, "-15")] {
            let mut v = val;
            let mut last = None;
            for _ in 0..2 {
                crate::interface::before_input(&ctx, 1.0);
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                    ui.add(Number::new(&mut v).explicit_plus().range(-255.0..=255.0).max_decimals(0).name("Offset"));
                });
                out.textures_delta.clear();
                last = out.platform_output.accesskit_update;
            }
            let node = last.unwrap().nodes.into_iter().map(|(_, n)| n).find(|n| n.label() == Some("Offset")).unwrap();
            assert_eq!(node.value(), Some(expect), "offset {val} formats as {expect}");
        }

        // 2. floor_text shows "Auto" at 0, accepts typing "Auto" back to 0, and marks escaped on Escape during drag.
        let mut cols = 0u32;
        let run_cols = |cols: &mut u32, events: Vec<egui::Event>| {
            let mut was_escaped = false;
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let r = ui.add(Number::new(cols).range(0..=1000).speed(0.1).floor_text("Auto").name("Columns"));
                was_escaped = escaped(&r);
            });
            out.textures_delta.clear();
            (out.platform_output.accesskit_update.unwrap().nodes, was_escaped)
        };
        let _ = run_cols(&mut cols, vec![]);
        let (nodes, _) = run_cols(&mut cols, vec![]);
        let col_node = nodes.iter().map(|(_, n)| n).find(|n| n.label() == Some("Columns")).expect("Columns node");
        assert_eq!(col_node.value(), Some("Auto"), "0 renders as Auto");
        let b = col_node.bounds().unwrap();
        let pt = egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32);

        // Drag Columns up and press Escape -> restores 0 and reports escaped.
        run_cols(&mut cols, vec![egui::Event::PointerMoved(pt)]);
        run_cols(&mut cols, vec![press(pt, true)]);
        run_cols(&mut cols, vec![egui::Event::PointerMoved(pt + egui::vec2(20.0, 0.0))]);
        run_cols(&mut cols, vec![egui::Event::PointerMoved(pt + egui::vec2(60.0, 0.0))]);
        assert!(cols > 0, "drag moved Columns above 0 (got {cols})");
        let (_, was_escaped) = run_cols(
            &mut cols,
            vec![
                egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
                egui::Event::Key { key: egui::Key::Escape, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE },
            ],
        );
        assert!(was_escaped, "Escape during Columns drag set escaped mark");
        assert_eq!(cols, 0, "Escape restored Columns to 0");
        run_cols(&mut cols, vec![press(pt + egui::vec2(60.0, 0.0), false)]);

        // Click, type "4", Enter -> 4; click, type "Auto", Enter -> 0.
        run_cols(&mut cols, vec![egui::Event::PointerMoved(pt), press(pt, true)]);
        run_cols(&mut cols, vec![press(pt, false)]);
        run_cols(&mut cols, vec![egui::Event::Text("4".into())]);
        run_cols(&mut cols, vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        run_cols(&mut cols, vec![]);
        assert_eq!(cols, 4);

        run_cols(&mut cols, vec![egui::Event::PointerMoved(pt), press(pt, true)]);
        run_cols(&mut cols, vec![press(pt, false)]);
        run_cols(&mut cols, vec![egui::Event::Text("Auto".into())]);
        run_cols(&mut cols, vec![egui::Event::Key { key: egui::Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }]);
        run_cols(&mut cols, vec![]);
        assert_eq!(cols, 0, "typing Auto sets 0");
    }

    /// The drag on a number's body stops in the pass of the release, and only there: a field that was not shown when
    /// the button came up reports no stop when it shows again.
    #[test]
    fn number_field_drag_stops_with_the_release_and_not_when_a_hidden_field_shows_again() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 120.));
        let press =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let run = |value: &mut f32, shown: bool, events: Vec<egui::Event>| {
            let mut stopped = false;
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                if shown {
                    stopped = ui.add(Number::new(value).speed(0.5).max_decimals(1).name("Angle")).drag_stopped();
                }
            });
            out.textures_delta.clear();
            let center = out.platform_output.accesskit_update.and_then(|tree| {
                let b = tree.nodes.iter().find(|(_, n)| n.label() == Some("Angle")).and_then(|(_, n)| n.bounds())?;
                Some(egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32))
            });
            (stopped, center)
        };
        let mut value = 20.0_f32;
        let mut pt = egui::Pos2::ZERO;
        for _ in 0..3 {
            pt = run(&mut value, true, vec![]).1.expect("the field's node");
        }
        let away = pt + egui::vec2(40.0, 0.0);
        let drag = |value: &mut f32| {
            run(value, true, vec![egui::Event::PointerMoved(pt)]);
            run(value, true, vec![press(pt, true)]);
            run(value, true, vec![egui::Event::PointerMoved(pt + egui::vec2(20.0, 0.0))]);
            assert!(!run(value, true, vec![egui::Event::PointerMoved(away)]).0, "no stop while the button is down");
        };

        drag(&mut value);
        assert!(value > 20.0, "the drag moved the value ({value})");
        assert!(run(&mut value, true, vec![press(away, false)]).0, "the release stops the drag");
        assert!(!run(&mut value, true, vec![]).0, "and only once");

        drag(&mut value);
        run(&mut value, false, vec![press(away, false)]);
        assert!(!run(&mut value, true, vec![]).0, "a field hidden at the release reports no stop when it shows again");
    }
}

//! Styled text while typing on the stage (ADR 0085): the runs and paragraph styles of the text
//! being typed, kept as the text changes (what is typed continues the style before it), shown
//! in the editor with their colours, sizes, slant, underline and baseline shift; Properties
//! styles the selected characters (or what is typed next, at a caret); copying and pasting
//! inside AniCraft keeps styles, text from other apps comes in plain.
//!
//! Every style change on an existing block is one `text.edit` with the text, runs and
//! paragraphs, so it shows on the stage the same frame and undoes as one step.

use crate::app::{App, TextEditing};
use anicraft_engine::cmds_text::{CharPatch, ParaPatch};
use anicraft_engine::doc::rich_text as rt;
use anicraft_engine::doc::{BaselineShift, CharStyle, ElementId, ParagraphStyle, Rgba, TextBlock, TextRun};
use egui::text::{LayoutJob, TextFormat};
use serde_json::{Value, json};

/// Styled text copied from the stage editor: pasted back as the same text, it keeps its runs.
#[derive(Clone, Debug, Default)]
pub struct StyledClip {
    pub text: String,
    pub runs: Vec<TextRun>,
}

/// Style state captured at the start of a live Properties number edit (drag or typing) so Escape
/// restores uncommitted text status, styled runs, paragraph styles, and pending caret style.
#[derive(Clone, Debug)]
pub struct StyleSnapshot {
    pub field_id: egui::Id,
    pub original: String,
    pub runs: Vec<TextRun>,
    pub paras: Vec<ParagraphStyle>,
    pub pending: Option<CharStyle>,
    /// Bridges the opening pass of a field's Craft `EditMenu` (which takes focus before
    /// `overlay::top` rotates) and its closing pass (before `end_pass` restores focus).
    pub menu_grace: bool,
}

impl TextEditing {
    /// Editing `block` (or new text in `style`, when there is none) with its top-left at `at`.
    pub fn new(at: egui::Pos2, element: Option<ElementId>, block: Option<&TextBlock>, style: &anicraft_engine::cmds_text::TextStyle) -> TextEditing {
        let (text, runs, paras) = match block {
            Some(b) => (b.text.clone(), b.styled_runs(), b.paragraph_styles()),
            None => {
                let c = CharStyle { font: style.font.clone(), size: style.size, bold: style.bold, italic: style.italic, color: style.color, letter_spacing: style.letter_spacing, ..CharStyle::default() };
                (String::new(), vec![TextRun { chars: 0, style: c }], vec![ParagraphStyle { align: style.align, line_spacing: style.line_spacing, ..ParagraphStyle::default() }])
            }
        };
        let n = text.chars().count() as u32;
        TextEditing { at, element, original: text.clone(), last: text.clone(), text, runs, paras, sel: (n, n), pending: None, paste: None, style_snapshot: None, focus: true }
    }

    /// The selected characters, first to last.
    pub fn range(&self) -> (u32, u32) {
        (self.sel.0.min(self.sel.1), self.sel.0.max(self.sel.1))
    }

    /// Follows a change of the text: the runs and paragraphs move with it, and a paste of
    /// styled text copied here takes its runs back.
    pub fn sync(&mut self) {
        if self.text == self.last {
            return;
        }
        let (start, old_end, new_end) = rt::diff_chars(&self.last, &self.text);
        let inserted: String = self.text.chars().skip(start as usize).take((new_end - start) as usize).collect();
        // A caret style picked before typing (Properties at a caret) styles what is typed.
        let typed = match (self.pending.take(), self.paste.take()) {
            (_, Some(clip)) if clip.text == inserted => clip.runs,
            (Some(style), _) => vec![TextRun { chars: new_end - start, style }],
            _ => vec![TextRun { chars: new_end - start, style: rt::style_at(&self.runs, start) }],
        };
        self.runs = rt::replace_runs(&self.runs, start, old_end, typed);
        self.paras = rt::edit_paragraphs(&self.paras, &self.last, start, old_end, &inserted);
        self.last = self.text.clone();
        self.style_snapshot = None;
    }

    /// What the selection shares (`None` attributes are mixed); at a caret, what typing gets.
    pub fn summary(&self) -> rt::StyleSummary {
        let (a, b) = self.range();
        match (&self.pending, a == b) {
            (Some(p), true) => rt::StyleSummary::of(p),
            _ => rt::summarize(&self.runs, a, b),
        }
    }

    /// Restyles the selection (at a caret: what is typed next there).
    pub fn restyle(&mut self, patch: &CharPatch) {
        let (a, b) = self.range();
        if a == b {
            let mut s = self.pending.clone().unwrap_or_else(|| rt::style_at(&self.runs, a));
            patch.apply(&mut s);
            self.pending = Some(s);
            return;
        }
        self.runs = rt::restyle_runs(&self.runs, a, b, |s| patch.apply(s));
    }

    /// Sets the layout of the paragraphs the selection touches.
    pub fn repara(&mut self, patch: &ParaPatch) {
        let (a, b) = self.range();
        let range = rt::paragraphs_in(&self.text, a, b);
        let n = rt::paragraph_count(&self.text);
        let fill = self.paras.last().copied().unwrap_or_default();
        self.paras.resize(n, fill);
        for (i, p) in self.paras.iter_mut().enumerate() {
            if range.contains(&i) {
                patch.apply(p);
            }
        }
    }

    /// The `text.edit` params that set the block to what is being typed.
    pub fn edit_params(&self) -> Value {
        let runs: Vec<Value> = self.runs.iter().filter(|r| r.chars > 0).map(run_json).collect();
        let paras: Vec<Value> = self.paras.iter().map(para_json).collect();
        json!({"text": self.text, "runs": runs, "paragraphs": paras})
    }

    /// The styled text of the selection (for Copy and Cut).
    pub fn clip(&self) -> Option<StyledClip> {
        let (a, b) = self.range();
        (a < b).then(|| StyledClip { text: self.text.chars().skip(a as usize).take((b - a) as usize).collect(), runs: rt::slice_runs(&self.runs, a, b) })
    }
}

fn hex(c: Rgba) -> String {
    let b = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(c.r), b(c.g), b(c.b))
}

fn run_json(r: &TextRun) -> Value {
    let s = &r.style;
    json!({"chars": r.chars, "font": s.font, "size": s.size, "bold": s.bold, "italic": s.italic, "color": hex(s.color), "letter_spacing": s.letter_spacing, "shift": s.shift.key(), "underline": s.underline, "url": s.url})
}

fn para_json(p: &ParagraphStyle) -> Value {
    let align = match p.align {
        anicraft_engine::doc::TextAlign::Left => "left",
        anicraft_engine::doc::TextAlign::Center => "center",
        anicraft_engine::doc::TextAlign::Right => "right",
    };
    json!({"align": align, "indent": p.indent, "left_margin": p.left_margin, "right_margin": p.right_margin, "line_spacing": p.line_spacing})
}

/// How the editor shows the text being typed: each run in its colour, size (at the stage's
/// zoom, within what the editor can show), slant, underline and baseline shift. The type is
/// the interface's (the stage itself shows the real faces).
pub fn layout_job(runs: &[TextRun], last: &str, text: &str, zoom: f32, wrap: f32) -> LayoutJob {
    let mut job = LayoutJob { wrap: egui::text::TextWrapping { max_width: wrap, ..Default::default() }, ..LayoutJob::default() };
    // Typed this frame (before the runs follow it): laid out as typing will style it.
    let runs = if last == text {
        runs.to_vec()
    } else {
        let (start, old_end, new_end) = rt::diff_chars(last, text);
        rt::type_into_runs(runs, start, old_end, new_end - start)
    };
    let mut bytes = text.char_indices().map(|(b, _)| b).chain(std::iter::once(text.len()));
    let mut at_byte = bytes.next().unwrap_or(0);
    let total = text.chars().count() as u32;
    let mut covered = 0u32;
    for (i, r) in runs.iter().enumerate() {
        let n = if i + 1 == runs.len() { total.saturating_sub(covered) } else { r.chars.min(total.saturating_sub(covered)) };
        if n == 0 {
            continue;
        }
        let mut end_byte = at_byte;
        for _ in 0..n {
            end_byte = bytes.next().unwrap_or(text.len());
        }
        let s = &r.style;
        let small = s.shift != BaselineShift::Normal;
        let size = s.size * zoom * if small { 0.6 } else { 1.0 };
        let mut f = TextFormat::simple(crate::theme::stage_text_run_font(size), crate::theme::stage_text_colour(s.color));
        f.italics = s.italic;
        if s.underline || !s.url.is_empty() {
            f.underline = egui::Stroke::new((size / 14.0).max(1.0), f.color);
        }
        f.valign = if s.shift == BaselineShift::Superscript { egui::Align::TOP } else { egui::Align::BOTTOM };
        if let Some(seg) = text.get(at_byte..end_byte) {
            job.append(seg, 0.0, f);
        }
        at_byte = end_byte;
        covered += n;
    }
    job
}

/// Returns keyboard focus to the stage text editor immediately (and on the next stage pass)
/// with the saved character selection intact, so the next typed letter enters the text rather
/// than firing a tool shortcut.
fn refocus_stage_text(ctx: &egui::Context, te: &mut TextEditing) {
    let id = crate::stage::stage_text_id();
    if let Some(mut state) = egui::text_edit::TextEditState::load(ctx, id) {
        let (a, b) = te.sel;
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(a as usize), egui::text::CCursor::new(b as usize))));
        state.store(ctx, id);
    }
    ctx.memory_mut(|m| m.request_focus(id));
    te.focus = true;
}

/// Keeps `te.style_snapshot` aligned with the active Properties number gesture: drops it once a
/// discrete commit (such as an ArrowUp step or drag release) completes or once focus has left the
/// field outside an open/closing Craft overlay (such as the field's `EditMenu`).
fn settle_style_snapshot(ctx: &egui::Context, te: &mut TextEditing, active: Option<egui::Id>, committed: bool) {
    if committed {
        te.style_snapshot = None;
        return;
    }
    let Some(snap) = te.style_snapshot.as_mut() else { return };
    if active == Some(snap.field_id) || crate::interface::overlay_open(ctx) {
        snap.menu_grace = true;
    } else if snap.menu_grace {
        snap.menu_grace = false;
    } else {
        te.style_snapshot = None;
    }
}

/// Applies the editor's runs to the block on the stage (one undo step) when it exists, so the
/// change shows there now.
fn push(app: &mut App, ctx: &egui::Context, label: &'static str, field: Option<&egui::Response>, refocus: bool) {
    let Some(te) = app.text_edit.as_mut() else { return };
    if field.is_none() && refocus {
        refocus_stage_text(ctx, te);
    }
    let Some(id) = te.element else { return };
    if te.text.trim().is_empty() {
        return;
    }
    let p = te.edit_params();
    te.original = te.text.clone();
    if let Some(resp) = field {
        crate::panels::transform_fields(app, &[resp], label, |app| {
            app.run("element.select", json!({"ids": [id.0]}));
            app.run("text.edit", p);
        });
    } else {
        app.run("element.select", json!({"ids": [id.0]}));
        crate::panels::live(app, label, "text.edit", p);
    }
}

/// Properties while typing on the stage: the selected characters' style (mixed values marked)
/// and the layout of the paragraphs they touch.
pub fn selection_rows(app: &mut App, ui: &mut egui::Ui) {
    let Some(te) = app.text_edit.as_ref() else { return };
    let m = te.summary();
    let (a, b) = te.range();
    let para = {
        let range = rt::paragraphs_in(&te.text, a, b);
        let list: Vec<ParagraphStyle> = te.paras.iter().enumerate().filter(|(i, _)| range.contains(i)).map(|(_, p)| *p).collect();
        let first = list.first().copied().or(te.paras.last().copied()).unwrap_or_default();
        (first, list.iter().any(|p| p.align != first.align), list.iter().any(|p| p.indent != first.indent || p.left_margin != first.left_margin || p.right_margin != first.right_margin), list.iter().any(|p| p.line_spacing != first.line_spacing))
    };
    let first = rt::style_at(&te.runs, a);
    let mut st = anicraft_engine::cmds_text::TextStyle {
        font: m.font.clone().unwrap_or(first.font.clone()),
        size: m.size.unwrap_or(first.size),
        bold: m.bold.unwrap_or(false),
        italic: m.italic.unwrap_or(false),
        color: m.color.unwrap_or(first.color),
        align: para.0.align,
        letter_spacing: m.letter_spacing.unwrap_or(first.letter_spacing),
        line_spacing: para.0.line_spacing,
    };
    let mixed = crate::panels::TextMixed { font: m.font.is_none(), size: m.size.is_none(), color: m.color.is_none(), bold: m.bold.is_none(), italic: m.italic.is_none(), letter_spacing: m.letter_spacing.is_none(), align: para.1, line_spacing: para.3 };
    let mut extra = crate::panels::TextExtra {
        shift: m.shift,
        underline: m.underline,
        url: m.url.clone(),
        indent: para.0.indent,
        left_margin: para.0.left_margin,
        right_margin: para.0.right_margin,
        layout_mixed: para.2,
    };
    let mut numbers = crate::panels::TextNumberState::default();
    // Its own ids: the block's rows may show in the same panel.
    let r = ui.push_id("text_selection_rows", |ui| {
        let edit = crate::panels::text_style_rows_with(app, ui, &mut st, None, Some(&mixed), Some(&mut numbers));
        let more = crate::panels::text_more_rows_with(ui, &mut extra, Some(&mut numbers));
        edit.or(more)
    });
    app.text_props_rect = Some(r.response.rect);
    let ctx = ui.ctx().clone();
    let Some(edit) = r.inner else {
        if let Some(te) = app.text_edit.as_mut() {
            settle_style_snapshot(&ctx, te, numbers.active, numbers.committed);
            if numbers.finished {
                refocus_stage_text(&ctx, te);
            }
        }
        return;
    };
    if let Some(resp) = &edit.field
        && crate::interface::escaped(resp)
    {
        crate::panels::transform_fields(app, &[resp], edit.label, |_| {});
        if let Some(te) = app.text_edit.as_mut() {
            if let Some(snap) = te.style_snapshot.take().filter(|s| s.field_id == resp.id) {
                te.original = snap.original;
                te.runs = snap.runs;
                te.paras = snap.paras;
                te.pending = snap.pending;
            }
            refocus_stage_text(&ctx, te);
        }
        return;
    }
    let (cp, pp) = (CharPatch::parse(&edit.params).unwrap_or_default(), ParaPatch::parse(&edit.params).unwrap_or_default());
    if let Some(te) = app.text_edit.as_mut() {
        if let Some(resp) = &edit.field {
            if te.style_snapshot.as_ref().is_none_or(|s| s.field_id != resp.id) {
                te.style_snapshot = Some(StyleSnapshot {
                    field_id: resp.id,
                    original: te.original.clone(),
                    runs: te.runs.clone(),
                    paras: te.paras.clone(),
                    pending: te.pending.clone(),
                    menu_grace: true,
                });
            }
        } else {
            te.style_snapshot = None;
        }
        te.restyle(&cp);
        te.repara(&pp);
    }
    let committed = numbers.committed || (edit.field.is_some() && crate::interface::number_committed(&ctx));
    push(app, &ctx, edit.label, edit.field.as_ref(), !numbers.keep_focus);
    if let Some(te) = app.text_edit.as_mut() {
        settle_style_snapshot(&ctx, te, numbers.active, committed);
        if numbers.finished {
            refocus_stage_text(&ctx, te);
        }
    }
}

/// Before the editor sees this frame's input: Copy and Cut keep the selection's styles, and a
/// paste of exactly that text takes them back.
pub fn watch_clipboard(app: &mut App, ctx: &egui::Context, focused: bool) {
    if !focused {
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    for e in events {
        match e {
            egui::Event::Copy | egui::Event::Cut => {
                if let Some(clip) = app.text_edit.as_ref().and_then(TextEditing::clip) {
                    app.text_clip = Some(clip);
                }
            }
            egui::Event::Paste(s) => {
                let clip = app.text_clip.clone().filter(|c| c.text == s.replace("\r\n", "\n"));
                if let Some(te) = app.text_edit.as_mut() {
                    te.paste = clip;
                }
            }
            _ => {}
        }
    }
}

/// A short title for the Properties section while typing.
pub fn title(te: &TextEditing) -> String {
    let (a, b) = te.range();
    if a == b { tr!("Text: at the caret").to_string() } else { trn!("Text: {n} character selected", "Text: {n} characters selected", (b - a) as usize).to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editing(text: &str) -> TextEditing {
        let mut te = TextEditing::new(egui::Pos2::ZERO, None, None, &anicraft_engine::cmds_text::TextStyle::default());
        te.text = text.into();
        te.sync();
        te
    }

    #[test]
    fn typing_after_a_styled_word_continues_its_style() {
        let mut te = editing("Hello world");
        te.sel = (0, 5);
        te.restyle(&CharPatch { bold: Some(true), ..CharPatch::default() });
        te.text = "Hello! world".into();
        te.sync();
        assert_eq!(te.runs.iter().map(|r| (r.chars, r.style.bold)).collect::<Vec<_>>(), vec![(6, true), (6, false)]);
        // At a caret, a style picked first styles what is typed next.
        te.sel = (12, 12);
        te.restyle(&CharPatch { italic: Some(true), ..CharPatch::default() });
        assert_eq!(te.summary().italic, Some(true));
        te.text = "Hello! world?".into();
        te.sync();
        assert_eq!(te.runs.last().map(|r| (r.chars, r.style.italic)), Some((1, true)));
    }

    #[test]
    fn copy_and_paste_inside_keeps_styles_and_outside_text_is_plain() {
        let mut te = editing("red blue");
        te.sel = (0, 3);
        te.restyle(&CharPatch { color: Some(Rgba::hex(0xff0000)), ..CharPatch::default() });
        let clip = te.clip().unwrap();
        assert_eq!(clip.text, "red");
        // Pasted at the end: red again.
        te.paste = Some(clip.clone());
        te.text = "red bluered".into();
        te.sync();
        assert_eq!(te.runs.last().map(|r| (r.chars, r.style.color)), Some((3, Rgba::hex(0xff0000))));
        // Other text (from another app): the style before it, plain.
        te.paste = Some(clip);
        te.text = "red bluered!!".into();
        te.sync();
        assert_eq!(te.runs.last().map(|r| (r.chars, r.style.color)), Some((5, Rgba::hex(0xff0000))), "continues the red before it");
        let mut te = editing("a b");
        te.paste = Some(StyledClip { text: "zz".into(), runs: vec![TextRun { chars: 2, style: CharStyle { bold: true, ..CharStyle::default() } }] });
        te.text = "a xyb".into();
        te.sync();
        assert!(te.runs.iter().all(|r| !r.style.bold), "a different text is plain");
    }

    #[test]
    fn paragraphs_follow_line_breaks_and_selection_rows_mark_mixed() {
        let mut te = editing("one\ntwo");
        te.sel = (0, 0);
        te.repara(&ParaPatch { align: Some(anicraft_engine::doc::TextAlign::Center), ..ParaPatch::default() });
        te.text = "one\ntwo\nthree".into();
        te.sync();
        assert_eq!(te.paras.len(), 3);
        assert_eq!(te.paras[0].align, anicraft_engine::doc::TextAlign::Center);
        let p = te.edit_params();
        assert_eq!(p["paragraphs"].as_array().map(Vec::len), Some(3));
        te.sel = (0, 5);
        te.restyle(&CharPatch { size: Some(50.0), ..CharPatch::default() });
        te.sel = (3, 9);
        assert_eq!(te.summary().size, None, "mixed sizes");
        // The editor shows each run in its own format.
        let job = layout_job(&te.runs, &te.last, &te.text, 1.0, 300.0);
        assert!(job.sections.len() >= 2);
    }

    fn text_block(app: &App) -> anicraft_engine::doc::TextBlock {
        app.s
            .visible_elements()
            .into_iter()
            .find_map(|e| match &e.kind {
                anicraft_engine::doc::ElementKind::Text(t) => Some((**t).clone()),
                _ => None,
            })
            .expect("text block on stage")
    }

    fn run_app_frame(
        ctx: &egui::Context,
        app: &mut App,
        events: Vec<egui::Event>,
    ) -> Vec<(egui::accesskit::NodeId, egui::accesskit::Node)> {
        crate::interface::before_input(ctx, 1.0);
        let input = egui::RawInput {
            events,
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 940.0))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| app.frame(ui));
        out.textures_delta.clear();
        out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default()
    }

    fn node_center(nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label: &str) -> egui::Pos2 {
        let b = nodes
            .iter()
            .find(|(_, n)| !n.is_hidden() && n.label() == Some(label))
            .and_then(|(_, n)| n.bounds())
            .unwrap_or_else(|| panic!("missing node {label:?}"));
        egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
    }

    fn primary(pos: egui::Pos2, pressed: bool) -> egui::Event {
        egui::Event::PointerButton { pos, pressed, button: egui::PointerButton::Primary, modifiers: egui::Modifiers::NONE }
    }

    fn key_tap(key: egui::Key) -> Vec<egui::Event> {
        vec![
            egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
            egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE },
        ]
    }

    #[test]
    fn escape_during_size_drag_preserves_uncommitted_text_and_styles() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
        app.run("text.create", json!({"text": "Hello", "x": 80, "y": 80, "size": 24.0}));
        let id = app.s.selected_elements()[0].1.id;
        let block = text_block(&app);
        let undo_before = app.s.history().undo_len();

        // Double-click / open existing block, type " world", select "world".
        let mut te = TextEditing::new(egui::pos2(80.0, 80.0), Some(id), Some(&block), &app.s.text_style);
        te.text = "Hello world".into();
        te.sync();
        te.sel = (6, 11);
        app.text_edit = Some(te);

        run_app_frame(&ctx, &mut app, vec![]);
        let nodes = run_app_frame(&ctx, &mut app, vec![]);
        let size_pt = node_center(&nodes, "Font size");
        let mid = size_pt + egui::vec2(40.0, 0.0);
        let end = size_pt + egui::vec2(80.0, 0.0);

        // Drag Size: live update changes both the editor's runs and the document inside the gesture.
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), primary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(mid)]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(end)]);
        assert!(app.text_edit.as_ref().unwrap().summary().size.unwrap() > 24.0, "drag changed live size");

        // Escape reverts the drag gesture AND restores pre-drag original/runs without losing " world".
        run_app_frame(&ctx, &mut app, key_tap(egui::Key::Escape));
        run_app_frame(&ctx, &mut app, vec![primary(end, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        let te = app.text_edit.as_ref().expect("text editor stayed open after Escape in Size");
        assert_eq!(te.text, "Hello world");
        assert_eq!(te.original, "Hello", "uncommitted typed text stays dirty after Escape");
        assert!((te.summary().size.unwrap() - 24.0).abs() < 1e-3, "selected word reverted to pre-drag size");
        assert_eq!(text_block(&app).text, "Hello", "document reverted to pre-drag text");
        assert_eq!(app.s.history().undo_len(), undo_before, "Escape left no extra undo step");

        // Finish the text edit: "Hello world" commits cleanly with pre-drag styles, and Undo reverts to "Hello".
        crate::stage::commit_text(&mut app);
        let final_block = text_block(&app);
        assert_eq!(final_block.text, "Hello world");
        assert!(final_block.styled_runs().iter().all(|r| (r.style.size - 24.0).abs() < 1e-3));
        assert_eq!(app.s.history().undo_len(), undo_before + 1);
        app.run("edit.undo", json!({}));
        assert_eq!(text_block(&app).text, "Hello");
    }

    #[test]
    fn escape_during_new_text_drag_reverts_style_and_keeps_pending_caret_style() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));

        // 1. New text (no element in document yet): type a word, select it, drag Size, press Escape.
        let mut te = TextEditing::new(egui::pos2(80.0, 80.0), None, None, &app.s.text_style);
        let initial_size = te.summary().size.unwrap();
        te.text = "Draft".into();
        te.sync();
        te.sel = (0, 5);
        app.text_edit = Some(te);

        run_app_frame(&ctx, &mut app, vec![]);
        let nodes = run_app_frame(&ctx, &mut app, vec![]);
        let size_pt = node_center(&nodes, "Font size");
        let end = size_pt + egui::vec2(80.0, 0.0);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), primary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt + egui::vec2(40.0, 0.0))]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(end)]);
        assert!(app.text_edit.as_ref().unwrap().summary().size.unwrap() > initial_size, "drag changed new text size");
        run_app_frame(&ctx, &mut app, key_tap(egui::Key::Escape));
        run_app_frame(&ctx, &mut app, vec![primary(end, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        let reverted = app.text_edit.as_ref().expect("new text stays open").summary().size.unwrap();
        assert!((reverted - initial_size).abs() < 1e-3, "new text reverted to {initial_size}, got {reverted}");

        // 2. Existing block with Bold picked at caret: drag Size, press Escape -> pending keeps Bold & original size.
        crate::stage::commit_text(&mut app);
        let id = app.s.selected_elements()[0].1.id;
        let block = text_block(&app);
        let mut te = TextEditing::new(egui::pos2(80.0, 80.0), Some(id), Some(&block), &app.s.text_style);
        te.sel = (5, 5);
        te.restyle(&CharPatch { bold: Some(true), ..CharPatch::default() });
        assert!(te.pending.as_ref().is_some_and(|p| p.bold), "Bold is pending at caret");
        app.text_edit = Some(te);

        run_app_frame(&ctx, &mut app, vec![]);
        let nodes = run_app_frame(&ctx, &mut app, vec![]);
        let size_pt = node_center(&nodes, "Font size");
        let end = size_pt + egui::vec2(80.0, 0.0);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), primary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt + egui::vec2(40.0, 0.0))]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(end)]);
        assert!(app.text_edit.as_ref().unwrap().summary().size.unwrap() > initial_size);
        run_app_frame(&ctx, &mut app, key_tap(egui::Key::Escape));
        run_app_frame(&ctx, &mut app, vec![primary(end, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        let pending = app.text_edit.as_ref().unwrap().pending.as_ref().expect("pending caret style kept after Escape");
        assert!(pending.bold, "Bold pending caret style survived Escape");
        assert!((pending.size - initial_size).abs() < 1e-3, "pending caret size reverted to {initial_size}");

        // 3. Click Size (no value change) and press Escape: uncommitted text styles and pending caret style stay intact.
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), primary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![primary(size_pt, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        run_app_frame(&ctx, &mut app, key_tap(egui::Key::Escape));
        run_app_frame(&ctx, &mut app, vec![]);
        let pending = app.text_edit.as_ref().unwrap().pending.as_ref().expect("pending caret style survived unchanged Escape");
        assert!(pending.bold);
    }

    #[test]
    fn releasing_text_style_number_drag_returns_focus_to_stage_text() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
        app.run("text.create", json!({"text": "Hello", "x": 80, "y": 80, "size": 24.0}));
        let id = app.s.selected_elements()[0].1.id;
        let block = text_block(&app);
        app.tool = crate::app::Tool::Select;
        app.text_edit = Some(TextEditing::new(egui::pos2(80.0, 80.0), Some(id), Some(&block), &app.s.text_style));

        run_app_frame(&ctx, &mut app, vec![]);
        let nodes = run_app_frame(&ctx, &mut app, vec![]);
        let size_pt = node_center(&nodes, "Font size");
        let mid = size_pt + egui::vec2(30.0, 0.0);
        let end = size_pt + egui::vec2(60.0, 0.0);

        // Drag Size and release with no pointer motion on the release frame.
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), primary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(mid)]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(end)]);
        run_app_frame(&ctx, &mut app, vec![primary(end, false)]);

        // Immediately type 'b' on the very next frame: it must go into the stage text, not switch to Brush.
        run_app_frame(
            &ctx,
            &mut app,
            vec![
                egui::Event::Key { key: egui::Key::B, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
                egui::Event::Text("b".into()),
                egui::Event::Key { key: egui::Key::B, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE },
            ],
        );
        assert_eq!(app.tool, crate::app::Tool::Select, "typing 'b' after Size drag must not switch to Brush");
        assert_eq!(app.text_edit.as_ref().expect("text edit still open").text, "Hellob", "'b' was typed into stage text");
    }

    #[test]
    fn escape_after_size_context_menu_preserves_uncommitted_text_and_styles() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
        app.run("text.create", json!({"text": "Hello", "x": 80, "y": 80, "size": 24.0}));
        let id = app.s.selected_elements()[0].1.id;
        let block = text_block(&app);
        let undo_before = app.s.history().undo_len();

        let mut te = TextEditing::new(egui::pos2(80.0, 80.0), Some(id), Some(&block), &app.s.text_style);
        te.text = "Hello world".into();
        te.sync();
        te.sel = (6, 11);
        app.text_edit = Some(te);

        run_app_frame(&ctx, &mut app, vec![]);
        let nodes = run_app_frame(&ctx, &mut app, vec![]);
        let size_pt = node_center(&nodes, "Font size");
        let secondary = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Secondary,
            modifiers: egui::Modifiers::NONE,
        };

        // Focus Size and type "48" live.
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), primary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![primary(size_pt, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::Text("48".into())]);
        run_app_frame(&ctx, &mut app, vec![]);
        assert!((app.text_edit.as_ref().unwrap().summary().size.unwrap() - 48.0).abs() < 1e-3, "typed 48 live");
        assert!(app.s.in_gesture(), "Size edit holds live document gesture open");

        // Right-click Size to open its Craft EditMenu overlay.
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), secondary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![secondary(size_pt, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        assert!(crate::interface::overlay_open(&ctx), "Size EditMenu opened");

        // First Escape closes EditMenu and returns focus to Size; snapshot stays alive across close.
        run_app_frame(&ctx, &mut app, key_tap(egui::Key::Escape));
        run_app_frame(&ctx, &mut app, vec![]);
        run_app_frame(&ctx, &mut app, vec![]);
        assert!(!crate::interface::overlay_open(&ctx), "first Escape closed EditMenu");
        assert!(app.text_edit.as_ref().unwrap().style_snapshot.is_some(), "style snapshot survived EditMenu open/close");

        // Second Escape cancels Size: document and editor both revert while keeping "Hello world" dirty.
        run_app_frame(&ctx, &mut app, key_tap(egui::Key::Escape));
        run_app_frame(&ctx, &mut app, vec![]);
        let te = app.text_edit.as_ref().expect("text editor stayed open after second Escape");
        assert_eq!(te.text, "Hello world");
        assert_eq!(te.original, "Hello", "uncommitted text stays dirty after second Escape");
        assert!((te.summary().size.unwrap() - 24.0).abs() < 1e-3, "selected word reverted to 24 px");
        assert_eq!(text_block(&app).text, "Hello", "document reverted to pre-edit text");
        assert_eq!(app.s.history().undo_len(), undo_before, "cancelled edit left no undo step");

        // Committing the text edit preserves "Hello world" at 24 px and Undo restores "Hello".
        crate::stage::commit_text(&mut app);
        let committed = text_block(&app);
        assert_eq!(committed.text, "Hello world");
        assert!(committed.styled_runs().iter().all(|r| (r.style.size - 24.0).abs() < 1e-3));
        assert_eq!(app.s.history().undo_len(), undo_before + 1);
        app.run("edit.undo", json!({}));
        assert_eq!(text_block(&app).text, "Hello");
    }

    #[test]
    fn escape_after_arrow_up_step_in_size_reverts_to_stepped_value_in_both_editor_and_document() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
        app.run("text.create", json!({"text": "Hello", "x": 80, "y": 80, "size": 24.0}));
        let id = app.s.selected_elements()[0].1.id;
        let block = text_block(&app);
        let undo_before = app.s.history().undo_len();

        let te = TextEditing::new(egui::pos2(80.0, 80.0), Some(id), Some(&block), &app.s.text_style);
        app.text_edit = Some(te);

        run_app_frame(&ctx, &mut app, vec![]);
        // Select all characters in the stage text editor so Size edits the text runs, not just a caret style.
        run_app_frame(
            &ctx,
            &mut app,
            vec![
                egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND },
                egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::COMMAND },
            ],
        );
        let nodes = run_app_frame(&ctx, &mut app, vec![]);
        assert_eq!(app.text_edit.as_ref().unwrap().range(), (0, 5), "whole word selected in stage text");
        let size_pt = node_center(&nodes, "Font size");

        // Focus Size and press ArrowUp: commits the stepped size as its own undo step while keeping focus.
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), primary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![primary(size_pt, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        assert_eq!(app.text_edit.as_ref().unwrap().range(), (0, 5), "the stage selection outlives the click that moves the focus to Size");
        run_app_frame(&ctx, &mut app, key_tap(egui::Key::ArrowUp));
        run_app_frame(&ctx, &mut app, vec![]);
        let stepped = app.text_edit.as_ref().unwrap().summary().size.unwrap();
        assert!(stepped > 24.0, "ArrowUp stepped Size above 24 (got {stepped})");
        assert_eq!(
            app.s.history().undo_len(),
            undo_before + 1,
            "ArrowUp committed its own undo step (sel={:?}, in_gesture={}, doc_size={}, stepped={stepped}, snap={:?})",
            app.text_edit.as_ref().unwrap().range(),
            app.s.in_gesture(),
            text_block(&app).styled_runs()[0].style.size,
            app.text_edit.as_ref().unwrap().style_snapshot.is_some(),
        );

        // Select all, type "40", then press Escape: both editor and document must revert to `stepped`.
        run_app_frame(
            &ctx,
            &mut app,
            vec![
                egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::COMMAND },
                egui::Event::Key { key: egui::Key::A, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::COMMAND },
            ],
        );
        run_app_frame(&ctx, &mut app, vec![egui::Event::Text("40".into())]);
        run_app_frame(&ctx, &mut app, vec![]);
        assert!((app.text_edit.as_ref().unwrap().summary().size.unwrap() - 40.0).abs() < 1e-3, "typed 40 live");

        run_app_frame(&ctx, &mut app, key_tap(egui::Key::Escape));
        run_app_frame(&ctx, &mut app, vec![]);
        let editor_size = app.text_edit.as_ref().expect("text edit stays open").summary().size.unwrap();
        let doc_size = text_block(&app).styled_runs()[0].style.size;
        assert!((editor_size - stepped).abs() < 1e-3, "editor reverted to stepped {stepped}, got {editor_size}");
        assert!((doc_size - stepped).abs() < 1e-3, "document reverted to stepped {stepped}, got {doc_size}");
        assert_eq!(app.s.history().undo_len(), undo_before + 1, "Escape left only the ArrowUp undo step");
    }

    #[test]
    fn blurring_text_style_number_to_another_field_does_not_steal_focus_back() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
        app.run("text.create", json!({"text": "Hello", "x": 80, "y": 80, "size": 24.0}));
        let id = app.s.selected_elements()[0].1.id;
        let block = text_block(&app);
        let mut te = TextEditing::new(egui::pos2(80.0, 80.0), Some(id), Some(&block), &app.s.text_style);
        te.sel = (0, 5);
        app.text_edit = Some(te);

        run_app_frame(&ctx, &mut app, vec![]);
        let nodes = run_app_frame(&ctx, &mut app, vec![]);
        let size_pt = node_center(&nodes, "Font size");
        let letter_pt = node_center(&nodes, "Letter spacing");

        // Focus Size, type an expression ("24+10") that evaluates on blur, then click Letter spacing.
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(size_pt), primary(size_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![primary(size_pt, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::Text("24+10".into())]);
        run_app_frame(&ctx, &mut app, vec![]);
        run_app_frame(&ctx, &mut app, vec![egui::Event::PointerMoved(letter_pt), primary(letter_pt, true)]);
        run_app_frame(&ctx, &mut app, vec![primary(letter_pt, false)]);
        run_app_frame(&ctx, &mut app, vec![]);
        assert!((app.text_edit.as_ref().unwrap().summary().size.unwrap() - 34.0).abs() < 1e-3, "expression committed on blur");
        assert!(!ctx.memory(|m| m.has_focus(crate::stage::stage_text_id())), "blurring Size to Letter spacing did not yank focus back to stage text");
    }
}

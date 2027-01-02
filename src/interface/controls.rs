//! Control styles shared by the inspectors, dialogs, command menus and timeline.
//! AniCraft's rows wrap and its dock can get very narrow. Allocate in the host
//! layout, then give Craft that rectangle for painting, input and accessibility.
use crate::theme::{T, Type, font};
use craft::behavior::Proposal;
use craft::ui::buttons::{Button, ToggleButton};
use craft::ui::choice::Checkbox;
use craft::ui::contract::{Bind, Props, Show};
use craft::ui::display::{Divider, Elide, Text};
use craft::ui::fonts::FontRef;
use craft::ui::menu::MenuItem;
use craft::ui::primitives::DocRun;
use egui::{Color32, Response, TextStyle, TextWrapMode, Ui, Vec2, Widget, WidgetText};

/// Colour role for [`selectable_caption`], mapped directly to Craft's shade and tone tokens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextTone {
    Normal,
    Muted,
    Faint,
    Error,
    Ok,
}

pub trait EditorUi {
    fn caption(&mut self, text: impl Into<WidgetText>) -> Response;
    fn selectable_caption(&mut self, role: Type, value: impl AsRef<str>, tone: TextTone) -> Response;
    fn action(&mut self, text: impl Into<WidgetText>) -> Response;
    fn compact_action(&mut self, text: impl Into<WidgetText>) -> Response;
    fn choice(&mut self, selected: bool, text: impl Into<WidgetText>) -> Response;
    fn format_choice(&mut self, selected: bool, mark: egui::RichText) -> Response;
    fn choose<V: PartialEq>(&mut self, current: &mut V, value: V, text: impl Into<WidgetText>) -> Response;
    fn check(&mut self, on: &mut bool, text: impl Into<WidgetText>) -> Response;
    fn rule(&mut self) -> Response;
    /// A menu row that opens a submenu: Craft's submenu row, the egui menu stack's open/close and arrow-key handling.
    fn submenu(&mut self, text: impl Into<WidgetText>, body: impl FnOnce(&mut Ui)) -> Response;
}

impl EditorUi for Ui {
    fn caption(&mut self, text: impl Into<WidgetText>) -> Response {
        caption(self, text.into(), self.wrap_mode())
    }

    fn selectable_caption(&mut self, role: Type, value: impl AsRef<str>, tone: TextTone) -> Response {
        selectable_caption(self, role, value, tone, self.wrap_mode())
    }

    fn action(&mut self, text: impl Into<WidgetText>) -> Response {
        self.add(Action::new(text))
    }

    fn compact_action(&mut self, text: impl Into<WidgetText>) -> Response {
        self.add(Action::new(text).small())
    }

    fn choice(&mut self, selected: bool, text: impl Into<WidgetText>) -> Response {
        self.add(Action::choice(selected, text))
    }

    fn format_choice(&mut self, selected: bool, mark: egui::RichText) -> Response {
        self.add(Action { format_mark: true, ..Action::choice(selected, mark) })
    }

    fn choose<V: PartialEq>(&mut self, current: &mut V, value: V, text: impl Into<WidgetText>) -> Response {
        let mut response = self.choice(*current == value, text);
        if response.clicked() && *current != value {
            *current = value;
            response.mark_changed();
        }
        response
    }

    fn check(&mut self, on: &mut bool, text: impl Into<WidgetText>) -> Response {
        let was = *on;
        let text = text.into();
        let label = text.text().to_owned();
        let styled = (!label.is_empty() && !matches!(&text, WidgetText::Text(_)))
            .then(|| text.into_galley(self, Some(self.wrap_mode()), self.available_width(), TextStyle::Body))
            .filter(|g| {
                g.job.sections.iter().any(|s| {
                    s.format.font_id != font(Type::Body)
                        || (s.format.color != Color32::PLACEHOLDER && s.format.color != T.text)
                        || s.format.italics
                        || !s.format.underline.is_empty()
                        || !s.format.strikethrough.is_empty()
                })
            });
        let mut response = if let Some(ref galley) = styled {
            use craft::ui::contract::{FieldLayout, LabelKind, ShowContainer as _, SideLabel};
            use craft::ui::layout_components::Row;
            let row = Row::new().show(self, |ui, cx| {
                let side = SideLabel::new().layout(FieldLayout::After).kind(LabelKind::Hidden);
                let check = Checkbox::new(Bind::bound(&mut *on)).label(label.clone());
                cx.labelled_with(ui, "check", label.clone().into(), side, check, caption_text(galley)).response
            });
            row.inner.unwrap_or(row.output)
        } else {
            let check = Checkbox::new(Bind::bound(on));
            if label.is_empty() {
                let (id, rect) = self.allocate_space(Vec2::splat(self.spacing().interact_size.y));
                check.id(id).show_at(self, rect)
            } else if !egui::containers::menu::is_in_menu(self) {
                check.label(label.clone()).show(self)
            } else {
                // Bound the label when measuring an auto-sized popup. Giving the
                // label the whole viewport would make a short menu as wide as it.
                // Craft's box and its gap to the label come from the interface sizes, not egui's icon spacing: bound
                // the room by what Craft lays out for the same check, or the widest check of a menu wraps its label
                // below the row. A leaf's measure is the box alone (its label step does not measure), so the row is
                // the box, the scope's inline gap (Craft's label gap beside a check) and the label in its Body role.
                let gap = craft::ui::style::StyleCx::of_env(self.ctx(), &craft::ui::runtime::env::Env::of(self)).control().gap;
                let craft = Checkbox::new(Bind::given(was)).measure_in(self, Proposal::Ideal).x
                    + gap
                    + Text::new(label.clone()).measure_in(self, Proposal::Ideal).x;
                let width = (self.painter().layout_no_wrap(label.clone(), font(Type::Body), T.text).size().x
                    + self.spacing().icon_width
                    + self.spacing().icon_spacing)
                    .max(craft);
                let height = self.spacing().interact_size.y;
                // The menu takes exactly the row in every pass, whatever the Craft check claims inside it: in egui's
                // sizing pass the row is not justified to the menu's width and the check stood 36.5 pt there (28 laid
                // out), so the ruler onion menu (eight checks) was measured 68 pt taller than it lays out and its first
                // frame was placed off. `show` keeps Craft's label step, which paints the label (`show_at` does not).
                let (_, rect) = self.allocate_space(egui::vec2(width, height));
                let layout = egui::Layout::left_to_right(egui::Align::Center);
                let mut row = self.new_child(egui::UiBuilder::new().max_rect(rect).layout(layout));
                row.set_min_height(height);
                check.label(label.clone()).show(&mut row)
            }
            .response
        };
        let edge = self.visuals().widgets.inactive.bg_stroke;
        if edge.width > 0. && !T.control_outline {
            let side = self.spacing().icon_width;
            let square = egui::Rect::from_center_size(response.rect.center(), Vec2::splat(side));
            self.painter().rect_stroke(square, T.rc(), edge, egui::StrokeKind::Inside);
        }
        if !label.is_empty() && response.visible() {
            use craft::ui::runtime::memory::sub;
            let caption = sub(sub(response.id, "field"), "label");
            self.ctx().accesskit_node_builder(caption, |node| node.clear_label());
            if styled.is_some() {
                self.ctx().accesskit_node_builder(sub(response.id, "content"), |node| node.clear_label());
            }
        }
        if was != *on {
            response.mark_changed();
        }
        response
    }

    fn submenu(&mut self, text: impl Into<WidgetText>, body: impl FnOnce(&mut Ui)) -> Response {
        submenu(self, text.into(), body)
    }

    fn rule(&mut self) -> Response {
        let horizontal = self.layout().is_horizontal();
        if !horizontal && craft::ui::runtime::env::Env::of(self).get::<craft::ui::contract::InMenu>().0 {
            return Divider::horizontal().show(self);
        }
        let room = if self.is_sizing_pass() { Vec2::ZERO } else { self.available_size_before_wrap() };
        let (divider, size) =
            if horizontal { (Divider::vertical(), egui::vec2(6., room.y)) } else { (Divider::horizontal(), egui::vec2(room.x, 6.)) };
        let (id, rect) = self.allocate_space(size);
        divider.id(id).show_at(self, rect)
    }
}

/// An inline error notice in the palette's error tone. Set `announce` when no other live region
/// (such as the status bar) already announces the same error.
pub fn error_notice(ui: &mut Ui, message: impl Into<String>, announce: bool) -> Response {
    use craft::theme::variant::Tone;
    use craft::ui::contract::Politeness;
    use craft::ui::notices::{Notice, NoticeLayout};

    let mut notice = Notice::new(Tone::Bad, message.into()).layout(NoticeLayout::Inline);
    if announce {
        notice = notice.announce(Politeness::Polite);
    }
    notice.show(ui).response
}

/// Draw the palette’s radio outline inside Craft’s well. A centred stroke clips at the edge and doubles the ring in light and
/// high contrast. Preferences also needs a visible outline in graphite.
pub fn radio<V: craft::behavior::Value>(ui: &mut Ui, radio: craft::ui::choice::Radio<V>) -> Response {
    use craft::ui::contract::Show as _;
    let response = radio.show(ui);
    if craft::ui::runtime::measure::active(ui.ctx()) {
        return response;
    }
    let widgets = &ui.visuals().widgets;
    let mut edge = if response.enabled() && response.hovered() { widgets.hovered.bg_stroke } else { widgets.inactive.bg_stroke };
    // A radio disabled through Craft's prop draws in an enabled ui, which egui would have faded for it.
    if !response.enabled() && ui.is_enabled() {
        edge.color = edge.color.gamma_multiply(ui.visuals().disabled_alpha());
    }
    if edge.width > 0. && edge.color.a() > 0 {
        // The response is Craft's box (its measure is the icon square; the label's hit area is the label step's).
        let side = response.rect.width();
        let square = egui::Rect::from_center_size(response.rect.center(), Vec2::splat(side));
        ui.painter().rect_stroke(square, egui::CornerRadius::from(side / 2.0), edge, egui::StrokeKind::Inside);
    }
    response
}

/// Craft keeps the ring in `rect` and the clipped ring and label in `interact_rect`.
pub fn disabled_radio_reason(r: &Response, reason: &str) {
    if r.enabled() || !r.interact_rect.is_positive() || craft::ui::runtime::measure::active(&r.ctx) {
        return;
    }
    let mut area = r.clone();
    area.rect = r.interact_rect;
    area.on_disabled_hover_text(reason);
    r.ctx.accesskit_node_builder(r.id, |node| node.set_description(reason));
}

/// Keep the surrounding form’s spacing for radio labels and notes. Craft’s default row gap pulls notes 4 pt left and changes
/// where the group wraps. The group remains a single Tab stop.
pub fn radio_group<T: craft::behavior::Value + 'static, R>(
    ui: &mut Ui,
    group: craft::ui::choice::RadioGroup<'_, T>,
    mut add: impl FnMut(&mut Ui) -> R,
) -> craft::ui::contract::Inner<craft::ui::contract::EditResponse<T>, R> {
    use craft::ui::contract::ShowContainer as _;
    let host = ui.spacing().item_spacing;
    group.show(ui, |ui, _| {
        ui.spacing_mut().item_spacing = host;
        add(ui)
    })
}

fn caption_text(galley: &egui::Galley) -> Text {
    let runs: Vec<_> = galley
        .job
        .sections
        .iter()
        .map(|section| {
            let f = &section.format;
            let face = match &f.font_id.family {
                egui::FontFamily::Monospace => FontRef::monospace(),
                egui::FontFamily::Proportional => FontRef::proportional(),
                egui::FontFamily::Name(name) => FontRef::named(name),
            };
            let ink = if f.color == Color32::PLACEHOLDER { T.text } else { f.color };
            let mut span = DocRun::new(&galley.job.text[section.byte_range.start.0..section.byte_range.end.0], face, f.font_id.size, ink.into());
            span.italic = f.italics;
            span.underline = !f.underline.is_empty();
            span.strikethrough = !f.strikethrough.is_empty();
            span
        })
        .collect();
    Text::spans(&runs)
}

/// Keep the text as the accessible value. Selection and copy include the full text of a shortened line.
pub fn selectable_caption(ui: &mut Ui, role: Type, value: impl AsRef<str>, tone: TextTone, mode: TextWrapMode) -> Response {
    use craft::theme::variant::Tone;
    use craft::ui::display::Shade;
    use craft::ui::primitives::Span;
    use craft::ui::style::TypeRole;
    use craft::ui::text::SelectableText;

    let face = match role {
        Type::Caption | Type::DataSmall | Type::Path | Type::Key => TypeRole::Caption,
        Type::Data | Type::DataLarge => TypeRole::Mono,
        // `Type::Label` is 12 pt proportional (`theme::font`), matching the status bar hint.
        // `TypeRole::Label` is 13 pt for control chrome, so `MessageBody` carries the 12 pt size.
        Type::Label => TypeRole::MessageBody,
        Type::Body => TypeRole::Body,
        Type::Title => TypeRole::Title,
        Type::Heading => TypeRole::Heading,
    };
    let mut span = Span::new(value.as_ref());
    if matches!(role, Type::Path | Type::Key | Type::DataSmall) {
        span = span.mono().at_role_size();
    }
    let text = SelectableText::spans("", vec![span]).role(face);
    let text = match tone {
        TextTone::Normal => text,
        TextTone::Muted => text.shade(Shade::Muted),
        TextTone::Faint => text.shade(Shade::Faint),
        TextTone::Error => text.tone(Tone::Bad),
        TextTone::Ok => text.tone(Tone::Good),
    };
    let text = match mode {
        TextWrapMode::Wrap => text.multiline(),
        TextWrapMode::Truncate => text.elide(Elide::End),
        TextWrapMode::Extend => text,
    };
    let response = text.show(ui);
    if !ui.is_sizing_pass() {
        ui.ctx().accesskit_node_builder(response.id, |node| node.clear_label());
    }
    response
}

/// Resolve existing typography roles, including font overrides and coloured
/// document runs, without flattening data and prose to the same face.
pub fn caption(ui: &mut Ui, text: WidgetText, mode: TextWrapMode) -> Response {
    let galley = text.into_galley(ui, Some(mode), ui.available_width(), TextStyle::Body);
    let (id, rect) = ui.allocate_space(galley.size());
    unexposed_while_sizing(ui, rect, id);
    let how = if mode == TextWrapMode::Truncate { Elide::End } else { Elide::Off };
    let response = caption_text(&galley).id(id).elide(how).show_at(ui, rect);
    if response.id != id {
        unexposed_while_sizing(ui, rect, response.id);
    }
    // A label exposes its text as the value. Reserve the accessible name
    // for the control it describes and for explicit Named::named overrides.
    ui.ctx().accesskit_node_builder(response.id, |node| node.clear_label());
    response
}

/// Craft registers nothing for a control laid out in egui's sizing pass, the invisible first pass of a new window or
/// popup (ui-contract run.rs: "no id registration, sensing or memory writes"). A node written for its id after that
/// (a picker's role and value, a menu row's shortcut, the caption's cleared name or a caller's `Named::set_name`)
/// would then be made there: a node with a name and no bounds that takes no action, which a lookup by name finds
/// before the window shows the control (Stagger Frames' Padding picker). Register the id as egui registers its own
/// widgets in that pass, invisible, so those writes are dropped for it as they are for egui's. Nothing changes in a
/// pass that shows the control.
fn unexposed_while_sizing(ui: &Ui, rect: egui::Rect, id: egui::Id) {
    if ui.is_sizing_pass() && !ui.is_visible() {
        let _ = ui.interact(rect, id, egui::Sense::hover());
    }
}

/// The horizontal inset of a menu row's content from Craft's resolved theme tokens (`space.pad.regular`).
fn menu_row_inset(ui: &Ui) -> f32 {
    craft::ui::runtime::env::Env::of(ui).tokens.space.pad.regular
}

pub struct Action {
    label: WidgetText,
    selected: Option<bool>,
    fill: Option<Color32>,
    minimum: Vec2,
    key: Option<WidgetText>,
    small: bool,
    format_mark: bool,
    check: Option<bool>,
}

impl Action {
    pub fn new(label: impl Into<WidgetText>) -> Self {
        Self { label: label.into(), selected: None, fill: None, minimum: Vec2::ZERO, key: None, small: false, format_mark: false, check: None }
    }
    pub fn choice(selected: bool, label: impl Into<WidgetText>) -> Self {
        Self { selected: Some(selected), ..Self::new(label) }
    }
    /// The check mark is separate from the accessible name.
    pub fn menu_check(on: bool, label: impl Into<WidgetText>) -> Self {
        Self { check: Some(on), ..Self::new(label) }
    }
    pub fn min_size(mut self, size: Vec2) -> Self {
        self.minimum = size;
        self
    }
    pub fn small(mut self) -> Self {
        self.small = true;
        self
    }
    pub fn fill(mut self, ink: Color32) -> Self {
        self.fill = Some(ink);
        self
    }
    pub fn shortcut_text(mut self, key: impl Into<WidgetText>) -> Self {
        self.key = Some(key.into());
        self
    }
}

impl Widget for Action {
    fn ui(self, ui: &mut Ui) -> Response {
        let mut pad = ui.spacing().button_padding;
        if self.small {
            pad.y = 0.;
        }
        let label = self.label.text().to_owned();
        let in_menu = egui::containers::menu::is_in_menu(ui);
        let in_picker = in_menu && ui.data(|d| d.get_temp::<egui::Id>(egui::Id::unique("anicraft_picker"))) == Some(ui.layer_id().id);
        let menu = (!ui.layout().is_horizontal() && in_menu) || self.key.is_some();
        // Menus reduce egui's padding to almost zero. Their inline controls
        // still need room for Craft's button face on both sides of the text.
        if in_menu && !menu {
            pad.x = pad.x.max(ui.spacing().item_spacing.x);
        }
        // A Craft menu row insets its label by the menu's own padding, not egui's
        // (which menus cut to a couple of pixels). Allocate for that inset, or the
        // widest row of a popup is narrower than its label and Craft elides it.
        if menu {
            pad.x = pad.x.max(menu_row_inset(ui));
        }
        let available = (ui.available_width() - 2. * pad.x).max(1.);
        let tinted_label = self.fill.is_some() && matches!(self.label, WidgetText::RichText(_));
        let text = self.label.into_galley(ui, Some(TextWrapMode::Extend), available, if self.small { TextStyle::Small } else { TextStyle::Button });
        let mono = text.job.sections.first().is_some_and(|run| run.format.font_id.family == egui::FontFamily::Monospace);
        let mut size = text.size() + 2. * pad;
        if !self.small {
            size.y = size.y.max(ui.spacing().interact_size.y);
        }
        // Reserve the button width that Craft measures to avoid shortening its label. Keep the host row height.
        if !menu {
            let measured = match self.selected {
                Some(selected) => ToggleButton::new(label.clone(), Bind::given(selected)).measure_in(ui, Proposal::Ideal),
                None => face(&label, in_menu, self.fill, self.small).measure_in(ui, Proposal::Ideal),
            };
            size.x = size.x.max(measured.x);
        }
        // A compact floating header reserves space for its menu. Give Craft the bounded face so it elides the text and
        // keeps the full name. After the measured width, which would widen the face past the header again.
        if !menu && ui.wrap_mode() == TextWrapMode::Truncate {
            size.x = size.x.min(ui.available_width());
        }
        let key = match &self.key {
            Some(k) if !k.text().is_empty() => {
                ui.painter().layout_no_wrap(k.text().to_owned(), font(Type::Key), T.text_faint).size().x + ui.spacing().item_spacing.x
            }
            _ => 0.,
        };
        size.x += key;
        // A choice row in a menu is a check row whether it is chosen or not: a check row reserves Craft's mark column
        // either way, so the captions of a choice list (a Picker's) start at one x and do not move with the selection,
        // and every option exposes its checked state. (An entry checked on at a level without values, as an
        // egui-hosted menu's is, took the column only on the chosen row: ui-widgets menu/item.rs `mark`.)
        let mark = self.check.or(self.selected);
        // Plain action rows inside a picker (such as "Remove tween" or "Motion Editor") reserve
        // the empty mark column so their labels share one left edge with choice rows, while
        // keeping their MenuItem role without a checked or selected state.
        let row_mark = mark.or((in_picker && self.check.is_none()).then_some(false));
        // A checked row takes Craft's mark column: allocate the row Craft measures, or its label is elided. The key
        // column is painted past the Craft row's own measure (which has no shortcut), so it is added to it.
        if menu && let Some(on) = row_mark {
            let mut row = MenuItem::new(craft::keymap::mnemonic::literal(&label)).no_icon(true).check(on);
            size.x = size.x.max(row.measure_in(ui, Proposal::Ideal).x + key);
        }
        let row = menu.then(|| {
            let mut row = MenuItem::new(craft::keymap::mnemonic::literal(&label)).no_icon(true);
            if let Some(on) = row_mark {
                row = row.check(on);
            }
            if mono {
                // Let the menu place the data after its check column. The plain name still
                // drives mnemonics, the accessibility tree and activation.
                use craft::ui::list::ThumbAspect;
                use craft::ui::primitives::{DocText, FacePaint};
                let style = &text.job.sections[0].format;
                let height = text.size().y;
                let aspect = ThumbAspect::from_ratio(text.size().x / height);
                let key = egui::Id::unique((&label, &style.font_id, style.color)).value();
                let run = DocRun::new(label.clone(), FontRef::monospace(), style.font_id.size, style.color.into());
                let sample = FacePaint::new(key, move |cx, mut slot| {
                    slot.min.y = slot.center().y - height * 0.5;
                    cx.with_draw(|draw| draw.doc(slot, &DocText::new(std::slice::from_ref(&run)).elide()));
                });
                row = row.sample(aspect, sample).sample_only();
                size.x = size.x.max(row.measure_in(ui, Proposal::Ideal).x);
            }
            row
        });
        let (id, rect) = ui.allocate_space(size.max(self.minimum));
        unexposed_while_sizing(ui, rect, id);
        let response = if let Some(row) = row {
            let row = row.id(id);
            // AniCraft manages the focused item of an egui menu (F10, Alt and
            // mnemonics), so activation need not come from a Craft menu level.
            let focused = ui.memory(|m| m.has_focus(id));
            if ui.is_enabled() && (focused || ui.rect_contains_pointer(rect)) {
                ui.painter().rect_filled(rect, T.rc(), if focused { T.accent_dim } else { T.hover });
            }
            let output = row.show_at(ui, rect);
            let mut response = output.response;
            let keyed = focused && response.enabled() && take_activate(ui, &[egui::Key::Enter, egui::Key::Space]);
            if in_picker && self.check.is_none() {
                if let Some(selected) = self.selected {
                    ui.ctx().accesskit_node_builder(response.id, |node| {
                        node.set_role(egui::accesskit::Role::ListBoxOption);
                        node.clear_toggled();
                        node.set_selected(selected);
                    });
                } else {
                    ui.ctx().accesskit_node_builder(response.id, |node| {
                        node.set_role(egui::accesskit::Role::MenuItem);
                        node.clear_toggled();
                    });
                }
            }
            if let Some(key) = self.key
                && !key.text().is_empty()
            {
                // Keep the editor's monospace key column and expose the actual
                // binding separately from the translated command name.
                ui.ctx().accesskit_node_builder(response.id, |node| node.set_keyboard_shortcut(key.text()));
                ui.painter().text(rect.right_center() - egui::vec2(pad.x, 0.), egui::Align2::RIGHT_CENTER, key.text(), font(Type::Key), T.text_faint);
            }
            if (keyed || output.ran) && response.enabled() && !response.clicked() {
                response.flags.insert(egui::response::Flags::FAKE_PRIMARY_CLICKED);
            }
            response
        } else if let Some(selected) = self.selected {
            let toggle = ToggleButton::new(label, Bind::given(selected)).id(id);
            let styled = text.job.sections.iter().any(|run| {
                run.format.italics || !run.format.underline.is_empty() || (run.format.color != Color32::PLACEHOLDER && run.format.color != T.text)
            });
            let mut response = if self.format_mark || mono || styled {
                // The mark or styled label demonstrates its style (formatting marks, monospace keys,
                // History's dimmed/italic rows). Craft keeps the name, face, input and focus while
                // the measured galley preserves colour, italics and underline.
                let response = toggle.painted("").show_at(ui, rect).edit.response;
                frame_edge(ui, &response, rect, Some(selected));
                ui.painter().with_clip_rect(rect).galley(rect.center() - text.size() * 0.5, text, T.text);
                response
            } else {
                let response = toggle.show_at(ui, rect).edit.response;
                frame_edge(ui, &response, rect, Some(selected));
                response
            };
            if in_menu
                && response.enabled()
                && !response.clicked()
                && ui.memory(|m| m.has_focus(response.id))
                && take_activate(ui, &[egui::Key::Enter])
            {
                response.flags.insert(egui::response::Flags::FAKE_PRIMARY_CLICKED);
            }
            with_secondary_click(ui, response)
        } else {
            let button = face(&label, in_menu, self.fill, self.small).id(id);
            let mut response = if mono || tinted_label {
                let response = button.painted("").show_at(ui, rect).response;
                ui.painter().with_clip_rect(rect).galley(rect.center() - text.size() * 0.5, text, T.text);
                response
            } else {
                button.show_at(ui, rect).response
            };
            frame_edge(ui, &response, rect, None);
            if in_menu
                && response.enabled()
                && !response.clicked()
                && ui.memory(|m| m.has_focus(response.id))
                && take_activate(ui, &[egui::Key::Enter])
            {
                response.flags.insert(egui::response::Flags::FAKE_PRIMARY_CLICKED);
            }
            with_secondary_click(ui, response)
        };
        if response.id != id {
            unexposed_while_sizing(ui, rect, response.id);
        }
        if in_menu && response.gained_focus() {
            response.scroll_to_me(None);
        }
        // A keyboard choice or command has no pointer release to dismiss the list.
        if in_picker && response.clicked() {
            ui.close();
        }
        response
    }
}

/// Consume one unmodified non-repeat activation key press (e.g. Enter or Space) in an egui popup.
fn take_activate(ui: &Ui, keys: &[egui::Key]) -> bool {
    ui.input_mut(|input| {
        let pos = input.events.iter().position(|event| {
            matches!(
                event,
                egui::Event::Key { key, pressed: true, repeat: false, modifiers, .. }
                    if !modifiers.any() && keys.contains(key)
            )
        });
        if let Some(pos) = pos {
            input.events.remove(pos);
            true
        } else {
            false
        }
    })
}

/// Restore the editor’s light and high-contrast button borders on flat Craft faces.
fn frame_edge(ui: &Ui, response: &Response, rect: egui::Rect, selected: Option<bool>) {
    if response.is_pointer_button_down_on() || response.has_focus() || craft::ui::runtime::measure::active(ui.ctx()) {
        return;
    }
    let widgets = &ui.visuals().widgets;
    let hovered = response.enabled() && (response.hovered() || response.highlighted());
    if selected == Some(false) && !hovered {
        return;
    }
    let stroke = if hovered { widgets.hovered.bg_stroke } else { widgets.inactive.bg_stroke };
    if stroke.width > 0. && stroke.color.a() > 0 {
        ui.painter().rect_stroke(rect, widgets.inactive.corner_radius, stroke, egui::StrokeKind::Inside);
    }
}

/// The Craft button an [`Action`] shows outside a menu row: ghost inside a menu, tinted by a fill, small on request.
/// One constructor for both the measure and the show, so the allocated width is the painted face's.
fn face(label: &str, in_menu: bool, fill: Option<Color32>, small: bool) -> Button<'static> {
    let mut button = Button::new(label.to_owned());
    if in_menu {
        button = button.variant(craft::theme::Variant::GHOST);
    }
    if let Some(fill) = fill {
        button = button.tint(craft::theme::Rgba(fill.to_srgba_unmultiplied()));
    }
    if small {
        button = button.size(craft::theme::ControlSize::Sm);
    }
    button
}

/// Craft's Button and ToggleButton sense a primary click and focus only (no `Sense::CONTEXT_CLICK`),
/// so a right-click on a command chip never reaches `Response::context_menu` or `secondary_clicked`.
/// The pointer button is still egui input, so report it when both press and release land in the
/// same enabled control.
fn with_secondary_click(ui: &Ui, mut response: Response) -> Response {
    let key = response.id.with("anicraft_secondary_press");
    let clipped = ui.clip_rect().intersect(response.rect);
    let global_rect = ui.ctx().layer_transform_to_global(ui.layer_id()).map_or(clipped, |t| t * clipped);
    let (press_pos, clicked, down) = ui.input(|i| {
        let press_pos = i
            .events
            .iter()
            .find_map(|e| match *e {
                egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed: true, .. } => Some(pos),
                _ => None,
            })
            .or_else(|| {
                i.pointer
                    .button_pressed(egui::PointerButton::Secondary)
                    .then(|| i.pointer.press_origin().or_else(|| i.pointer.interact_pos()))
                    .flatten()
            });
        (press_pos, i.pointer.button_clicked(egui::PointerButton::Secondary), i.pointer.button_down(egui::PointerButton::Secondary))
    });
    if let Some(pos) = press_pos {
        let in_row = response.enabled() && global_rect.is_positive() && global_rect.contains(pos) && ui.ctx().layer_id_at(pos) == Some(ui.layer_id());
        ui.data_mut(|d| {
            if in_row {
                d.insert_temp(key, true);
            } else {
                d.remove_temp::<bool>(key);
            }
        });
    }
    if clicked {
        let started_here = ui.data_mut(|d| d.remove_temp::<bool>(key)).unwrap_or(false);
        if started_here && response.enabled() && ui.rect_contains_pointer(response.rect) {
            response.flags.insert(egui::response::Flags::CLICKED);
        }
    } else if !down {
        ui.data_mut(|d| d.remove_temp::<bool>(key));
    }
    response
}

/// Where a press menu hangs from its opener: from the opener's start edge when the menu fits there,
/// else from its end edge. A Craft `Menu` keeps the start edge and slides inside the window instead,
/// so a menu opened near the window's right edge would sit against that edge, off its opener
/// (Library options, Swap…). The menu's width is the one it showed at in the last pass ([`hung`]).
pub fn hang<'a>(menu: craft::ui::menu::Menu<'a>, ui: &Ui, opener: &Response) -> craft::ui::menu::Menu<'a> {
    if hangs_from_end(ui, opener, ui.data(|d| d.get_temp::<f32>(hang_key(opener)))) { menu.align(craft::behavior::overlay::Align::End) } else { menu }
}

/// Remember the measured width for [`hang`] so a press menu stays attached to its opener on subsequent frames.
pub fn hung(ui: &Ui, opener: &Response, menu: &Response) {
    if !menu.rect.is_positive() {
        return;
    }
    let key = hang_key(opener);
    let width = menu.rect.width();
    let placed = hangs_from_end(ui, opener, ui.data(|d| d.get_temp::<f32>(key)));
    ui.data_mut(|d| d.insert_temp(key, width));
    if placed != hangs_from_end(ui, opener, Some(width)) {
        ui.ctx().request_discard("a press menu's placement"); // i18n-exempt: egui debug reason
    }
}

/// Whether a menu `width` wide hangs from the end edge of `opener`: it does not fit from the start edge and does from
/// the end. With no width known the menu keeps Craft's start edge.
fn hangs_from_end(ui: &Ui, opener: &Response, width: Option<f32>) -> bool {
    let Some(width) = width else { return false };
    let room = ui.ctx().content_rect();
    let fits_start = opener.rect.left() + width <= room.right() + 0.5;
    let fits_end = opener.rect.right() - width >= room.left() - 0.5;
    !fits_start && fits_end
}

fn hang_key(opener: &Response) -> egui::Id {
    opener.id.with("anicraft.menu.hang")
}

/// Inspector pickers can contain commands, live previews and filter fields as
/// well as choices. Keep the popup in the same stack as AniCraft's menus so
/// that opening one dismisses the other and focus loss closes both.
pub struct Picker {
    widget_key: egui::IdSalt,
    value: WidgetText,
    width: Option<f32>,
    height: Option<f32>,
    truncate: bool,
    close_behavior: egui::PopupCloseBehavior,
}

impl Picker {
    pub fn new(widget_key: impl egui::AsIdSalt) -> Self {
        Self {
            widget_key: egui::IdSalt::new(widget_key),
            value: WidgetText::default(),
            width: None,
            height: None,
            truncate: false,
            close_behavior: egui::PopupCloseBehavior::CloseOnClick,
        }
    }
    pub fn selected_text(mut self, value: impl Into<WidgetText>) -> Self {
        self.value = value.into();
        self
    }
    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }
    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }
    pub fn truncate(mut self) -> Self {
        self.truncate = true;
        self
    }
    pub fn close_behavior(mut self, behavior: egui::PopupCloseBehavior) -> Self {
        self.close_behavior = behavior;
        self
    }
    pub fn show_ui<R>(self, ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<Option<R>> {
        let id = ui.make_persistent_id(self.widget_key);
        let list = id.with("popup");
        let was_open = egui::Popup::is_id_open(ui.ctx(), list);
        let value = self.value.text().to_owned();
        let mut width = self.width.unwrap_or(ui.spacing().combo_width);
        let mut face = Button::new(value.clone())
            .frame(craft::ui::buttons::ButtonFrame::Dropdown)
            .align(craft::ui::primitives::HAlign::Start)
            .trailing_icon(craft::behavior::IconId::new("chevron_down"))
            .popup(craft::ui::contract::PopupKind::Listbox)
            .expanded(was_open);
        if !self.truncate {
            let text = self.value.into_galley(ui, Some(TextWrapMode::Extend), f32::INFINITY, TextStyle::Button);
            width = width.max(text.size().x + ui.spacing().icon_width + ui.spacing().icon_spacing + 2. * ui.spacing().button_padding.x);
            // Craft's dropdown face pads its sides and sets off its chevron by the interface sizes, not egui's
            // icon spacing: a picker that shows its whole value is at least as wide as Craft measures that face.
            // In a narrow form keep the field beside its label if just the inset
            // would force a second row. Still measure the whole value and chevron.
            let room = ui.available_size_before_wrap().x;
            let ideal = face.measure_in(ui, Proposal::Ideal).x;
            let need = if self.width.is_some() && width <= room && ideal > room {
                face = face.tight();
                face.measure_in(ui, Proposal::Ideal).x
            } else {
                ideal
            };
            width = width.max(need);
        }
        let size = egui::vec2(width, ui.spacing().interact_size.y);
        let (_, rect) = ui.allocate_space(size);
        unexposed_while_sizing(ui, rect, id);
        let response = face.id(id).show_at(ui, rect).response;
        if response.id != id {
            unexposed_while_sizing(ui, rect, response.id);
        }
        let height = self.height.unwrap_or(ui.spacing().combo_height);
        // A pointer can open a picker without giving it host focus. Start Tab traversal from this
        // field so that the first Tab goes into the list, even when the menu bar was focused.
        if response.clicked() && !was_open {
            response.request_focus();
            super::focus(&response);
        }
        let inner = egui::Popup::menu(&response)
            .id(list)
            .width(rect.width())
            .max_height_from_constrain(true)
            .close_behavior(super::popup_close_behavior(ui.ctx(), self.close_behavior))
            .style(egui::style::StyleModifier::default())
            .show(|ui| {
                ui.data_mut(|d| d.insert_temp(egui::Id::unique("anicraft_picker"), list));
                ui.set_min_width(ui.available_width());
                egui::ScrollArea::vertical()
                    .max_height(height)
                    .show(ui, |ui| {
                        ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                        contents(ui)
                    })
                    .inner
            })
            .map(|outer| outer.inner);
        let open = egui::Popup::is_id_open(ui.ctx(), list);
        // Consume Escape that closed this popup so an enclosing dialog stays open.
        if was_open && !open {
            ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
        }
        // Leave outside clicks free to focus their target. Return both host and Craft focus after a key closes the list.
        if inner.is_some() && !open && !ui.input(|i| i.pointer.any_click()) {
            response.request_focus();
            super::focus(&response);
        }
        if open {
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("anicraft_picker"), list));
            ui.ctx().accesskit_node_builder(list, |node| node.set_role(egui::accesskit::Role::ListBox));
        }
        ui.ctx().accesskit_node_builder(id, |node| {
            node.set_role(egui::accesskit::Role::ComboBox);
            node.set_value(value);
            node.set_expanded(open);
        });
        egui::InnerResponse { response, inner }
    }
}

/// A row of a menu that opens a submenu: laid out and painted like [`Action`]'s menu rows, with Craft's submenu
/// arrow, and its popup managed by egui's menu stack so hover, the arrow keys and Escape work as for the other rows.
fn submenu(ui: &mut Ui, label: WidgetText, body: impl FnOnce(&mut Ui)) -> Response {
    // Craft insets the row's label by the menu's own padding, not by egui's button padding (which menus cut to 2 pt),
    // as for Action's menu rows: allocated with egui's, a submenu row that is the widest of its popup is narrower than
    // its label and Craft elides it (the Filter presets popup's "Built-in Pr…", "Rename Pr…", "Delete Pre…").
    let mut pad = ui.spacing().button_padding;
    pad.x = pad.x.max(menu_row_inset(ui));
    let name = label.text().to_owned();
    let text = label.into_galley(ui, Some(TextWrapMode::Extend), (ui.available_width() - 2. * pad.x).max(1.), TextStyle::Button);
    let arrow = ui.spacing().icon_width + ui.spacing().item_spacing.x;
    let mut size = text.size() + 2. * pad;
    size.x += arrow;
    // At least the width Craft measures for the row (its inset, label, gap and arrow column), so a label that egui's
    // font metrics put a fraction narrower than Craft's is not elided either.
    let item = || MenuItem::submenu(craft::keymap::mnemonic::literal(&name)).no_icon(true);
    size.x = size.x.max(item().measure_in(ui, Proposal::Ideal).x);
    size.y = size.y.max(ui.spacing().interact_size.y);
    let (id, rect) = ui.allocate_space(size);
    let backdrop = ui.painter().add(egui::Shape::Noop);
    let focused = ui.memory(|m| m.has_focus(id));
    let access_clicked = super::accesskit_clicked(ui.ctx(), id);
    let output = item().id(id).show_at(ui, rect);
    let mut response = output.response;
    let keyed = focused && response.enabled() && (take_activate(ui, &[egui::Key::Enter, egui::Key::Space]) || super::key_activated(ui.ctx()));
    // MenuItem::submenu removes its click and reports keyboard/screen-reader requests via
    // `opens_submenu`; forward those (not hover) to egui's SubMenu, which opens and focuses its first row.
    let non_pointer_open = output.opens_submenu && !response.hovered() && !response.clicked_by(egui::PointerButton::Primary);
    if response.enabled() && (keyed || access_clicked || non_pointer_open) {
        if keyed {
            super::clear_key_activated(ui.ctx());
        }
        if !focused {
            response.request_focus();
        }
        if !response.clicked() {
            response.flags.insert(egui::response::Flags::FAKE_PRIMARY_CLICKED);
        }
    }
    let popup = egui::containers::menu::SubMenu::new().show(ui, &response, body);
    if ui.is_enabled() && (popup.is_some() || response.has_focus() || ui.rect_contains_pointer(rect)) {
        let fill = if response.has_focus() { T.accent_dim } else { T.hover };
        ui.painter().set(backdrop, egui::Shape::rect_filled(rect, T.rc(), fill));
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::text;

    #[test]
    fn actions_keep_the_editors_font_and_ink() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.add(Action::new(text(Type::Key, "Shift+F2").color(T.text)));
            ui.add(Action::new(text(Type::Key, "Press keys…").color(T.on_fill)).fill(T.accent));
            ui.add(Action::new(text(Type::Body, "Save").strong().color(T.on_fill)).fill(T.accent));
            ui.add(Action::new(text(Type::Body, "Discard").color(T.on_fill).strong()).fill(T.danger));
            ui.choice(false, text(Type::Data, "200 %"));
            ui.scope_builder(egui::UiBuilder::new().ui_stack_info(egui::UiStackInfo::new(egui::UiKind::Menu)), |ui| {
                ui.choice(true, text(Type::Data, "48000 Hz"));
            });
        });
        out.textures_delta.clear();
        let tree = out.platform_output.accesskit_update.expect("actions");
        for (name, role, ink) in [
            ("Shift+F2", Type::Key, T.text),
            ("Press keys…", Type::Key, T.on_fill),
            ("Save", Type::Body, T.on_fill),
            ("Discard", Type::Body, T.on_fill),
            ("200 %", Type::Data, T.text),
            ("48000 Hz", Type::Data, T.text),
        ] {
            assert!(tree.nodes.iter().any(|(_, n)| n.label() == Some(name) && n.supports_action(egui::accesskit::Action::Click)), "{name}");
            let mut labels = out.shapes.iter().filter_map(|s| match &s.shape {
                egui::Shape::Text(t) if t.galley.job.text == name => Some(t),
                _ => None,
            });
            let label = labels.next().unwrap_or_else(|| panic!("missing {name}"));
            assert!(labels.next().is_none(), "double-painted {name}");
            let style = &label.galley.job.sections[0].format;
            assert_eq!(style.font_id, font(role), "{name}");
            assert_eq!(style.color, ink, "{name}");
            assert!(!label.galley.elided, "{name}");
        }
    }

    #[test]
    fn controls_laid_out_in_a_sizing_pass_expose_no_node_until_they_are_shown() {
        // A picker must not expose an accessible node without bounds during the window sizing pass.
        use crate::a11y::Named as _;
        use egui::accesskit::{Action as A, Role};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        for sizing in [true, false, true, false] {
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let mut b = egui::UiBuilder::new();
                if sizing {
                    b = b.sizing_pass().invisible();
                }
                ui.scope_builder(b, |ui| {
                    ui.caption("Bottom first");
                    Picker::new("sizing_probe_padding").selected_text("None").show_ui(ui, |ui| ui.label("None")).response.set_name("Padding");
                    ui.add(Action::new("Commit")).set_name("Commit stagger");
                    ui.scope_builder(egui::UiBuilder::new().ui_stack_info(egui::UiStackInfo::new(egui::UiKind::Menu)), |ui| {
                        ui.add(Action::new("Select All").shortcut_text("Ctrl+A"));
                    });
                });
            });
            out.textures_delta.clear();
            let tree = out.platform_output.accesskit_update.expect("a tree");
            let find = |f: &dyn Fn(&egui::accesskit::Node) -> bool| tree.nodes.iter().map(|(_, n)| n).filter(|n| f(n)).cloned().collect::<Vec<_>>();
            let padding = find(&|n| n.label() == Some("Padding"));
            let commit = find(&|n| n.label() == Some("Commit stagger"));
            let caption = find(&|n| n.value() == Some("Bottom first"));
            let keyed = find(&|n| n.keyboard_shortcut().is_some());
            if sizing {
                assert!(
                    padding.is_empty() && commit.is_empty() && caption.is_empty() && keyed.is_empty(),
                    "no node before the controls are shown: {padding:?} {commit:?} {caption:?} {keyed:?}"
                );
                continue;
            }
            let [picker] = &padding[..] else { panic!("one picker named Padding: {padding:?}") };
            assert_eq!(picker.role(), Role::ComboBox);
            assert!(picker.bounds().is_some_and(|b| b.width() > 8. && b.height() > 8.) && picker.supports_action(A::Click), "{picker:?}");
            let [action] = &commit[..] else { panic!("one Commit: {commit:?}") };
            assert!(action.bounds().is_some() && action.supports_action(A::Click), "{action:?}");
            let [text] = &caption[..] else { panic!("one caption: {caption:?}") };
            assert_eq!((text.role(), text.label()), (Role::Label, None));
            let [row] = &keyed[..] else { panic!("one menu row with a key: {keyed:?}") };
            assert_eq!((row.label(), row.keyboard_shortcut()), (Some("Select All"), Some("Ctrl+A")));
        }
    }

    #[test]
    fn formatting_choices_keep_their_marks_on_and_off() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        for selected in [false, true] {
            let mut faces = Vec::new();
            let outline = egui::Stroke::new(1., egui::Color32::GOLD);
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                faces.clear();
                ui.visuals_mut().widgets.inactive.bg_stroke = outline;
                ui.horizontal(|ui| {
                    for label in [text(Type::Body, "B").strong(), text(Type::Body, "I").italics(), text(Type::Body, "U").underline()] {
                        faces.push(ui.format_choice(selected, label).rect);
                    }
                });
            });
            out.textures_delta.clear();
            let tree = out.platform_output.accesskit_update.expect("formatting controls");
            assert_eq!(faces.len(), 3);
            for (mark, face) in ["B", "I", "U"].into_iter().zip(faces) {
                let (_, toggle) = tree.nodes.iter().find(|(_, n)| n.label() == Some(mark)).expect("accessible mark");
                assert_eq!(toggle.toggled(), Some(if selected { egui::accesskit::Toggled::True } else { egui::accesskit::Toggled::False }));
                let outlined = out.shapes.iter().any(|s| matches!(&s.shape, egui::Shape::Rect(r) if r.rect == face && r.stroke == outline));
                assert_eq!(outlined, selected, "resting outline of {mark}");
                let mut labels = out.shapes.iter().filter_map(|s| match &s.shape {
                    egui::Shape::Text(t) if t.galley.job.text == mark => Some(t),
                    _ => None,
                });
                let label = labels.next().expect("formatting mark on the toggle");
                assert!(labels.next().is_none(), "double-painted {mark}");
                let style = &label.galley.job.sections[0].format;
                assert_eq!(style.italics, mark == "I", "{mark}");
                assert_eq!(!style.underline.is_empty(), mark == "U", "{mark}");
                assert_eq!(style.font_id, font(Type::Body));
                assert!((label.pos + label.galley.size() * 0.5).distance(face.center()) <= 1., "{mark}");
            }
        }
    }

    /// Hovering a menu row changes the fill and preserves the row’s ink.
    #[test]
    fn craft_menus_take_the_hover_highlight() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        crate::interface::before_input(&ctx, 1.0);
        let mut seen = None;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let env = craft::ui::runtime::env::Env::of(ui);
            seen = Some(env.get::<craft::ui::list::CommandHighlight>());
        });
        out.textures_delta.clear();
        assert_eq!(seen, Some(craft::ui::list::CommandHighlight::Hover));
    }

    /// interface/sizes.json is AniCraft's layer over Craft's compact size set. Craft drops a file that breaks
    /// one of its rules whole (`AppSizes::parse_or_default` logs and ignores it), so one bad value put every
    /// Craft control back at Craft's own 24 pt height and 12 px text: an icon-only button's glyph of 18 over
    /// the standard 16 pt icon broke `size.icon.glyph_md <= size.icon.md`.
    #[test]
    fn the_interface_sizes_json_is_valid() {
        if let Err(errors) = craft::theme::AppSizes::parse(include_bytes!("sizes.json")) {
            panic!("interface/sizes.json is ignored: {:?}", errors.0);
        }
    }

    /// The push button and the menu rows use their respective height tokens.
    #[test]
    fn craft_controls_stand_the_interface_control_height() {
        use craft::ui::contract::{Show as _, ShowContainer as _, Trigger};
        use craft::ui::menu::Menu;
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        ctx.enable_accesskit();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 600.));
        let (button, rows) = (std::cell::Cell::new(egui::Rect::NOTHING), std::cell::RefCell::new(Vec::new()));
        let mut t = 0.0;
        let mut pass = |events: Vec<egui::Event>| {
            t += 0.1;
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let opener = Button::new("Open").show(ui).response;
                button.set(opener.rect);
                let _ = Menu::new("Sizes".to_owned()).opened_by(&opener, Trigger::Press).show(ui, |ui, _| {
                    rows.borrow_mut().clear();
                    for row in ["First row", "Second row"] {
                        rows.borrow_mut().push(MenuItem::new(row.to_owned()).show(ui).response.rect);
                    }
                });
            });
            out.textures_delta.clear();
        };
        pass(Vec::new());
        pass(Vec::new());
        assert!((button.get().height() - crate::theme::TARGET).abs() < 0.01, "a Craft button is {} high", button.get().height());
        let at = button.get().center();
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        pass(vec![egui::Event::PointerMoved(at), press(true)]);
        pass(vec![press(false)]);
        pass(Vec::new());
        let rows = rows.borrow();
        assert_eq!(rows.len(), 2, "the menu opened");
        for row in rows.iter() {
            assert!((row.height() - 28.0).abs() < 0.01, "a Craft menu row is {} high", row.height());
        }
    }

    /// A short menu should size to its widest row.
    #[test]
    fn a_craft_menu_is_as_wide_as_its_rows() {
        use craft::ui::contract::{Show as _, ShowContainer as _, Trigger};
        use craft::ui::menu::Menu;
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 600.));
        let labels = ["Select Unused Items", "Delete Unused Items…", "Expand All Folders", "Collapse All Folders"];
        let (button, rows) = (std::cell::Cell::new(egui::Rect::NOTHING), std::cell::RefCell::new(Vec::new()));
        let mut shapes = Vec::new();
        let mut t = 0.0;
        let mut pass = |events: Vec<egui::Event>| {
            t += 0.1;
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let opener = Button::new("Options").show(ui).response;
                button.set(opener.rect);
                let _ = Menu::new("Library options".to_owned()).opened_by(&opener, Trigger::Press).show(ui, |ui, _| {
                    rows.borrow_mut().clear();
                    for row in labels {
                        rows.borrow_mut().push(MenuItem::new(row.to_owned()).show(ui).response.rect);
                    }
                });
            });
            out.textures_delta.clear();
            shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
        };
        pass(Vec::new());
        pass(Vec::new());
        let at = button.get().center();
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        pass(vec![egui::Event::PointerMoved(at), press(true)]);
        pass(vec![press(false)]);
        pass(Vec::new());
        let rows = rows.borrow().clone();
        assert_eq!(rows.len(), labels.len(), "the menu opened");
        let mut painted = Vec::new();
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(inner) => shapes.extend(inner),
                egui::Shape::Text(t) => painted.push((t.galley.text().to_owned(), t.galley.elided)),
                _ => {}
            }
        }
        for label in labels {
            assert!(painted.iter().any(|(text, elided)| text == label && !elided), "menu row {label:?} painted {painted:?}");
        }
        for row in &rows {
            assert!(
                row.width() < 192.0 - 0.5,
                "a Craft menu row is {} wide: the menu took Craft's 192 pt popup floor, not its rows' width",
                row.width()
            );
        }
    }

    /// Align the popup to its opener and keep it on screen when the right edge is close.
    #[test]
    fn a_press_menu_hangs_from_the_end_of_an_opener_it_does_not_fit_from_the_start_of() {
        use craft::ui::contract::{ShowContainer as _, Trigger};
        use craft::ui::menu::Menu;
        let labels = ["Select Unused Items", "Delete Unused Items…", "Expand All Folders", "Collapse All Folders"];
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 600.));
        let openers = [
            ("start", egui::Rect::from_min_size(egui::pos2(100., 20.), egui::vec2(60., 28.))),
            ("end", egui::Rect::from_min_size(egui::pos2(780., 20.), egui::vec2(60., 28.))),
        ];
        for (place, opener) in openers {
            let ctx = egui::Context::default();
            crate::interface::install(&ctx);
            crate::theme::apply(&ctx);
            let rows = std::cell::RefCell::new(Vec::new());
            let mut seen = Vec::new();
            let mut completed = Vec::new();
            let mut t = 0.0;
            let mut pass = |events: Vec<egui::Event>| {
                t += 0.1;
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
                let mut menu_rect = egui::Rect::NOTHING;
                rows.borrow_mut().clear();
                let mut out = ctx.run_ui(input, |ui| {
                    let more = Button::new("More").show_at(ui, opener).response;
                    let menu = crate::interface::hang(Menu::new("Library options".to_owned()).opened_by(&more, Trigger::Press), ui, &more);
                    let shown = menu.show(ui, |ui, _| {
                        let mut placed = Vec::new();
                        for row in labels {
                            placed.push(MenuItem::new(row.to_owned()).show(ui).response.rect);
                        }
                        *rows.borrow_mut() = placed;
                    });
                    menu_rect = shown.output.response.rect;
                    crate::interface::hung(ui, &more, &shown.output.response);
                });
                out.textures_delta.clear();
                completed.push(out.platform_output.num_completed_passes);
                let mut shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
                let mut painted = false;
                while let Some(shape) = shapes.pop() {
                    match shape {
                        egui::Shape::Vec(inner) => shapes.extend(inner),
                        egui::Shape::Text(t) => painted |= t.galley.text() == labels[0],
                        _ => {}
                    }
                }
                if painted {
                    seen.push(rows.borrow().clone());
                }
            };
            pass(Vec::new());
            pass(Vec::new());
            let at = opener.center();
            let press =
                |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
            pass(vec![egui::Event::PointerMoved(at), press(true)]);
            pass(vec![press(false)]);
            pass(Vec::new());
            pass(Vec::new());
            assert!(!seen.is_empty(), "the {place} menu opened and painted its rows");
            // Only the pass that opens the menu may be redone: a menu that stays open is placed once per frame.
            assert!(completed[3..].iter().all(|n| *n == 1), "{place}: ui passes per frame {completed:?} (a pass after the opening one was redone)");
            for (i, rows) in seen.iter().enumerate() {
                let (left, right) = rows.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(l, r), row| (l.min(row.left()), r.max(row.right())));
                if place == "start" {
                    let start = opener.left();
                    assert!(left >= start - 0.5 && left <= start + 10., "painted pass {i}: rows start at {left}, not at the opener's start {start}");
                } else {
                    let end = opener.right();
                    assert!(right <= end + 0.5 && right >= end - 10., "painted pass {i}: rows end at {right}, not at the opener's end {end}");
                }
            }
        }
    }

    /// A value menu marks the selected entry with the selection fill.
    #[test]
    fn a_value_menu_marks_its_current_entry_with_the_selection_fill() {
        use craft::ui::contract::{Entry, Trigger};
        use craft::ui::menu::Menu;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900., 600.));
        let opener = egui::Rect::from_min_size(egui::pos2(100., 20.), egui::vec2(80., 28.));
        let names = ["Ball copy", "Characters/Ball", "Star"];
        let mut t = 0.0;
        let mut pass = |events: Vec<egui::Event>| {
            t += 0.1;
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let swap = Button::new("Swap…").show_at(ui, opener).response;
                let entries: Vec<Entry<u32>> =
                    names.iter().enumerate().map(|(i, name)| Entry::new(i as u32, (*name).to_owned()).checked(i == 1)).collect();
                let _ = Menu::new("Swap Symbol".to_owned()).values().opened_by(&swap, Trigger::Press).pick(ui, &entries);
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default()
        };
        pass(Vec::new());
        pass(Vec::new());
        let at = opener.center();
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        pass(vec![egui::Event::PointerMoved(at), press(true)]);
        pass(vec![press(false)]);
        let nodes = pass(Vec::new());
        let row = |name: &str| nodes.iter().map(|(_, n)| n).find(|n| n.label() == Some(name)).cloned();
        let current = row("Characters/Ball").expect("the menu is open with its entries");
        assert_eq!(current.role(), egui::accesskit::Role::MenuItem, "the current entry is a menu item, not a radio item");
        assert_eq!(current.is_selected(), Some(true), "the current entry is selected");
        for name in ["Ball copy", "Star"] {
            let other = row(name).unwrap_or_else(|| panic!("{name} shows"));
            assert_eq!(other.role(), egui::accesskit::Role::MenuItem, "{name} is a menu item");
            assert_ne!(other.is_selected(), Some(true), "{name} is not the current entry");
        }
    }

    /// Include Craft’s corner and content insets so the widest menu label fits.
    #[test]
    fn an_action_paints_its_whole_label_at_the_interface_sizes() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        for label in ["More", "Duplicate Symbol", "Onion 2", "Clear"] {
            type Case<'a> = (&'a str, &'a dyn Fn(&mut Ui) -> Response, &'a dyn Fn(&mut Ui) -> f32);
            let kinds: [Case<'_>; 3] = [
                ("action", &|ui| ui.horizontal(|ui| ui.action(label)).inner, &|ui| face(label, false, None, false).measure_in(ui, Proposal::Ideal).x),
                ("choice", &|ui| ui.choice(false, label), &|ui| {
                    ToggleButton::new(label.to_owned(), Bind::given(false)).measure_in(ui, Proposal::Ideal).x
                }),
                ("small action", &|ui| ui.horizontal(|ui| ui.compact_action(label)).inner, &|ui| {
                    face(label, false, None, true).measure_in(ui, Proposal::Ideal).x
                }),
            ];
            for (kind, add, measure) in kinds {
                let (mut rect, mut craft) = (egui::Rect::NOTHING, 0.0);
                let mut shapes = Vec::new();
                for pass in 0..2 {
                    crate::interface::before_input(&ctx, 1.0);
                    let input = egui::RawInput { screen_rect: Some(screen), time: Some(pass as f64 * 0.1), ..Default::default() };
                    let mut out = ctx.run_ui(input, |ui| {
                        rect = add(ui).rect;
                        craft = measure(ui);
                    });
                    out.textures_delta.clear();
                    shapes = out.shapes.into_iter().map(|s| s.shape).collect();
                }
                let mut painted = Vec::new();
                while let Some(shape) = shapes.pop() {
                    match shape {
                        egui::Shape::Vec(inner) => shapes.extend(inner),
                        egui::Shape::Text(t) => painted.push((t.galley.text().to_owned(), t.galley.elided)),
                        _ => {}
                    }
                }
                assert!(painted.iter().any(|(text, elided)| text == label && !elided), "{kind} {label:?} painted {painted:?}");
                assert!(rect.width() >= craft - 0.5, "{kind} {label:?} is {} wide, Craft measures {craft}", rect.width());
            }
        }
    }

    /// A checked menu item should fit its label without stretching to the available width.
    #[test]
    fn a_menu_check_paints_its_whole_label_at_the_interface_sizes() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        for label in ["Onion Skin", "Edit Multiple Frames", "Always Show Markers"] {
            let mut shapes = Vec::new();
            for pass in 0..2 {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), time: Some(pass as f64 * 0.1), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    ui.scope_builder(egui::UiBuilder::new().ui_stack_info(egui::UiStackInfo::new(egui::UiKind::Menu)), |ui| {
                        assert!(egui::containers::menu::is_in_menu(ui), "the check is laid out as a menu's");
                        let mut on = false;
                        ui.check(&mut on, label);
                    });
                });
                out.textures_delta.clear();
                shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
            }
            let mut painted = Vec::new();
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inner) => shapes.extend(inner),
                    egui::Shape::Text(t) => painted.push((t.galley.text().to_owned(), t.galley.elided, t.galley.rows.len())),
                    _ => {}
                }
            }
            assert!(painted.iter().any(|(text, elided, _)| text == label && !elided), "menu check {label:?} painted {painted:?}");
            // A label can wrap into a second line even when the renderer reports no elision.
            assert!(painted.iter().any(|(text, _, rows)| text == label && *rows == 1), "menu check {label:?} wraps its label: painted {painted:?}");
        }
    }

    /// The checkbox hit area includes its label.
    #[test]
    fn a_labelled_check_toggles_from_a_click_on_its_label() {
        check_label_click(false);
    }

    #[test]
    fn a_styled_checkbox_label_keeps_its_font_colour_and_click_target() {
        check_label_click(true);
    }

    fn check_label_click(styled: bool) {
        use egui::accesskit::Role;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        let label = "Show border";
        let mut on = false;
        let frame = |events: Vec<egui::Event>, on: &mut bool| {
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut box_rect = egui::Rect::NOTHING;
            let mut out = ctx.run_ui(input, |ui| {
                egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                    let text = if styled { crate::theme::text(Type::Caption, label).color(T.text_dim).into() } else { WidgetText::from(label) };
                    box_rect = ui.check(on, text).rect;
                });
            });
            out.textures_delta.clear();
            let nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
            let mut shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
            let mut text = None;
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inner) => shapes.extend(inner),
                    egui::Shape::Text(t) if t.galley.text() == label => {
                        if styled {
                            let fmt = &t.galley.job.sections[0].format;
                            assert_eq!(fmt.font_id.size, font(Type::Caption).size);
                            assert_eq!(fmt.color, T.text_dim);
                        }
                        text = Some(t.galley.rect.translate(t.pos.to_vec2()));
                    }
                    _ => {}
                }
            }
            (box_rect, text, nodes)
        };
        let _ = frame(vec![], &mut on);
        let (box_rect, text, nodes) = frame(vec![], &mut on);
        assert!(nodes.iter().any(|(_, n)| n.role() == Role::CheckBox && n.label() == Some(label)), "checkbox keeps its accessible name");
        assert!(
            !nodes.iter().any(|(_, n)| n.role() == Role::Label && n.label() == Some(label)),
            "label node does not duplicate the checkbox's accessible name"
        );
        let text = text.unwrap_or_else(|| panic!("the check paints its label {label:?}"));
        // The middle of the painted label: clear of the box (16 pt at the row's start) and of the gap beside it.
        let at = text.center();
        assert!(at.x > box_rect.left() + 16. + 4., "the probe point {at:?} on the label {text:?} is clear of the box (response {box_rect:?})");
        let click = |at: egui::Pos2, pressed: bool| egui::Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for (round, want) in [(1, true), (2, false)] {
            frame(vec![egui::Event::PointerMoved(at)], &mut on);
            frame(vec![click(at, true)], &mut on);
            frame(vec![click(at, false)], &mut on);
            frame(vec![], &mut on);
            assert_eq!(on, want, "click {round} on the label {text:?} at {at:?} (box {box_rect:?}) toggles the check");
        }
    }

    /// A menu checkbox must measure at the same height it occupies on screen.
    #[test]
    fn a_menu_check_is_as_tall_in_the_sizing_pass_as_laid_out() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600., 940.));
        for label in ["Onion Skin (F)", "Edit Multiple Frames", "Fade by Distance"] {
            for sizing in [true, false, true, false] {
                let (mut row, mut scope, mut target) = (0.0, 0.0, 0.0);
                crate::interface::before_input(&ctx, 1.0);
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                    // A menu's column as egui's popup menu lays it out: justified, at least as wide as its rows (the
                    // sizing pass drops the justify).
                    let column = egui::Rect::from_min_size(egui::pos2(20., 20.), egui::vec2(260., 600.));
                    let mut b = egui::UiBuilder::new()
                        .ui_stack_info(egui::UiStackInfo::new(egui::UiKind::Menu))
                        .layout(egui::Layout::top_down_justified(egui::Align::Min))
                        .max_rect(column);
                    if sizing {
                        b = b.sizing_pass();
                    }
                    scope = ui
                        .scope_builder(b, |ui| {
                            target = ui.spacing().interact_size.y;
                            let mut on = false;
                            row = ui.check(&mut on, label).rect.height();
                        })
                        .response
                        .rect
                        .height();
                });
                out.textures_delta.clear();
                let pass = if sizing { "sizing pass" } else { "laid out" };
                assert!((scope - target).abs() < 0.01, "menu check {label:?} takes {scope} {pass}, not {target}");
                if !sizing {
                    assert!((row - target).abs() < 0.01, "menu check {label:?} is {row} high {pass}, not {target}");
                }
            }
        }
    }

    /// A picker that does not truncate shows its whole value: its width covers Craft's dropdown face (side padding,
    /// chevron and its gap at the interface sizes), not only egui's estimate, also past the width it was given.
    #[test]
    fn a_picker_paints_its_whole_value_at_the_interface_sizes() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        for value in ["Name", "Quad In", "Duplicate Symbol and Folder", "Characters/Library & row 29"] {
            let mut shapes = Vec::new();
            for pass in 0..2 {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), time: Some(pass as f64 * 0.1), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    Picker::new("probe_picker").width(110.0).selected_text(value).show_ui(ui, |_| {});
                });
                out.textures_delta.clear();
                shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
            }
            let mut painted = Vec::new();
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inner) => shapes.extend(inner),
                    egui::Shape::Text(t) => painted.push((t.galley.text().to_owned(), t.galley.elided)),
                    _ => {}
                }
            }
            assert!(painted.iter().any(|(text, elided)| text == value && !elided), "picker {value:?} painted {painted:?}");
        }
    }

    /// A menu row (a row with a shortcut is always one) is allocated at least its label plus Craft's
    /// inset on both sides, even where menus cut egui's padding, so Craft never elides it.
    #[test]
    fn a_menu_row_is_wide_enough_for_its_label_and_the_craft_inset() {
        let ctx = egui::Context::default();
        let label = "Copy All Filters";
        let (mut rect, mut text, mut inset) = (egui::Rect::NOTHING, 0.0, 0.0);
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            ui.spacing_mut().button_padding = egui::vec2(2., 0.);
            inset = menu_row_inset(ui);
            text = ui.painter().layout_no_wrap(label.to_owned(), font(Type::Body), egui::Color32::WHITE).size().x;
            rect = ui.add(Action::new(label).shortcut_text("F")).rect;
        });
        out.textures_delta.clear();
        let key = ui_key_width(&ctx);
        assert!(rect.width() >= text + 2. * inset + key - 0.5, "row {} vs label {text} + inset {inset} + key {key}", rect.width());
    }

    /// Allow for the submenu arrow when its row has the widest label.
    #[test]
    fn a_submenu_row_that_is_the_widest_row_of_its_popup_shows_its_whole_label() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let label = "Built-in Presets";
        let mut painted = Vec::new();
        for t in 0..4 {
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { time: Some(f64::from(t) * 0.1), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let anchor = ui.button("Presets");
                egui::Popup::menu(&anchor).open(true).show(|ui| {
                    ui.submenu(label, |ui| {
                        ui.action("Sun & Moon");
                    });
                    ui.action("Save");
                });
            });
            out.textures_delta.clear();
            painted.clear();
            let mut shapes: Vec<&egui::Shape> = out.shapes.iter().map(|s| &s.shape).collect();
            while let Some(shape) = shapes.pop() {
                if let egui::Shape::Vec(inner) = shape {
                    shapes.extend(inner.iter());
                } else if let egui::Shape::Text(t) = shape
                    && t.galley.text() == label
                {
                    painted.push((t.galley.elided, t.galley.size().x));
                }
            }
        }
        assert!(!painted.is_empty(), "the submenu row painted its label");
        assert!(painted.iter().all(|(elided, _)| !elided), "the submenu row's label is not elided: {painted:?}");
    }

    /// Every kind of row AniCraft puts in a menu shows its whole label when it is the widest row of a real egui menu
    /// popup (menu style, 2 pt button padding): a plain row, a row with a shortcut, a checked and an unchecked check
    /// row, a chosen and an unchosen choice row, and a submenu opener. Both plain rows and submenus allocate room for
    /// Craft's menu row inset so labels like "Built-in Presets" are not elided; this checks the class for every
    /// sibling that hands Craft a MenuItem rect, reading the label galleys Craft paints.
    #[test]
    fn every_menu_row_kind_shows_its_whole_label_as_the_widest_row_of_its_popup() {
        type Row = fn(&mut Ui, &str);
        let kinds: [(&str, Row); 7] = [
            ("action", |ui, l| {
                ui.action(l);
            }),
            ("shortcut", |ui, l| {
                ui.add(Action::new(l).shortcut_text("Ctrl+Shift+V"));
            }),
            ("check on", |ui, l| {
                ui.add(Action::menu_check(true, l));
            }),
            ("check off", |ui, l| {
                ui.add(Action::menu_check(false, l));
            }),
            ("choice on", |ui, l| {
                ui.choice(true, l);
            }),
            ("choice off", |ui, l| {
                ui.choice(false, l);
            }),
            ("submenu", |ui, l| {
                ui.submenu(l, |ui| {
                    ui.action("Sun & Moon");
                });
            }),
        ];
        let mut failures = Vec::new();
        for (kind, row) in kinds {
            for label in ["Built-in Presets", "Convert Layers to Symbol", "Delete Preset"] {
                let ctx = egui::Context::default();
                crate::interface::install(&ctx);
                crate::theme::apply(&ctx);
                let (mut whole, mut other) = (Vec::new(), Vec::new());
                for t in 0..4 {
                    crate::interface::before_input(&ctx, 1.0);
                    let input = egui::RawInput { time: Some(f64::from(t) * 0.1), ..Default::default() };
                    let mut out = ctx.run_ui(input, |ui| {
                        let anchor = ui.button("Menu");
                        egui::Popup::menu(&anchor).open(true).show(|ui| {
                            row(ui, label);
                            ui.action("Save");
                        });
                    });
                    out.textures_delta.clear();
                    whole.clear();
                    other.clear();
                    let mut shapes: Vec<&egui::Shape> = out.shapes.iter().map(|s| &s.shape).collect();
                    while let Some(shape) = shapes.pop() {
                        if let egui::Shape::Vec(inner) = shape {
                            shapes.extend(inner.iter());
                        } else if let egui::Shape::Text(t) = shape {
                            let text = t.galley.text();
                            if text == label {
                                whole.push(t.galley.elided);
                            } else if text.starts_with(&label[..4]) {
                                other.push(text.to_owned());
                            }
                        }
                    }
                }
                if whole.is_empty() || whole.iter().any(|elided| *elided) || !other.is_empty() {
                    failures.push(format!("{kind} {label:?}: elided {whole:?}, other galleys {other:?}"));
                }
            }
        }
        assert!(failures.is_empty(), "menu rows that do not show their whole label: {failures:#?}");
    }

    /// The mark column keeps checked and unchecked labels aligned.
    #[test]
    fn choice_rows_in_a_menu_start_their_labels_at_one_x() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let labels = ["Static Text", "Dynamic Text", "Input Text"];
        let mut starts = Vec::new();
        for t in 0..4 {
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { time: Some(f64::from(t) * 0.1), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let anchor = ui.button("Kind");
                egui::Popup::menu(&anchor).open(true).show(|ui| {
                    for (i, label) in labels.iter().enumerate() {
                        ui.choice(i == 1, *label);
                    }
                });
            });
            out.textures_delta.clear();
            starts.clear();
            let mut shapes: Vec<&egui::Shape> = out.shapes.iter().map(|s| &s.shape).collect();
            while let Some(shape) = shapes.pop() {
                if let egui::Shape::Vec(inner) = shape {
                    shapes.extend(inner.iter());
                } else if let egui::Shape::Text(t) = shape
                    && labels.contains(&t.galley.text())
                {
                    starts.push((t.galley.text().to_owned(), t.pos.x + t.galley.rect.min.x));
                }
            }
        }
        assert_eq!(starts.len(), labels.len(), "each choice row painted its label once: {starts:?}");
        let first = starts[0].1;
        assert!(starts.iter().all(|(_, x)| (x - first).abs() < 0.5), "choice labels start at one x: {starts:?}");
    }

    /// Every option of a choice menu is a check item that reports its state, chosen or not, and the
    /// captions do not move with the selection.
    #[test]
    fn choice_menu_reserves_the_mark_for_unselected_options_too() {
        use egui::accesskit::{Role, Toggled};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let labels = ["16-bit", "24-bit", "32-bit float"];
        for chosen in 0..labels.len() {
            let mut starts = Vec::new();
            let mut nodes = Vec::new();
            for t in 0..3 {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { time: Some(f64::from(t) * 0.1 + chosen as f64), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    ui.vertical(|ui| {
                        for (i, label) in labels.iter().enumerate() {
                            // A key column (even an empty one) makes the row a menu row outside a menu.
                            ui.add(Action::choice(i == chosen, *label).shortcut_text(""));
                        }
                    });
                });
                out.textures_delta.clear();
                starts.clear();
                let mut shapes: Vec<&egui::Shape> = out.shapes.iter().map(|s| &s.shape).collect();
                while let Some(shape) = shapes.pop() {
                    if let egui::Shape::Vec(inner) = shape {
                        shapes.extend(inner.iter());
                    } else if let egui::Shape::Text(t) = shape
                        && labels.contains(&t.galley.text())
                    {
                        starts.push((t.galley.text().to_owned(), t.pos.x + t.galley.rect.min.x));
                    }
                }
                nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
            }
            for (i, label) in labels.iter().enumerate() {
                let (_, node) = nodes.iter().find(|(_, n)| n.label() == Some(*label)).expect("choice menu item");
                assert_eq!(node.role(), Role::MenuItemCheckBox, "{label} is a check item");
                let want = if i == chosen { Toggled::True } else { Toggled::False };
                assert_eq!(node.toggled(), Some(want), "{label} reports its state with option {chosen} chosen");
            }
            assert_eq!(starts.len(), labels.len(), "each option painted its whole label once: {starts:?}");
            // The digit shapes can have different left bearings.
            let first = starts[0].1;
            assert!(starts.iter().all(|(_, x)| (x - first).abs() <= 2.), "captions at one x with option {chosen} chosen: {starts:?}");
        }
    }

    /// Whether a right-click, injected as real pointer events, reaches the response of the widget `add` draws.
    fn secondary_click_reported(add: impl Fn(&mut Ui) -> Response) -> bool {
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(400., 300.));
        let (seen, rect, mut t) = (std::cell::Cell::new(false), std::cell::Cell::new(Rect::NOTHING), 0.0);
        let mut frame = |events: Vec<Event>| {
            t += 0.1;
            let input = RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let r = add(ui);
                rect.set(r.rect);
                seen.set(seen.get() | r.secondary_clicked());
            });
            out.textures_delta.clear();
        };
        frame(Vec::new());
        let at = rect.get().center();
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        frame(vec![Event::PointerMoved(at)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        frame(Vec::new());
        seen.get()
    }

    /// A command chip reports a right-click, so `context_menu` on it opens (the shortcut sheet's
    /// "right-click a key to remove it" and the history step menu depend on this).
    #[test]
    fn an_action_reports_a_secondary_click() {
        assert!(secondary_click_reported(|ui| ui.add(Action::new("Ctrl+Z"))), "a secondary click on an Action reaches the caller");
    }

    /// Right-clicks the centre of `target` among the widgets `add` draws, as real pointer events, and returns per
    /// widget whether it reported a secondary click and whether it reported a primary click.
    fn right_click(add: impl Fn(&mut Ui) -> Vec<Response>, target: usize) -> Vec<(bool, bool)> {
        use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, Rect};
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(400., 300.));
        let (rects, seen) = (std::cell::RefCell::new(Vec::new()), std::cell::RefCell::new(Vec::<(bool, bool)>::new()));
        let mut t = 0.0;
        let mut frame = |events: Vec<Event>| {
            t += 0.1;
            let input = RawInput { screen_rect: Some(screen), time: Some(t), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let responses = add(ui);
                let mut seen = seen.borrow_mut();
                seen.resize(responses.len(), (false, false));
                for (s, r) in seen.iter_mut().zip(&responses) {
                    s.0 |= r.secondary_clicked();
                    s.1 |= r.clicked();
                }
                *rects.borrow_mut() = responses.iter().map(|r| r.rect).collect();
            });
            out.textures_delta.clear();
        };
        frame(Vec::new());
        let at = rects.borrow()[target].center();
        let button = |pressed| Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
        frame(vec![Event::PointerMoved(at)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        frame(Vec::new());
        seen.into_inner()
    }

    /// A chosen chip (the History panel's steps are `ui.choice`) reports a right-click as a plain chip does.
    #[test]
    fn a_choice_reports_a_secondary_click() {
        assert_eq!(right_click(|ui| vec![ui.add(Action::choice(true, "Step 2"))], 0), vec![(true, false)]);
    }

    /// A right-click never runs a chip: a history step does not jump, a key chip is not re-captured.
    #[test]
    fn a_secondary_click_does_not_activate_an_action() {
        assert_eq!(right_click(|ui| vec![ui.add(Action::new("Ctrl+Z")), ui.add(Action::choice(false, "Step 3"))], 0)[0], (true, false));
        assert_eq!(right_click(|ui| vec![ui.add(Action::new("Ctrl+Z")), ui.add(Action::choice(false, "Step 3"))], 1)[1], (true, false));
    }

    /// Only the chip under the pointer reports it, also for chips side by side in a row.
    #[test]
    fn only_the_action_under_the_pointer_reports_a_secondary_click() {
        let row = |ui: &mut Ui| {
            ui.horizontal(|ui| vec![ui.add(Action::new("Ctrl+Z")), ui.add(Action::new("Ctrl+Y")), ui.add(Action::choice(false, "Step"))]).inner
        };
        assert_eq!(right_click(row, 1), vec![(false, false), (true, false), (false, false)]);
    }

    /// A disabled chip reports no right-click, as egui's own disabled button reports no click.
    #[test]
    fn a_disabled_action_reports_no_secondary_click() {
        assert_eq!(right_click(|ui| vec![ui.add_enabled(false, Action::new("Ctrl+Z"))], 0), vec![(false, false)]);
        assert_eq!(right_click(|ui| vec![ui.add_enabled(false, Action::choice(true, "Step 2"))], 0), vec![(false, false)]);
    }

    /// A right-click on the clipped-off part of a chip (scrolled out of a panel) is not the chip's.
    #[test]
    fn a_clipped_action_reports_no_secondary_click_outside_its_visible_part() {
        let clipped = |ui: &mut Ui| {
            ui.set_clip_rect(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(3., 300.)));
            vec![ui.add(Action::new("Ctrl+Z"))]
        };
        assert_eq!(right_click(clipped, 0), vec![(false, false)]);
    }

    /// A radio group keeps the editor's option spacing and note alignment.
    #[test]
    fn a_radio_group_spaces_its_options_and_notes() {
        use craft::ui::choice::{Radio, RadioGroup};
        use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum Layout {
            Egui,
            Bare,
            Adapter,
        }
        const OPTIONS: [(u8, &str, &str); 3] = [(0, "First", "The first note"), (1, "Second", "The second note"), (2, "Third", "The third note")];
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(640., 480.));
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        // (the options' vertical centres, the left edge of the text painted for "Second" and for its note)
        let run = |layout: Layout| {
            let mut pick = 1u8;
            let mut rects: Vec<egui::Rect> = Vec::new();
            let mut shapes = Vec::new();
            // A few passes: Craft settles its group's measure in the first.
            for _ in 0..3 {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    rects.clear();
                    egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                        let egui_indent = (ui.spacing().icon_width + ui.spacing().icon_spacing - ui.spacing().item_spacing.x).max(0.0);
                        match layout {
                            Layout::Egui => {
                                ui.vertical(|ui| {
                                    for (value, name, note) in OPTIONS {
                                        rects.push(ui.radio_value(&mut pick, value, name).rect);
                                        crate::theme::form_note(ui, egui_indent, note);
                                        ui.add_space(2.0);
                                    }
                                });
                            }
                            Layout::Bare => {
                                RadioGroup::new("Pick", Bind::bound(&mut pick)).show(ui, |ui, _| {
                                    ui.vertical(|ui| {
                                        for (value, name, note) in OPTIONS {
                                            rects.push(crate::interface::radio(ui, Radio::new(value).label(name)).rect);
                                            crate::theme::form_note(ui, egui_indent, note);
                                            ui.add_space(2.0);
                                        }
                                    });
                                });
                            }
                            Layout::Adapter => {
                                crate::interface::radio_group(ui, RadioGroup::new("Pick", Bind::bound(&mut pick)), |ui| {
                                    ui.vertical(|ui| {
                                        for (value, name, note) in OPTIONS {
                                            rects.push(crate::interface::radio(ui, Radio::new(value).label(name)).rect);
                                            crate::theme::form_note(ui, egui_indent, note);
                                            ui.add_space(2.0);
                                        }
                                    });
                                });
                            }
                        }
                    });
                });
                out.textures_delta.clear();
                shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
            }
            fn flat(shapes: Vec<egui::Shape>, out: &mut Vec<egui::Shape>) {
                for shape in shapes {
                    match shape {
                        egui::Shape::Vec(inner) => flat(inner, out),
                        other => out.push(other),
                    }
                }
            }
            let mut all = Vec::new();
            flat(shapes, &mut all);
            let left = |text: &str| {
                all.iter()
                    .filter_map(|s| match s {
                        egui::Shape::Text(t) if t.galley.text() == text => Some(t.pos.x + t.galley.rect.left()),
                        _ => None,
                    })
                    .next_back()
                    .unwrap_or_else(|| panic!("{layout:?}: no text {text:?} painted"))
            };
            // Craft's group runs its body twice in a pass (measuring, then real): the last three are the options shown.
            let rects = rects.split_off(rects.len().saturating_sub(3));
            assert_eq!(rects.len(), 3, "{layout:?}");
            let centres: Vec<f32> = rects.iter().map(|r| r.center().y).collect();
            (centres, rects[1], left("Second"), left("The second note"))
        };
        let (baseline, _, baseline_label, baseline_note) = run(Layout::Egui);
        let (bare, _, bare_label, bare_note) = run(Layout::Bare);
        let (adapter, adapter_box, adapter_label, adapter_note) = run(Layout::Adapter);
        let pitch = |c: &[f32]| (c[1] - c[0], c[2] - c[1]);
        // Align the note with the label text.
        assert!((baseline_note - baseline_label).abs() < 0.5, "baseline note {baseline_note} label {baseline_label}");
        // A bare Craft RadioGroup uses 2 pt less per gap (two gaps an option) and puts the note left of the label.
        let (p, b) = (pitch(&baseline), pitch(&bare));
        assert!((p.0 - b.0 - 4.0).abs() < 0.5 && (p.1 - b.1 - 4.0).abs() < 0.5, "bare pitch {b:?} vs baseline {p:?}");
        assert!(bare_note < bare_label - 7.5, "bare note {bare_note} label {bare_label}");
        // The adapter matches the baseline pitch and note indent so notes wrap identically.
        let a = pitch(&adapter);
        assert!((a.0 - p.0).abs() < 0.5 && (a.1 - p.1).abs() < 0.5, "adapter pitch {a:?} vs baseline {p:?}");
        assert!((adapter_note - baseline_note).abs() < 0.5, "adapter note {adapter_note} baseline note {baseline_note}");
        // Craft leaves 8 pt between its radio mark and label (where egui's radio leaves 4 pt), so the
        // Craft label stands 4 pt right of its note; the test fails if Craft's measure changes.
        const MARK_LABEL_GAP: f32 = 8.;
        assert!(
            (adapter_label - adapter_box.right() - MARK_LABEL_GAP).abs() < 0.5,
            "Craft label at {adapter_label}, box {adapter_box:?}, MARK_LABEL_GAP {MARK_LABEL_GAP}"
        );
    }

    /// Preferences keeps the notes aligned below the radio labels at each form width.
    #[test]
    fn a_radio_group_in_a_form_row_stays_beside_its_label() {
        use crate::prefs::RenderMode;
        use crate::theme::{FORM_LABEL_DIALOG, Type, form_note, form_row, text};
        use craft::ui::choice::{Radio, RadioGroup};
        use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
        const WIDTH: f32 = 540.;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
        let run = |layout: u8| {
            let ctx = egui::Context::default();
            crate::interface::install(&ctx);
            crate::theme::apply(&ctx);
            let mut pick = RenderMode::Auto;
            let mut last = (f32::NAN, f32::NAN, f32::NAN, (f32::NAN, f32::NAN));
            for _ in 0..4 {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                        ui.set_width(WIDTH);
                        let left = ui.min_rect().left();
                        let egui_indent = (ui.spacing().icon_width + ui.spacing().icon_spacing - ui.spacing().item_spacing.x).max(0.0);
                        let mut rects: Vec<egui::Rect> = Vec::new();
                        let mut used = f32::NAN;
                        form_row(ui, FORM_LABEL_DIALOG, "Rendering", |ui| {
                            let start = ui.cursor().left();
                            match layout {
                                0 => {
                                    ui.vertical(|ui| {
                                        for (mode, name, tip) in RenderMode::ALL {
                                            rects.push(ui.radio_value(&mut pick, mode, name).rect);
                                            form_note(ui, egui_indent, text(Type::Caption, tip));
                                            ui.add_space(2.0);
                                        }
                                    });
                                }
                                1 => {
                                    RadioGroup::new("Rendering", Bind::bound(&mut pick)).show(ui, |ui, _| {
                                        ui.vertical(|ui| {
                                            for (mode, name, tip) in RenderMode::ALL {
                                                rects.push(crate::theme::radio(ui, Radio::new(mode).label(name)).rect);
                                                form_note(ui, egui_indent, text(Type::Caption, tip));
                                                ui.add_space(2.0);
                                            }
                                        });
                                    });
                                }
                                2 => {
                                    crate::interface::radio_group(ui, RadioGroup::new("Rendering", Bind::bound(&mut pick)), |ui| {
                                        ui.vertical(|ui| {
                                            for (mode, name, tip) in RenderMode::ALL {
                                                rects.push(crate::theme::radio(ui, Radio::new(mode).label(name)).rect);
                                                form_note(ui, egui_indent, text(Type::Caption, tip));
                                                ui.add_space(2.0);
                                            }
                                        });
                                    });
                                }
                                _ => unreachable!(),
                            }
                            used = ui.min_rect().right() - start;
                        });
                        // Craft's containers run their bodies more than once in a pass: the last three are the options shown.
                        let shown = rects.split_off(rects.len().saturating_sub(3));
                        if shown.len() == 3 {
                            let c: Vec<f32> = shown.iter().map(|r| r.center().y).collect();
                            last = (shown[0].left() - left, used, WIDTH - FORM_LABEL_DIALOG, (c[1] - c[0], c[2] - c[1]));
                        }
                    });
                });
                out.textures_delta.clear();
            }
            last
        };
        let results: Vec<_> = (0u8..3).map(run).collect();
        // Beside: the first radio starts in the value column, after the label column (and one item spacing).
        for (layout, r) in results.iter().enumerate() {
            assert!(r.0 > FORM_LABEL_DIALOG, "layout {layout}: the group sits under its label (radio x {:.1}, used {:.1})", r.0, r.1);
        }
        // The measured group must fit the same value column as the individual choices.
        assert!((results[2].1 - results[0].1).abs() < 0.5, "adapter width {:.1} vs baseline {:.1}", results[2].1, results[0].1);
    }

    /// Keep the editor’s vertical spacing for the Type, Import as and Write lists.
    #[test]
    fn radios_in_a_stack_keep_item_spacing_pitch() {
        use craft::ui::choice::{Radio, RadioGroup};
        use craft::ui::contract::{Bind, Gap, Props as _, ShowContainer as _};
        use craft::ui::layout_components::Stack;
        const NAMES: [&str; 3] = ["First", "Second", "Third"];
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480., 360.));
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        // 0: egui radios; 1: bare Craft Stack; 2: the Stack with Gap::Stack. Returns vertical centres.
        let run = |layout: u8| {
            let mut pick = 0u8;
            let mut rects: Vec<egui::Rect> = Vec::new();
            for _ in 0..3 {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    rects.clear();
                    egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                        if layout == 0 {
                            ui.vertical(|ui| {
                                for (value, name) in (0u8..).zip(NAMES) {
                                    rects.push(ui.radio_value(&mut pick, value, name).rect);
                                }
                            });
                        } else {
                            RadioGroup::new("Pick", Bind::bound(&mut pick)).show(ui, |ui, _| {
                                let stack = if layout == 1 { Stack::new() } else { Stack::new().gap(Gap::Stack) };
                                stack.show(ui, |ui, _| {
                                    for (value, name) in (0u8..).zip(NAMES) {
                                        rects.push(crate::interface::radio(ui, Radio::new(value).label(name)).rect);
                                    }
                                });
                            });
                        }
                    });
                });
                out.textures_delta.clear();
            }
            // Craft's containers run their bodies more than once in a pass: the last three are the options shown.
            let rects = rects.split_off(rects.len().saturating_sub(3));
            assert_eq!(rects.len(), 3, "layout {layout}");
            let c: Vec<f32> = rects.iter().map(|r| r.center().y).collect();
            (c[1] - c[0], c[2] - c[1])
        };
        let spacing = ctx.global_style().spacing.clone();
        let baseline = run(0);
        let row = spacing.interact_size.y + spacing.item_spacing.y;
        assert!((baseline.0 - row).abs() < 0.5 && (baseline.1 - row).abs() < 0.5, "baseline pitch {baseline:?} vs {row}");
        let bare = run(1);
        assert!((baseline.0 - bare.0 - 2.0).abs() < 0.5 && (baseline.1 - bare.1 - 2.0).abs() < 0.5, "bare stack {bare:?} vs baseline {baseline:?}");
        let stack = run(2);
        assert!((stack.0 - baseline.0).abs() < 0.5 && (stack.1 - baseline.1).abs() < 0.5, "Gap::Stack {stack:?} vs baseline {baseline:?}");
    }

    /// Keep the Apply to choices on one line when the available width permits.
    #[test]
    fn radios_in_a_row_keep_item_spacing_gap() {
        use craft::ui::choice::{Radio, RadioGroup};
        use craft::ui::contract::{Bind, Gap, Props as _, ShowContainer as _};
        use craft::ui::layout_components::Row;
        use egui::accesskit::Role;
        const NAMES: [&str; 2] = ["Whole layer", "This keyframe"];
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480., 200.));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        // Compare the gaps for egui radios, the default Craft row and `Gap::Inline`.
        let run = |layout: u8| {
            let mut pick = 0u8;
            let mut rects: Vec<egui::Rect> = Vec::new();
            let mut nodes = Vec::new();
            for _ in 0..3 {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
                let mut out = ctx.run_ui(input, |ui| {
                    rects.clear();
                    egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                        if layout == 0 {
                            ui.horizontal(|ui| {
                                for (value, name) in (0u8..).zip(NAMES) {
                                    rects.push(ui.radio_value(&mut pick, value, name).rect);
                                }
                            });
                        } else {
                            RadioGroup::new("Apply to", Bind::bound(&mut pick)).show(ui, |ui, _| {
                                let row = if layout == 1 { Row::new() } else { Row::new().gap(Gap::Inline) };
                                row.wrap(true).show(ui, |ui, _| {
                                    for (value, name) in (0u8..).zip(NAMES) {
                                        rects.push(crate::interface::radio(ui, Radio::new(value).label(name)).rect);
                                    }
                                });
                            });
                        }
                    });
                });
                out.textures_delta.clear();
                nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
            }
            let rects = rects.split_off(rects.len().saturating_sub(2));
            assert_eq!(rects.len(), 2, "layout {layout}");
            assert!((rects[0].center().y - rects[1].center().y).abs() < 0.5, "layout {layout}: one line {rects:?}");
            if layout == 0 {
                // An egui radio's response covers its circle and its text: the text's end is the response's end.
                let text_x0 = rects[0].left() + ctx.global_style().spacing.icon_width + ctx.global_style().spacing.icon_spacing;
                return (rects[1].left() - rects[0].right(), text_x0 - (rects[0].left() + ctx.global_style().spacing.icon_width));
            }
            // A Craft radio's response is its box; its text is the label step's Label node.
            let text = nodes
                .iter()
                .find(|(_, n)| n.role() == Role::Label && (n.label() == Some(NAMES[0]) || n.value() == Some(NAMES[0])))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("layout {layout}: no label node for {}", NAMES[0]));
            (rects[1].left() - text.x1 as f32, text.x0 as f32 - rects[0].right())
        };
        let item = ctx.global_style().spacing.item_spacing.x;
        let baseline = run(0);
        assert!((baseline.0 - item).abs() < 0.5, "egui radios stand the item spacing apart: {baseline:?} vs {item}");
        let bare = run(1);
        assert!((baseline.0 - bare.0 - 4.0).abs() < 0.5, "a Craft Row's default gap: {bare:?} vs baseline {baseline:?}");
        assert!(bare.0 < bare.1, "with the default gap a label sits nearer the next radio than its own: {bare:?}");
        let inline = run(2);
        assert!((inline.0 - baseline.0).abs() < 0.5, "Gap::Inline {inline:?} vs baseline {baseline:?}");
        assert!(inline.0 >= inline.1 - 0.5, "a label is no nearer the next radio than its own: {inline:?}");
    }

    /// A radio’s accessible bounds should include both the ring and the label.
    #[test]
    fn a_radio_is_picked_by_a_click_on_its_label() {
        use craft::ui::choice::{Radio, RadioGroup};
        use craft::ui::contract::{Bind, Gap, Props as _, ShowContainer as _};
        use craft::ui::layout_components::Row;
        use egui::accesskit::Role;
        const NAMES: [&str; 2] = ["Whole layer", "This keyframe"];
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480., 200.));
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let mut pick = 0u8;
        let mut boxes: Vec<egui::Rect> = Vec::new();
        let mut frame = |events: Vec<egui::Event>, pick: &mut u8| {
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                boxes.clear();
                egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                    RadioGroup::new("Apply to", Bind::bound(&mut *pick)).show(ui, |ui, _| {
                        Row::new().gap(Gap::Inline).show(ui, |ui, _| {
                            for (value, name) in (0u8..).zip(NAMES) {
                                boxes.push(crate::interface::radio(ui, Radio::new(value).label(name)).rect);
                            }
                        });
                    });
                });
            });
            out.textures_delta.clear();
            (out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default(), boxes.split_off(boxes.len().saturating_sub(2)))
        };
        frame(vec![], &mut pick);
        let (nodes, last) = frame(vec![], &mut pick);
        let text = nodes
            .iter()
            .map(|(_, n)| n)
            .find(|n| n.role() == Role::Label && (n.label() == Some(NAMES[1]) || n.value() == Some(NAMES[1])))
            .and_then(|n| n.bounds())
            .expect("the second option's text is a Label node");
        let at = egui::pos2(((text.x0 + text.x1) / 2.0) as f32, ((text.y0 + text.y1) / 2.0) as f32);
        assert!(!last[1].contains(at), "the probe point {at:?} is on the text, clear of the ring {:?}", last[1]);
        let click = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        frame(vec![egui::Event::PointerMoved(at)], &mut pick);
        frame(vec![click(true)], &mut pick);
        frame(vec![click(false)], &mut pick);
        frame(vec![], &mut pick);
        assert_eq!(pick, 1, "a click on '{}' at {at:?} picks it", NAMES[1]);
    }

    #[test]
    fn a_radio_carries_the_palette_edge_in_every_palette() {
        use crate::theme::Palette;
        use craft::ui::choice::{Radio, RadioGroup};
        use craft::ui::contract::{Bind, Props as _, Show as _, ShowContainer as _};
        #[derive(Clone, Copy, PartialEq, Debug)]
        enum Kind {
            Bare,
            Plain,
            Edged,
        }
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        for palette in [Palette::Graphite, Palette::Light, Palette::HighContrast] {
            let ctx = egui::Context::default();
            crate::interface::install(&ctx);
            crate::theme::apply(&ctx);
            crate::theme::apply_palette(&ctx, palette);
            // (radio boxes, ring strokes painted on their centres, the second label's painted rect)
            let run = |events: Vec<egui::Event>, pick: &mut u8, kind: Kind| {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
                let mut boxes = Vec::new();
                let mut out = ctx.run_ui(input, |ui| {
                    boxes.clear();
                    egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                        RadioGroup::new("Pick", Bind::bound(&mut *pick)).show(ui, |ui, _| {
                            for (value, name, enabled) in [(0u8, "First", true), (1, "Second", true), (2, "Third", false)] {
                                let radio = Radio::new(value).label(name).enabled(enabled);
                                let response = match kind {
                                    Kind::Bare => radio.show(ui),
                                    Kind::Plain => crate::interface::radio(ui, radio),
                                    Kind::Edged => crate::theme::radio(ui, radio),
                                };
                                boxes.push(response.rect);
                            }
                        });
                    });
                });
                out.textures_delta.clear();
                // In paint order: Craft paints its well while showing the radio, the helpers after it.
                fn flat(shapes: Vec<egui::Shape>, out: &mut Vec<egui::Shape>) {
                    for shape in shapes {
                        match shape {
                            egui::Shape::Vec(inner) => flat(inner, out),
                            other => out.push(other),
                        }
                    }
                }
                let mut shapes = Vec::new();
                flat(out.shapes.into_iter().map(|s| s.shape).collect(), &mut shapes);
                let (mut circles, mut edges, mut label) = (Vec::new(), Vec::new(), None);
                for shape in shapes {
                    match shape {
                        // A centred stroke would extend past the clip rectangle.
                        egui::Shape::Circle(c) if c.stroke.width > 0. && c.stroke.color.a() > 0 => circles.push(c.center),
                        // Strokes inside a box: Craft's own well line (radio.rs paint) and the helpers' ring.
                        egui::Shape::Rect(r) if r.stroke.width > 0. && r.stroke.color.a() > 0 => {
                            edges.push((r.rect, r.stroke, r.stroke_kind, r.corner_radius))
                        }
                        egui::Shape::Text(t) if t.galley.text() == "Second" => label = Some(t.galley.rect.translate(t.pos.to_vec2())),
                        _ => {}
                    }
                }
                // RadioGroup measures before painting. Inspect the final set of boxes.
                let boxes = boxes.split_off(boxes.len().saturating_sub(3));
                (boxes, circles, edges, label)
            };
            type Edge = (egui::Rect, egui::Stroke, egui::StrokeKind, egui::CornerRadius);
            // The strokes on a radio's box square, in paint order.
            let on_box = |edges: &[Edge], b: egui::Rect| {
                let square = egui::Rect::from_center_size(b.center(), Vec2::splat(b.width()));
                let on = edges.iter().filter(|(r, ..)| (r.min - square.min).length() < 0.5 && (r.max - square.max).length() < 0.5);
                on.map(|&(_, s, kind, round)| (s, kind, round)).collect::<Vec<_>>()
            };
            // What a helper adds on a box: the strokes after as many as Craft's bare radio paints there in the same state.
            let added = |with: &[Edge], bare: &[Edge], b: egui::Rect| on_box(with, b).split_off(on_box(bare, b).len().min(on_box(with, b).len()));
            // The ring a helper paints: Craft's own primitive on the box (the square, fully rounded, stroked inside).
            let ring = |b: egui::Rect, c: Color32| (egui::Stroke::new(1.0, c), egui::StrokeKind::Inside, egui::CornerRadius::from(b.width() / 2.0));
            let faded = |c: Color32| c.gamma_multiply(ctx.global_style().visuals.disabled_alpha());
            // The palette supplies the control strokes.
            let (plain_rest, plain_hover) = match palette {
                Palette::Graphite => (None, None),
                Palette::Light => (Some(T.border), None),
                Palette::HighContrast => (Some(T.control_edge), Some(T.text)),
            };
            let mut pick = 0u8;
            // Craft's bare radio: no ring of the control edge on any member (the gap, measured in graphite).
            run(vec![], &mut pick, Kind::Bare);
            let (boxes, _, bare, _) = run(vec![], &mut pick, Kind::Bare);
            if palette == Palette::Graphite {
                for b in &boxes {
                    let edge = on_box(&bare, *b);
                    assert!(edge.iter().all(|(s, ..)| s.color != T.control_edge), "{palette:?}: Craft's bare radio paints no control edge {edge:?}");
                }
            } else {
                // An outline offset from the well would double the ring in light and high contrast.
                for b in &boxes {
                    let square = egui::Rect::from_center_size(b.center(), Vec2::splat(b.width()));
                    let own = on_box(&bare, *b);
                    assert!(
                        own.iter().any(|(s, kind, _)| s.width == 1.0 && *kind == egui::StrokeKind::Inside),
                        "{palette:?}: Craft's bare radio rings its box {square:?} with a 1 pt inside line ({own:?})"
                    );
                }
            }
            for (kind, rest, hover) in [(Kind::Plain, plain_rest, plain_hover), (Kind::Edged, Some(T.control_edge), Some(T.text_dim))] {
                run(vec![], &mut pick, kind);
                let (boxes, circles, edges, label) = run(vec![], &mut pick, kind);
                assert_eq!(boxes.len(), 3);
                for (i, b) in boxes.iter().enumerate() {
                    let want = rest.map(|c| ring(*b, if i == 2 { faded(c) } else { c }));
                    assert_eq!(added(&edges, &bare, *b), want.into_iter().collect::<Vec<_>>(), "{palette:?} {kind:?}: radio {i} (box {b:?}) at rest");
                    assert!(circles.iter().all(|c| c.distance(b.center()) > 0.01), "{palette:?} {kind:?}: no egui circle stroke on radio {i}");
                }
                // The hovered border uses the dim text colour.
                let over = boxes[1].center();
                run(vec![egui::Event::PointerMoved(over)], &mut pick, Kind::Bare);
                let (_, _, bare_over, _) = run(vec![], &mut pick, Kind::Bare);
                run(vec![egui::Event::PointerMoved(over)], &mut pick, kind);
                let (_, _, edges, _) = run(vec![], &mut pick, kind);
                let want = hover.map(|c| ring(boxes[1], c));
                assert_eq!(added(&edges, &bare_over, boxes[1]), want.into_iter().collect::<Vec<_>>(), "{palette:?} {kind:?}: a hovered radio's ring");
                // A click on the second radio's label (clear of its box) picks it.
                let label = label.unwrap_or_else(|| panic!("{palette:?} {kind:?}: the radio paints its label"));
                let at = label.center();
                assert!(at.x > boxes[1].right() + 4., "{palette:?}: the probe {at:?} is on the label, clear of the box {:?}", boxes[1]);
                let click = |pressed: bool| egui::Event::PointerButton {
                    pos: at,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                };
                pick = 0;
                run(vec![egui::Event::PointerMoved(at)], &mut pick, kind);
                run(vec![click(true)], &mut pick, kind);
                run(vec![click(false)], &mut pick, kind);
                run(vec![egui::Event::PointerGone], &mut pick, kind);
                assert_eq!(pick, 1, "{palette:?} {kind:?}: a click on the label picks the radio");
                pick = 0;
                run(vec![], &mut pick, kind);
            }
        }
    }

    /// Light and high-contrast controls retain their visible border.
    #[test]
    fn an_action_carries_the_palette_frame_edge_in_every_palette() {
        use crate::theme::Palette;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        for palette in [Palette::Graphite, Palette::Light, Palette::HighContrast] {
            let ctx = egui::Context::default();
            crate::interface::install(&ctx);
            crate::theme::apply(&ctx);
            crate::theme::apply_palette(&ctx, palette);
            // The strokes painted on each control's rect: an action, an unselected and a selected choice.
            let run = |events: Vec<egui::Event>| {
                crate::interface::before_input(&ctx, 1.0);
                let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
                let mut rects = Vec::new();
                let mut out = ctx.run_ui(input, |ui| {
                    rects.clear();
                    egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                        rects.push(ui.add(Action::new("Go")).rect);
                        rects.push(ui.add(Action::choice(false, "Solid")).rect);
                        rects.push(ui.add(Action::choice(true, "Linear")).rect);
                    });
                });
                out.textures_delta.clear();
                let mut shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
                let mut strokes = Vec::new();
                while let Some(shape) = shapes.pop() {
                    match shape {
                        egui::Shape::Vec(inner) => shapes.extend(inner),
                        egui::Shape::Rect(r) if r.stroke.width > 0. && r.stroke.color.a() > 0 => strokes.push((r.rect, r.stroke)),
                        _ => {}
                    }
                }
                // Look only for border inks. The selection fill can also stroke a toggle.
                let edges = [T.border, T.control_edge, T.text, T.text_dim];
                rects
                    .iter()
                    .map(|rect| strokes.iter().filter(|(r, s)| r == rect && edges.contains(&s.color)).map(|&(_, s)| s).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            };
            let (rest, hover) = match palette {
                Palette::Graphite => (None, None),
                Palette::Light => (Some(T.border), None),
                Palette::HighContrast => (Some(T.control_edge), Some(T.text)),
            };
            let edge = |c: Option<Color32>| c.map(|c| egui::Stroke::new(1.0, c)).into_iter().collect::<Vec<_>>();
            run(vec![]);
            let painted = run(vec![]);
            assert_eq!(painted, vec![edge(rest), vec![], edge(rest)], "{palette:?}: action, unselected and selected choice at rest");
            // Under the pointer: the visuals' hovered stroke on the action and on an unselected choice.
            let rects = {
                let mut rects = Vec::new();
                crate::interface::before_input(&ctx, 1.0);
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                    rects.clear();
                    egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                        rects.push(ui.add(Action::new("Go")).rect);
                        rects.push(ui.add(Action::choice(false, "Solid")).rect);
                        rects.push(ui.add(Action::choice(true, "Linear")).rect);
                    });
                });
                out.textures_delta.clear();
                rects
            };
            for (i, rect) in rects.iter().take(2).enumerate() {
                run(vec![egui::Event::PointerMoved(rect.center())]);
                let painted = run(vec![]);
                assert_eq!(painted[i], edge(hover), "{palette:?}: control {i} hovered");
            }
            run(vec![egui::Event::PointerGone]);
        }
    }

    /// The type picker must shrink to the available width in a narrow Properties dock.
    fn type_row(picker: &dyn Fn(&mut Ui)) -> (egui::Rect, egui::Rect) {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        let (mut rect, mut label) = (egui::Rect::NOTHING, egui::Rect::NOTHING);
        for pass in 0..4 {
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { screen_rect: Some(screen), time: Some(pass as f64 * 0.1), ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                let column = egui::Rect::from_min_size(egui::pos2(20., 20.), egui::vec2(175., 200.));
                ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                    ui.set_max_width(175.);
                    crate::theme::form_row(ui, crate::theme::FORM_LABEL_DOCK, "Type", |ui| picker(ui));
                });
            });
            out.textures_delta.clear();
            let mut shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inner) => shapes.extend(inner),
                    egui::Shape::Text(t) if t.galley.text() == "Type" => label = t.galley.rect.translate(t.pos.to_vec2()),
                    _ => {}
                }
            }
            rect = ctx.data(|d| d.get_temp::<egui::Rect>(egui::Id::unique("b50.type_row.picker"))).unwrap_or(egui::Rect::NOTHING);
        }
        (rect, label)
    }

    /// On the label's line (the column starts at y 20, a row is TARGET 28 pt) and after the label column (x 20 + 78 + 8).
    fn beside(rect: egui::Rect) -> bool {
        rect.top() < 20. + crate::theme::TARGET - 0.5 && rect.left() > 20. + crate::theme::FORM_LABEL_DOCK + 8. - 0.5
    }

    fn keep_rect(ui: &Ui, rect: egui::Rect) {
        ui.data_mut(|d| d.insert_temp(egui::Id::unique("b50.type_row.picker"), rect));
    }

    /// The 89 pt column in a narrow dock has room for the value and chevron.
    #[test]
    fn a_picker_stays_beside_its_label_in_a_narrow_dock_row() {
        let (rect, label) = type_row(&|ui: &mut Ui| {
            let r = Picker::new("symbol_kind").width(crate::theme::fit(ui, 150.0)).selected_text("Graphic").show_ui(ui, |_| {});
            keep_rect(ui, r.response.rect);
        });
        assert!(rect.width() <= 89. + 0.5, "the picker takes the row's 89 pt: {rect:?}");
        assert!(beside(rect), "beside the label {label:?} (column at x 20, y 20; controls from x 106): {rect:?}");
    }

    /// Programmatic focus stays quiet until the first keyboard navigation event.
    #[test]
    fn a_focus_set_in_code_shows_craft_s_ring_only_after_the_first_tab() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        // Both unticked: no mark is painted in an accent ink that could pass for a ring.
        let mut on = [false, false];
        let frame = |events: Vec<egui::Event>, focus_first: bool, on: &mut [bool; 2]| {
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let (mut focused, mut rects) = ([false; 2], [egui::Rect::NOTHING; 2]);
            let mut out = ctx.run_ui(input, |ui| {
                egui::Frame::new().inner_margin(20.).show(ui, |ui| {
                    let [a, b] = &mut *on;
                    let first = ui.check(a, "First");
                    if focus_first {
                        first.request_focus();
                    }
                    let second = ui.check(b, "Second");
                    focused = [first.has_focus(), second.has_focus()];
                    rects = [first.rect, second.rect];
                });
            });
            out.textures_delta.clear();
            let mut shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
            let mut rings = Vec::new();
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inner) => shapes.extend(inner),
                    egui::Shape::Rect(r) if r.stroke.width > 0. && r.stroke.color == T.accent => rings.push(r.rect),
                    egui::Shape::Path(p) if p.stroke.width > 0. && matches!(p.stroke.color, egui::epaint::ColorMode::Solid(c) if c == T.accent) => {
                        rings.push(p.visual_bounding_rect())
                    }
                    _ => {}
                }
            }
            // A ring round a control meets its rect; the neighbour's (6 pt away) does not reach 2 pt inside it.
            let ringed = rects.map(|rect| rings.iter().any(|ring| ring.intersects(rect.shrink(2.))));
            (focused, ringed, rings)
        };
        frame(vec![], false, &mut on);
        // The dialog opens: its first control takes the focus in code.
        frame(vec![], true, &mut on);
        let (focused, ringed, rings) = frame(vec![], false, &mut on);
        assert_eq!(focused, [true, false], "the first check holds the focus set in code");
        assert_eq!(ringed, [false, false], "Craft paints no focus ring for a focus set in code (focus-visible); rings {rings:?}");
        let tab = |pressed| egui::Event::Key { key: egui::Key::Tab, physical_key: None, pressed, repeat: false, modifiers: egui::Modifiers::NONE };
        frame(vec![tab(true)], false, &mut on);
        frame(vec![tab(false)], false, &mut on);
        let (focused, ringed, rings) = frame(vec![], false, &mut on);
        assert_eq!(focused, [false, true], "one Tab moves the focus to the second check");
        assert_eq!(ringed, [false, true], "after the Tab Craft rings the focused check; rings {rings:?}");
    }

    fn ui_key_width(ctx: &egui::Context) -> f32 {
        ctx.fonts_mut(|f| f.layout_no_wrap("F".to_owned(), font(Type::Key), T.text_faint).size().x)
    }

    /// Choices whose labels carry colour or italics (such as History's dimmed/italic undone steps
    /// and its dimmed "Opened document" row) keep their style rather than drawing plain.
    #[test]
    fn styled_choices_keep_their_colour_and_italics() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 200.));
        crate::interface::before_input(&ctx, 1.0);
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            ui.choice(false, text(Type::Body, "Opened document").color(T.text_dim));
            ui.choice(true, text(Type::Body, "Move"));
            ui.choice(false, text(Type::Body, "Rotate").color(T.text_faint).italics());
        });
        out.textures_delta.clear();
        let mut shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
        let mut drawn: Vec<(String, Color32, bool)> = Vec::new();
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(inner) => shapes.extend(inner),
                egui::Shape::Text(t) => {
                    let fmt = &t.galley.job.sections[0].format;
                    let ink = if fmt.color == Color32::PLACEHOLDER { t.fallback_color } else { fmt.color };
                    drawn.push((t.galley.job.text.clone(), ink, fmt.italics));
                }
                _ => {}
            }
        }
        let find = |label: &str| drawn.iter().find(|(s, ..)| s == label).cloned().unwrap_or_else(|| panic!("painted {label}: {drawn:?}"));
        let (_, base_ink, base_italic) = find("Opened document");
        let (_, done_ink, done_italic) = find("Move");
        let (_, undone_ink, undone_italic) = find("Rotate");
        assert_eq!(base_ink, T.text_dim, "dimmed base row keeps its colour");
        assert!(!base_italic);
        assert!(!done_italic);
        assert_eq!(undone_ink, T.text_faint, "undone step keeps its faint colour");
        assert_ne!(undone_ink, done_ink, "undone step colour differs from done step");
        assert!(undone_italic, "undone step keeps its italics");
    }

    /// In hairline palettes (Light), `EditorUi::check` paints its square around the checkbox box
    /// itself (Craft's response rect is the box, not box + label), never overlapping the label.
    #[test]
    fn checkbox_outline_in_light_palette_sits_on_the_box_not_the_label() {
        use crate::theme::Palette;
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        crate::theme::apply_palette(&ctx, Palette::Light);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 120.));
        let mut on = false;
        let mut box_rect = egui::Rect::NOTHING;
        crate::interface::before_input(&ctx, 1.0);
        let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
            box_rect = crate::theme::checkbox(ui, &mut on, "Preview on the stage").rect;
        });
        out.textures_delta.clear();
        let mut shapes = out.shapes.into_iter().map(|s| s.shape).collect::<Vec<_>>();
        let mut label_rect = None;
        let mut squares = Vec::new();
        while let Some(shape) = shapes.pop() {
            match shape {
                egui::Shape::Vec(inner) => shapes.extend(inner),
                egui::Shape::Text(t) if t.galley.job.text == "Preview on the stage" => {
                    label_rect = Some(egui::Rect::from_min_size(t.pos, t.galley.size()));
                }
                egui::Shape::Rect(r) if r.stroke.width > 0. && (r.rect.width() - r.rect.height()).abs() < 1.0 => {
                    squares.push(r.rect);
                }
                _ => {}
            }
        }
        let label_rect = label_rect.expect("checkbox painted its label");
        assert!(box_rect.right() <= label_rect.left() + 0.5, "checkbox response is the box ({box_rect:?}), left of label ({label_rect:?})");
        assert!(
            squares.iter().any(|sq| sq.center().distance(box_rect.center()) < 1.0 && !sq.intersects(label_rect)),
            "outline square sits on the box ({box_rect:?}), clear of label ({label_rect:?}); squares={squares:?}"
        );
        crate::theme::apply_palette(&ctx, Palette::Graphite);
    }

    /// `error_notice` renders Craft's inline error notice and only attaches a polite alert live
    /// region when `announce` is true (avoiding duplicate announcements beside the status bar).
    #[test]
    fn error_notice_announces_only_when_requested() {
        use egui::accesskit::{Live, Role};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 200.));
        let mut nodes = Vec::new();
        for _ in 0..2 {
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                error_notice(ui, "Announced error", true);
                error_notice(ui, "Silent error", false);
            });
            out.textures_delta.clear();
            nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
        }
        let find = |text: &str| nodes.iter().map(|(_, n)| n).find(|n| n.label() == Some(text)).unwrap_or_else(|| panic!("missing notice {text:?}"));
        let loud = find("Announced error");
        let quiet = find("Silent error");
        assert_eq!(loud.role(), Role::Alert);
        assert_eq!(loud.live(), Some(Live::Polite));
        assert_eq!(quiet.role(), Role::Label);
        assert_eq!(quiet.live(), None);
    }

    /// Inside a Craft menu, `ui.rule()` delegates to `Divider::horizontal().show(ui)` so it gets
    /// Craft's menu separator spacing (> 6 pt), while panels keep the compact 6 pt rule.
    #[test]
    fn rule_uses_craft_menu_divider_inside_craft_menus() {
        use craft::ui::contract::{Show as _, ShowContainer as _, Trigger};
        use craft::ui::menu::{Menu, MenuItem};
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        let run = |events: Vec<egui::Event>| {
            let (mut panel_h, mut menu_h, mut opener_rect) = (0.0_f32, 0.0_f32, egui::Rect::NOTHING);
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                panel_h = ui.rule().rect.height();
                let opener = Button::new("Menu").show(ui).response;
                opener_rect = opener.rect;
                let _ = Menu::new("Test menu").opened_by(&opener, Trigger::Press).show(ui, |ui, _| {
                    MenuItem::new("First").show(ui);
                    menu_h = ui.rule().rect.height();
                    MenuItem::new("Second").show(ui);
                });
            });
            out.textures_delta.clear();
            (panel_h, menu_h, opener_rect)
        };
        let (_, _, opener_rect) = run(vec![]);
        let at = opener_rect.center();
        let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        run(vec![egui::Event::PointerMoved(at), press(true)]);
        run(vec![press(false)]);
        let (panel_h, menu_h, _) = run(vec![]);
        assert!((panel_h - 6.0).abs() < 0.5, "panel rule stays 6 pt ({panel_h})");
        assert!(menu_h > 10.0, "Craft menu divider takes Craft's menu separator spacing ({menu_h})");
    }

    /// Choice rows inside a `Picker` popup expose `Role::ListBoxOption` with `selected` state (and
    /// no check-box toggled state), while choice/check rows inside real menus keep `MenuItemCheckBox`.
    #[test]
    fn picker_choices_expose_listbox_options_and_real_menus_keep_check_items() {
        use egui::accesskit::{Action as A, ActionRequest, Role, Toggled, TreeId};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420., 300.));
        let mut fps = 24u32;
        let run = |fps: &mut u32, events: Vec<egui::Event>, show_real_menu: bool| {
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                if show_real_menu {
                    let anchor = ui.button("Real menu");
                    egui::Popup::menu(&anchor).open(true).show(|ui| {
                        ui.add(Action::menu_check(true, "Snap to Grid"));
                        ui.choice(false, "Normal");
                    });
                } else {
                    Picker::new("a11y_fps_picker").selected_text(format!("{fps} fps")).show_ui(ui, |ui| {
                        for rate in [12u32, 24, 30] {
                            ui.choose(fps, rate, format!("{rate} fps"));
                        }
                    });
                }
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default()
        };
        let mut nodes = run(&mut fps, vec![], false);
        for _ in 0..2 {
            nodes = run(&mut fps, vec![], false);
        }
        let (picker_id, _) = nodes.iter().find(|(_, n)| n.role() == Role::ComboBox).expect("ComboBox");
        let click =
            egui::Event::AccessKitActionRequest(ActionRequest { action: A::Click, target_tree: TreeId::ROOT, target_node: *picker_id, data: None });
        nodes = run(&mut fps, vec![click], false);
        for _ in 0..2 {
            nodes = run(&mut fps, vec![], false);
        }
        let find = |nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label: &str| {
            nodes.iter().map(|(_, n)| n).find(|n| n.label() == Some(label)).cloned().unwrap_or_else(|| panic!("missing {label:?}"))
        };
        let opt_12 = find(&nodes, "12 fps");
        let opt_24 = find(&nodes, "24 fps");
        assert_eq!(opt_12.role(), Role::ListBoxOption);
        assert_eq!(opt_12.is_selected(), Some(false));
        assert_eq!(opt_12.toggled(), None);
        assert_eq!(opt_24.role(), Role::ListBoxOption);
        assert_eq!(opt_24.is_selected(), Some(true));
        assert_eq!(opt_24.toggled(), None);
        // Real menus still expose MenuItemCheckBox with toggled state.
        let mut menu_nodes = Vec::new();
        for _ in 0..3 {
            menu_nodes = run(&mut fps, vec![], true);
        }
        let snap = find(&menu_nodes, "Snap to Grid");
        let normal = find(&menu_nodes, "Normal");
        assert_eq!(snap.role(), Role::MenuItemCheckBox);
        assert_eq!(snap.toggled(), Some(Toggled::True));
        assert_eq!(normal.role(), Role::MenuItemCheckBox);
        assert_eq!(normal.toggled(), Some(Toggled::False));
    }

    /// A submenu inside an egui menu opens from keyboard (Enter, Space, Right) and screen reader
    /// (AccessKit Click), moves focus to its first enabled row, and closes with Left.
    #[test]
    fn submenu_opens_from_keyboard_and_accesskit_and_leaves_with_left() {
        use egui::accesskit::{Action as A, ActionRequest, Role, TreeId};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(500., 300.));
        let mut ran = false;
        let run = |ran: &mut bool, events: Vec<egui::Event>, open_menu: bool| {
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let anchor = ui.button("Menu");
                let popup_id = anchor.id.with("popup");
                if open_menu {
                    egui::Popup::open_id(ui.ctx(), popup_id);
                }
                egui::Popup::menu(&anchor).id(popup_id).show(|ui| {
                    ui.action("First");
                    ui.submenu("Transform", |ui| {
                        ui.add_enabled(false, Action::new("Disabled Row"));
                        if ui.action("Flip Horizontal").clicked() {
                            *ran = true;
                        }
                    });
                });
            });
            out.textures_delta.clear();
            out.platform_output.accesskit_update.expect("a11y tree")
        };
        let key =
            |k: egui::Key| vec![egui::Event::Key { key: k, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
        let focused_label =
            |tree: &egui::accesskit::TreeUpdate| tree.nodes.iter().find(|(id, _)| *id == tree.focus).and_then(|(_, n)| n.label().map(str::to_owned));
        let _ = run(&mut ran, vec![], true);
        for _ in 0..2 {
            let _ = run(&mut ran, vec![], false);
        }
        // Screen-reader Click on Transform opens the submenu and focuses its first enabled row.
        let tree = run(&mut ran, vec![], false);
        let (transform_id, _) = tree.nodes.iter().find(|(_, n)| n.role() == Role::MenuItem && n.label() == Some("Transform")).expect("Transform row");
        let _ = run(
            &mut ran,
            vec![egui::Event::AccessKitActionRequest(ActionRequest {
                action: A::Click,
                target_tree: TreeId::ROOT,
                target_node: *transform_id,
                data: None,
            })],
            false,
        );
        let _ = run(&mut ran, vec![], false);
        let tree = run(&mut ran, vec![], false);
        assert_eq!(focused_label(&tree).as_deref(), Some("Flip Horizontal"), "AccessKit Click opened Transform and focused its first enabled row");
        // Left arrow closes the submenu and returns focus to Transform.
        let _ = run(&mut ran, key(egui::Key::ArrowLeft), false);
        let _ = run(&mut ran, vec![], false);
        let tree = run(&mut ran, vec![], false);
        assert_eq!(focused_label(&tree).as_deref(), Some("Transform"), "Left returned focus to Transform");
        assert!(!tree.nodes.iter().any(|(_, n)| n.label() == Some("Flip Horizontal")), "Left closed the submenu");
        // Space re-opens Transform and focuses Flip Horizontal; Enter runs it.
        let _ = run(&mut ran, key(egui::Key::Space), false);
        let _ = run(&mut ran, vec![], false);
        let tree = run(&mut ran, vec![], false);
        assert_eq!(focused_label(&tree).as_deref(), Some("Flip Horizontal"), "Space opened Transform and focused its first enabled row");
        let _ = run(&mut ran, key(egui::Key::Enter), false);
        assert!(ran, "Enter ran Flip Horizontal");
    }

    /// A secondary press near the edge of one choice row that moves a few points into the neighbor
    /// row before release must not open the neighbor's context menu; press and release inside the
    /// same row opens that row's menu.
    #[test]
    fn secondary_click_requires_press_and_release_in_the_same_row() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 200.));
        let secondary =
            |pos, pressed| egui::Event::PointerButton { pos, button: egui::PointerButton::Secondary, pressed, modifiers: egui::Modifiers::NONE };
        let run = |events: Vec<egui::Event>| {
            let (mut rect_a, mut rect_b) = (egui::Rect::NOTHING, egui::Rect::NOTHING);
            let (mut clicked_a, mut clicked_b) = (false, false);
            let (mut menu_a, mut menu_b) = (false, false);
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let a = ui.choice(false, "Step 1");
                rect_a = a.rect;
                clicked_a = a.secondary_clicked();
                a.context_menu(|ui| {
                    menu_a = true;
                    ui.action("Save Step 1");
                });
                let b = ui.choice(false, "Step 2");
                rect_b = b.rect;
                clicked_b = b.secondary_clicked();
                b.context_menu(|ui| {
                    menu_b = true;
                    ui.action("Save Step 2");
                });
            });
            out.textures_delta.clear();
            (rect_a, rect_b, clicked_a, clicked_b, menu_a, menu_b)
        };
        let _ = run(vec![]);
        let (rect_a, rect_b, ..) = run(vec![]);
        // Press near the bottom edge of Step 1, drift 3 pt down into Step 2 (within click distance), and release.
        let edge_a = egui::pos2(rect_a.center().x, rect_a.bottom() - 1.5);
        let edge_b = egui::pos2(rect_b.center().x, rect_b.top() + 1.5);
        assert!(edge_a.distance(edge_b) < 5.0, "drift stays within egui's click threshold");
        run(vec![egui::Event::PointerMoved(edge_a), secondary(edge_a, true)]);
        let (_, _, clicked_a, clicked_b, _, _) = run(vec![egui::Event::PointerMoved(edge_b), secondary(edge_b, false)]);
        let (_, _, _, _, menu_a, menu_b) = run(vec![]);
        assert!(!clicked_a && !clicked_b, "cross-row press/release triggers neither row");
        assert!(!menu_a && !menu_b, "drifting across a row edge must not open the neighbor's menu");

        // Same-frame press on Step 1 + drift into Step 2 + release on Step 2 also stays closed
        // (including after Craft's one-press hook delivers the held release on the follow-up pass).
        let (_, _, c1a, c1b, m1a, m1b) =
            run(vec![egui::Event::PointerMoved(edge_a), secondary(edge_a, true), egui::Event::PointerMoved(edge_b), secondary(edge_b, false)]);
        let (_, _, c2a, c2b, m2a, m2b) = run(vec![]);
        let (_, _, _, _, m3a, m3b) = run(vec![]);
        assert!(!c1a && !c1b && !c2a && !c2b, "same-frame cross-row press/release triggers neither row");
        assert!(!m1a && !m1b && !m2a && !m2b && !m3a && !m3b, "same-frame cross-row release stays closed");

        // Pressing and releasing inside Step 1 opens Step 1's context menu.
        let center_a = rect_a.center();
        run(vec![egui::Event::PointerMoved(center_a), secondary(center_a, true)]);
        let (_, _, clicked_a, clicked_b, _, _) = run(vec![secondary(center_a, false)]);
        let (_, _, _, _, menu_a, menu_b) = run(vec![]);
        assert!(clicked_a && !clicked_b, "in-row secondary click hits Step 1 only");
        assert!(menu_a && !menu_b, "in-row secondary click opened Step 1's context menu");
    }

    #[test]
    fn disabled_radio_explains_itself_over_its_label() {
        use craft::ui::choice::{Radio, RadioGroup};
        use craft::ui::contract::ShowContainer as _;
        use egui::accesskit::Role;
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let reason = "A mask layer is required";
        let mut ring = egui::Rect::NOTHING;
        let mut draw = |time, events| {
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { time: Some(time), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| {
                RadioGroup::new("Type", Bind::given(false)).show(ui, |ui, _| {
                    let r = radio(ui, Radio::new(true).label("Masked").enabled(false));
                    ring = r.rect;
                    disabled_radio_reason(&r, reason);
                });
            });
            out.textures_delta.clear();
            (ring, out.platform_output.accesskit_update.unwrap().nodes)
        };
        draw(0.0, vec![]);
        let (ring, nodes) = draw(0.1, vec![]);
        let label =
            nodes.iter().map(|(_, n)| n).find(|n| n.role() == Role::Label && (n.label() == Some("Masked") || n.value() == Some("Masked"))).unwrap();
        let b = label.bounds().unwrap();
        let on_label = egui::pos2(((b.x0 + b.x1) / 2.0) as f32, ((b.y0 + b.y1) / 2.0) as f32);
        assert!(!ring.contains(on_label));
        assert!(nodes.iter().any(|(_, n)| n.role() == Role::RadioButton && n.is_disabled() && n.description() == Some(reason)));
        let mut t = 0.2;
        for (where_at, pt) in [("label", on_label), ("ring", ring.center())] {
            draw(t, vec![egui::Event::PointerMoved(pt)]);
            let shown = (1..=15).any(|_| {
                t += 0.1;
                draw(t, vec![]).1.iter().any(|(_, n)| n.label() == Some(reason) || n.value() == Some(reason))
            });
            assert!(shown, "disabled radio tooltip appeared over {where_at}");
            t += 0.1;
            draw(t, vec![egui::Event::PointerMoved(egui::pos2(0.0, 400.0))]);
            t += 0.1;
            draw(t, vec![]);
            t += 0.1;
        }
    }

    /// Hovering a disabled toggle or disabled radio must not draw the active hovered border stroke.
    #[test]
    fn disabled_controls_do_not_paint_hover_border_when_hovered() {
        use craft::ui::choice::{Radio, RadioGroup};
        use craft::ui::contract::{Bind, Props as _, ShowContainer as _};
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(320., 180.));
        let mut pick = 0u8;
        let mut run = |hover_at: Option<egui::Pos2>| {
            let mut toggle_rect = egui::Rect::NOTHING;
            let mut radio_rect = egui::Rect::NOTHING;
            let events = hover_at.into_iter().map(egui::Event::PointerMoved).collect();
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                // Use a distinct bright hover stroke so any hovered border stands out in painted shapes.
                ui.visuals_mut().widgets.hovered.bg_stroke = egui::Stroke::new(2.0, egui::Color32::from_rgb(0x11, 0xee, 0x22));
                ui.visuals_mut().widgets.inactive.bg_stroke = egui::Stroke::new(1.0, egui::Color32::from_rgb(0x44, 0x55, 0x66));
                toggle_rect = ui.add_enabled(false, Action::choice(false, "Disabled choice")).rect;
                RadioGroup::new("Pick", Bind::bound(&mut pick)).show(ui, |ui, _| {
                    let _ = radio(ui, Radio::new(0u8).label("Enabled"));
                    radio_rect = radio(ui, Radio::new(1u8).label("Disabled").enabled(false)).rect;
                });
            });
            out.textures_delta.clear();
            let hover_color = egui::Color32::from_rgb(0x11, 0xee, 0x22);
            let mut shapes: Vec<&egui::Shape> = out.shapes.iter().map(|s| &s.shape).collect();
            let mut saw_hover_stroke = false;
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inner) => shapes.extend(inner.iter()),
                    egui::Shape::Rect(r) if r.stroke.color == hover_color => saw_hover_stroke = true,
                    _ => {}
                }
            }
            (toggle_rect, radio_rect, saw_hover_stroke)
        };
        let (toggle_rect, radio_rect, saw_idle) = run(None);
        assert!(!saw_idle);
        let (_, _, saw_toggle) = run(Some(toggle_rect.center()));
        assert!(!saw_toggle, "hovering disabled toggle painted no hover stroke");
        let (_, _, saw_radio) = run(Some(radio_rect.center()));
        assert!(!saw_radio, "hovering disabled radio painted no hover stroke");
    }

    #[test]
    fn selectable_caption_label_matches_status_hint_font_size() {
        let ctx = egui::Context::default();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(480.0, 120.0));
        let draw = || {
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                ui.caption(crate::theme::text(Type::Label, "Status hint text"));
                ui.selectable_caption(Type::Label, "Status message text", TextTone::Ok);
            });
            out.textures_delta.clear();
            let mut shapes: Vec<&egui::Shape> = out.shapes.iter().map(|s| &s.shape).collect();
            let (mut hint_size, mut msg_size) = (None, None);
            while let Some(shape) = shapes.pop() {
                match shape {
                    egui::Shape::Vec(inner) => shapes.extend(inner.iter()),
                    egui::Shape::Text(t) => {
                        let text = t.galley.text();
                        let size = t.galley.job.sections.first().map(|s| s.format.font_id.size);
                        if text.contains("Status hint text") {
                            hint_size = size;
                        } else if text.contains("Status message text") {
                            msg_size = size;
                        }
                    }
                    _ => {}
                }
            }
            (hint_size, msg_size)
        };
        let _ = draw();
        let (hint_size, msg_size) = draw();
        let expected = font(Type::Label).size;
        assert_eq!(expected, 12.0);
        assert!((hint_size.expect("hint text painted") - expected).abs() < 1e-3, "hint size: {hint_size:?}");
        assert!((msg_size.expect("message text painted") - expected).abs() < 1e-3, "message size: {msg_size:?}");
    }

    /// Inside an open egui popup, horizontal Craft actions and choices activate on non-repeat
    /// Enter (even while Craft treats egui popups as foreign), and vertical menu rows ignore
    /// auto-repeated Enter/Space and consume Enter on activation so an enclosing dialog is not
    /// also submitted.
    #[test]
    fn popup_horizontal_action_activates_on_non_repeat_enter_and_menu_row_ignores_repeat() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 400.0));
        let popup_id = egui::Id::unique("test_popup_enter_actions");
        egui::Popup::open_id(&ctx, popup_id);

        let run = |events: Vec<egui::Event>| {
            let mut ids = (egui::Id::NULL, egui::Id::NULL, egui::Id::NULL);
            let mut clicks = (false, false, false);
            let mut leaked_enter = false;
            crate::interface::before_input(&ctx, 1.0);
            let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), events, ..Default::default() }, |ui| {
                let anchor = ui.action("Anchor");
                egui::Popup::menu(&anchor).id(popup_id).close_behavior(egui::PopupCloseBehavior::IgnoreClicks).show(|ui| {
                    ui.horizontal(|ui| {
                        let a = ui.add(Action::new("Apply"));
                        ids.0 = a.id;
                        clicks.0 = a.clicked();
                        let c = ui.add(Action::choice(false, "Mode"));
                        ids.1 = c.id;
                        clicks.1 = c.clicked();
                    });
                    let r = ui.add(Action::new("Row"));
                    ids.2 = r.id;
                    clicks.2 = r.clicked();
                });
                leaked_enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            out.textures_delta.clear();
            (ids, clicks, leaked_enter)
        };
        let key_down = |key| vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE }];
        let key_up = |key| vec![egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: egui::Modifiers::NONE }];

        let _ = run(vec![]);
        let ((horiz_id, choice_id, row_id), _, _) = run(vec![]);
        assert!(egui::Popup::is_id_open(&ctx, popup_id));

        // Desktop platforms send every press with `repeat: false` and egui sets `repeat: true`
        // when the key is already down. Sending two presses with no release between them must
        // activate only once for horizontal Actions, horizontal choices, and vertical menu rows.
        ctx.memory_mut(|m| m.request_focus(horiz_id));
        let _ = run(vec![]);
        let (_, (c, _, _), leaked_enter) = run(key_down(egui::Key::Enter));
        assert!(c, "first Enter press activates focused horizontal Action in popup");
        assert!(!leaked_enter, "horizontal Action consumed Enter");
        let (_, (c, _, _), leaked_enter) = run(key_down(egui::Key::Enter));
        assert!(!c, "held Enter repeat (second press with no release) must not activate horizontal Action");
        assert!(!leaked_enter, "held Enter repeat did not leak to enclosing dialog");
        let _ = run(key_up(egui::Key::Enter));

        ctx.memory_mut(|m| m.request_focus(choice_id));
        let _ = run(vec![]);
        let (_, (_, c, _), leaked_enter) = run(key_down(egui::Key::Enter));
        assert!(c, "first Enter press activates focused horizontal choice in popup");
        assert!(!leaked_enter, "horizontal choice consumed Enter");
        let (_, (_, c, _), leaked_enter) = run(key_down(egui::Key::Enter));
        assert!(!c, "held Enter repeat must not activate horizontal choice");
        assert!(!leaked_enter, "held Enter repeat did not leak");
        let _ = run(key_up(egui::Key::Enter));

        ctx.memory_mut(|m| m.request_focus(row_id));
        let _ = run(vec![]);
        let (_, (_, _, c), leaked_enter) = run(key_down(egui::Key::Enter));
        assert!(c, "first Enter press activates focused menu row");
        assert!(!leaked_enter, "menu row consumed Enter so enclosing dialog is not submitted");
        let (_, (_, _, c), leaked_enter) = run(key_down(egui::Key::Enter));
        assert!(!c, "held Enter repeat must not activate menu row");
        assert!(!leaked_enter, "held Enter repeat did not leak");
        let _ = run(key_up(egui::Key::Enter));
        let (_, (_, _, c), _) = run(key_down(egui::Key::Space));
        assert!(c, "first Space press activates focused menu row");
        let (_, (_, _, c), _) = run(key_down(egui::Key::Space));
        assert!(!c, "held Space repeat must not activate menu row");
        let _ = run(key_up(egui::Key::Space));

        // Direct check on `take_activate` without HostNavigation: egui sets `repeat: true` on a
        // second press with no release, and `take_activate` ignores it.
        let plain = egui::Context::default();
        let mut fired = Vec::new();
        for ev in [key_down(egui::Key::Enter), key_down(egui::Key::Enter), key_up(egui::Key::Enter), key_down(egui::Key::Enter)] {
            let mut out = plain.run_ui(egui::RawInput { screen_rect: Some(screen), events: ev, ..Default::default() }, |ui| {
                fired.push(take_activate(ui, &[egui::Key::Enter]));
            });
            out.textures_delta.clear();
        }
        assert_eq!(fired, vec![true, false, false, true], "take_activate ignores egui-marked key repeats");
    }
}

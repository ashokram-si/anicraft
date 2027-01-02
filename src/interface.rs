//! The Craft runtime shared by the native shell, the browser and the headless editor.
//! The document, command registry, palette and font stack belong to AniCraft.
use std::sync::{Arc, OnceLock};

use craft::theme::{AppSizes, ColorToken as C, ModePins, Pins, Rgba, ThemeId};
use craft::ui::runtime::env::{RootEnv, Scale};
use craft::ui::runtime::focus::{EditSet, KeepKeys, KeyUse};
use craft::ui::runtime::frame::FrameInput;
use egui::{Context, Id};

use crate::theme::Tokens;

pub fn install(ctx: &Context) {
    ctx.add_plugin(HostNavigation::default());
    let spec = craft::ui::InstallSpec::new(craft::host::target::ShellInfo::default(), Arc::new(craft::window::system::NoWindows)).app_id("anicraft");
    match craft::ui::install(ctx, spec) {
        Ok(()) => ctx.add_plugin(EditorKeys),
        Err(craft::ui::InstallError::AlreadyInstalled) => (),
        Err(error) => eprintln!("AniCraft UI: {error}"), // i18n-exempt: startup diagnostic
    }
}

/// Close editor menus immediately. On the pinned Craft version a fading
/// menu can still run a queued accessibility action after Escape.
pub fn menu_scope<R>(ui: &mut egui::Ui, show: impl FnOnce(&mut egui::Ui) -> R) -> R {
    // This layer is outside the opener's layout. The environment scope must
    // not reserve an empty row below every filter or library entry.
    let mut layer = ui.new_child(egui::UiBuilder::new().max_rect(ui.max_rect()));
    craft::ui::runtime::env::with_env(&mut layer, |env| env.motion = Some(craft::behavior::MotionMode::Off), show)
}

fn environment() -> Id {
    Id::unique("anicraft_ui_environment")
}

pub fn before_input(ctx: &Context, scale: f32) {
    if let Some(root) = ctx.data(|d| d.get_temp::<RootEnv>(environment())) {
        craft::ui::shell::embed::before_input(ctx, |_| FrameInput::new(root.scale(Scale::new(scale))));
    }
}

/// With no field focused the stage keeps the clipboard, editing chords and Tab
/// (which traverses the artwork). A focused field gets its own editing keys.
pub fn stage(ctx: &Context, id: Id) {
    let keys = KeyUse::CANVAS.with_edits(EditSet::ALL).with_keep(KeepKeys::Tab);
    craft::ui::runtime::focus::host_canvas(ctx, id, keys);
}

/// A painted drag target participates in egui focus, outside Craft's component
/// key routing. Offer the same context action on its accessibility node and take
/// only an exact context chord while the target has focus.
pub fn context_requested(target: &egui::Response) -> bool {
    use egui::{Event, Key, Modifiers, accesskit::Action};
    if !target.enabled() || !target.interact_rect.is_positive() {
        return false;
    }
    let ctx = &target.ctx;
    ctx.accesskit_node_builder(target.id, |n| n.add_action(Action::ShowContextMenu));
    let focused = target.has_focus();
    ctx.input_mut(|input| {
        let mut requested = false;
        input.events.retain(|event| {
            let matches = match event {
                Event::AccessKitActionRequest(req) => req.target_node == target.id.accesskit_id() && req.action == Action::ShowContextMenu,
                Event::Key { key, pressed: true, repeat: false, modifiers, .. } if focused => {
                    (*key == Key::Menu && modifiers.matches_exact(Modifiers::NONE)) || (*key == Key::F10 && modifiers.matches_exact(Modifiers::SHIFT))
                }
                _ => false,
            };
            requested |= matches;
            !matches
        });
        requested
    })
}

/// The active palette can be a user file. Use its resolved colours in both modes
/// so that a system appearance change cannot mix two palettes within one frame.
pub fn palette(ctx: &Context, t: Tokens) {
    static SIZES: OnceLock<Arc<AppSizes>> = OnceLock::new();
    let mut root = RootEnv::new()
        .density(craft::theme::Size::Compact)
        .mode(if t.dark { craft::theme::Mode::Dark } else { craft::theme::Mode::Light })
        .pointer_scoped_field_wheel(true);
    root.sizes = SIZES.get_or_init(|| Arc::new(AppSizes::parse_or_default(include_bytes!("interface/sizes.json")))).clone();
    root.values.set(craft::ui::buttons::PushButtonLook::Filled);
    root.values.set(craft::ui::buttons::TextToggleLook::new(craft::ui::buttons::ActiveLook::Pressed).flat());
    root.values.set(craft::ui::choice::ChoiceLook::Well);
    // Menus light the row under the pointer with the hover fill and keep its ink, rather than Craft's default accent
    // highlight.
    root.values.set(craft::ui::list::CommandHighlight::Hover);
    // Value lists (Swap…, the zoom presets) light the current entry with the selection fill and draw no radio circles.
    root.values.set(craft::ui::menu::ValueMark::Fill);
    if let Some(theme) = library_theme(t) {
        root = root.library_theme(Arc::new(theme));
    }
    ctx.data_mut(|d| d.insert_temp(environment(), root));
}

/// The suite theme with the palette's colours pinned in both modes.
fn library_theme(t: Tokens) -> Option<craft::theme::ThemeDef> {
    let mut theme = craft::theme::builtins().iter().find(|theme| theme.id == ThemeId::suite_default()).cloned()?;
    let id = ThemeId::parse("anicraft.interface").ok()?;
    let pins: Pins = [
        (C::SurfaceBackground, t.field),
        (C::SurfaceChrome, t.chrome),
        (C::SurfacePanel, t.panel),
        (C::SurfaceRaised, t.panel_alt),
        (C::SurfaceSunken, t.header),
        (C::SurfaceControl, t.header),
        (C::TextNormal, t.text),
        (C::TextMuted, t.text_dim),
        (C::TextFaint, t.text_faint),
        (C::TextDisabled, t.text_faint),
        (C::TextOnSelected, t.text),
        (C::LineBorder, t.border),
        (C::LineDivider, t.border),
        (C::LineFocus, t.accent),
        (
            C::LineControlEdge,
            if t.control_outline {
                t.control_edge
            } else if t.control_hairline {
                t.border
            } else {
                egui::Color32::TRANSPARENT
            },
        ),
        (C::StatusBadFg, t.error),
        (C::StatusBadBorder, t.error),
        (C::StatusBadSolid, t.danger),
        (C::StatusGoodFg, t.ok),
        (C::StatusGoodBorder, t.ok),
        (C::StatusGoodSolid, t.ok),
        (C::AccentSolid, t.accent),
        (C::AccentSoft, t.accent_dim),
        (C::AccentBorder, t.accent),
        (C::StateHover, t.hover),
        (C::StatePressed, t.accent_dim),
        (C::StateSelected, t.accent_dim),
        // Selected text in a field, as the editor's egui fields draw it (theme::restyle):
        // the theme file's "text on accent_dim" check then covers Craft fields too.
        (C::StateTextSelection, t.accent_dim),
        (C::StateTextSelectionInk, t.text),
        (C::StateDisabledFill, t.panel),
    ]
    .into_iter()
    .map(|(key, color)| (key, Rgba(color.to_srgba_unmultiplied())))
    .collect();
    theme
        .shape
        .get_or_insert(craft::theme::ShapeSeed { radius: None, radius_offset: None, button_radius: None, edge: None, knob: None, wells: None })
        .button_radius = Some(t.rc());
    theme.id = id;
    theme.name = "AniCraft".into();
    theme.pins = ModePins { dark: pins.clone(), light: pins };
    Some(theme)
}

mod controls;
pub use controls::{
    Action, EditorUi, Picker, TextTone, caption, disabled_radio_reason, error_notice, hang, hung, radio, radio_group, selectable_caption,
};
mod fields;
pub use fields::{Input, LIVE_EDITS, Number, edit_ended, entered, escaped, number_committed, prefix_scrubbed};

/// Whether a Craft overlay (such as a field edit context menu or a Craft menu/select) is open.
pub fn overlay_open(ctx: &Context) -> bool {
    craft::ui::runtime::overlay::top(ctx).is_some()
}

/// Whether either an egui popup or a Craft overlay is open in this viewport.
pub fn any_popup_open(ctx: &Context) -> bool {
    egui::Popup::is_any_open(ctx) || overlay_open(ctx)
}

/// Keep a host egui popup open while a Craft overlay (such as a field's edit context menu)
/// sits above it, so clicking a menu row that extends past the popup bounds runs the command
/// instead of dismissing the popup.
pub fn popup_close_behavior(ctx: &Context, base: egui::PopupCloseBehavior) -> egui::PopupCloseBehavior {
    if overlay_open(ctx) { egui::PopupCloseBehavior::IgnoreClicks } else { base }
}

/// Whether keyboard focus is on a read-only selectable text stop (such as
/// `SelectableText` or `Notice`), which accepts Copy, Select All and caret
/// movement without editing text.
pub fn read_only_text_focused(ctx: &Context) -> bool {
    craft::ui::runtime::focus::focused_rec(ctx).is_some_and(|rec| rec.stop.press_only && !rec.stop.host)
}

/// Whether an editable text widget holds keyboard focus in this viewport.
/// Read-only selectable captions do not count as text fields so editor
/// shortcuts and single-Escape cancellation stay active.
pub fn editing_text(ctx: &Context) -> bool {
    ctx.text_edit_focused() && !read_only_text_focused(ctx)
}

/// Whether `key` is a caret or selection navigation key that stays with a
/// focused read-only selectable text stop rather than firing editor shortcuts.
pub fn is_caret_key(key: egui::Key) -> bool {
    matches!(key, egui::Key::Home | egui::Key::End | egui::Key::ArrowLeft | egui::Key::ArrowRight | egui::Key::ArrowUp | egui::Key::ArrowDown)
}

/// Whether the shortcut `(modifiers, key)` stays with a focused read-only
/// selectable text stop (caret/selection navigation, Copy `Ctrl/Cmd+C`, or
/// Select All `Ctrl/Cmd+A`) rather than firing an editor shortcut.
pub fn is_read_only_text_key(modifiers: egui::Modifiers, key: egui::Key) -> bool {
    is_caret_key(key)
        || ((modifiers.command || modifiers.ctrl)
            && !modifiers.shift
            && !modifiers.alt
            && matches!(key, egui::Key::C | egui::Key::A))
}

pub fn context_menu_was_open(ui: &egui::Ui, id: Id) -> bool {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data(|d| d.get_temp::<(bool, u64)>(id)).is_some_and(|(open, last)| open && last.saturating_add(1) == pass)
}

/// Record whether a lazily-built context menu stays open after this pass.
pub fn set_context_menu_open(ui: &egui::Ui, id: Id, open: bool) {
    let pass = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|d| {
        if open {
            d.insert_temp(id, (true, pass));
        } else {
            d.remove_temp::<(bool, u64)>(id);
        }
    });
}

fn pass_key_activate_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_pass_key_activate", viewport))
}

fn pass_access_clicks_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_pass_access_clicks", viewport))
}

fn raw_key_activate_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_raw_key_activate", viewport))
}

fn raw_access_clicks_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_raw_access_clicks", viewport))
}

fn navigation_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_navigation", viewport))
}

fn close_overlay_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_close_overlay", viewport))
}

fn preceding_stop_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_preceding_stop", viewport))
}

/// What the per-window records keep of the focused Craft stop.
#[derive(Clone, Copy)]
struct FocusedStop {
    id: Id,
    root: Id,
    host: bool,
    space: bool,
    /// A read-only selectable text stop (`read_only_text_focused`).
    read_only: bool,
}

impl FocusedStop {
    fn of(rec: &craft::ui::runtime::focus::StopRec) -> Self {
        Self {
            id: rec.stop.id,
            root: rec.stop.root,
            host: rec.stop.host,
            space: rec.stop.keys.activate.space(),
            read_only: rec.stop.press_only && !rec.stop.host,
        }
    }
}

fn pass_overlay_top_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_pass_overlay_top", viewport))
}

fn viewport_nav_key(viewport: egui::ViewportId) -> Id {
    Id::unique(("anicraft_viewport_nav", viewport))
}

/// Per-viewport navigation state captured at the end of each pass so `HostNavigation::input_hook`
/// reads the target viewport's own state even before egui switches `ctx.viewport_id()` to it.
#[derive(Clone, Copy, Default)]
struct ViewportNavState {
    read_only_text: bool,
    popup_open: bool,
    modal_open: bool,
    overlay_top: Option<Id>,
    text_edit_focused: bool,
    space_activates: bool,
    focus_lock_filter: egui::EventFilter,
}

fn snapshot_viewport_nav(ctx: &Context) -> ViewportNavState {
    ViewportNavState {
        read_only_text: read_only_text_focused(ctx),
        popup_open: egui::Popup::is_any_open(ctx),
        modal_open: ctx.memory(|m| m.top_modal_layer().is_some()),
        overlay_top: craft::ui::runtime::overlay::top(ctx),
        text_edit_focused: ctx.text_edit_focused(),
        space_activates: craft::ui::runtime::focus::focused_rec(ctx).is_some_and(|rec| !rec.stop.host && rec.stop.keys.activate.space()),
        focus_lock_filter: ctx.memory(|m| m.focus_lock_filter()).unwrap_or_default(),
    }
}

pub(crate) fn key_activated(ctx: &Context) -> bool {
    let key = pass_key_activate_key(ctx.viewport_id());
    ctx.data(|d| d.get_temp::<u64>(key)) == Some(ctx.cumulative_pass_nr())
}

pub(crate) fn clear_key_activated(ctx: &Context) {
    let key = pass_key_activate_key(ctx.viewport_id());
    ctx.data_mut(|d| d.remove_temp::<u64>(key));
}

pub(crate) fn accesskit_clicked(ctx: &Context, id: Id) -> bool {
    let pass = ctx.cumulative_pass_nr();
    let target = id.accesskit_id();
    let key = pass_access_clicks_key(ctx.viewport_id());
    ctx.data(|d| d.get_temp::<(u64, Vec<egui::accesskit::NodeId>)>(key))
        .is_some_and(|(at, targets)| at == pass && targets.contains(&target))
}

/// egui owns the focus order in its popups and modal layers. Record the traversal
/// before Craft handles input, then apply it after its focus pass.
#[derive(Default)]
struct HostNavigation {
    /// Physical keys currently held per viewport, tracked before Craft consumes
    /// events (such as Space on a menu item) so desktop auto-repeats arriving with
    /// `repeat: false` are recognized accurately even when egui never sees the press.
    keys_down: std::collections::HashMap<egui::ViewportId, std::collections::HashSet<egui::Key>>,
}

impl egui::plugin::Plugin for HostNavigation {
    fn debug_name(&self) -> &'static str {
        "AniCraft dialog navigation" // i18n-exempt: internal plugin name
    }

    fn input_hook(&mut self, ctx: &Context, raw: &mut egui::RawInput) {
        use egui::{Event, FocusDirection, Key};
        let viewport = raw.viewport_id;
        // egui runs `input_hook` before switching `ctx.viewport_id()` to `raw.viewport_id`, so
        // secondary viewports (floating panels) must read their own per-viewport snapshot recorded
        // in `EditorKeys::on_end_pass` rather than the parent viewport's live memory.
        let nav = if viewport == ctx.viewport_id() {
            snapshot_viewport_nav(ctx)
        } else {
            ctx.data(|d| d.get_temp::<ViewportNavState>(viewport_nav_key(viewport))).unwrap_or_default()
        };
        // A focused read-only selectable text stop registers under OwnerClass::Text so
        // Copy, Select All and caret keys stay with it. Drop typed Text events before
        // Craft runs so paired letter presses (Key + Text) are not withdrawn as typing
        // into the read-only text and still reach editor shortcuts.
        if nav.read_only_text {
            let mut focus_moved = false;
            raw.events.retain(|event| match event {
                Event::PointerButton { pressed: true, .. } | Event::Key { key: Key::Tab, pressed: true, .. } | Event::AccessKitActionRequest(_) => {
                    focus_moved = true;
                    true
                }
                Event::Text(_) if !focus_moved => false,
                _ => true,
            });
        }
        let down = self.keys_down.entry(viewport).or_default();
        let repeated: Vec<bool> = raw
            .events
            .iter()
            .map(|event| match event {
                Event::WindowFocused(false) => {
                    down.clear();
                    false
                }
                Event::Key { key, pressed: true, repeat, .. } => *repeat || !down.insert(*key),
                Event::Key { key, pressed: false, .. } => {
                    down.remove(key);
                    false
                }
                _ => false,
            })
            .collect();
        let popup = nav.popup_open;
        if let Some(top) = nav.overlay_top {
            // Craft's overlay (e.g. a field's edit context menu or a Craft menu/select) owns
            // arrows and Tab; never redirect them to an enclosing egui popup or modal.
            // While an egui popup is also open beneath it, Craft treats the pass as foreign
            // (`areas::popup_open`) and leaves plain Escape/Enter to egui: forward non-repeat
            // Escape to the overlay, drop repeated Space, and translate non-repeat Enter on a
            // Space-activatable Craft item to Space so Craft activates it without dismissing the
            // host popup behind it.
            if popup && !nav.text_edit_focused {
                let mut close_overlay = false;
                let mut idx = 0usize;
                raw.events.retain_mut(|event| {
                    let is_repeat = repeated[idx];
                    idx += 1;
                    let Event::Key { key, physical_key, pressed: true, modifiers, .. } = event else {
                        return true;
                    };
                    if modifiers.any() {
                        return true;
                    }
                    if *key == Key::Escape {
                        if !is_repeat {
                            close_overlay = true;
                        }
                        return false;
                    }
                    if *key == Key::Space && is_repeat {
                        return false;
                    }
                    if *key == Key::Enter {
                        if is_repeat {
                            return false;
                        }
                        if nav.space_activates {
                            *key = Key::Space;
                            *physical_key = Some(Key::Space);
                        }
                    }
                    true
                });
                if close_overlay {
                    ctx.data_mut(|d| d.insert_temp(close_overlay_key(viewport), top));
                }
            }
            return;
        }
        if !popup && !nav.modal_open {
            return;
        }
        // Inside an open egui popup, Craft leaves plain Enter to egui (`record.foreign`), where
        // egui's `key_pressed` would otherwise fire focused buttons/toggles on key auto-repeat,
        // and Craft itself sees Space with `repeat: false` on desktop. Drop repeated Enter/Space
        // presses tracked against physical key state before Craft and egui read them.
        let mut kept_repeated = repeated;
        if popup && !nav.text_edit_focused {
            let mut next_repeated = Vec::with_capacity(kept_repeated.len());
            let mut idx = 0usize;
            raw.events.retain(|event| {
                let is_repeat = kept_repeated[idx];
                idx += 1;
                let drop_repeat = matches!(
                    event,
                    Event::Key { key: Key::Enter | Key::Space, pressed: true, modifiers, .. } if is_repeat && !modifiers.any()
                );
                if !drop_repeat {
                    next_repeated.push(is_repeat);
                }
                !drop_repeat
            });
            kept_repeated = next_repeated;
        }
        // Record AccessKit Click targets and unmodified non-repeat Enter/Space before Craft
        // consumes them, so submenu rows in egui menus can distinguish keyboard/screen-reader
        // opens from hover.
        let mut access_clicks = Vec::new();
        let mut key_activate = false;
        for (event, is_repeat) in raw.events.iter().zip(kept_repeated.iter().copied()) {
            match event {
                Event::AccessKitActionRequest(req) if req.action == egui::accesskit::Action::Click => {
                    access_clicks.push(req.target_node);
                }
                Event::Key { key: Key::Enter | Key::Space, pressed: true, modifiers, .. } if !is_repeat && !modifiers.any() => {
                    key_activate = true;
                }
                _ => {}
            }
        }
        if !access_clicks.is_empty() || key_activate {
            ctx.data_mut(|d| {
                if !access_clicks.is_empty() {
                    d.insert_temp(raw_access_clicks_key(viewport), access_clicks);
                }
                if key_activate {
                    d.insert_temp(raw_key_activate_key(viewport), true);
                }
            });
        }
        // Pass all four plain arrows on for every open egui menu/popup, except while a text field
        // inside it has focus or the focused widget explicitly locks that arrow axis (menu bar, flyouts).
        let editing_text = nav.text_edit_focused;
        let filter = nav.focus_lock_filter;
        let vertical = popup && !editing_text && !filter.vertical_arrows;
        let horizontal = popup && !editing_text && !filter.horizontal_arrows;
        raw.events.retain(|event| {
            let Event::Key { key, pressed: true, modifiers, .. } = event else { return true };
            let direction = match key {
                Key::Tab if modifiers.shift_only() => FocusDirection::Previous,
                Key::Tab if !modifiers.any() => FocusDirection::Next,
                Key::ArrowDown if vertical && !modifiers.any() => FocusDirection::Down,
                Key::ArrowUp if vertical && !modifiers.any() => FocusDirection::Up,
                Key::ArrowRight if horizontal && !modifiers.any() => FocusDirection::Right,
                Key::ArrowLeft if horizontal && !modifiers.any() => FocusDirection::Left,
                _ => return true,
            };
            let tab = (*key == Key::Tab).then(|| event.clone());
            ctx.data_mut(|d| d.insert_temp(navigation_key(viewport), (direction, tab)));
            // A popup arrow moves focus. It must not also step a number on the way out.
            false
        });
    }
}

/// A host widget immediately before a composite field in a popup. Record this
/// only until the next pass, while this field holds keyboard focus.
pub fn preceding_stop(field: &egui::Response, previous: &egui::Response) {
    if craft::ui::runtime::focus::is_focused(&field.ctx, field.id) {
        let viewport = field.ctx.viewport_id();
        field.ctx.data_mut(|d| d.insert_temp(preceding_stop_key(viewport), (field.id, previous.id)));
    }
}

/// A dialog can own Escape even when its focused field handled the cancel
/// intent. Forward one press to the editor's normal cancellation path.
struct EditorKeys;

impl egui::plugin::Plugin for EditorKeys {
    fn debug_name(&self) -> &'static str {
        "AniCraft editor keys" // i18n-exempt: internal egui plugin debug name
    }
    fn on_begin_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let viewport = ctx.viewport_id();
        let pass = ctx.cumulative_pass_nr();
        // Craft's overlay list is the one of this window only while its pass runs, so the layer that takes the
        // keys is read here and stored with the rest of the window's state at the end of the pass.
        let top = craft::ui::runtime::overlay::top(ctx);
        let stop = craft::ui::runtime::focus::focused_rec(ctx).map(|rec| FocusedStop::of(&rec));
        ctx.data_mut(|d| d.insert_temp(pass_overlay_top_key(viewport), (top, stop)));
        use craft::ui::runtime::keys::{Intent, with_window_intents};
        type Traversal = (egui::FocusDirection, Option<egui::Event>);
        if let Some(clicks) = ctx.data_mut(|d| d.remove_temp::<Vec<egui::accesskit::NodeId>>(raw_access_clicks_key(viewport))) {
            ctx.data_mut(|d| d.insert_temp(pass_access_clicks_key(viewport), (pass, clicks)));
        }
        if ctx.data_mut(|d| d.remove_temp::<bool>(raw_key_activate_key(viewport))).unwrap_or(false) {
            ctx.data_mut(|d| d.insert_temp(pass_key_activate_key(viewport), pass));
        }
        let preceding = ctx.data_mut(|d| {
            let key = preceding_stop_key(viewport);
            let stop = d.get_temp::<(Id, Id)>(key);
            d.remove::<(Id, Id)>(key);
            stop
        });
        if let Some((direction, tab)) = ctx.data_mut(|d| d.remove_temp::<Traversal>(navigation_key(viewport))) {
            // Decide before egui walks the field and its editable part. A queued
            // Previous would move back to the field again on key release.
            if matches!(direction, egui::FocusDirection::Previous)
                && let Some((field, previous)) = preceding
                && craft::ui::runtime::focus::is_focused(ctx, field)
            {
                ctx.memory_mut(|m| m.request_focus(previous));
            } else {
                // Tool flyouts handle Tab by closing and traversing from the anchor.
                if let Some(tab) = tab {
                    ctx.input_mut(|input| input.events.push(tab));
                }
                ctx.memory_mut(|m| m.move_focus(direction));
            }
        }
        // A menu above the host owns the first Escape. Taking the window
        // intent here would pass it through to the artwork behind the menu.
        let close_overlay = ctx.data_mut(|d| {
            let key = close_overlay_key(viewport);
            let id = d.get_temp::<Id>(key);
            d.remove::<Id>(key);
            id
        });
        if let Some(top) = close_overlay {
            craft::ui::runtime::overlay::request_close(ctx, top, craft::ui::runtime::overlay::CloseReason::Escape);
            return;
        }
        if craft::ui::runtime::overlay::top(ctx).is_some() {
            return;
        }
        if with_window_intents(ctx, false, |queue| queue.take(Intent::Cancel)) || !craft::ui::runtime::keys::escape_places(ctx).is_empty() {
            ctx.input_mut(|input| {
                if !input.key_pressed(egui::Key::Escape) {
                    input.events.push(egui::Event::Key {
                        key: egui::Key::Escape,
                        physical_key: None,
                        modifiers: input.modifiers,
                        pressed: true,
                        repeat: false,
                    });
                }
            });
        }
    }

    fn on_end_pass(&mut self, ui: &mut egui::Ui) {
        let ctx = ui.ctx();
        let viewport = ctx.viewport_id();
        let mut nav = snapshot_viewport_nav(ctx);
        // A stop in a floating window has no record of its own left at the end of the pass: the one read
        // when the pass began stands while the focus is still on that stop.
        let mut stop = craft::ui::runtime::focus::focused_rec(ctx).map(|rec| FocusedStop::of(&rec));
        if let Some((top, began)) = ctx.data(|d| d.get_temp::<(Option<Id>, Option<FocusedStop>)>(pass_overlay_top_key(viewport))) {
            nav.overlay_top = top;
            let focused = ctx.memory(|m| m.focused());
            if stop.is_none()
                && let Some(began) = began
                && (focused == Some(began.root) || focused == Some(began.id))
            {
                nav.space_activates = !began.host && began.space;
                nav.read_only_text = began.read_only;
                stop = Some(began);
            }
        }
        ctx.data_mut(|d| d.insert_temp(viewport_nav_key(viewport), nav));
        // A composite Craft field (TextField / NumberField) registers both its outer component stop
        // (`rec.stop.id`) and its inner editable widget (`rec.stop.root`) as egui focus candidates.
        // Record the candidate before the outer stop so Shift+Tab inside an egui popup or modal
        // leaves the field cleanly instead of stepping onto `rec.stop.id` and bouncing back in.
        if let Some(stop) = stop
            && !stop.host
            && stop.id != stop.root
        {
            let prev_key = preceding_stop_key(viewport);
            let explicit = ctx.data(|d| d.get_temp::<(Id, Id)>(prev_key)).is_some_and(|(field, _)| field == stop.id);
            if !explicit {
                let previous = ctx.memory(|m| {
                    let candidates = m.focus_candidates();
                    let pos = candidates.iter().position(|c| c.id == stop.root || c.id == stop.id)?;
                    candidates[..pos]
                        .iter()
                        .rev()
                        .chain(candidates[pos + 1..].iter().rev())
                        .find(|c| c.id != stop.id && c.id != stop.root)
                        .map(|c| c.id)
                });
                if let Some(previous) = previous {
                    ctx.data_mut(|d| d.insert_temp(prev_key, (stop.id, previous)));
                }
            }
        }
    }
}

/// Whether Craft's focus is on the field: a form's one-shot `Input::focus_once` flag is spent only once it is.
pub fn holds_focus(r: &egui::Response) -> bool {
    craft::ui::runtime::focus::is_focused(&r.ctx, r.id)
}

/// Move both Craft and host focus when a form opens with a selected field.
pub fn focus(r: &egui::Response) {
    use craft::ui::runtime::focus::{FocusTarget, request};
    request(&r.ctx, FocusTarget::Id(r.id));
}

#[cfg(test)]
mod tests {
    use super::*;
    use craft::theme::{Appearance, Contrast, Mode, Size, TextSize};

    #[test]
    fn a_picker_arrow_navigates_once_and_does_not_also_edit_the_current_field() {
        use egui::plugin::Plugin;
        use egui::{Event, FocusDirection, Key, Modifiers};

        let ctx = Context::default();
        let popup = Id::unique("test_number_picker");
        ctx.data_mut(|d| d.insert_temp(Id::unique("anicraft_picker"), popup));
        egui::Popup::open_id(&ctx, popup);
        let press = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        for (key, direction) in [(Key::ArrowDown, FocusDirection::Down), (Key::ArrowUp, FocusDirection::Up)] {
            let modified = press(key, Modifiers::SHIFT);
            let mut input = egui::RawInput { events: vec![press(key, Modifiers::NONE), modified.clone()], ..Default::default() };
            HostNavigation::default().input_hook(&ctx, &mut input);
            assert_eq!(input.events, vec![modified]);
            let nav = ctx.data_mut(|d| d.remove_temp::<(FocusDirection, Option<Event>)>(navigation_key(egui::ViewportId::ROOT)));
            assert_eq!(nav, Some((direction, None)));
        }
    }

    #[test]
    fn open_egui_menus_forward_all_four_plain_arrows_unless_text_or_locked() {
        use egui::plugin::Plugin;
        use egui::{Event, FocusDirection, Key, Modifiers};

        let ctx = Context::default();
        let popup = Id::unique("test_context_menu");
        egui::Popup::open_id(&ctx, popup);
        let press = |key, modifiers| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };
        for (key, direction) in [
            (Key::ArrowDown, FocusDirection::Down),
            (Key::ArrowUp, FocusDirection::Up),
            (Key::ArrowRight, FocusDirection::Right),
            (Key::ArrowLeft, FocusDirection::Left),
        ] {
            let mut input = egui::RawInput { events: vec![press(key, Modifiers::NONE)], ..Default::default() };
            HostNavigation::default().input_hook(&ctx, &mut input);
            assert!(input.events.is_empty(), "plain {key:?} is routed for menu navigation");
            let nav = ctx.data_mut(|d| d.remove_temp::<(FocusDirection, Option<Event>)>(navigation_key(egui::ViewportId::ROOT)));
            assert_eq!(nav, Some((direction, None)));
        }
        // When a widget inside the popup holds a text edit focus, arrows stay with the field.
        let mut buf = String::from("abc");
        let mut edit_id = Id::NULL;
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let r = ui.text_edit_singleline(&mut buf);
            edit_id = r.id;
            r.request_focus();
        });
        out.textures_delta.clear();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
            let _ = ui.text_edit_singleline(&mut buf);
        });
        out.textures_delta.clear();
        assert!(ctx.text_edit_focused(), "text edit is focused");
        let ev = press(Key::ArrowLeft, Modifiers::NONE);
        let mut input = egui::RawInput { events: vec![ev.clone()], ..Default::default() };
        HostNavigation::default().input_hook(&ctx, &mut input);
        assert_eq!(input.events, vec![ev], "focused text edit keeps its arrow keys");
        assert!(ctx.data(|d| d.get_temp::<(FocusDirection, Option<Event>)>(navigation_key(egui::ViewportId::ROOT))).is_none());
        ctx.memory_mut(|m| m.surrender_focus(edit_id));
    }

    /// Selected text in a Craft field is highlighted as the editor's egui fields highlight it
    /// (theme::restyle: `text` on `accent_dim`), in every built-in palette, not in Craft's faded
    /// accent, so the theme file's "text on accent_dim" contrast check covers both kinds of field.
    #[test]
    fn craft_fields_highlight_selected_text_in_the_editor_selection_colours() {
        for (palette, _, _) in crate::theme::Palette::ALL {
            let t = *palette.tokens();
            let theme = library_theme(t).expect("the suite theme with the palette pinned");
            let mode = if t.dark { Mode::Dark } else { Mode::Light };
            let appearance =
                Appearance { mode, contrast: Contrast::Standard, size: Size::Compact, text_size: TextSize::default(), reduced_motion: false };
            let tokens = craft::theme::resolve(&theme, appearance, None).tokens;
            assert_eq!(tokens.color(C::StatusBadBorder), Rgba(t.error.to_srgba_unmultiplied()), "{palette:?}: the invalid field");
            assert_eq!(tokens.color(C::StatusBadSolid), Rgba(t.danger.to_srgba_unmultiplied()), "{palette:?}: the destructive fill");
            assert_eq!(tokens.color(C::StatusGoodFg), Rgba(t.ok.to_srgba_unmultiplied()), "{palette:?}: the success message");
            assert_eq!(tokens.color(C::StateTextSelection), Rgba(t.accent_dim.to_srgba_unmultiplied()), "{palette:?}: the selection fill");
            assert_eq!(tokens.color(C::StateTextSelectionInk), Rgba(t.text.to_srgba_unmultiplied()), "{palette:?}: the selected text");
        }
    }

    #[test]
    fn overlay_over_egui_popup_drops_repeated_space_presses() {
        use egui::plugin::Plugin;
        use egui::{Event, Key, Modifiers};

        let ctx = Context::default();
        let viewport = egui::ViewportId::from_hash_of("overlay_repeat_space_vp");
        let overlay_id = Id::unique("fake_edit_menu");
        ctx.data_mut(|d| {
            d.insert_temp(
                viewport_nav_key(viewport),
                ViewportNavState {
                    popup_open: true,
                    overlay_top: Some(overlay_id),
                    space_activates: true,
                    ..Default::default()
                },
            );
        });
        let press = |key| Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE };
        let release = |key| Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE };
        let mut plugin = HostNavigation::default();

        // First physical Space press passes through; repeated Space arriving with repeat: false while held is dropped.
        let mut first = egui::RawInput { viewport_id: viewport, events: vec![press(Key::Space)], ..Default::default() };
        plugin.input_hook(&ctx, &mut first);
        assert_eq!(first.events, vec![press(Key::Space)]);

        let mut held = egui::RawInput { viewport_id: viewport, events: vec![press(Key::Space)], ..Default::default() };
        plugin.input_hook(&ctx, &mut held);
        assert!(held.events.is_empty(), "held Space repeat must be dropped over a Craft overlay");

        let mut released = egui::RawInput { viewport_id: viewport, events: vec![release(Key::Space)], ..Default::default() };
        plugin.input_hook(&ctx, &mut released);
        let mut again = egui::RawInput { viewport_id: viewport, events: vec![press(Key::Space)], ..Default::default() };
        plugin.input_hook(&ctx, &mut again);
        assert_eq!(again.events, vec![press(Key::Space)], "fresh Space after release passes through");
    }

    #[test]
    fn secondary_viewport_popup_handles_edit_menu_escape_enter_and_shift_tab_without_root_popup() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let ctx = Context::default();
        ctx.enable_accesskit();
        ctx.set_embed_viewports(false);
        install(&ctx);
        crate::theme::apply(&ctx);

        let root_screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0));
        let float_screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 520.0));
        let float_vp = egui::ViewportId::from_hash_of("test_floating_colour_vp");
        let next_float_events: Rc<RefCell<Vec<egui::Event>>> = Rc::new(RefCell::new(Vec::new()));
        let last_tree: Rc<RefCell<Option<egui::accesskit::TreeUpdate>>> = Rc::new(RefCell::new(None));
        let float_state: Rc<RefCell<(bool, bool)>> = Rc::new(RefCell::new((false, false)));

        {
            let events_slot = next_float_events.clone();
            let tree_slot = last_tree.clone();
            let state_slot = float_state.clone();
            egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
                let events = std::mem::take(&mut *events_slot.borrow_mut());
                let mut raw = egui::RawInput {
                    viewport_id: viewport.ids.this,
                    screen_rect: Some(float_screen),
                    focused: true,
                    events,
                    ..Default::default()
                };
                raw.viewports.insert(
                    viewport.ids.this,
                    egui::ViewportInfo {
                        parent: Some(viewport.ids.parent),
                        inner_rect: Some(float_screen),
                        outer_rect: Some(float_screen),
                        focused: Some(true),
                        ..Default::default()
                    },
                );
                let mut out = ctx.run_ui(raw, |ui| {
                    (viewport.viewport_ui_cb)(ui);
                    *state_slot.borrow_mut() = (egui::Popup::is_any_open(ui.ctx()), overlay_open(ui.ctx()));
                });
                out.textures_delta.clear();
                *tree_slot.borrow_mut() = out.platform_output.accesskit_update;
            });
        }

        let mut colour = [0x11u8, 0x22, 0x33, 255];
        let pass = |colour: &mut [u8; 4], float_events: Vec<egui::Event>| {
            *next_float_events.borrow_mut() = float_events;
            before_input(&ctx, 1.0);
            let mut root_raw = egui::RawInput { screen_rect: Some(root_screen), ..Default::default() };
            root_raw.viewports.insert(
                float_vp,
                egui::ViewportInfo {
                    parent: Some(egui::ViewportId::ROOT),
                    inner_rect: Some(float_screen),
                    outer_rect: Some(float_screen),
                    focused: Some(true),
                    ..Default::default()
                },
            );
            let mut out = ctx.run_ui(root_raw, |ui| {
                // Root has no popup open at all.
                ui.ctx().show_viewport_immediate(float_vp, egui::ViewportBuilder::default(), |ui, _| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        use crate::a11y::Named as _;
                        let _ = crate::colour::button_alpha(ui, colour).named("Colour");
                    });
                });
            });
            out.textures_delta.clear();
            let (popup_open, craft_overlay) = *float_state.borrow();
            (last_tree.borrow().clone().expect("floating viewport a11y tree"), popup_open, craft_overlay)
        };

        // Each step is the pass that gets the events and one more to settle: a layer shown in one pass of a
        // floating window is the one that takes the keys from the next.
        let step = |colour: &mut [u8; 4], float_events: Vec<egui::Event>| {
            let _ = pass(colour, float_events);
            pass(colour, Vec::new())
        };

        let center_of = |tree: &egui::accesskit::TreeUpdate, role: Option<egui::accesskit::Role>, label: &str| {
            let b = tree
                .nodes
                .iter()
                .find(|(_, n)| !n.is_hidden() && n.label() == Some(label) && role.is_none_or(|r| n.role() == r))
                .and_then(|(_, n)| n.bounds())
                .unwrap_or_else(|| panic!("missing {label:?} ({role:?})"));
            egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32)
        };
        let btn = |pos, button, pressed| egui::Event::PointerButton { pos, button, pressed, modifiers: egui::Modifiers::NONE };
        let key_tap = |key, modifiers| {
            vec![
                egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers },
                egui::Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers },
            ]
        };

        // Open the Colour picker popup inside the floating viewport (ROOT has no popup).
        let _ = step(&mut colour, vec![]);
        let (tree, _, _) = step(&mut colour, vec![]);
        let swatch = center_of(&tree, None, "Colour");
        let _ = step(&mut colour, vec![egui::Event::PointerMoved(swatch), btn(swatch, egui::PointerButton::Primary, true)]);
        let _ = step(&mut colour, vec![btn(swatch, egui::PointerButton::Primary, false)]);
        let _ = step(&mut colour, vec![]);
        let (tree, popup_open, _) = step(&mut colour, vec![]);
        assert!(popup_open, "colour picker popup opened in floating viewport");
        assert!(!egui::Popup::is_any_open(&ctx), "ROOT has no popup open");

        // Right-click Hex colour in the floating popup to open EditMenu; Escape must close ONLY EditMenu.
        let hex_pt = center_of(&tree, None, "Hex colour");
        let _ = step(&mut colour, vec![egui::Event::PointerMoved(hex_pt), btn(hex_pt, egui::PointerButton::Primary, true)]);
        let _ = step(&mut colour, vec![btn(hex_pt, egui::PointerButton::Primary, false)]);
        let _ = step(&mut colour, vec![egui::Event::Text("ab".into())]);
        let (typed_tree, _, _) = step(&mut colour, vec![]);
        let hex_val = typed_tree
            .nodes
            .iter()
            .find(|(_, n)| !n.is_hidden() && n.label() == Some("Hex colour"))
            .and_then(|(_, n)| n.value())
            .unwrap_or("");
        assert!(hex_val.contains("ab"), "typing reached Hex colour in floating viewport (got {hex_val:?})");
        let _ = step(&mut colour, vec![egui::Event::PointerMoved(hex_pt), btn(hex_pt, egui::PointerButton::Secondary, true)]);
        let (_, p2, c2) = step(&mut colour, vec![btn(hex_pt, egui::PointerButton::Secondary, false)]);
        let (after_rc, popup_open, craft_overlay) = step(&mut colour, vec![]);
        let labels: Vec<_> = after_rc.nodes.iter().filter(|(_, n)| !n.is_hidden()).filter_map(|(_, n)| n.label().map(str::to_owned)).collect();
        assert!(
            popup_open && craft_overlay,
            "EditMenu opened over floating colour picker (p2={p2}, c2={c2}, popup_open={popup_open}, craft_overlay={craft_overlay}, hex_pt={hex_pt:?}, labels={labels:?})"
        );

        let _ = step(&mut colour, key_tap(egui::Key::Escape, egui::Modifiers::NONE));
        let (_, popup_open, craft_overlay) = step(&mut colour, vec![]);
        assert!(!craft_overlay, "first Escape closed EditMenu in floating viewport");
        assert!(popup_open, "first Escape kept floating colour picker popup open");

        // Re-open EditMenu and press ArrowDown + Enter: Enter activates EditMenu without closing the popup.
        let _ = step(&mut colour, vec![egui::Event::PointerMoved(hex_pt), btn(hex_pt, egui::PointerButton::Secondary, true)]);
        let _ = step(&mut colour, vec![btn(hex_pt, egui::PointerButton::Secondary, false)]);
        let (_, _, craft_overlay) = step(&mut colour, vec![]);
        assert!(craft_overlay, "EditMenu re-opened in floating viewport");
        let _ = step(&mut colour, key_tap(egui::Key::ArrowDown, egui::Modifiers::NONE));
        let _ = step(&mut colour, vec![]);
        let _ = step(&mut colour, key_tap(egui::Key::Enter, egui::Modifiers::NONE));
        let (tree, popup_open, craft_overlay) = step(&mut colour, vec![]);
        assert!(!craft_overlay, "Enter activated EditMenu item in floating viewport");
        assert!(popup_open, "activating EditMenu item kept floating colour picker open");

        // Focus the Alpha Number field (which has no manual preceding_stop) and press Shift+Tab:
        // focus must leave the composite Number field onto the Alpha slider instead of trapping.
        let alpha_num_pt = center_of(&tree, Some(egui::accesskit::Role::SpinButton), "Alpha");
        let (slider_id, _) = tree
            .nodes
            .iter()
            .find(|(_, n)| !n.is_hidden() && n.role() == egui::accesskit::Role::Slider && n.label() == Some("Alpha"))
            .expect("Alpha slider in floating colour picker");
        let slider_id = *slider_id;
        let _ = step(&mut colour, vec![egui::Event::PointerMoved(alpha_num_pt), btn(alpha_num_pt, egui::PointerButton::Primary, true)]);
        let _ = step(&mut colour, vec![btn(alpha_num_pt, egui::PointerButton::Primary, false)]);
        let (focused_num, _, _) = step(&mut colour, vec![]);
        assert_ne!(focused_num.focus, slider_id, "Alpha number field took focus");
        let _ = step(&mut colour, key_tap(egui::Key::Tab, egui::Modifiers::SHIFT));
        let (after_shift_tab, popup_open, _) = step(&mut colour, vec![]);
        assert!(popup_open, "Shift+Tab kept floating colour picker open");
        assert_eq!(after_shift_tab.focus, slider_id, "Shift+Tab left Alpha Number field onto Alpha Slider without trapping");
    }

    /// A letter pressed with a read-only text focused in a floating panel window reaches that window as a key, as it
    /// does in the main window, and is not taken as typing into the text.
    #[test]
    fn a_letter_key_reaches_a_floating_window_whose_read_only_text_has_the_focus() {
        use std::cell::RefCell;
        use std::rc::Rc;

        let ctx = Context::default();
        ctx.enable_accesskit();
        ctx.set_embed_viewports(false);
        install(&ctx);
        crate::theme::apply(&ctx);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(520.0, 320.0));
        let float_vp = egui::ViewportId::from_hash_of("test_floating_output_vp");
        let line = "trace: a line of output";
        let next_events: Rc<RefCell<Vec<egui::Event>>> = Rc::new(RefCell::new(Vec::new()));
        // What the floating window's pass saw: its tree, whether the text had the focus, its key presses and typed text.
        type Seen = (Option<egui::accesskit::TreeUpdate>, bool, Vec<egui::Key>, Vec<String>);
        let seen: Rc<RefCell<Seen>> = Rc::new(RefCell::new((None, false, Vec::new(), Vec::new())));
        {
            let next_events = next_events.clone();
            let seen = seen.clone();
            egui::Context::set_immediate_viewport_renderer(move |ctx, mut viewport| {
                let events = std::mem::take(&mut *next_events.borrow_mut());
                let mut raw = egui::RawInput { viewport_id: viewport.ids.this, screen_rect: Some(screen), focused: true, events, ..Default::default() };
                raw.viewports.insert(
                    viewport.ids.this,
                    egui::ViewportInfo {
                        parent: Some(viewport.ids.parent),
                        inner_rect: Some(screen),
                        outer_rect: Some(screen),
                        focused: Some(true),
                        ..Default::default()
                    },
                );
                let (mut focused, mut keys, mut typed) = (false, Vec::new(), Vec::new());
                let mut out = ctx.run_ui(raw, |ui| {
                    (viewport.viewport_ui_cb)(ui);
                    focused = read_only_text_focused(ui.ctx());
                    ui.input(|i| {
                        for event in &i.events {
                            match event {
                                egui::Event::Key { key, pressed: true, .. } => keys.push(*key),
                                egui::Event::Text(text) => typed.push(text.clone()),
                                _ => {}
                            }
                        }
                    });
                });
                out.textures_delta.clear();
                *seen.borrow_mut() = (out.platform_output.accesskit_update, focused, keys, typed);
            });
        }
        let pass = |float_events: Vec<egui::Event>| {
            *next_events.borrow_mut() = float_events;
            before_input(&ctx, 1.0);
            let mut root_raw = egui::RawInput { screen_rect: Some(screen), ..Default::default() };
            root_raw.viewports.insert(
                float_vp,
                egui::ViewportInfo {
                    parent: Some(egui::ViewportId::ROOT),
                    inner_rect: Some(screen),
                    outer_rect: Some(screen),
                    focused: Some(true),
                    ..Default::default()
                },
            );
            let mut out = ctx.run_ui(root_raw, |ui| {
                ui.ctx().show_viewport_immediate(float_vp, egui::ViewportBuilder::default(), |ui, _| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        let _ = selectable_caption(ui, crate::theme::Type::Label, line, TextTone::Normal, egui::TextWrapMode::Extend);
                    });
                });
            });
            out.textures_delta.clear();
            seen.borrow().clone()
        };

        let _ = pass(vec![]);
        let (tree, ..) = pass(vec![]);
        let bounds = tree
            .expect("floating viewport a11y tree")
            .nodes
            .iter()
            .find(|(_, n)| !n.is_hidden() && n.value() == Some(line))
            .and_then(|(_, n)| n.bounds())
            .expect("the output line");
        let at = egui::pos2(((bounds.x0 + bounds.x1) * 0.5) as f32, ((bounds.y0 + bounds.y1) * 0.5) as f32);
        let button = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: egui::Modifiers::NONE };
        let _ = pass(vec![egui::Event::PointerMoved(at), button(true)]);
        let _ = pass(vec![button(false)]);
        let (_, focused, ..) = pass(vec![]);
        assert!(focused, "the click put the focus on the read-only text");

        let (_, focused, keys, typed) = pass(vec![
            egui::Event::Key { key: egui::Key::B, physical_key: None, pressed: true, repeat: false, modifiers: egui::Modifiers::NONE },
            egui::Event::Text("b".into()),
        ]);
        assert!(focused, "the text keeps the focus");
        assert!(keys.contains(&egui::Key::B), "the letter reached the floating window as a key press");
        assert!(typed.is_empty(), "and not as typing into the read-only text: {typed:?}");
    }
}

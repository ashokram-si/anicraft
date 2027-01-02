//! The zoom edit-bar field (#43): an editable percentage with a separate presets arrow,
//! driven frame by frame like the retime tests.

use crate::app::App;
use egui::{Event, Modifiers, PointerButton, Pos2, Rect, vec2};

fn frame(ctx: &egui::Context, app: &mut App, events: Vec<Event>, modifiers: Modifiers) {
    sized_frame(ctx, app, vec2(1600.0, 940.0), events, modifiers);
}

fn sized_frame(ctx: &egui::Context, app: &mut App, size: egui::Vec2, events: Vec<Event>, modifiers: Modifiers) {
    let mut all = vec![Event::ModifiersChanged(modifiers)];
    all.extend(events);
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), events: all, ..Default::default() };
    ctx.run_ui(input, |ui| app.frame(ui)).textures_delta.clear();
}

fn settle(ctx: &egui::Context, app: &mut App) {
    for _ in 0..3 {
        frame(ctx, app, Vec::new(), Modifiers::NONE);
    }
}

fn button(pos: Pos2, pressed: bool, modifiers: Modifiers) -> Event {
    Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers }
}

fn click(ctx: &egui::Context, app: &mut App, at: Pos2, modifiers: Modifiers) {
    frame(ctx, app, vec![Event::PointerMoved(at)], modifiers);
    frame(ctx, app, vec![button(at, true, modifiers)], modifiers);
    frame(ctx, app, vec![button(at, false, modifiers)], modifiers);
    settle(ctx, app);
}

fn key(ctx: &egui::Context, app: &mut App, key: egui::Key, modifiers: Modifiers) {
    frame(ctx, app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }], modifiers);
    frame(ctx, app, vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers }], modifiers);
    settle(ctx, app);
}

fn type_text(ctx: &egui::Context, app: &mut App, s: &str) {
    frame(ctx, app, vec![Event::Text(s.to_owned())], Modifiers::NONE);
    settle(ctx, app);
}

fn select_all(ctx: &egui::Context, app: &mut App) {
    frame(ctx, app, vec![Event::Key { key: egui::Key::A, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::CTRL }], Modifiers::CTRL);
    frame(ctx, app, vec![Event::Key { key: egui::Key::A, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::CTRL }], Modifiers::CTRL);
    settle(ctx, app);
}

fn clear_field(ctx: &egui::Context, app: &mut App) {
    select_all(ctx, app);
    // Selection or not (Select All is ⌘A on macOS, so Ctrl+A selects nothing there), this
    // leaves the field empty: the seed is 3-4 digits, deleted on both sides of the cursor.
    for key in [egui::Key::Backspace, egui::Key::Delete] {
        for _ in 0..8 {
            frame(ctx, app, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }], Modifiers::NONE);
            frame(ctx, app, vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }], Modifiers::NONE);
        }
    }
    settle(ctx, app);
}

fn zoom_rects(ctx: &egui::Context) -> (Rect, Rect) {
    let field = ctx.data(|d| d.get_temp::<Rect>(egui::Id::unique("zoom_field"))).expect("the zoom field drew");
    let arrow = ctx.data(|d| d.get_temp::<Rect>(egui::Id::unique("zoom_arrow"))).expect("the zoom arrow drew");
    (field, arrow)
}

#[test]
fn zoom_field_types_a_value_and_rejects_garbage() {
    let ctx = egui::Context::default();
    let session = anicraft_engine::Session::new(anicraft_engine::doc::sample::demo());
    let mut app = App::with_context(&ctx, session, Some(std::path::PathBuf::from("unused.png")));
    app.view.fit = false;
    app.view.zoom = 1.0;
    settle(&ctx, &mut app);
    app.view.fit = false;
    app.view.zoom = 1.0;
    settle(&ctx, &mut app);

    // Clicking the text focuses it without changing the zoom (no presets menu from the text).
    let (field, arrow) = zoom_rects(&ctx);
    let before = app.view.zoom;
    click(&ctx, &mut app, field.center(), Modifiers::NONE);
    assert!((app.view.zoom - before).abs() < 1e-6, "focusing the field leaves zoom alone");
    // Clicking the arrow alone does not change the zoom either (it only opens the presets).
    click(&ctx, &mut app, arrow.center(), Modifiers::NONE);
    assert!((app.view.zoom - before).abs() < 1e-6, "the presets arrow alone zooms nothing");
    key(&ctx, &mut app, egui::Key::Escape, Modifiers::NONE);

    // Type a custom value and press Enter: the stage zooms there.
    let (field, _) = zoom_rects(&ctx);
    click(&ctx, &mut app, field.center(), Modifiers::NONE);
    clear_field(&ctx, &mut app);
    type_text(&ctx, &mut app, "150");
    key(&ctx, &mut app, egui::Key::Enter, Modifiers::NONE);
    assert!((app.view.zoom - 1.5).abs() < 0.01, "typed 150% zooms to 1.5, got {}", app.view.zoom);

    // Garbage reverts to the current zoom without changing anything.
    let (field, _) = zoom_rects(&ctx);
    click(&ctx, &mut app, field.center(), Modifiers::NONE);
    clear_field(&ctx, &mut app);
    type_text(&ctx, &mut app, "abc");
    key(&ctx, &mut app, egui::Key::Enter, Modifiers::NONE);
    assert!((app.view.zoom - 1.5).abs() < 0.01, "invalid text keeps zoom at 1.5, got {}", app.view.zoom);
}

#[test]
fn stage_zoom_measures_device_pixels_at_non_unit_display_scale() {
    let ctx = egui::Context::default();
    let session = anicraft_engine::Session::new(anicraft_engine::doc::sample::demo());
    let mut app = App::with_context(&ctx, session, Some(std::path::PathBuf::from("unused.png")));
    settle(&ctx, &mut app);
    app.view.fit = false;
    ctx.set_pixels_per_point(1.6);
    settle(&ctx, &mut app);
    let scale = ctx.pixels_per_point();
    assert!((scale - 1.0).abs() > 0.1, "simulate a scaled display");

    key(&ctx, &mut app, egui::Key::Num1, Modifiers::COMMAND);
    assert!((app.view.zoom * scale - 1.0).abs() < 0.01, "100% maps one stage pixel to one device pixel");

    let centre_px = |app: &App| (app.stage_cache.canvas.center().to_vec2() + app.view.pan) * ctx.pixels_per_point();
    let previous_centre = centre_px(&app);
    ctx.set_pixels_per_point(2.0);
    // The same window in device pixels takes fewer points on the new display.
    for _ in 0..3 {
        sized_frame(&ctx, &mut app, vec2(1280.0, 752.0), Vec::new(), Modifiers::NONE);
    }
    let scale = ctx.pixels_per_point();
    assert!((scale - 2.0).abs() < 0.01, "simulate changing to another display scale");
    assert!((app.view.zoom * scale - 1.0).abs() < 0.01, "a chosen 100% remains 100% after the display scale changes");
    let current_centre = centre_px(&app);
    assert!((current_centre - previous_centre).length() < 1.0, "the stage centre is stable in device pixels: {previous_centre:?} → {current_centre:?}");

    settle(&ctx, &mut app);
    let (field, _) = zoom_rects(&ctx);
    click(&ctx, &mut app, field.center(), Modifiers::NONE);
    clear_field(&ctx, &mut app);
    type_text(&ctx, &mut app, "200");
    key(&ctx, &mut app, egui::Key::Enter, Modifiers::NONE);
    assert!((app.view.zoom * scale - 2.0).abs() < 0.01, "typed 200% maps one stage pixel to two device pixels");
}

#[test]
fn fit_in_window_shows_the_whole_large_stage_below_the_manual_zoom_limit() {
    let ctx = egui::Context::default();
    let mut doc = anicraft_engine::doc::Document::default();
    doc.stage.width = 16000;
    doc.stage.height = 100;
    let session = anicraft_engine::Session::new(doc);
    let mut app = App::with_context(&ctx, session, Some(std::path::PathBuf::from("unused.png")));
    ctx.set_pixels_per_point(0.8);
    let size = vec2(800.0, 800.0);
    for _ in 0..3 {
        sized_frame(&ctx, &mut app, size, Vec::new(), Modifiers::NONE);
    }
    let scale = ctx.pixels_per_point();
    let stage = app.s.doc.stage.width as f32;
    let canvas = app.stage_cache.canvas.width();
    assert!((scale - 0.8).abs() < 0.01 && canvas * scale < stage * 0.05, "this canvas needs less than 5%: {canvas} pt, stage {stage} px, scale {scale}");
    let width = stage * app.view.zoom;
    assert!(width <= canvas && width > canvas * 0.5, "stage width {width} fits the canvas {canvas}");

    let fitted = app.view.zoom;
    let modifiers = Modifiers::COMMAND;
    for pressed in [true, false] {
        let event = Event::Key { key: egui::Key::Minus, physical_key: None, pressed, repeat: false, modifiers };
        sized_frame(&ctx, &mut app, size, vec![event], modifiers);
    }
    assert_eq!(app.view.zoom, fitted, "Zoom Out from Fit does not jump up to the manual minimum");

    let (field, _) = zoom_rects(&ctx);
    let stage_center = app.stage_cache.canvas.center();
    for (at, editing) in [(field.center(), true), (stage_center, false)] {
        for event in [Event::PointerMoved(at), button(at, true, Modifiers::NONE), button(at, false, Modifiers::NONE)] {
            sized_frame(&ctx, &mut app, size, vec![event], Modifiers::NONE);
        }
        sized_frame(&ctx, &mut app, size, Vec::new(), Modifiers::NONE);
        assert_eq!(app.zoom_text.is_some(), editing, "the field receives and then loses focus");
        assert_eq!(app.view.zoom, fitted, "leaving the unedited field keeps the fitted zoom");
    }

    for event in [Event::PointerMoved(field.center()), button(field.center(), true, Modifiers::NONE), button(field.center(), false, Modifiers::NONE)] {
        sized_frame(&ctx, &mut app, size, vec![event], Modifiers::NONE);
    }
    assert!(app.zoom_text.as_ref().is_some_and(|draft| !draft.edited), "the field is focused and still untouched");
    for pressed in [true, false] {
        let event = Event::Key { key: egui::Key::Enter, physical_key: None, pressed, repeat: false, modifiers: Modifiers::NONE };
        sized_frame(&ctx, &mut app, size, vec![event], Modifiers::NONE);
    }
    assert!(app.zoom_text.is_none(), "Enter submits the field");
    assert!(!app.view.fit, "Enter changes fit to manual zoom");
    assert!((app.view.zoom * scale - 0.05).abs() < 1e-6, "the submitted value uses the manual 5% minimum");
}

#[test]
fn view_centre_inverts_the_actual_zoom_below_a_thousandth() {
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some(std::path::PathBuf::from("unused.png")));
    app.view.zoom = 0.000625;
    app.view.pan = vec2(10.0, -8.0);
    let stage_center = vec2(app.s.doc.stage.width as f32, app.s.doc.stage.height as f32) * 0.5;
    let offset_points = (stage_center - app.view_center_stage()) * app.view.zoom;
    assert!((offset_points - app.view.pan).length() < 0.01, "expected pan {:?}, got {offset_points:?}", app.view.pan);
}

#[test]
fn clicking_the_zoom_field_selects_the_old_number() {
    let ctx = egui::Context::default();
    let session = anicraft_engine::Session::new(anicraft_engine::doc::sample::demo());
    let mut app = App::with_context(&ctx, session, Some(std::path::PathBuf::from("unused.png")));
    app.view.fit = false;
    app.view.zoom = 1.0;
    settle(&ctx, &mut app);
    app.view.fit = false;
    app.view.zoom = 1.0;
    settle(&ctx, &mut app);
    // Click the field and type without clearing it first: the old number is selected
    // (#1094), so the typed value replaces it instead of adding to it.
    let (field, _) = zoom_rects(&ctx);
    click(&ctx, &mut app, field.center(), Modifiers::NONE);
    type_text(&ctx, &mut app, "150");
    key(&ctx, &mut app, egui::Key::Enter, Modifiers::NONE);
    assert!((app.view.zoom - 1.5).abs() < 0.01, "typed 150% over the selected 100% zooms to 1.5, got {}", app.view.zoom);
}

#[test]
fn presets_cancel_or_step_from_the_manual_scale_without_starting_playback() {
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
    settle(&ctx, &mut app);
    app.view.fit = false;
    app.view.zoom = 1.0;
    settle(&ctx, &mut app);
    let before = (app.s.history_len(), app.view.zoom);
    let (field, arrow) = zoom_rects(&ctx);
    assert!(field.right() <= arrow.left(), "typing and choosing a preset have separate targets");
    click(&ctx, &mut app, arrow.center(), Modifiers::NONE);
    key(&ctx, &mut app, egui::Key::ArrowDown, Modifiers::NONE);
    key(&ctx, &mut app, egui::Key::Escape, Modifiers::NONE);
    assert_eq!(app.view.zoom, before.1, "leaving a highlighted preset does not apply it");
    // Escape returns focus to the opener. Reopen by keyboard to step from the checked row.
    key(&ctx, &mut app, egui::Key::Enter, Modifiers::NONE);
    assert!(!app.playing, "Enter reopens the menu without reaching Play");
    key(&ctx, &mut app, egui::Key::ArrowDown, Modifiers::NONE);
    assert_eq!(app.view.zoom, before.1, "moving the highlight keeps the manual zoom");
    key(&ctx, &mut app, egui::Key::Enter, Modifiers::NONE);
    assert_eq!(app.view.zoom, 2.0, "Down moves from 100% to 200%");
    assert!(!app.playing, "the menu owns Enter");
    assert!(!app.view.fit && app.zoom_text.is_none());
    assert_eq!(app.s.history_len(), before.0, "view controls leave document history alone");
}

#[test]
fn tab_commits_a_typed_percentage_once_and_a_nonfinite_draft_cannot_move_the_stage() {
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
    settle(&ctx, &mut app);
    for (draft, expected) in [("132.5%", 1.325), ("NaN", 1.325)] {
        let (field, _) = zoom_rects(&ctx);
        click(&ctx, &mut app, field.center(), Modifiers::NONE);
        clear_field(&ctx, &mut app);
        let old = app.view.zoom;
        type_text(&ctx, &mut app, draft);
        assert_eq!(old, app.view.zoom, "drafting leaves the canvas in place");
        key(&ctx, &mut app, egui::Key::Tab, Modifiers::NONE);
        assert!(app.zoom_text.is_none(), "Tab leaves the editing stop");
        assert!((app.view.zoom - expected).abs() < 1e-6, "valid decimal with percent sign or unchanged prior zoom");
    }
}

#[test]
fn opening_zoom_context_menu_keeps_draft_without_committing() {
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
    settle(&ctx, &mut app);
    app.view.fit = false;
    app.view.zoom = 1.0;
    settle(&ctx, &mut app);

    let (field, _) = zoom_rects(&ctx);
    click(&ctx, &mut app, field.center(), Modifiers::NONE);
    type_text(&ctx, &mut app, "150");
    assert_eq!(app.view.zoom, 1.0, "typing alone leaves zoom unchanged");
    assert_eq!(app.zoom_text.as_ref().map(|d| d.text.as_str()), Some("150"));

    // Right-click opens the Craft field edit context menu; the draft stays open and zoom does not commit.
    let at = field.center();
    let right = |pressed| Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    frame(&ctx, &mut app, vec![Event::PointerMoved(at)], Modifiers::NONE);
    frame(&ctx, &mut app, vec![right(true)], Modifiers::NONE);
    frame(&ctx, &mut app, vec![right(false)], Modifiers::NONE);
    settle(&ctx, &mut app);
    assert!(crate::interface::overlay_open(&ctx), "zoom field context menu opened");
    assert_eq!(app.view.zoom, 1.0, "opening context menu did not commit 150%");
    assert_eq!(app.zoom_text.as_ref().map(|d| d.text.as_str()), Some("150"), "zoom draft kept while context menu is open");

    // Closing the context menu with Escape leaves the draft intact; Enter then commits 150%.
    key(&ctx, &mut app, egui::Key::Escape, Modifiers::NONE);
    assert!(!crate::interface::overlay_open(&ctx), "Escape closed context menu");
    assert_eq!(app.view.zoom, 1.0);
    assert_eq!(app.zoom_text.as_ref().map(|d| d.text.as_str()), Some("150"));
    key(&ctx, &mut app, egui::Key::Enter, Modifiers::NONE);
    assert!((app.view.zoom - 1.5).abs() < 0.01, "Enter committed 150%, got {}", app.view.zoom);
}

#[test]
fn escape_cancels_zoom_draft_and_edit_menu_actions_keep_focus_and_draft() {
    let ctx = egui::Context::default();
    ctx.enable_accesskit();
    let mut app = App::with_context(&ctx, anicraft_engine::Session::default(), Some("unused.png".into()));
    settle(&ctx, &mut app);
    app.view.fit = false;
    app.view.zoom = 1.0;
    settle(&ctx, &mut app);

    // 1. Typing "150" and pressing Escape cancels without zooming.
    let (field, _) = zoom_rects(&ctx);
    click(&ctx, &mut app, field.center(), Modifiers::NONE);
    type_text(&ctx, &mut app, "150");
    assert_eq!(app.zoom_text.as_ref().map(|d| d.text.as_str()), Some("150"));
    key(&ctx, &mut app, egui::Key::Escape, Modifiers::NONE);
    assert!(app.zoom_text.is_none(), "Escape ended zoom edit");
    assert!((app.view.zoom - 1.0).abs() < 1e-6, "Escape cancelled typed 150%, got {}", app.view.zoom);

    // 2. Right-clicking and choosing Copy / Cut keeps the zoom draft focused without prematurely committing.
    let (field, _) = zoom_rects(&ctx);
    click(&ctx, &mut app, field.center(), Modifiers::NONE);
    type_text(&ctx, &mut app, "150");
    let at = field.center();
    let right = |pressed| Event::PointerButton { pos: at, button: PointerButton::Secondary, pressed, modifiers: Modifiers::NONE };
    frame(&ctx, &mut app, vec![Event::PointerMoved(at)], Modifiers::NONE);
    frame(&ctx, &mut app, vec![right(true)], Modifiers::NONE);
    frame(&ctx, &mut app, vec![right(false)], Modifiers::NONE);
    settle(&ctx, &mut app);
    assert!(crate::interface::overlay_open(&ctx), "zoom EditMenu opened");
    let mut copy_pt = None;
    let out = ctx.run_ui(egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 940.0))), ..Default::default() }, |ui| app.frame(ui));
    if let Some(tree) = out.platform_output.accesskit_update {
        copy_pt = tree
            .nodes
            .into_iter()
            .find(|(_, n)| !n.is_hidden() && n.label() == Some("Copy"))
            .and_then(|(_, n)| n.bounds())
            .map(|b| egui::pos2(((b.x0 + b.x1) * 0.5) as f32, ((b.y0 + b.y1) * 0.5) as f32));
    }
    let copy_pt = copy_pt.expect("Copy in zoom EditMenu");
    click(&ctx, &mut app, copy_pt, Modifiers::NONE);
    assert!(!crate::interface::overlay_open(&ctx), "Copy closed EditMenu");
    assert_eq!(app.zoom_text.as_ref().map(|d| d.text.as_str()), Some("150"), "Copy kept zoom draft alive");
    assert!((app.view.zoom - 1.0).abs() < 1e-6, "Copy did not commit zoom");
    type_text(&ctx, &mut app, "200");
    key(&ctx, &mut app, egui::Key::Enter, Modifiers::NONE);
    assert!((app.view.zoom - 2.0).abs() < 0.01, "typing after Copy replaced selected draft and committed 200%, got {}", app.view.zoom);
}

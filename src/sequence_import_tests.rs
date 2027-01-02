// File › Import › Import Image Sequence and Import to Stage on numbered pictures:
// Searching -> Ask -> Reading through the window, menu closing before the OS picker opens,
// and immediate repaint / first-frame window display.

use crate::app::App;
use crate::sequence_import::{self, Answer};
use egui::accesskit::{Action, ActionRequest, TreeId};
use egui::{Event, Key, Modifiers, Pos2, Rect, vec2};
use serde_json::json;
use std::path::{Path, PathBuf};

struct TempDir(PathBuf);
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn temp_dir(tag: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("anicraft-seq-ui-{tag}-{}-{}", std::process::id(), anicraft_engine::vfs::random_suffix()));
    std::fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

/// Writes a small PNG of width `w` × 2 so tests can tell which pictures landed.
fn png(dir: &Path, name: &str, w: u32) -> PathBuf {
    let b = anicraft_engine::doc::Bitmap::from_rgba(anicraft_engine::doc::BitmapId(1), "p", w, 2, vec![128; (w * 2 * 4) as usize]).unwrap();
    let path = dir.join(name);
    std::fs::write(&path, b.png.as_slice()).unwrap();
    path
}

fn new_app() -> (egui::Context, App) {
    let ctx = egui::Context::default();
    let mut app = App::with_context(&ctx, anicraft_engine::Session::new(anicraft_engine::doc::sample::demo()), Some(PathBuf::from("unused.png")));
    frames(&ctx, &mut app, 3);
    (ctx, app)
}

fn frame_with(ctx: &egui::Context, app: &mut App, events: Vec<Event>) -> egui::FullOutput {
    let input = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1600.0, 940.0))), events, ..Default::default() };
    let mut out = ctx.run_ui(input, |ui| app.frame(ui));
    out.textures_delta.clear();
    out
}

fn frames(ctx: &egui::Context, app: &mut App, n: usize) {
    for _ in 0..n {
        let _ = frame_with(ctx, app, vec![]);
    }
}

fn until(ctx: &egui::Context, app: &mut App, done: impl Fn(&App) -> bool) -> bool {
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !done(app) && std::time::Instant::now() < end {
        frames(ctx, app, 1);
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    done(app)
}

/// Simulates choosing `path` in the native system file picker for `cmd`.
fn pick_via_dialog(ctx: &egui::Context, app: &mut App, cmd: &'static str, path: &Path) {
    let (tx, rx) = std::sync::mpsc::channel();
    app.file_dialog = Some((cmd, "path", rx));
    tx.send(Some(path.to_path_buf())).unwrap();
    app.poll_file_dialog(ctx);
}

fn active_layer_bitmap_widths(app: &App) -> Vec<u32> {
    let layer = app.s.active_layer().unwrap();
    layer
        .keyframes
        .iter()
        .filter_map(|k| {
            let el = k.elements.first()?;
            let anicraft_engine::doc::ElementKind::Shape(shape) = &el.kind else { return None };
            let Some(anicraft_engine::doc::Paint::Bitmap { bitmap, .. }) = shape.fill else { return None };
            app.s.doc.bitmaps.iter().find(|b| b.id == bitmap).map(|b| b.width)
        })
        .collect()
}

#[test]
fn import_to_stage_on_numbered_picture_asks_and_handles_all_four_answers() {
    let d = temp_dir("four-answers");
    for n in [1, 2, 3, 4] {
        png(&d.0, &format!("walk{n}.png"), n);
    }
    let picked = d.0.join("walk2.png");

    // 1. Import entire sequence (from Import to Stage): asks, changes nothing before answer, one undo step.
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    let bitmaps = app.s.doc.bitmaps.len();
    crate::start::open(&mut app);
    pick_via_dialog(&ctx, &mut app, "file.import", &picked);
    // Searching starts immediately, schedules a repaint right away, and shows on the first frame.
    assert!(sequence_import::is_searching(&app) && app.modal_open(), "searching window opens immediately");
    assert!(ctx.has_requested_repaint(), "start requests an immediate repaint");
    assert_eq!(app.s.timeline().layers.len(), layers, "nothing changes before the answer");
    assert_eq!(app.s.doc.bitmaps.len(), bitmaps);
    let out = frame_with(&ctx, &mut app, vec![]);
    assert!(ctx.memory(|m| m.area_rect(egui::Id::unique("sequence_import"))).is_some(), "window is shown on the first frame after the choice");
    assert!(out.viewport_output.values().any(|v| v.repaint_delay <= std::time::Duration::from_millis(60)), "first frame schedules repaint while searching");
    assert!(until(&ctx, &mut app, sequence_import::is_asking), "reaches Ask");
    assert_eq!(sequence_import::ask_counts(&app), Some((4, 3, true)));
    assert_eq!(app.s.timeline().layers.len(), layers, "still unchanged while asking");
    // Enter activates Import entire sequence when enabled.
    let _ = frame_with(&ctx, &mut app, vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert!(until(&ctx, &mut app, |a| a.sequence_import.is_none()), "finishes reading");
    assert_eq!(app.s.timeline().layers.len(), layers + 1);
    assert_eq!(active_layer_bitmap_widths(&app), [1, 2, 3, 4]);
    assert!(app.start.is_none(), "the document is shown, not the start screen");
    app.perform_here("edit.undo", json!({}));
    assert_eq!((app.s.timeline().layers.len(), app.s.doc.bitmaps.len()), (layers, bitmaps), "one undo step");

    // 2. Import from this image: starts at walk2.png (widths 2, 3, 4).
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    pick_via_dialog(&ctx, &mut app, "file.import", &picked);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    sequence_import::answer(&mut app, &ctx, Answer::FromPicked);
    assert!(sequence_import::is_reading(&app), "Reading starts immediately after answer");
    assert!(ctx.has_requested_repaint(), "answer requests an immediate repaint");
    assert!(until(&ctx, &mut app, |a| a.sequence_import.is_none()));
    assert_eq!(app.s.timeline().layers.len(), layers + 1);
    assert_eq!(active_layer_bitmap_widths(&app), [2, 3, 4]);
    app.perform_here("edit.undo", json!({}));
    assert_eq!(app.s.timeline().layers.len(), layers);

    // 3. Import only this image (from Import to Stage): uses original params (lands on active layer).
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    let active_layer = app.s.layer;
    let before_bitmaps = app.s.doc.bitmaps.len();
    pick_via_dialog(&ctx, &mut app, "file.import", &picked);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    sequence_import::answer(&mut app, &ctx, Answer::OnlyThis);
    assert!(app.sequence_import.is_none());
    assert_eq!(app.s.timeline().layers.len(), layers, "Import to Stage puts a single image on the active layer");
    assert_eq!(app.s.layer, active_layer);
    assert_eq!(app.s.doc.bitmaps.len(), before_bitmaps + 1);
    assert_eq!(app.s.doc.bitmaps.last().map(|b| b.width), Some(2));

    // Import only this image (from Import Image Sequence): runs file.import {path} (new layer).
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    pick_via_dialog(&ctx, &mut app, "file.import_image_sequence", &picked);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    sequence_import::answer(&mut app, &ctx, Answer::OnlyThis);
    assert!(app.sequence_import.is_none());
    assert_eq!(app.s.timeline().layers.len(), layers + 1, "sequence command OnlyThis uses plain file.import");
    assert_eq!(app.s.doc.bitmaps.last().map(|b| b.width), Some(2));

    // 4. Cancel (via Escape at Ask): nothing changes, start screen stays.
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    crate::start::open(&mut app);
    pick_via_dialog(&ctx, &mut app, "file.import", &picked);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    let _ = frame_with(&ctx, &mut app, vec![Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert!(app.sequence_import.is_none());
    assert_eq!(app.s.timeline().layers.len(), layers);
    assert!(!app.s.can_undo());
    assert!(app.start.is_some(), "nothing came in: the start screen stays");
}

#[test]
fn strict_checkbox_toggles_counts_and_controls_gapped_import() {
    let d = temp_dir("strict-toggle");
    for n in [1, 2, 5, 6, 7, 10, 11] {
        png(&d.0, &format!("shot{n}.png"), n);
    }
    let picked = d.0.join("shot6.png");
    let (ctx, mut app) = new_app();
    pick_via_dialog(&ctx, &mut app, "file.import_image_sequence", &picked);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    // Default ON: strict block [5, 6, 7] (entire=3, from=2).
    assert_eq!(sequence_import::ask_counts(&app), Some((3, 2, true)));
    // Turn off: whole run [1, 2, 5, 6, 7, 10, 11] (entire=7, from=4).
    sequence_import::set_strict(&mut app, false);
    assert_eq!(sequence_import::ask_counts(&app), Some((7, 4, false)));
    frames(&ctx, &mut app, 1);
    sequence_import::answer(&mut app, &ctx, Answer::Entire);
    assert!(until(&ctx, &mut app, |a| a.sequence_import.is_none()));
    assert_eq!(active_layer_bitmap_widths(&app), [1, 2, 5, 6, 7, 10, 11]);

    // A run with only gapped neighbours (10, 20, 30): strict has count 1 (disabled), unchecked has 3/2.
    let d2 = temp_dir("gapped-only");
    for n in [10, 20, 30] {
        png(&d2.0, &format!("g{n}.png"), n);
    }
    let picked2 = d2.0.join("g20.png");
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    pick_via_dialog(&ctx, &mut app, "file.import_image_sequence", &picked2);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    assert_eq!(sequence_import::ask_counts(&app), Some((1, 1, true)));
    // Enter does nothing while Entire is disabled (< 2 pictures).
    let _ = frame_with(&ctx, &mut app, vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    assert!(sequence_import::is_asking(&app), "Enter does not fire disabled Entire");
    sequence_import::set_strict(&mut app, false);
    assert_eq!(sequence_import::ask_counts(&app), Some((3, 2, false)));
    sequence_import::answer(&mut app, &ctx, Answer::FromPicked);
    assert!(until(&ctx, &mut app, |a| a.sequence_import.is_none()));
    assert_eq!(app.s.timeline().layers.len(), layers + 1);
    assert_eq!(active_layer_bitmap_widths(&app), [20, 30]);
}

#[test]
fn single_or_unnumbered_picture_from_import_to_stage_imports_directly() {
    let d = temp_dir("single-direct");
    let plain = png(&d.0, "hero.png", 6);
    let alone = png(&d.0, "alone1.png", 8);

    // Unnumbered picture: never opens the sequence window, imports immediately.
    let (ctx, mut app) = new_app();
    let bitmaps = app.s.doc.bitmaps.len();
    pick_via_dialog(&ctx, &mut app, "file.import", &plain);
    assert!(app.sequence_import.is_none());
    assert_eq!(app.s.doc.bitmaps.len(), bitmaps + 1);

    // Numbered picture with no neighbours from Import to Stage: searches, falls back silently to single import.
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    let bitmaps = app.s.doc.bitmaps.len();
    pick_via_dialog(&ctx, &mut app, "file.import", &alone);
    assert!(until(&ctx, &mut app, |a| a.sequence_import.is_none()));
    assert_eq!(app.s.timeline().layers.len(), layers, "single image stays on active layer");
    assert_eq!(app.s.doc.bitmaps.len(), bitmaps + 1);
    assert!(app.status.as_ref().is_some_and(|s| !s.error), "no error message for lone numbered image");

    // Same lone picture via Import Image Sequence: gives the engine's error.
    let (ctx, mut app) = new_app();
    let bitmaps = app.s.doc.bitmaps.len();
    pick_via_dialog(&ctx, &mut app, "file.import_image_sequence", &alone);
    assert!(until(&ctx, &mut app, |a| a.sequence_import.is_none()));
    assert_eq!(app.s.doc.bitmaps.len(), bitmaps);
    assert!(app.status.as_ref().is_some_and(|s| s.error && s.text.contains("only picture")));
}

#[test]
fn a_command_not_from_the_picker_is_never_asked() {
    let d = temp_dir("not-picker");
    for n in 1..=3 {
        png(&d.0, &format!("s{n}.png"), n);
    }
    let picked = d.0.join("s2.png").display().to_string();

    // Direct perform / perform_here of file.import runs immediately as a single image, never asks.
    let (_ctx, mut app) = new_app();
    let bitmaps = app.s.doc.bitmaps.len();
    let out = app.perform("file.import", json!({"path": picked}));
    assert!(out.is_some());
    assert!(app.sequence_import.is_none());
    assert_eq!(app.s.doc.bitmaps.len(), bitmaps + 1);

    // Direct perform_here of file.import_image_sequence runs synchronously without opening the Ask window.
    let (_ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    let out = app.perform_here("file.import_image_sequence", json!({"path": picked}));
    assert!(out.is_some());
    assert!(app.sequence_import.is_none());
    assert_eq!(app.s.timeline().layers.len(), layers + 1);
    assert_eq!(active_layer_bitmap_widths(&app), [1, 2, 3]);
}

#[test]
fn cancel_during_reading_and_tab_switch_while_asking_change_nothing() {
    let d = temp_dir("cancel-and-tab");
    for n in 1..=3 {
        png(&d.0, &format!("c{n}.png"), n);
    }
    let picked = d.0.join("c2.png");

    // Cancel during Searching (even after the search finishes): nothing changes.
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    pick_via_dialog(&ctx, &mut app, "file.import", &picked);
    assert!(sequence_import::is_searching(&app));
    sequence_import::cancel(&mut app);
    assert!(until(&ctx, &mut app, |a| a.sequence_import.is_none()));
    assert_eq!(app.s.timeline().layers.len(), layers);
    assert!(!app.s.can_undo());

    // Cancel during Reading (even after worker finishes reading): nothing changes.
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    pick_via_dialog(&ctx, &mut app, "file.import_image_sequence", &picked);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    sequence_import::answer(&mut app, &ctx, Answer::Entire);
    assert!(sequence_import::is_reading(&app));
    std::thread::sleep(std::time::Duration::from_millis(200));
    sequence_import::cancel(&mut app);
    frames(&ctx, &mut app, 2);
    assert!(app.sequence_import.is_none());
    assert_eq!(app.s.timeline().layers.len(), layers);
    assert!(!app.s.can_undo());

    // Switching to another document while Searching or Ask is open drops the import with a message.
    let (ctx, mut app) = new_app();
    pick_via_dialog(&ctx, &mut app, "file.import", &picked);
    assert!(sequence_import::is_searching(&app));
    app.perform("file.new", json!({}));
    frames(&ctx, &mut app, 1);
    assert!(app.sequence_import.is_none(), "import dropped on document switch while searching");
    assert!(app.status.as_ref().is_some_and(|s| s.error && s.text.contains("another document")));

    let (ctx, mut app) = new_app();
    pick_via_dialog(&ctx, &mut app, "file.import", &picked);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    app.perform("file.new", json!({}));
    frames(&ctx, &mut app, 1);
    assert!(app.sequence_import.is_none(), "import dropped on document switch while asking");
    assert!(app.status.as_ref().is_some_and(|s| s.error && s.text.contains("another document")));

    // Near the end of the timeline, Ask warns about the picture cap and imports up to the cap.
    let (ctx, mut app) = new_app();
    app.s.frame = anicraft_engine::MAX_FRAME - 1; // room for 2 pictures
    pick_via_dialog(&ctx, &mut app, "file.import_image_sequence", &picked);
    assert!(until(&ctx, &mut app, sequence_import::is_asking));
    frames(&ctx, &mut app, 1);
    sequence_import::answer(&mut app, &ctx, Answer::Entire);
    assert!(until(&ctx, &mut app, |a| a.sequence_import.is_none()));
    assert_eq!(active_layer_bitmap_widths(&app), [1, 2]);
}

#[test]
fn menu_is_closed_before_the_picker_request_is_taken() {
    let (ctx, mut app) = new_app();
    app.shot = None;
    app.prefs.native_dialogs = true;
    for cmd in ["file.import_image_sequence", "file.import"] {
        // Open the File menu popup so a menu is visibly painted on screen.
        let file_top = app.menu_keys.top_ids()[0];
        egui::Popup::open_id(&ctx, file_top.with("popup"));
        frames(&ctx, &mut app, 1);
        assert!(egui::Popup::is_any_open(&ctx), "File menu is open");

        // Invoking the command requests the picker, with the menu still painted in this frame.
        app.invoke(cmd);
        assert!(app.file_request.is_some());
        // Before a clean menu-free frame has painted, the picker must NOT open yet.
        assert!(app.take_ready_file_request(&ctx).is_none(), "{cmd}: closes open popup before taking picker");
        assert!(!egui::Popup::is_any_open(&ctx), "{cmd}: menu popup is now closed");

        // One clean frame renders without the menu.
        frames(&ctx, &mut app, 1);
        assert!(!egui::Popup::is_any_open(&ctx));

        // Now the picker request is ready to open.
        let taken = app.take_ready_file_request(&ctx);
        assert_eq!(taken.map(|r| r.0), Some(cmd));
        assert!(!egui::Popup::is_any_open(&ctx));
    }
}

#[test]
fn enter_answers_only_once_the_question_is_shown_and_not_from_the_check_box() {
    let d = temp_dir("enter");
    for n in 1..=3 {
        png(&d.0, &format!("e{n}.png"), n);
    }
    let press = |key| vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }];
    let (ctx, mut app) = new_app();
    pick_via_dialog(&ctx, &mut app, "file.import", &d.0.join("e2.png"));
    // The Enter that chose the file is still arriving while the folder is searched.
    let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while !sequence_import::is_asking(&app) && std::time::Instant::now() < end {
        let _ = frame_with(&ctx, &mut app, press(Key::Enter));
        assert!(!sequence_import::is_reading(&app), "nothing is answered before the question is on screen");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert!(sequence_import::is_asking(&app));
    // With the focus on the check box, Enter is the box's.
    ctx.enable_accesskit();
    let update = frame_with(&ctx, &mut app, vec![]).platform_output.accesskit_update.unwrap();
    let target_node = update.nodes.iter().find(|(_, n)| n.label() == Some("Only import sequentially numbered images")).unwrap().0;
    let focus = ActionRequest { action: Action::Focus, target_tree: TreeId::ROOT, target_node, data: None };
    let _ = frame_with(&ctx, &mut app, vec![Event::AccessKitActionRequest(focus)]);
    assert!(ctx.memory(|m| m.focused()).is_some(), "the check box takes the focus");
    let _ = frame_with(&ctx, &mut app, press(Key::Enter));
    assert!(sequence_import::is_asking(&app), "Enter on the check box imports nothing");
    // Elsewhere it imports the entire sequence.
    if let Some(id) = ctx.memory(|m| m.focused()) {
        ctx.memory_mut(|m| m.surrender_focus(id));
    }
    let _ = frame_with(&ctx, &mut app, press(Key::Enter));
    assert!(!sequence_import::is_asking(&app), "Enter imports the entire sequence");
}

fn tree(ctx: &egui::Context, app: &mut App) -> egui::accesskit::TreeUpdate {
    frame_with(ctx, app, vec![]).platform_output.accesskit_update.unwrap()
}

fn node(tree: &egui::accesskit::TreeUpdate, role: egui::accesskit::Role, name: &str) -> Option<egui::accesskit::NodeId> {
    tree.nodes.iter().find(|(_, n)| n.role() == role && n.label() == Some(name)).map(|(id, _)| *id)
}

fn request(action: Action, target_node: egui::accesskit::NodeId) -> Vec<Event> {
    vec![Event::AccessKitActionRequest(ActionRequest { action, target_tree: TreeId::ROOT, target_node, data: None })]
}

/// Each answer is a button named by its label, and Enter on a focused one gives that answer
/// instead of the default (the entire sequence).
#[test]
fn enter_on_a_focused_answer_button_gives_that_answer() {
    use egui::accesskit::Role;
    let d = temp_dir("focused-answer");
    for n in 1..=3 {
        png(&d.0, &format!("f{n}.png"), n);
    }
    let (ctx, mut app) = new_app();
    let layers = app.s.timeline().layers.len();
    pick_via_dialog(&ctx, &mut app, "file.import", &d.0.join("f2.png"));
    assert!(until(&ctx, &mut app, sequence_import::is_asking), "reaches Ask");
    ctx.enable_accesskit();
    frames(&ctx, &mut app, 2);
    let shown = tree(&ctx, &mut app);
    for name in ["Import entire sequence", "Import from this image", "Import only this image"] {
        assert!(node(&shown, Role::Button, name).is_some(), "{name} is a button");
    }
    let cancel = node(&shown, Role::Button, "Cancel").expect("Cancel is a button");
    let _ = frame_with(&ctx, &mut app, request(Action::Focus, cancel));
    let _ = frame_with(&ctx, &mut app, vec![Event::Key { key: Key::Enter, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
    frames(&ctx, &mut app, 2);
    assert!(app.sequence_import.is_none(), "Enter on Cancel closes the window");
    assert_eq!(app.s.timeline().layers.len(), layers, "and imports nothing");
    assert!(!app.s.can_undo());
}

/// While a thread searches or reads, the window names its busy mark or its bar, and pressing
/// Cancel asks the thread to stop, says so, and cannot be pressed again.
#[test]
fn a_running_phase_names_its_progress_and_cancel_stops_it() {
    use egui::accesskit::Role;
    for (reading, progress) in [(false, "Searching the folder for numbered pictures…"), (true, "Pictures read")] {
        let (ctx, mut app) = new_app();
        let control = sequence_import::hold(&mut app, reading);
        ctx.enable_accesskit();
        frames(&ctx, &mut app, 3);
        let shown = tree(&ctx, &mut app);
        assert!(node(&shown, Role::ProgressIndicator, progress).is_some(), "{progress} names the progress");
        let cancel = node(&shown, Role::Button, "Cancel").expect("Cancel is a button");
        assert!(!control.cancelled());
        let _ = frame_with(&ctx, &mut app, request(Action::Click, cancel));
        frames(&ctx, &mut app, 2);
        assert!(control.cancelled(), "Cancel asks the thread to stop ({progress})");
        let shown = tree(&ctx, &mut app);
        let stopping = shown.nodes.iter().any(|(_, n)| n.value() == Some("Stopping…") || n.label() == Some("Stopping…"));
        assert!(stopping, "the window says it is stopping ({progress})");
        let again = shown.nodes.iter().find(|(_, n)| n.role() == Role::Button && n.label() == Some("Cancel")).map(|(_, n)| n.is_disabled());
        assert_eq!(again, Some(true), "Cancel is off while stopping ({progress})");
    }
}

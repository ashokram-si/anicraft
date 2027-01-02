//! File › Publish Settings (Ctrl+Shift+F12) and File › Publish (Shift+F12), ADR 0060.
//!
//! Publish Settings is a window that stays open while you work: every format with a checkbox,
//! and for the one selected its output name (relative to the document's folder, `{name}` the
//! document's name, checked as you type) and the same options its File › Export command has.
//! Each change is `publish.settings_set`: saved in the document, one undo step. Presets (yours,
//! in Preferences) apply a whole profile at once.
//!
//! Publish runs the formats that are on, in order, on a worker thread (`engine::publish::
//! Publisher`, a session of its own), so the editor never waits. Its window shows each format's
//! progress and a Cancel button, then one report: what each wrote, skipped, left out or why it
//! failed. In a browser there are no threads: one format runs per frame, and the files come
//! back as downloads, as one ZIP when there are several.

use crate::interface::EditorUi as _;
use crate::a11y::Named;
use crate::app::App;
use crate::theme::{FORM_LABEL_DIALOG, T, TARGET, Type, form_note, form_row, text};
use anicraft_engine::doc::publish::{FrameRange, MAX_KEYFRAME_INTERVAL, MAX_VIDEO_KBITS, MIN_VIDEO_KBITS, NeedsFfmpeg, PixelFormat, PublishFormat, PublishProfile, VideoContainer, VideoProblem, VideoProfile, VideoSettings};
use anicraft_engine::publish::{self, Control, Outcome, Publisher, Report, Status};
use craft::ui::contract::{Props as _, Show as _};
use craft::ui::display::{Progress, Spinner};
use serde_json::{Value, json};
use std::sync::Arc;

/// The Publish Settings window and the publish running or last run (view state).
pub struct PublishState {
    pub open: bool,
    /// The format whose options show.
    pub selected: PublishFormat,
    /// The output being typed, before it is checked and kept.
    output_edit: Option<(PublishFormat, String)>,
    /// The preset last applied or saved, and the name in the Save field.
    preset: Option<String>,
    preset_name: String,
    /// Delete was clicked once: the second click deletes (a preset is gone for good).
    confirm_delete: bool,
    job: Option<Job>,
    /// The last publish's report, while its window is open.
    pub report: Option<Report>,
    /// `(active_tab_id, format, movie_frame_count)` last shown in Publish Settings, and whether an
    /// out-of-range frame or range was already written for that showing (so Undo is not
    /// immediately re-clamped and Redo history is never discarded, while shortening the movie again
    /// or switching documents clamps).
    shown: Option<(u64, PublishFormat, u32)>,
    clamped_shown: bool,
}

impl Default for PublishState {
    fn default() -> Self {
        PublishState {
            open: false,
            selected: PublishFormat::Html,
            output_edit: None,
            preset: None,
            preset_name: String::new(),
            confirm_delete: false,
            job: None,
            report: None,
            shown: None,
            clamped_shown: false,
        }
    }
}

impl PublishState {
    pub fn running(&self) -> bool {
        self.job.is_some()
    }

    pub(crate) fn forget_document(&mut self) {
        self.shown = None;
        self.clamped_shown = false;
    }
}

/// A message from the worker.
enum Msg {
    Started(PublishFormat),
    Done(Box<Outcome>),
    Finished,
}

/// Where the publish runs.
enum Runner {
    /// A worker thread (the desktop).
    Thread(std::sync::mpsc::Receiver<Msg>),
    /// Here, one format per frame (a browser, or when no thread could start).
    Here(Box<Publisher>),
}

/// A publish in progress.
struct Job {
    control: Arc<Control>,
    /// The formats it runs, and the file each writes first (for its row).
    formats: Vec<(PublishFormat, String)>,
    running: Option<PublishFormat>,
    done: Vec<Outcome>,
    runner: Runner,
    /// The document's name, for the browser's ZIP.
    name: String,
}

/// The format's name, in the interface language.
pub fn label(f: PublishFormat) -> &'static str {
    crate::i18n::t(match f {
        PublishFormat::Html => tr_noop!("HTML canvas"),
        PublishFormat::Gif => tr_noop!("Animated GIF"),
        PublishFormat::Apng => tr_noop!("Animated PNG"),
        PublishFormat::Webp => tr_noop!("Animated WebP"),
        PublishFormat::Video => tr_noop!("Video"),
        PublishFormat::Lottie => tr_noop!("Lottie"),
        PublishFormat::SpriteSheet => tr_noop!("Sprite sheet"),
        PublishFormat::PngSequence => tr_noop!("PNG sequence"),
        PublishFormat::Png => tr_noop!("PNG image"),
        PublishFormat::JpegSequence => tr_noop!("JPEG sequence"),
        PublishFormat::Jpeg => tr_noop!("JPEG image"),
        PublishFormat::Svg => tr_noop!("SVG image"),
        PublishFormat::Audio => tr_noop!("Audio"),
    })
}

/// What the format makes, for its options' heading.
fn about(f: PublishFormat) -> &'static str {
    crate::i18n::t(match f {
        PublishFormat::Html => tr_noop!("One web page that plays the movie, buttons and actions included."),
        PublishFormat::Gif => tr_noop!("An animated GIF, with exact frame timing."),
        PublishFormat::Apng => tr_noop!("An animated PNG: full colour and real transparency, for the web and chat apps."),
        PublishFormat::Webp => tr_noop!("An animated WebP, lossless: full colour and real transparency, smaller than PNG."),
        PublishFormat::Video => tr_noop!("MP4 video, or WebM made with your ffmpeg (ffmpeg.org)."),
        PublishFormat::Lottie => tr_noop!("A Lottie animation (JSON) for web and apps."),
        PublishFormat::SpriteSheet => tr_noop!("Frames in a grid on one PNG, with a JSON frame map beside it."),
        PublishFormat::PngSequence => tr_noop!("One PNG per frame, in a folder."),
        PublishFormat::Png => tr_noop!("One frame as a PNG image."),
        PublishFormat::JpegSequence => tr_noop!("One JPEG per frame, in a folder: smaller files, no transparency."),
        PublishFormat::Jpeg => tr_noop!("One frame as a JPEG image: a smaller file, no transparency."),
        PublishFormat::Svg => tr_noop!("One frame as an SVG drawing."),
        PublishFormat::Audio => tr_noop!("The movie's soundtrack as a WAV file."),
    })
}

/// File › Publish Settings (Ctrl+Shift+F12): opens the window.
pub fn open(app: &mut App) {
    app.publish.open = true;
}

/// File › Publish (Shift+F12), after any confirmation: starts publishing in the background.
pub fn start(app: &mut App, params: &Value) {
    begin(app, params, true);
}

/// Publishes the formats that are on, here and now, to the report (screenshots and tests).
pub fn publish_now(app: &mut App) {
    begin(app, &json!({"confirm": true}), false);
    if let Some(mut job) = app.publish.job.take() {
        if let Runner::Here(p) = &mut job.runner {
            while let Some(o) = p.step() {
                job.done.push(o.clone());
            }
        }
        finish(app, job);
    }
}

fn begin(app: &mut App, params: &Value, threaded: bool) {
    if app.publish.job.is_some() {
        app.status_err(tr!("Publishing is already running"));
        return;
    }
    let only = match publish::formats_param(params) {
        Ok(o) => o,
        Err(e) => return app.status_err(crate::i18n::t_dyn(&e.to_string()).into_owned()),
    };
    let steps = match publish::plan(&app.s.doc, app.s.path.as_deref(), only.as_deref()) {
        Ok(s) => s,
        Err(e) => {
            if app.s.path.is_none() && !crate::platform::WEB {
                // Untitled: files go beside the document, so it needs a folder first.
                app.status_err(tr!("Save the document first: Publish writes its files beside it."));
                app.invoke("file.save_as");
            } else {
                app.status_err(crate::i18n::t_dyn(&e).into_owned());
                app.publish.open = true;
            }
            return;
        }
    };
    if steps.is_empty() {
        app.status_err(tr!("No format is on in Publish Settings: turn one on first."));
        app.publish.open = true;
        return;
    }
    app.playing = false;
    let formats = steps.iter().map(|s| (s.format, s.outputs.first().and_then(|o| o.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())).collect();
    let control = Arc::new(Control::default());
    let (doc, path) = (app.s.doc.clone(), app.s.path.clone());
    let name = publish::base(path.as_deref()).map(|(_, n)| n).unwrap_or_default();
    let runner = threaded.then(|| spawn(doc.clone(), path.clone(), steps.clone(), control.clone())).flatten().unwrap_or_else(|| Runner::Here(Box::new(Publisher::new(doc, path, steps, control.clone()))));
    app.publish.report = None;
    app.publish.job = Some(Job { control, formats, running: None, done: Vec::new(), runner, name });
}

/// The worker thread, on the desktop; `None` where there are no threads (or none started).
fn spawn(doc: anicraft_engine::doc::Document, path: Option<std::path::PathBuf>, steps: Vec<publish::Step>, control: Arc<Control>) -> Option<Runner> {
    if crate::platform::WEB {
        return None;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("anicraft-publish".into())
        .spawn(move || {
            let mut job = Publisher::new(doc, path, steps, control);
            while let Some(f) = job.current() {
                let _ = tx.send(Msg::Started(f));
                let Some(out) = job.step().cloned() else { break };
                let _ = tx.send(Msg::Done(Box::new(out)));
            }
            let _ = tx.send(Msg::Finished);
        })
        .ok()?;
    Some(Runner::Thread(rx))
}

/// Moves a running publish along (every frame): takes the worker's news, or runs the next
/// format here; and when it is done, reports.
pub fn tick(app: &mut App, ctx: &egui::Context) {
    let Some(job) = app.publish.job.as_mut() else { return };
    let mut finished = false;
    match &mut job.runner {
        Runner::Thread(rx) => finished = drain_worker(rx, &mut job.running, &mut job.done),
        Runner::Here(p) => {
            // A frame shows which format runs before it runs (it holds this thread).
            match (job.running, p.current()) {
                (None, Some(f)) => job.running = Some(f),
                (Some(_), Some(_)) => {
                    if let Some(o) = p.step() {
                        job.done.push(o.clone());
                    }
                    job.running = None;
                }
                (_, None) => finished = true,
            }
        }
    }
    ctx.request_repaint_after(std::time::Duration::from_millis(50));
    if finished && let Some(job) = app.publish.job.take() {
        finish(app, job);
    }
}

/// Takes every message the worker has sent so far, in order: the format it started, the outcomes
/// it finished (kept, in `done`), and whether the job is over. The job is over when the worker
/// says so, or when it is gone (what it reported is the report).
fn drain_worker(rx: &std::sync::mpsc::Receiver<Msg>, running: &mut Option<PublishFormat>, done: &mut Vec<Outcome>) -> bool {
    loop {
        match rx.try_recv() {
            Ok(Msg::Started(f)) => *running = Some(f),
            Ok(Msg::Done(o)) => {
                *running = None;
                done.push(*o);
            }
            Ok(Msg::Finished) => return true,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => return true,
        }
    }
}

/// The final status line of a publish, and whether it is an error. An archive that could not be
/// made is always an error, and it comes first, so a failed download is never shown as success
/// (the counts follow it).
fn final_status(ok: usize, failed: usize, skipped: usize, cancelled: bool, files: usize, archive: Option<&str>) -> (String, bool) {
    let counts = if cancelled {
        trn!("Publish cancelled after {n} format", "Publish cancelled after {n} formats", ok)
    } else if failed > 0 {
        trn!("Published {n} format; {failed} failed. The report says why.", "Published {n} formats; {failed} failed. The report says why.", ok, failed = failed)
    } else if skipped > 0 {
        trn!("Published {n} format; {skipped} skipped (see the report)", "Published {n} formats; {skipped} skipped (see the report)", ok, skipped = skipped)
    } else {
        trn!("Published {n} format ({files} files)", "Published {n} formats ({files} files)", ok, files = files)
    };
    match archive {
        Some(e) => (format!("{} {counts}", tr!("Could not make the archive: {e}", e = e)), true),
        None => (counts, !cancelled && failed > 0),
    }
}

fn finish(app: &mut App, job: Job) {
    let report = Report { outcomes: job.done };
    let files = report.files();
    app.s.published.extend(files.iter().cloned());
    let mut archive = None;
    if crate::platform::WEB {
        // In a browser the files are in memory: they go to the downloads, in one ZIP when there
        // are several (ADR 0060).
        let (files, failed) = crate::platform::as_one_download(anicraft_engine::vfs::take_written(), Some(&job.name));
        crate::platform::deliver(files);
        archive = failed;
    }
    let (ok, failed, skipped) = (report.count(Status::Published), report.count(Status::Failed), report.count(Status::Skipped));
    let (text, is_error) = final_status(ok, failed, skipped, report.count(Status::Cancelled) > 0, files.len(), archive.as_deref());
    if is_error {
        app.status_err(text);
    } else {
        app.status_ok(text);
    }
    app.publish.report = Some(report);
}

/// Cancels the running publish: the format running stops at its next frame, the rest don't run.
pub fn cancel(app: &mut App) {
    if let Some(j) = &app.publish.job {
        j.control.cancel();
    }
}

pub fn show(app: &mut App, ctx: &egui::Context) {
    tick(app, ctx);
    settings_window(app, ctx);
    progress_window(app, ctx);
}

// ----- Publish Settings -------------------------------------------------------------------------

fn settings_window(app: &mut App, ctx: &egui::Context) {
    if !app.publish.open {
        app.publish.forget_document();
        return;
    }
    let mut open = true;
    let at = ctx.content_rect().center() - egui::vec2(330.0, 260.0);
    let shown = crate::windows::new(ctx, tr!("Publish Settings")).id(egui::Id::unique("publish_settings")).open(&mut open).default_pos(at).default_width(660.0).resizable(true).collapsible(false).show(ctx, |ui| settings(app, ui));
    crate::a11y::name_title_bar(&shown, tr!("Publish Settings"));
    if !open {
        app.publish.open = false;
        app.publish.output_edit = None;
        app.publish.forget_document();
    }
}

fn settings(app: &mut App, ui: &mut egui::Ui) {
    presets_row(app, ui);
    ui.rule();
    ui.horizontal_top(|ui| {
        // The formats, each with its switch; clicking a name shows its options.
        ui.vertical(|ui| {
            ui.set_width(190.0);
            ui.caption(text(Type::Heading, tr!("Formats")));
            for f in PublishFormat::ALL {
                let mut on = app.s.doc.publish.target(f).0;
                ui.horizontal(|ui| {
                    if crate::theme::checkbox(ui, &mut on, "").named(&tr!("Publish {format}", format = label(f))).changed() {
                        app.run("publish.settings_set", json!({"format": f.key(), "enabled": on}));
                        app.publish.selected = f;
                    }
                    let sel = app.publish.selected == f;
                    let (r, resp) = ui.allocate_exact_size(egui::vec2(140.0, TARGET - 4.0), egui::Sense::click());
                    if sel || resp.hovered() {
                        ui.painter().rect_filled(r, T.rc(), if sel { T.accent_dim } else { T.hover });
                    }
                    let font = crate::theme::font(Type::Body);
                    ui.painter().text(egui::pos2(r.left() + 8.0, r.center().y), egui::Align2::LEFT_CENTER, label(f), font, crate::theme::color(Type::Body));
                    crate::a11y::control(ui, &resp, egui::Role::Button, label(f), Some(sel));
                    if resp.on_hover_text(about(f)).clicked() {
                        app.publish.selected = f;
                        app.publish.output_edit = None;
                    }
                });
            }
        });
        ui.add_space(12.0);
        ui.vertical(|ui| {
            ui.set_min_height(360.0);
            options(app, ui, app.publish.selected);
        });
    });
    ui.rule();
    footer(app, ui);
}

/// The output name field, checked as you type and kept when it is one.
fn output_row(app: &mut App, ui: &mut egui::Ui, f: PublishFormat) {
    let saved = app.s.doc.publish.target(f).1.to_string();
    let mut value = match &app.publish.output_edit {
        Some((g, v)) if *g == f => v.clone(),
        _ => saved.clone(),
    };
    let base = publish::base(app.s.path.as_deref());
    let name = base.as_ref().map_or_else(|_| tr!("Untitled").to_string(), |(_, n)| n.clone());
    let checked = publish::resolve(f, &value, &name);
    let resp = form_row(ui, FORM_LABEL_DIALOG, tr!("Output"), |ui| {
        let edit = crate::interface::Input::new(&mut value).mono().desired_width(300.0).char_limit(anicraft_engine::doc::publish::MAX_OUTPUT_CHARS).hint_text(f.default_output());
        let r = ui.add(edit).named(&tr!("{format} output name", format = label(f)));
        if ui.action(tr!("Default")).on_hover_text(tr!("Use the format's usual name: {name}", name = f.default_output())).clicked() {
            value = f.default_output().to_string();
            app.publish.output_edit = None;
            app.run("publish.settings_set", json!({"format": f.key(), "output": value}));
        }
        r
    });
    if resp.changed() {
        app.publish.output_edit = Some((f, value.clone()));
    }
    // Kept when you leave the field (or press Enter) and it is a name Publish can use.
    if crate::interface::edit_ended(&resp) {
        if checked.is_ok() && value.trim() != saved {
            app.run("publish.settings_set", json!({"format": f.key(), "output": value.trim()}));
        }
        if checked.is_ok() {
            app.publish.output_edit = None;
        }
    }
    let (role, note, tone) = match (&checked, &base) {
        (Err(e), _) => (Type::Caption, crate::i18n::t_dyn(e).into_owned(), crate::interface::TextTone::Error),
        (Ok(rel), Ok((dir, _))) => (Type::Path, dir.join(rel).display().to_string(), crate::interface::TextTone::Muted),
        (Ok(rel), Err(_)) => (Type::Caption, tr!("{path}, beside the document once it is saved", path = rel.display().to_string()), crate::interface::TextTone::Faint),
    };
    crate::theme::selectable_note(ui, FORM_LABEL_DIALOG, role, note, tone);
}

/// A setting changed: kept in the document (drags coalesce into one undo step).
fn set(app: &mut App, f: PublishFormat, key: &str, v: Value, drag: bool) {
    let p = json!({"format": f.key(), key: v});
    if drag {
        crate::panels::live(app, tr_noop!("Publish Settings"), "publish.settings_set", p);
    } else {
        app.run("publish.settings_set", p);
    }
}

fn set_field(app: &mut App, resp: &egui::Response, f: PublishFormat, key: &str, v: Value) {
    let p = json!({"format": f.key(), key: v});
    crate::panels::transform_fields(app, &[resp], tr_noop!("Publish Settings"), |app| {
        app.run("publish.settings_set", p);
    });
}

fn check(app: &mut App, ui: &mut egui::Ui, f: PublishFormat, key: &str, mut on: bool, label: &str, tip: &str) {
    ui.horizontal(|ui| {
        ui.add_space(FORM_LABEL_DIALOG + ui.spacing().item_spacing.x);
        if crate::theme::checkbox(ui, &mut on, label).on_hover_text(tip).changed() {
            set(app, f, key, json!(on), false);
        }
    });
}

fn scale_row(app: &mut App, ui: &mut egui::Ui, f: PublishFormat, scale: f32) {
    let mut pct = (scale * 100.0).round();
    form_row(ui, FORM_LABEL_DIALOG, tr!("Scale"), |ui| {
        let r = ui.add(crate::interface::Number::new(&mut pct).range(1.0..=800.0).suffix(" %").speed(1.0).name(tr!("Scale")));
        set_field(app, &r, f, "scale", json!(pct / 100.0));
        let s = &app.s.doc.stage;
        ui.caption(text(Type::Data, format!("{} × {}", (s.width as f32 * pct / 100.0).ceil(), (s.height as f32 * pct / 100.0).ceil())));
    });
}

/// JPEG quality, 1 to 100: higher keeps more detail in a larger file.
fn quality_row(app: &mut App, ui: &mut egui::Ui, f: PublishFormat, quality: u8) {
    let mut q = quality;
    form_row(ui, FORM_LABEL_DIALOG, tr!("Quality"), |ui| {
        let r = ui.add(egui::DragValue::new(&mut q).range(1..=100).speed(0.5)).named(tr!("Quality")).on_hover_text(tr!("Higher keeps more detail in a larger file"));
        if r.changed() {
            set(app, f, "quality", json!(q), true);
        }
    });
}

/// How many times it plays: forever, or a count.
fn plays_row(app: &mut App, ui: &mut egui::Ui, f: PublishFormat, plays: u32) {
    let mut forever = plays == 0;
    form_row(ui, FORM_LABEL_DIALOG, tr!("Playback"), |ui| {
        if crate::theme::checkbox(ui, &mut forever, tr!("Loop forever")).on_hover_text(tr!("Off: it plays the number of times you set, then stops on the last frame")).changed() {
            set(app, f, "loop", json!(if forever { 0 } else { 1 }), false);
        }
        if !forever {
            let mut n = plays.max(1);
            ui.caption(text(Type::Label, tr!("Plays")));
            let r = ui.add(crate::interface::Number::new(&mut n).range(1..=anicraft_engine::doc::publish::MAX_PLAYS).speed(0.1).name(tr!("Plays")));
            set_field(app, &r, f, "loop", json!(n));
        }
    });
}

/// A setting that is the encoder's own choice until a number is set.
struct OptionalNumber<'a> {
    key: &'a str,
    label: &'a str,
    /// The checkbox for "the encoder's choice".
    unset: &'a str,
    tip: &'a str,
    value: Option<u32>,
    /// The number the field starts at when the checkbox is turned off.
    start: u32,
    range: std::ops::RangeInclusive<u32>,
    suffix: String,
}

/// A checkbox for the encoder's own choice, and the number beside it once it is off.
fn optional_number(app: &mut App, ui: &mut egui::Ui, f: PublishFormat, o: OptionalNumber<'_>) {
    form_row(ui, FORM_LABEL_DIALOG, o.label, |ui| {
        let mut auto = o.value.is_none();
        // Named with its row, so the rows' "Automatic" boxes differ for a screen reader.
        let name = tr!("{choice} ({row})", choice = o.unset, row = o.label);
        if crate::theme::checkbox(ui, &mut auto, o.unset).named(&name).on_hover_text(o.tip).changed() {
            set(app, f, o.key, if auto { Value::Null } else { json!(o.start) }, false);
        }
        if let Some(mut n) = o.value {
            // A value out of range (crf 60 after renaming a WebM to .mp4) stays as it is, for
            // the note below to report, instead of being changed without a word.
            let r = ui.add(crate::interface::Number::new(&mut n).range(o.range).suffix(o.suffix).speed(0.2)).named(o.label).on_hover_text(o.tip);
            set_field(app, &r, f, o.key, json!(n));
        }
    });
}

/// Video encoder settings (#752): quality, a bitrate limit, keyframes, the H.264 profile and
/// colour detail. Each is the encoder's own choice until set.
fn encoding_rows(app: &mut App, ui: &mut egui::Ui, f: PublishFormat, v: &VideoSettings) {
    let e = v.encoding;
    let name = anicraft_engine::publish::base(app.s.path.as_deref()).ok().map(|(_, n)| n);
    let container = VideoContainer::of_output(&v.output, name.as_deref());
    let kind = container.unwrap_or(VideoContainer::Mp4);
    let fps = app.s.doc.stage.fps;
    optional_number(app, ui, f, OptionalNumber { key: "crf", label: tr!("Quality"), unset: tr!("Automatic"), tip: tr!("Lower is better quality and a bigger file"), value: e.crf, start: kind.default_crf(), range: 0..=kind.max_crf(), suffix: String::new() });
    optional_number(app, ui, f, OptionalNumber { key: "max_bitrate", label: tr!("Bitrate limit"), unset: tr!("None"), tip: tr!("About the most the video may take each second, sound not counted: an MP4 can go above it for a moment, a WebM aims to stay under it, and hard content can go above it"), value: e.max_bitrate, start: 8_000, range: MIN_VIDEO_KBITS..=MAX_VIDEO_KBITS, suffix: format!(" {}", tr!("kbit/s")) });
    // Two seconds' worth of frames to start from.
    let start = ((fps * 2.0).round() as u32).clamp(1, MAX_KEYFRAME_INTERVAL);
    let tip = tr!("The most frames from one keyframe to the next. Video sites often ask for one every 2 to 5 seconds.");
    optional_number(app, ui, f, OptionalNumber { key: "keyframe_interval", label: tr!("Keyframe every"), unset: tr!("Automatic"), tip, value: e.keyframe_interval, start, range: 1..=MAX_KEYFRAME_INTERVAL, suffix: format!(" {}", tr!("frames")) });
    if let Some(k) = e.keyframe_interval
        && fps > 0.0
    {
        form_note(ui, FORM_LABEL_DIALOG, text(Type::Caption, tr!("At least one keyframe every {seconds} s", seconds = format!("{:.2}", k as f32 / fps))));
    }
    // MP4 only; shown on a WebM too while one is set, so it can be taken off.
    if container == Some(VideoContainer::Mp4) || e.h264_profile.is_some() {
        let name = |p: Option<VideoProfile>| p.map_or_else(|| tr!("Automatic").to_string(), profile_name);
        form_row(ui, FORM_LABEL_DIALOG, tr!("Profile"), |ui| {
            crate::interface::Picker::new("publish_video_profile")
                .selected_text(name(e.h264_profile))
                .show_ui(ui, |ui| {
                    for choice in std::iter::once(None).chain(VideoProfile::ALL.into_iter().map(Some)) {
                        if ui.choice(e.h264_profile == choice, name(choice)).clicked() {
                            set(app, f, "h264_profile", choice.map_or(Value::Null, |p| json!(p.key())), false);
                        }
                    }
                })
                .response
                .on_hover_text(tr!("Which players can decode an MP4"))
                .set_name(tr!("Profile"));
        });
    }
    let colour = colour_name;
    let current = e.pixel_format.unwrap_or_default();
    form_row(ui, FORM_LABEL_DIALOG, tr!("Colour detail"), |ui| {
        crate::interface::Picker::new("publish_video_pixel_format")
            .selected_text(colour(current))
            .show_ui(ui, |ui| {
                for pf in PixelFormat::ALL {
                    if ui.choice(current == pf, colour(pf)).clicked() {
                        // The default is kept as no setting, so files stay as they were.
                        set(app, f, "pixel_format", if pf == PixelFormat::default() { Value::Null } else { json!(pf.key()) }, false);
                    }
                }
            })
            .response
            .on_hover_text(tr!("More colour detail makes a bigger file that fewer players read"))
            .set_name(tr!("Colour detail"));
    });
    if container == Some(VideoContainer::Mp4) && e.needs_ffmpeg().is_none() {
        form_note(ui, FORM_LABEL_DIALOG, text(Type::Caption, tr!("Automatic with AniCraft's own MP4 encoder: quality 14, High profile and a keyframe at least every 2 seconds. ffmpeg has its own.")));
    }
    if let Some(why) = e.problem(container) {
        crate::theme::selectable_note(ui, FORM_LABEL_DIALOG, Type::Caption, tr!("Publish can't make this video yet: {why}", why = problem_text(why)), crate::interface::TextTone::Error);
    } else if container == Some(VideoContainer::Mp4)
        && let Some(why) = e.needs_ffmpeg()
    {
        form_note(ui, FORM_LABEL_DIALOG, text(Type::Caption, tr!("This MP4 needs ffmpeg on this computer, for {setting}.", setting = needs_ffmpeg_text(why))));
    }
}

fn profile_name(p: VideoProfile) -> String {
    match p {
        VideoProfile::Baseline => tr!("Baseline (oldest phones)").to_string(),
        VideoProfile::Main => tr!("Main").to_string(),
        VideoProfile::High => tr!("High (most players)").to_string(),
        VideoProfile::High422 => tr!("High 4:2:2").to_string(),
        VideoProfile::High444 => tr!("High 4:4:4").to_string(),
    }
}

fn colour_name(pf: PixelFormat) -> String {
    match pf {
        PixelFormat::Yuv420p => tr!("4:2:0 (every player)").to_string(),
        PixelFormat::Yuv422p => tr!("4:2:2").to_string(),
        PixelFormat::Yuv444p => tr!("4:4:4 (all colour detail)").to_string(),
    }
}

/// The setting that sends an MP4 to ffmpeg, in the rows' own words.
fn needs_ffmpeg_text(n: NeedsFfmpeg) -> String {
    match n {
        NeedsFfmpeg::Lossless => tr!("lossless video (quality 0)").to_string(),
        NeedsFfmpeg::QualityAndLimit => tr!("a quality together with a bitrate limit").to_string(),
        NeedsFfmpeg::Profile(p) => tr!("the {profile} profile", profile = profile_name(p)),
        NeedsFfmpeg::Colour(pf) => tr!("{colour} colour detail", colour = colour_name(pf)),
    }
}

/// Why Publish can't make the video, in the rows' own words.
fn problem_text(p: VideoProblem) -> String {
    match p {
        VideoProblem::Crf { max, .. } => tr!("Quality goes up to {max} for this kind of video", max = max),
        VideoProblem::Bitrate => tr!("the bitrate limit must be {min} to {max} kbit/s", min = MIN_VIDEO_KBITS, max = MAX_VIDEO_KBITS),
        VideoProblem::KeyframeInterval => tr!("a keyframe must come every 1 to {max} frames", max = MAX_KEYFRAME_INTERVAL),
        VideoProblem::ProfileColour { profile, pixel_format } => tr!("the {profile} profile can't hold {colour} colour detail", profile = profile_name(profile), colour = colour_name(pixel_format)),
        VideoProblem::ProfileOnWebm => tr!("a WebM has no profile: choose Automatic, or end the name in .mp4").to_string(),
        VideoProblem::LosslessProfile => tr!("Quality 0 is lossless, which only the High 4:4:4 profile holds").to_string(),
        VideoProblem::LosslessLimit => tr!("Quality 0 is lossless and can't keep to a bitrate limit").to_string(),
    }
}

/// Which movie frames: all of them, or from one to another (shown 1-based, as the timeline).
fn range_row(app: &mut App, ui: &mut egui::Ui, f: PublishFormat, r: FrameRange) {
    let total = app.s.doc.frame_count();
    let mut all = r.from.is_none() && r.to.is_none();
    form_row(ui, FORM_LABEL_DIALOG, tr!("Frames"), |ui| {
        if crate::theme::checkbox(ui, &mut all, tr!("All")).on_hover_text(tr!("Every frame of every scene, in order")).changed() {
            if all {
                app.run("publish.settings_set", json!({"format": f.key(), "from": null, "to": null}));
            } else {
                app.run("publish.settings_set", json!({"format": f.key(), "from": 0, "to": total.saturating_sub(1)}));
            }
        }
        if all {
            ui.caption(text(Type::Data, format!("1–{total}")));
            return;
        }
        let last = total.saturating_sub(1);
        let next_to = r.to.map(|v| v.min(last));
        let to_end = next_to.unwrap_or(last);
        let next_from = r.from.map(|v| v.min(to_end));
        if (next_from != r.from || next_to != r.to) && !app.publish.clamped_shown && !app.s.can_redo() {
            app.publish.clamped_shown = true;
            app.run("publish.settings_set", json!({"format": f.key(), "from": next_from, "to": next_to}));
        }
        let mut to = next_to.unwrap_or(last).saturating_add(1);
        let mut from = next_from.unwrap_or(0).min(to.saturating_sub(1)).saturating_add(1);
        let r_from = ui.add(crate::interface::Number::new(&mut from).range(1..=to.max(1)).speed(0.2).name(tr!("First frame")));
        set_field(app, &r_from, f, "from", json!(from.saturating_sub(1)));
        ui.caption(text(Type::Label, tr!("to")));
        let r_to = ui.add(crate::interface::Number::new(&mut to).range(from..=total.max(from)).speed(0.2).name(tr!("Last frame")));
        set_field(app, &r_to, f, "to", json!(to.saturating_sub(1)));
    });
}

fn frame_row(app: &mut App, ui: &mut egui::Ui, f: PublishFormat, frame: u32) {
    let total = app.s.doc.frame_count();
    let clamped = frame.min(total.saturating_sub(1));
    if clamped != frame && !app.publish.clamped_shown && !app.s.can_redo() {
        app.publish.clamped_shown = true;
        set(app, f, "frame", json!(clamped), false);
    }
    let mut shown = clamped.saturating_add(1);
    form_row(ui, FORM_LABEL_DIALOG, tr!("Frame"), |ui| {
        let r = ui.add(crate::interface::Number::new(&mut shown).range(1..=total.max(1)).speed(0.2).name(tr!("Frame to publish")));
        set_field(app, &r, f, "frame", json!(shown.saturating_sub(1)));
        if ui.action(tr!("Playhead")).on_hover_text(tr!("The frame the playhead is on")).clicked() {
            let movie = app.s.doc.scene_start(app.s.scene).saturating_add(app.s.frame);
            set(app, f, "frame", json!(movie), false);
        }
    });
}

fn options(app: &mut App, ui: &mut egui::Ui, f: PublishFormat) {
    let showing = (app.tabs.active_id(), f, app.s.doc.frame_count());
    if app.publish.shown != Some(showing) {
        app.publish.shown = Some(showing);
        app.publish.clamped_shown = false;
    }
    ui.caption(text(Type::Heading, label(f)));
    ui.caption(text(Type::Caption, about(f)));
    ui.add_space(4.0);
    output_row(app, ui, f);
    let p: PublishProfile = (*app.s.doc.publish).clone();
    match f {
        PublishFormat::Html => {
            let mut title = p.html.title.clone();
            form_row(ui, FORM_LABEL_DIALOG, tr!("Page title"), |ui| {
                let r = ui.add(crate::interface::Input::new(&mut title).desired_width(300.0).char_limit(anicraft_engine::doc::publish::MAX_TITLE_CHARS).hint_text(tr!("The file's name")).name(tr!("Page title")));
                if r.changed() {
                    set(app, f, "title", json!(title), true);
                }
            });
            check(app, ui, f, "sound", p.html.sound, tr!("Include sounds"), tr!("The movie's sounds play in the page"));
            check(app, ui, f, "fit", p.html.fit, tr!("Scale to the browser window"), tr!("Off: the movie shows at its stage size"));
        }
        PublishFormat::Gif => {
            range_row(app, ui, f, p.gif.range);
            scale_row(app, ui, f, p.gif.scale);
            check(app, ui, f, "loop", p.gif.looping, tr!("Loop"), tr!("Off: it plays once and stops on the last frame"));
        }
        PublishFormat::Apng | PublishFormat::Webp => {
            let (range, scale, plays, background) = if f == PublishFormat::Apng { (p.apng.range, p.apng.scale, p.apng.plays, p.apng.background) } else { (p.webp.range, p.webp.scale, p.webp.plays, p.webp.background) };
            range_row(app, ui, f, range);
            scale_row(app, ui, f, scale);
            plays_row(app, ui, f, plays);
            check(app, ui, f, "background", background, tr!("Stage colour as background"), tr!("Off: transparent"));
        }
        PublishFormat::Video => {
            range_row(app, ui, f, p.video.range);
            scale_row(app, ui, f, p.video.scale);
            check(app, ui, f, "audio", p.video.audio, tr!("Include sound"), tr!("The movie's sounds: AAC in MP4, Opus in WebM"));
            encoding_rows(app, ui, f, &p.video);
            form_note(ui, FORM_LABEL_DIALOG, text(Type::Caption, tr!("End the name in .mp4 (H.264) or .webm (VP9). MP4 needs nothing else, unless its size, frame rate or a setting needs ffmpeg; WebM uses the ffmpeg on this computer.")));
        }
        PublishFormat::Lottie => {
            range_row(app, ui, f, p.lottie.range);
            check(app, ui, f, "background", p.lottie.background, tr!("Stage colour as background"), tr!("Off: transparent"));
        }
        PublishFormat::SpriteSheet => {
            let sh = &p.sprite_sheet;
            range_row(app, ui, f, sh.range);
            scale_row(app, ui, f, sh.scale);
            let (mut cols, mut pad) = (sh.columns, sh.padding);
            form_row(ui, FORM_LABEL_DIALOG, tr!("Columns"), |ui| {
                let r = ui.add(crate::interface::Number::new(&mut cols).range(0..=1000).speed(0.1).floor_text(tr!("Auto")).name(tr!("Columns")));
                set_field(app, &r, f, "columns", json!(cols));
                ui.caption(text(Type::Label, tr!("Padding")));
                let r_pad = ui.add(crate::interface::Number::new(&mut pad).range(0..=256).suffix(" px").speed(0.2).name(tr!("Padding")));
                set_field(app, &r_pad, f, "padding", json!(pad));
            });
            check(app, ui, f, "background", sh.background, tr!("Stage colour as background"), tr!("Off: transparent"));
        }
        PublishFormat::PngSequence => {
            range_row(app, ui, f, p.png_sequence.range);
            scale_row(app, ui, f, p.png_sequence.scale);
            check(app, ui, f, "background", p.png_sequence.background, tr!("Stage colour as background"), tr!("Off: transparent"));
            form_note(ui, FORM_LABEL_DIALOG, text(Type::Caption, tr!("The output is a folder; the frames in it are frame_00001.png and on.")));
        }
        PublishFormat::Png => {
            frame_row(app, ui, f, p.png.frame);
            scale_row(app, ui, f, p.png.scale);
            check(app, ui, f, "background", p.png.background, tr!("Stage colour as background"), tr!("Off: transparent"));
        }
        PublishFormat::JpegSequence => {
            range_row(app, ui, f, p.jpeg_sequence.range);
            scale_row(app, ui, f, p.jpeg_sequence.scale);
            quality_row(app, ui, f, p.jpeg_sequence.quality);
            form_note(ui, FORM_LABEL_DIALOG, text(Type::Caption, tr!("The output is a folder; the frames in it are frame_00001.jpg and on, each with the stage colour behind it.")));
        }
        PublishFormat::Jpeg => {
            frame_row(app, ui, f, p.jpeg.frame);
            scale_row(app, ui, f, p.jpeg.scale);
            quality_row(app, ui, f, p.jpeg.quality);
            form_note(ui, FORM_LABEL_DIALOG, text(Type::Caption, tr!("JPEG has no transparency: the stage colour is behind the frame.")));
        }
        PublishFormat::Svg => frame_row(app, ui, f, p.svg.frame),
        PublishFormat::Audio => {
            range_row(app, ui, f, p.audio.range);
            let rates = [22_050u32, 44_100, 48_000, 96_000];
            form_row(ui, FORM_LABEL_DIALOG, tr!("Sample rate"), |ui| {
                crate::interface::Picker::new("publish_rate").selected_text(text(Type::Data, format!("{} Hz", p.audio.rate))).show_ui(ui, |ui| {
                    for r in rates {
                        if ui.choice(p.audio.rate == r, text(Type::Data, format!("{r} Hz"))).clicked() {
                            set(app, f, "rate", json!(r), false);
                        }
                    }
                })
                .response
                .set_name(tr!("Sample rate"));
            });
            form_row(ui, FORM_LABEL_DIALOG, tr!("Bit depth"), |ui| {
                let name = |b: u32| if b == 32 { tr!("32-bit float").to_string() } else { tr!("{bits}-bit", bits = b) };
                crate::interface::Picker::new("publish_bits").selected_text(name(p.audio.bits)).show_ui(ui, |ui| {
                    for b in [16u32, 24, 32] {
                        if ui.choice(p.audio.bits == b, name(b)).clicked() {
                            set(app, f, "bits", json!(b), false);
                        }
                    }
                })
                .response
                .set_name(tr!("Bit depth"));
            });
            if !anicraft_engine::doc::sound::has_sounds(&app.s.doc) {
                form_note(ui, FORM_LABEL_DIALOG, text(Type::Caption, tr!("The movie has no sounds yet, so Publish skips the audio.")));
            }
        }
    }
}

/// Where the files go, and Publish.
fn footer(app: &mut App, ui: &mut egui::Ui) {
    let on = app.s.doc.publish.enabled().len();
    ui.horizontal(|ui| {
        let where_ = match publish::base(app.s.path.as_deref()) {
            Ok((dir, _)) if crate::platform::WEB => {
                let _ = dir;
                tr!("Files go to your downloads (several as one ZIP).").to_string()
            }
            Ok((dir, _)) => tr!("Files go beside the document, in {folder}", folder = dir.display().to_string()),
            Err(_) => tr!("Save the document first: files go beside it.").to_string(),
        };
        ui.caption(text(Type::Caption, where_));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let key = app.keymap.primary("file.publish").map(crate::platform::shortcut_label).unwrap_or_default();
            let busy = app.publish.running();
            let button = crate::interface::Action::new(text(Type::Body, tr!("Publish")).strong().color(T.on_fill)).fill(T.accent).min_size(egui::vec2(110.0, TARGET + 4.0));
            let tip = crate::a11y::with_key(&trn!("Publish the {n} format that is on", "Publish the {n} formats that are on", on), Some(&key));
            if ui.add_enabled(on > 0 && !busy, button).on_hover_text(tip).on_disabled_hover_text(if busy { tr!("Publishing is running") } else { tr!("Turn a format on first") }).clicked() {
                app.request("file.publish", json!({}));
            }
            ui.caption(text(Type::Caption, trn!("{n} format on", "{n} formats on", on)));
        });
    });
}

/// Presets (yours, kept in Preferences): apply one, save the settings as one, delete one.
fn presets_row(app: &mut App, ui: &mut egui::Ui) {
    form_row(ui, FORM_LABEL_DIALOG, tr!("Preset"), |ui| {
        let names: Vec<String> = app.prefs.publish_presets.keys().cloned().collect();
        let shown = app.publish.preset.clone().filter(|p| names.contains(p)).unwrap_or_else(|| tr!("Choose a preset").to_string());
        let mut chosen = None;
        crate::interface::Picker::new("publish_preset")
            .width(170.0)
            .selected_text(shown)
            .show_ui(ui, |ui| {
                if ui.choice(false, tr!("Default")).on_hover_text(tr!("The HTML page on, every other format off")).clicked() {
                    chosen = Some((tr!("Default").to_string(), PublishProfile::default()));
                }
                for n in &names {
                    if ui.choice(app.publish.preset.as_deref() == Some(n.as_str()), n.as_str()).clicked() {
                        chosen = app.prefs.publish_presets.get(n).map(|p| (n.clone(), p.clone()));
                    }
                }
            })
            .response
            .set_name(tr!("Apply a preset"));
        if let Some((n, p)) = chosen {
            if app.run("publish.settings_set", json!({"profile": p})).is_some() {
                app.status_ok(tr!("Applied the preset “{name}” — {undo} to undo", name = n, undo = app.undo_key()));
            }
            app.publish.preset = Some(n);
            app.publish.output_edit = None;
            app.publish.confirm_delete = false;
        }
        let name_ok = !app.publish.preset_name.trim().is_empty();
        ui.add(crate::interface::Input::new(&mut app.publish.preset_name).desired_width(130.0).char_limit(crate::prefs::MAX_PRESET_NAME).hint_text(tr!("New preset name"))).set_name(tr!("New preset name"));
        if ui.add_enabled(name_ok, crate::interface::Action::new(tr!("Save Preset"))).on_hover_text(tr!("Keep these settings as a preset you can apply to any document")).clicked() {
            save_preset(app);
        }
        let current = app.publish.preset.clone().filter(|p| app.prefs.publish_presets.contains_key(p));
        if let Some(n) = current {
            if app.publish.confirm_delete {
                if ui.add(crate::interface::Action::new(text(Type::Body, tr!("Delete “{name}”", name = n)).color(T.on_fill)).fill(T.danger)).on_hover_text(tr!("Deleting a preset can't be undone")).clicked() {
                    delete_preset(app, &n);
                }
                if ui.action(tr!("Keep")).clicked() {
                    app.publish.confirm_delete = false;
                }
            } else if ui.action(tr!("Delete Preset")).on_hover_text(tr!("Delete the preset “{name}” (asks once more)", name = n)).clicked() {
                app.publish.confirm_delete = true;
            }
        }
    });
}

fn save_presets(app: &mut App) {
    app.save_prefs();
}

/// Keeps the document's settings as the preset named in the field (replacing one of that name).
pub fn save_preset(app: &mut App) {
    let name: String = app.publish.preset_name.trim().chars().take(crate::prefs::MAX_PRESET_NAME).collect();
    if name.is_empty() {
        return;
    }
    let presets = &mut app.prefs.publish_presets;
    if !presets.contains_key(&name) && presets.len() >= crate::prefs::MAX_PUBLISH_PRESETS {
        app.status_err(tr!("You have {n} presets, the most there can be: delete one first", n = crate::prefs::MAX_PUBLISH_PRESETS));
        return;
    }
    let replaced = presets.insert(name.clone(), (*app.s.doc.publish).clone()).is_some();
    save_presets(app);
    app.status_ok(if replaced { tr!("Updated the preset “{name}”", name = name) } else { tr!("Saved the preset “{name}”", name = name) });
    app.publish.preset = Some(name);
    app.publish.preset_name.clear();
    app.publish.confirm_delete = false;
}

fn delete_preset(app: &mut App, name: &str) {
    app.prefs.publish_presets.remove(name);
    save_presets(app);
    app.publish.preset = None;
    app.publish.confirm_delete = false;
    app.status_ok(tr!("Deleted the preset “{name}”", name = name));
}

// ----- progress and report ----------------------------------------------------------------------

fn status_text(s: Status) -> (&'static str, egui::Color32) {
    match s {
        Status::Published => (tr!("Published"), T.ok),
        Status::Skipped => (tr!("Skipped"), T.text_dim),
        Status::Failed => (tr!("Failed"), T.error),
        Status::Cancelled => (tr!("Cancelled"), T.text_dim),
    }
}

fn progress_window(app: &mut App, ctx: &egui::Context) {
    if app.publish.job.is_none() && app.publish.report.is_none() {
        return;
    }
    let running = app.publish.job.is_some();
    let mut open = true;
    let title = if running { tr!("Publishing") } else { tr!("Publish report") };
    let at = ctx.content_rect().center() - egui::vec2(220.0, 160.0);
    let shown = crate::windows::new(ctx, title).id(egui::Id::unique("publish_progress")).open(&mut open).default_pos(at).default_width(460.0).resizable(true).collapsible(false).show(ctx, |ui| {
        if let Some(job) = &app.publish.job {
            job_rows(ui, job);
        } else if let Some(r) = &app.publish.report {
            report_rows(ui, r);
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if running {
                let cancelling = app.publish.job.as_ref().is_some_and(|j| j.control.cancelled());
                if ui.add_enabled(!cancelling, crate::interface::Action::new(tr!("Cancel")).min_size(egui::vec2(96.0, TARGET))).on_hover_text(tr!("Stop after the frame being made; formats not started don't run")).clicked() {
                    cancel(app);
                }
                if cancelling {
                    ui.caption(text(Type::Caption, tr!("Stopping…")));
                }
            } else {
                if ui.add(crate::interface::Action::new(tr!("Close")).min_size(egui::vec2(96.0, TARGET))).clicked() {
                    app.publish.report = None;
                }
                if ui.action(tr!("Publish Settings…")).clicked() {
                    open_settings_from_report(app);
                }
            }
        });
    });
    crate::a11y::name_title_bar(&shown, title);
    if !open {
        if running {
            cancel(app);
        } else {
            app.publish.report = None;
        }
    }
}

fn open_settings_from_report(app: &mut App) {
    app.publish.open = true;
    if let Some(f) = app.publish.report.as_ref().and_then(|r| r.outcomes.iter().find(|o| o.status == Status::Failed)).map(|o| o.format) {
        app.publish.selected = f;
    }
}

/// A format's name at the start of its row, in a column of its own.
fn name_cell(ui: &mut egui::Ui, name: &str) {
    ui.allocate_ui_with_layout(egui::vec2(120.0, TARGET), egui::Layout::left_to_right(egui::Align::Center), |ui| {
        ui.set_min_size(egui::vec2(120.0, TARGET));
        ui.caption(text(Type::Body, name));
    });
}

/// A message as a sentence: capital first, full stop at the end.
fn sentence(m: &str) -> String {
    let mut c = m.trim().chars();
    let mut s: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    if !s.is_empty() && !s.ends_with(['.', ')', '!', '?']) {
        s.push('.');
    }
    s
}

/// One row per format: done, running (with its frames), or waiting.
fn job_rows(ui: &mut egui::Ui, job: &Job) {
    let (done, total) = job.control.progress();
    for (f, file) in &job.formats {
        ui.horizontal(|ui| {
            ui.set_min_height(TARGET);
            name_cell(ui, label(*f));
            if let Some(o) = job.done.iter().find(|o| o.format == *f) {
                let (s, c) = status_text(o.status);
                ui.caption(text(Type::Label, s).color(c));
            } else if job.running == Some(*f) {
                running_cell(ui, label(*f), done, total);
            } else {
                ui.caption(text(Type::Label, tr!("Waiting")));
            }
            ui.selectable_caption(Type::Path, file.as_str(), crate::interface::TextTone::Muted);
        });
    }
}

/// The running format's cell. With a frame count, the count stays readable as text beside a Craft
/// bar named for the format; until the exporter has a count, a busy spinner named for it, and Working….
fn running_cell(ui: &mut egui::Ui, name: &'static str, done: u64, total: u64) {
    if total > 0 {
        ui.caption(text(Type::DataSmall, format!("{done} / {total}")));
        let (_, rect) = ui.allocate_space(egui::vec2(160.0, TARGET));
        Progress::new(done as f32 / total as f32).label(name).show_at(ui, rect);
    } else {
        Spinner::new().label(name).show(ui);
        ui.caption(text(Type::Label, tr!("Working…")));
    }
}

/// The report: each format's outcome, and what its exporter left out, skipped or why it failed.
fn report_rows(ui: &mut egui::Ui, r: &Report) {
    egui::ScrollArea::vertical().max_height(320.0).auto_shrink([false, true]).show(ui, |ui| {
        for o in &r.outcomes {
            ui.horizontal(|ui| {
                ui.set_min_height(TARGET);
                name_cell(ui, label(o.format));
                let (s, c) = status_text(o.status);
                ui.caption(text(Type::Label, s).color(c));
                let files: Vec<String> = o.files.iter().filter_map(|f| f.file_name()).map(|n| n.to_string_lossy().into_owned()).collect();
                if !files.is_empty() {
                    ui.selectable_caption(Type::Path, files.join(", "), crate::interface::TextTone::Muted);
                }
            });
            if !o.message.is_empty() {
                // The exporter's English, translated when a catalog has it.
                ui.horizontal(|ui| {
                    ui.add_space(128.0);
                    crate::interface::selectable_caption(ui, Type::Caption, sentence(&crate::i18n::t_dyn(&o.message)), crate::interface::TextTone::Faint, egui::TextWrapMode::Wrap);
                });
            }
            if !o.warning.is_empty() && o.warning != o.message {
                // Artwork was left out: the picture is partial, and the report says so.
                ui.horizontal(|ui| {
                    ui.add_space(128.0);
                    crate::interface::selectable_caption(ui, Type::Caption, sentence(&crate::i18n::t_dyn(&o.warning)), crate::interface::TextTone::Faint, egui::TextWrapMode::Wrap);
                });
            }
        }
    });
    if let Some(dir) = r.files().first().and_then(|f| f.parent()).filter(|d| !d.as_os_str().is_empty()) {
        ui.selectable_caption(Type::Caption, tr!("In {folder}", folder = dir.display().to_string()), crate::interface::TextTone::Faint);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anicraft_engine::Session;
    use anicraft_engine::doc::sample;

    fn app(name: &str) -> (App, egui::Context, std::path::PathBuf) {
        let ctx = egui::Context::default();
        let mut app = App::with_context(&ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")));
        let dir = std::env::temp_dir().join(format!("anicraft-publish-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        app.run("file.save", json!({"path": dir.join("walk.anicraft").display().to_string()}));
        (app, ctx, dir)
    }

    /// Draws the windows and moves the publish along until it is done (or `frames` run out).
    fn frames(app: &mut App, ctx: &egui::Context, n: usize) {
        for _ in 0..n {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| show(app, &ui.ctx().clone()));
            out.textures_delta.clear();
            if !app.publish.running() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    #[test]
    fn the_running_format_reads_its_frames_beside_a_bar_named_for_it() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let gif = label(PublishFormat::Gif);
        for (done, total) in [(0, 0), (3, 8), (9, 8)] {
            crate::interface::before_input(&ctx, 1.0);
            let mut frame = ctx.run_ui(Default::default(), |ui| {
                ui.horizontal(|ui| running_cell(ui, gif, done, total));
            });
            frame.textures_delta.clear();
            let tree = frame.platform_output.accesskit_update.expect("publish progress accessibility");
            let text = |t: &str| tree.nodes.iter().find(|(_, n)| n.value() == Some(t) || n.label() == Some(t)).map(|(_, n)| n);
            let mark = &tree
                .nodes
                .iter()
                .find(|(_, n)| n.role() == egui::accesskit::Role::ProgressIndicator && n.label() == Some(gif))
                .expect("a progress indicator named for the running format")
                .1;
            if total == 0 {
                assert!(mark.is_busy() && mark.numeric_value().is_none(), "no frame count yet: busy, no fraction");
                assert!(text("Working…").is_some(), "Working… stays readable");
            } else {
                let count = text(&format!("{done} / {total}")).expect("the frame count reads as text").bounds().unwrap();
                let bar = mark.bounds().unwrap();
                assert!(bar.x0 >= count.x1 && bar.width() >= 159.0, "the {}-wide bar follows its count", bar.width());
                assert_eq!(mark.numeric_value(), Some((done as f64 / total as f64).min(1.0)), "the fraction, clamped");
                assert!(!mark.is_busy());
            }
        }
    }

    #[test]
    fn a_report_shows_its_left_out_warning_as_wrapped_caption_text_under_the_message() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let message = "Clips were approximated.";
        let warning = "Artwork was left out of 3 frames because its filter is not supported by this format, so those frames are partial.";
        let mut o = Outcome {
            format: PublishFormat::Html,
            status: Status::Published,
            files: Vec::new(),
            message: message.into(),
            left_out: true,
            warning: warning.into(),
        };
        let report = Report { outcomes: vec![o.clone()] };
        let lines = |r: &Report| {
            crate::interface::before_input(&ctx, 1.0);
            let mut frame = ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(420.0, 600.0))), ..Default::default() },
                |ui| report_rows(ui, r),
            );
            frame.textures_delta.clear();
            let tree = frame.platform_output.accesskit_update.expect("report accessibility");
            let line = |t: &str| {
                tree.nodes
                    .iter()
                    .find(|(_, n)| !n.is_hidden() && n.role() != egui::accesskit::Role::TextRun && n.value() == Some(t))
                    .map(|(_, n)| (n.role(), n.label().map(str::to_owned), n.bounds().expect("bounds")))
            };
            let count = tree
                .nodes
                .iter()
                .filter(|(_, n)| !n.is_hidden() && n.role() != egui::accesskit::Role::TextRun && n.value() == Some(sentence(message).as_str()))
                .count();
            (line(&sentence(message)), line(&sentence(warning)), count)
        };
        let (shown, warned, _) = lines(&report);
        let (role, name, said) = shown.expect("the message reads as text");
        let (warning_role, warning_name, warned) = warned.expect("the warning reads as text");
        assert_eq!((role, warning_role), (egui::accesskit::Role::Label, egui::accesskit::Role::Label), "both lines are static text");
        assert_eq!((name, warning_name), (None, None), "a caption keeps its words as its value, not as a name");
        assert!(warned.y0 >= said.y1 - 0.5, "the warning sits under the message");
        assert!((warned.x0 - said.x0).abs() < 0.5, "both lines start at the report's indent");
        assert!(warned.height() > said.height() + 4.0, "the long warning wraps in the 420 pt report instead of running off it");
        // A warning that only repeats the message is not said twice.
        o.warning = o.message.clone();
        let (_, _, said_lines) = lines(&Report { outcomes: vec![o] });
        assert_eq!(said_lines, 1, "a warning equal to the message is one line");
    }

    #[test]
    fn publish_runs_on_a_worker_and_reports_once() {
        let (mut app, ctx, dir) = app("worker");
        app.run("publish.settings_set", json!({"format": "gif", "enabled": true, "scale": 0.1, "to": 5}));
        app.run("publish.settings_set", json!({"format": "audio", "enabled": true}));
        app.publish.open = true;
        app.request("file.publish", json!({}));
        assert!(app.publish.running(), "it starts in the background");
        app.request("file.publish", json!({}));
        frames(&mut app, &ctx, 2000);
        assert!(!app.publish.running());
        let r = app.publish.report.clone().expect("a report");
        assert_eq!((r.count(Status::Published), r.count(Status::Skipped)), (2, 1));
        assert!(dir.join("walk.gif").is_file() && dir.join("walk.html").is_file());
        assert!(app.s.published.contains(&dir.join("walk.gif")), "the session knows what it published");
        // Published again: no question, this session wrote them.
        assert!(app.s.confirmation("file.publish", &json!({})).is_none());
        frames(&mut app, &ctx, 1);
        open_settings_from_report(&mut app);
        assert!(app.publish.open);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn outcome(format: PublishFormat, status: Status) -> Outcome {
        Outcome { format, status, files: Vec::new(), message: String::new(), left_out: false, warning: String::new() }
    }

    #[test]
    fn every_outcome_the_worker_sent_is_kept_even_when_it_arrives_with_the_end() {
        // A Done that arrives between two receives used to be lost; the drain keeps every one.
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Msg::Started(PublishFormat::Html)).unwrap();
        tx.send(Msg::Done(Box::new(outcome(PublishFormat::Html, Status::Published)))).unwrap();
        tx.send(Msg::Started(PublishFormat::Svg)).unwrap();
        tx.send(Msg::Done(Box::new(outcome(PublishFormat::Svg, Status::Failed)))).unwrap();
        tx.send(Msg::Finished).unwrap();
        let (mut running, mut done) = (None, Vec::new());
        assert!(drain_worker(&rx, &mut running, &mut done), "Finished ends the job");
        let kept: Vec<Status> = done.iter().map(|o| o.status).collect();
        assert_eq!(kept, [Status::Published, Status::Failed]);
        assert_eq!(running, None, "the Done cleared the format that ran");
    }

    #[test]
    fn a_worker_that_is_gone_finishes_the_job_and_keeps_what_it_sent() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(Msg::Done(Box::new(outcome(PublishFormat::Gif, Status::Published)))).unwrap();
        drop(tx);
        let (mut running, mut done) = (None, Vec::new());
        assert!(drain_worker(&rx, &mut running, &mut done));
        assert_eq!(done.len(), 1);
        // Nothing sent yet and the worker still there: the job goes on.
        let (_tx2, rx2) = std::sync::mpsc::channel::<Msg>();
        assert!(!drain_worker(&rx2, &mut running, &mut done));
    }

    #[test]
    fn a_failed_archive_is_an_error_even_when_every_format_published() {
        let (text, is_error) = final_status(2, 0, 0, false, 2, Some("disk full"));
        assert!(is_error, "{text}");
        assert!(text.contains("disk full") && text.contains("Published 2 formats"), "{text}");
        let (text, is_error) = final_status(2, 0, 0, false, 2, None);
        assert!(!is_error && text.starts_with("Published 2 formats"), "{text}");
        let (_, is_error) = final_status(1, 1, 0, false, 1, None);
        assert!(is_error, "a failed format is an error");
        let (_, is_error) = final_status(0, 0, 1, true, 0, None);
        assert!(!is_error, "a cancelled publish is not reported as an error here, as before");
    }

    #[test]
    fn cancel_stops_the_worker() {
        let (mut app, ctx, dir) = app("cancel");
        app.run("publish.settings_set", json!({"format": "png_sequence", "enabled": true, "scale": 0.2}));
        app.run("publish.settings_set", json!({"format": "svg", "enabled": true}));
        start(&mut app, &json!({}));
        cancel(&mut app);
        frames(&mut app, &ctx, 2000);
        let r = app.publish.report.clone().expect("a report");
        assert!(r.count(Status::Cancelled) >= 1, "{:?}", r.to_json());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn publishing_here_steps_one_format_per_frame() {
        let (mut app, ctx, dir) = app("here");
        app.run("publish.settings_set", json!({"format": "svg", "enabled": true}));
        begin(&mut app, &json!({}), false);
        let mut seen_running = false;
        for _ in 0..20 {
            seen_running |= app.publish.job.as_ref().is_some_and(|j| j.running.is_some());
            frames(&mut app, &ctx, 1);
        }
        assert!(seen_running && !app.publish.running());
        assert_eq!(app.publish.report.as_ref().map(|r| r.count(Status::Published)), Some(2));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_publish_cant_run_says_why() {
        let ctx = egui::Context::default();
        let mut app = App::with_context(&ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")));
        start(&mut app, &json!({}));
        assert!(!app.publish.running(), "untitled: saves first");
        start(&mut app, &json!({"formats": 5}));
        assert!(!app.publish.running());
        let (mut app, _, dir) = self::app("none");
        app.run("publish.settings_set", json!({"format": "html", "enabled": false}));
        start(&mut app, &json!({}));
        assert!(!app.publish.running() && app.publish.open, "nothing on: the settings open");
        app.run("publish.settings_set", json!({"format": "sprite_sheet", "enabled": true}));
        app.run("publish.settings_set", json!({"format": "png", "enabled": true, "output": "{name}_sheet.png"}));
        start(&mut app, &json!({}));
        assert!(!app.publish.running(), "two formats on one file");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn presets_save_apply_and_delete() {
        let (mut app, ctx, dir) = app("presets");
        app.run("publish.settings_set", json!({"format": "gif", "enabled": true, "scale": 0.5}));
        app.publish.preset_name = "  Small GIF ".into();
        save_preset(&mut app);
        assert!(app.prefs.publish_presets.get("Small GIF").is_some_and(|p| p.gif.enabled && p.gif.scale == 0.5));
        app.publish.preset_name = "Small GIF".into();
        save_preset(&mut app);
        assert_eq!(app.prefs.publish_presets.len(), 1, "the same name replaces it");
        app.publish.preset_name = "   ".into();
        save_preset(&mut app);
        assert_eq!(app.prefs.publish_presets.len(), 1);
        for i in 0..crate::prefs::MAX_PUBLISH_PRESETS {
            app.prefs.publish_presets.insert(format!("p{i}"), PublishProfile::default());
        }
        app.publish.preset_name = "one too many".into();
        save_preset(&mut app);
        assert!(!app.prefs.publish_presets.contains_key("one too many"));
        delete_preset(&mut app, "Small GIF");
        assert!(!app.prefs.publish_presets.contains_key("Small GIF") && app.publish.preset.is_none());
        // Every format's options draw.
        app.publish.open = true;
        for f in PublishFormat::ALL {
            app.publish.selected = f;
            app.publish.output_edit = Some((f, "../nope".into()));
            frames(&mut app, &ctx, 1);
        }
        app.publish.preset = Some("p1".into());
        app.publish.confirm_delete = true;
        frames(&mut app, &ctx, 1);
        assert_eq!(sentence("the movie has no sounds"), "The movie has no sounds.");
        assert_eq!(sentence(""), "");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The video encoder rows (#801) on the interface's Number and Picker: a stored quality outside the MP4 range is
    /// shown and kept unclamped (for the note to report), and a profile is chosen from the Profile picker's rows.
    #[test]
    fn the_video_rows_keep_an_out_of_range_quality_and_take_a_profile_from_their_picker() {
        use egui::accesskit::{Action, ActionRequest, Node, NodeId, Role, TreeId};
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let mut app = App::with_context(&ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")));
        // A WebM allows crf 60. Renamed to .mp4 (at most 51), the value stays.
        app.run("publish.settings_set", json!({"format": "video", "output": "walk.webm"}));
        app.run("publish.settings_set", json!({"format": "video", "crf": 60}));
        app.run("publish.settings_set", json!({"format": "video", "output": "walk.mp4"}));
        assert_eq!(app.s.doc.publish.video.encoding.crf, Some(60), "the fixture's stored quality");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1200.0));
        let draw = |app: &mut App, events: Vec<egui::Event>| -> Vec<(NodeId, Node)> {
            crate::interface::before_input(&ctx, 1.0);
            let input = egui::RawInput { screen_rect: Some(screen), events, ..Default::default() };
            let mut out = ctx.run_ui(input, |ui| options(app, ui, PublishFormat::Video));
            out.textures_delta.clear();
            out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default()
        };
        let find = |nodes: &[(NodeId, Node)], label: &str, role: Option<Role>| {
            nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label) && role.is_none_or(|r| n.role() == r))
                .map(|(id, n)| (*id, n.clone()))
                .unwrap_or_else(|| panic!("no accessible {label}"))
        };
        let click = |id: NodeId| {
            egui::Event::AccessKitActionRequest(ActionRequest { action: Action::Click, target_tree: TreeId::ROOT, target_node: id, data: None })
        };
        let mut nodes = Vec::new();
        for _ in 0..3 {
            nodes = draw(&mut app, vec![]);
        }
        let quality = nodes.iter().find(|(_, n)| n.label() == Some("Quality") && n.numeric_value().is_some()).expect("the Quality number");
        assert_eq!(quality.1.numeric_value(), Some(60.0), "the field shows the stored quality");
        assert_eq!(app.s.doc.publish.video.encoding.crf, Some(60), "showing the row does not pull the quality into range");
        let (picker, _) = find(&nodes, "Profile", Some(Role::ComboBox));
        draw(&mut app, vec![click(picker)]);
        for _ in 0..2 {
            nodes = draw(&mut app, vec![]);
        }
        let (row, _) = find(&nodes, "Baseline (oldest phones)", None);
        draw(&mut app, vec![click(row)]);
        draw(&mut app, vec![]);
        assert_eq!(app.s.doc.publish.video.encoding.h264_profile, Some(VideoProfile::Baseline), "the chosen profile is stored");
    }

    /// When a movie is shortened below a stored publish range (e.g. 1..100 shortened to 60 frames)
    /// or below a stored single frame, Publish Settings clamps both the displayed and stored values
    /// via `publish.settings_set` in one command.
    #[test]
    fn publish_range_clamps_last_frame_when_movie_is_shortened() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let mut app = App::with_context(&ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")));
        // Extend the movie to 100 frames and set a 1..100 GIF range, a 71..100 APNG range, and PNG frame 100.
        app.run("timeline.goto", json!({"frame": 99}));
        app.run("timeline.insert_keyframe", json!({}));
        assert_eq!(app.s.doc.frame_count(), 100);
        app.run("publish.settings_set", json!({"format": "gif", "enabled": true, "from": 0, "to": 99}));
        app.run("publish.settings_set", json!({"format": "apng", "enabled": true, "from": 70, "to": 99}));
        app.run("publish.settings_set", json!({"format": "png", "enabled": true, "frame": 99}));
        // Shorten the movie back to 60 frames (removing frames 60..100).
        for _ in 0..40 {
            app.run("timeline.goto", json!({"frame": 60}));
            app.run("timeline.remove_frame", json!({}));
        }
        assert_eq!(app.s.doc.frame_count(), 60);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 1200.0));
        let draw = |app: &mut App, fmt: PublishFormat| {
            let mut nodes = Vec::new();
            for _ in 0..3 {
                crate::interface::before_input(&ctx, 1.0);
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| options(app, ui, fmt));
                out.textures_delta.clear();
                nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
            }
            nodes
        };
        let undo_before = app.s.history().undo_len();
        let gif_nodes = draw(&mut app, PublishFormat::Gif);
        let first = gif_nodes.iter().find(|(_, n)| n.label() == Some("First frame") && n.numeric_value().is_some()).expect("First frame");
        let last = gif_nodes.iter().find(|(_, n)| n.label() == Some("Last frame") && n.numeric_value().is_some()).expect("Last frame");
        assert_eq!(first.1.numeric_value(), Some(1.0), "first frame stays 1");
        assert_eq!(last.1.numeric_value(), Some(60.0), "last frame is clamped to the 60-frame movie");
        assert_eq!(app.s.doc.publish.gif.range, FrameRange { from: Some(0), to: Some(59) }, "stored GIF range is synced to 1..60");
        assert_eq!(app.s.history().undo_len(), undo_before + 1, "clamping both ends ran once in one command");
        // Both ends past the movie length clamp together in one command.
        let undo_before = app.s.history().undo_len();
        let apng_nodes = draw(&mut app, PublishFormat::Apng);
        let first = apng_nodes.iter().find(|(_, n)| n.label() == Some("First frame") && n.numeric_value().is_some()).expect("First frame");
        let last = apng_nodes.iter().find(|(_, n)| n.label() == Some("Last frame") && n.numeric_value().is_some()).expect("Last frame");
        assert_eq!(first.1.numeric_value(), Some(60.0));
        assert_eq!(last.1.numeric_value(), Some(60.0));
        assert_eq!(app.s.doc.publish.apng.range, FrameRange { from: Some(59), to: Some(59) }, "stored APNG range clamped both ends");
        assert_eq!(app.s.history().undo_len(), undo_before + 1, "clamping both ends used one command");
        // Single-frame formats ("Frame to publish") also sync the stored frame.
        let png_nodes = draw(&mut app, PublishFormat::Png);
        let frame = png_nodes.iter().find(|(_, n)| n.label() == Some("Frame to publish") && n.numeric_value().is_some()).expect("Frame to publish");
        assert_eq!(frame.1.numeric_value(), Some(60.0));
        assert_eq!(app.s.doc.publish.png.frame, 59, "stored PNG frame is synced to 60 (0-based 59)");
    }

    /// Showing Publish Settings on a format whose frame or range exceeds a shortened movie writes
    /// the clamped value at most once during that showing: Undo restores the old value without
    /// the next frame re-clamping it, and a second Undo restores the movie's previous length.
    #[test]
    fn publish_settings_clamp_runs_once_and_does_not_block_undo() {
        for (format, setup_params) in [
            (PublishFormat::Png, json!({"format": "png", "enabled": true, "frame": 99})),
            (PublishFormat::Gif, json!({"format": "gif", "enabled": true, "from": 0, "to": 99})),
        ] {
            let ctx = egui::Context::default();
            crate::interface::install(&ctx);
            crate::theme::apply(&ctx);
            let mut app = App::with_context(&ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")));
            app.run("timeline.goto", json!({"frame": 99}));
            app.run("timeline.insert_keyframe", json!({}));
            assert_eq!(app.s.doc.frame_count(), 100);
            app.run("publish.settings_set", setup_params);
            // Shorten the movie to 60 frames in one undoable edit.
            app.run("timeline.remove_frame", json!({"frame": 60, "count": 40}));
            assert_eq!(app.s.doc.frame_count(), 60);

            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0));
            let draw = |app: &mut App| {
                for _ in 0..3 {
                    crate::interface::before_input(&ctx, 1.0);
                    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                        show(app, &ui.ctx().clone());
                    });
                    out.textures_delta.clear();
                }
            };

            app.publish.open = true;
            app.publish.selected = format;
            let undo_before = app.s.history().undo_len();
            draw(&mut app);
            assert_eq!(app.s.history().undo_len(), undo_before + 1, "{format:?}: initial show clamped once");
            match format {
                PublishFormat::Png => assert_eq!(app.s.doc.publish.png.frame, 59),
                PublishFormat::Gif => assert_eq!(app.s.doc.publish.gif.range, FrameRange { from: Some(0), to: Some(59) }),
                _ => unreachable!(),
            }

            // First Undo restores the pre-clamp setting; redrawing while the window stays open
            // must not re-clamp or clear the redo stack.
            app.run("edit.undo", json!({}));
            draw(&mut app);
            assert_eq!(app.s.history().undo_len(), undo_before, "{format:?}: redraw after Undo did not push a new step");
            assert!(app.s.can_redo(), "{format:?}: redraw after Undo preserved the redo list");
            match format {
                PublishFormat::Png => assert_eq!(app.s.doc.publish.png.frame, 99),
                PublishFormat::Gif => assert_eq!(app.s.doc.publish.gif.range, FrameRange { from: Some(0), to: Some(99) }),
                _ => unreachable!(),
            }

            // Second Undo reaches the edit that shortened the movie, restoring its 100-frame length.
            app.run("edit.undo", json!({}));
            draw(&mut app);
            assert_eq!(app.s.doc.frame_count(), 100, "{format:?}: second Undo restored the movie's old length");
        }
    }

    /// Shortening a movie a second time while Publish Settings stays open immediately updates the
    /// displayed and stored frames; switching documents while Publish Settings stays open clamps
    /// per document; and Undo restores the old setting without showing out-of-range frames.
    #[test]
    fn publish_settings_clamps_on_second_shorten_and_across_documents_while_preserving_undo() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let mut app = App::with_context(&ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")));
        app.run("timeline.goto", json!({"frame": 99}));
        app.run("timeline.insert_keyframe", json!({}));
        assert_eq!(app.s.doc.frame_count(), 100);
        app.run("publish.settings_set", json!({"format": "png", "enabled": true, "frame": 99}));
        app.run("publish.settings_set", json!({"format": "gif", "enabled": true, "from": 0, "to": 99}));

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0));
        let draw = |app: &mut App| {
            let mut nodes = Vec::new();
            for _ in 0..3 {
                crate::interface::before_input(&ctx, 1.0);
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                    show(app, &ui.ctx().clone());
                });
                out.textures_delta.clear();
                nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
            }
            nodes
        };
        let numeric = |nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label: &str| {
            nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label) && n.numeric_value().is_some())
                .and_then(|(_, n)| n.numeric_value())
                .unwrap_or_else(|| panic!("missing numeric {label:?}"))
        };

        // 1. Shorten 100 -> 60 and open Publish Settings on PNG.
        app.run("timeline.remove_frame", json!({"frame": 60, "count": 40}));
        assert_eq!(app.s.doc.frame_count(), 60);
        app.publish.open = true;
        app.publish.selected = PublishFormat::Png;
        let nodes = draw(&mut app);
        assert_eq!(numeric(&nodes, "Frame to publish"), 60.0);
        assert_eq!(app.s.doc.publish.png.frame, 59);

        // 2. Shorten a second time (60 -> 40) while Publish Settings stays open on PNG:
        // displayed and stored frame both update immediately to 40 (0-based 39).
        app.run("timeline.remove_frame", json!({"frame": 40, "count": 20, "all_layers": true}));
        assert_eq!(app.s.doc.frame_count(), 40);
        let undo_before_second_clamp = app.s.history().undo_len();
        let nodes = draw(&mut app);
        assert_eq!(numeric(&nodes, "Frame to publish"), 40.0, "second shorten updated displayed PNG frame to 40");
        assert_eq!(app.s.doc.publish.png.frame, 39, "second shorten clamped stored PNG frame to 39");
        assert_eq!(app.s.history().undo_len(), undo_before_second_clamp + 1);

        // 3. First Undo restores stored frame 59 without re-clamping, while the displayed value
        // stays limited to the 40-frame movie; second Undo restores the 60-frame movie length.
        app.run("edit.undo", json!({}));
        let nodes = draw(&mut app);
        assert_eq!(app.s.doc.publish.png.frame, 59, "Undo restored stored frame 59");
        assert!(app.s.can_redo(), "redraw after Undo preserved redo");
        assert_eq!(numeric(&nodes, "Frame to publish"), 40.0, "displayed value stays limited to current 40-frame movie");
        app.run("edit.undo", json!({}));
        let _ = draw(&mut app);
        assert_eq!(app.s.doc.frame_count(), 60, "second Undo reached the movie edit");

        // 4. Same second-shorten check for range rows (GIF: 60 -> 50 -> 40 while open).
        // Switching to GIF right after Step 3's Undos (while redo steps remain) still clamps the
        // shown range to 60 without writing a new step that would clear the redo list.
        app.publish.selected = PublishFormat::Gif;
        let nodes = draw(&mut app);
        assert_eq!(numeric(&nodes, "Last frame"), 60.0);
        assert!(app.s.can_redo(), "switching to GIF while redo is available preserves redo");
        assert_eq!(app.s.doc.publish.gif.range, FrameRange { from: Some(0), to: Some(99) });
        app.run("timeline.remove_frame", json!({"frame": 50, "count": 10, "all_layers": true}));
        assert_eq!(app.s.doc.frame_count(), 50);
        let nodes = draw(&mut app);
        assert_eq!(numeric(&nodes, "Last frame"), 50.0);
        assert_eq!(app.s.doc.publish.gif.range, FrameRange { from: Some(0), to: Some(49) });
        app.run("timeline.remove_frame", json!({"frame": 40, "count": 10, "all_layers": true}));
        assert_eq!(app.s.doc.frame_count(), 40);
        let nodes = draw(&mut app);
        assert_eq!(numeric(&nodes, "Last frame"), 40.0, "second shorten updated displayed GIF last frame to 40");
        assert_eq!(app.s.doc.publish.gif.range, FrameRange { from: Some(0), to: Some(39) });

        // 5. Switch to a second document tab with the same 40-frame length while Publish Settings
        // stays open on PNG: the second document clamps independently.
        app.publish.selected = PublishFormat::Png;
        let _ = draw(&mut app);
        let first_tab = app.tabs.active_id();
        assert!(crate::tabs::open(&mut app, "file.new", json!({})).is_some());
        assert_ne!(app.tabs.active_id(), first_tab);
        app.run("timeline.goto", json!({"frame": 39}));
        app.run("timeline.insert_keyframe", json!({}));
        assert_eq!(app.s.doc.frame_count(), 40);
        app.run("publish.settings_set", json!({"format": "png", "enabled": true, "frame": 99}));
        // Stay on tab 1 first so `shown` records (tab 1, Png, 40) with clamped_shown = true, then
        // switch back to tab 2 (also 40 frames, Png) with Publish Settings open the entire time.
        let second_tab = app.tabs.active_id();
        assert!(crate::tabs::activate_id(&mut app, first_tab));
        let _ = draw(&mut app);
        assert!(crate::tabs::activate_id(&mut app, second_tab));
        let nodes = draw(&mut app);
        assert_eq!(numeric(&nodes, "Frame to publish"), 40.0, "second document displayed frame is clamped to 40");
        assert_eq!(app.s.doc.publish.png.frame, 39, "second document stored frame is clamped to 39");
    }

    /// Even if an unsanitized document carries `u32::MAX` in its stored publish frame or range,
    /// showing Publish Settings clamps before adding 1 and never overflows.
    #[test]
    fn publish_settings_handles_u32_max_stored_frames_without_overflow() {
        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        crate::interface::install(&ctx);
        crate::theme::apply(&ctx);
        let mut app = App::with_context(&ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")));
        let total = app.s.doc.frame_count();
        let mut prof = (*app.s.doc.publish).clone();
        prof.png.frame = u32::MAX;
        prof.svg.frame = u32::MAX;
        prof.gif.range = FrameRange { from: Some(u32::MAX), to: Some(u32::MAX) };
        app.s.doc.publish = Arc::new(prof);

        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0));
        let draw_fmt = |app: &mut App, fmt: PublishFormat| {
            let mut nodes = Vec::new();
            for _ in 0..3 {
                crate::interface::before_input(&ctx, 1.0);
                let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| options(app, ui, fmt));
                out.textures_delta.clear();
                nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
            }
            nodes
        };
        let numeric = |nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label: &str| {
            nodes
                .iter()
                .find(|(_, n)| n.label() == Some(label) && n.numeric_value().is_some())
                .and_then(|(_, n)| n.numeric_value())
                .unwrap_or_else(|| panic!("missing numeric {label:?}"))
        };

        let png = draw_fmt(&mut app, PublishFormat::Png);
        assert_eq!(numeric(&png, "Frame to publish"), f64::from(total));
        assert_eq!(app.s.doc.publish.png.frame, total - 1);

        let svg = draw_fmt(&mut app, PublishFormat::Svg);
        assert_eq!(numeric(&svg, "Frame to publish"), f64::from(total));
        assert_eq!(app.s.doc.publish.svg.frame, total - 1);

        let gif = draw_fmt(&mut app, PublishFormat::Gif);
        assert_eq!(numeric(&gif, "First frame"), f64::from(total));
        assert_eq!(numeric(&gif, "Last frame"), f64::from(total));
        assert_eq!(app.s.doc.publish.gif.range, FrameRange { from: Some(total - 1), to: Some(total - 1) });
    }

    /// Keeping Publish Settings open while undoing across a movie-length change and redoing must
    /// keep limiting the shown values without storing a new clamp step that clears the redo list.
    #[test]
    fn publish_settings_clamp_does_not_clear_redo_after_undo_and_redo() {
        for (format, setup_params, field_label) in [
            (PublishFormat::Png, json!({"format": "png", "enabled": true, "frame": 99}), "Frame to publish"),
            (PublishFormat::Gif, json!({"format": "gif", "enabled": true, "from": 0, "to": 99}), "Last frame"),
        ] {
            let ctx = egui::Context::default();
            ctx.enable_accesskit();
            crate::interface::install(&ctx);
            crate::theme::apply(&ctx);
            let mut app = App::with_context(&ctx, Session::new(sample::demo()), Some(std::path::PathBuf::from("unused.png")));
            app.run("timeline.goto", json!({"frame": 99}));
            app.run("timeline.insert_keyframe", json!({}));
            assert_eq!(app.s.doc.frame_count(), 100);
            app.run("publish.settings_set", setup_params);

            let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(900.0, 900.0));
            let draw = |app: &mut App| {
                let mut nodes = Vec::new();
                for _ in 0..3 {
                    crate::interface::before_input(&ctx, 1.0);
                    let mut out = ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                        show(app, &ui.ctx().clone());
                    });
                    out.textures_delta.clear();
                    nodes = out.platform_output.accesskit_update.map(|u| u.nodes).unwrap_or_default();
                }
                nodes
            };
            let numeric = |nodes: &[(egui::accesskit::NodeId, egui::accesskit::Node)], label: &str| {
                nodes
                    .iter()
                    .find(|(_, n)| n.label() == Some(label) && n.numeric_value().is_some())
                    .and_then(|(_, n)| n.numeric_value())
                    .unwrap_or_else(|| panic!("missing numeric {label:?}"))
            };

            app.publish.open = true;
            app.publish.selected = format;
            let _ = draw(&mut app);

            // Shorten to 60 frames and make two more edits while Publish Settings stays open.
            let base_undo_len = app.s.history().undo_len();
            app.run("timeline.remove_frame", json!({"frame": 60, "count": 40}));
            assert_eq!(app.s.doc.frame_count(), 60);
            app.run("draw.rect", json!({"x": 10, "y": 10, "w": 30, "h": 20, "fill": "#ff0000", "stroke": null}));
            app.run("draw.rect", json!({"x": 60, "y": 10, "w": 30, "h": 20, "fill": "#00ff00", "stroke": null}));
            let _ = draw(&mut app);
            let final_undo_len = app.s.history().undo_len();
            let final_doc = app.s.doc.clone();
            assert!(final_undo_len >= base_undo_len + 3, "{format:?}: shorten + two edits recorded");

            // Undo everything back to the start of the session, redrawing at each step.
            let mut undone = 0usize;
            while app.s.can_undo() {
                app.run("edit.undo", json!({}));
                let _ = draw(&mut app);
                undone += 1;
            }
            assert_eq!(undone, final_undo_len, "{format:?}: undid every recorded step");

            // Redo every step one by one, redrawing after each redo: the step that re-shortens
            // the movie to 60 frames must clamp the shown value to 60 without discarding any redo.
            let mut saw_shortened_with_redo = false;
            let mut redone = 0usize;
            while app.s.can_redo() {
                app.run("edit.redo", json!({}));
                let nodes = draw(&mut app);
                redone += 1;
                if app.s.doc.frame_count() == 60 && app.s.can_redo() {
                    saw_shortened_with_redo = true;
                    assert_eq!(numeric(&nodes, field_label), 60.0, "{format:?}: displayed value stays clamped during redo");
                }
            }
            assert!(saw_shortened_with_redo, "{format:?}: passed through the 60-frame state with redo steps remaining");
            assert_eq!(redone, undone, "{format:?}: every undone step could still be redone");
            assert_eq!(app.s.doc, final_doc, "{format:?}: redoing all steps restored the final document");
        }
    }
}

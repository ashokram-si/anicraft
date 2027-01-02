//! File › Import › Import Image Sequence and numbered images from Import to Stage (P-037):
//! searches the folder on a thread with Cancel, asks how to bring the sequence in (entire run,
//! from the picked image, only this image, or Cancel, with a strict +1 numbering check box),
//! then reads the pictures on a thread with progress and Cancel. The document changes once, at
//! the end, through `file.import_image_sequence` or `file.import` (one undo step).

use crate::a11y::Named;
use crate::app::App;
use crate::interface::EditorUi as _;
use crate::theme::{FORM_LABEL_DIALOG, T, TARGET, Type, form_row, text};
use anicraft_engine::EngineError;
use anicraft_engine::cmds_sequence::{self, Prepared, Run};
use anicraft_engine::publish::Control;
use craft::ui::contract::{Props as _, Show as _};
use craft::ui::display::Spinner;
use egui::Key;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

/// How this import was started: decides what a lone picture or "Import only this image" does.
pub(crate) enum Origin {
    /// File › Import › Import Image Sequence…
    Sequence,
    /// File › Import › Import to Stage… (keeps the original params for single-image import).
    ImportToStage(Value),
}

/// The person's answer in the Ask phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Entire,
    FromPicked,
    OnlyThis,
    Cancel,
}

enum Phase {
    Searching {
        control: Arc<Control>,
        done: Receiver<Result<Run, EngineError>>,
    },
    Ask {
        run: Run,
        strict: bool,
    },
    Reading {
        params: Value,
        control: Arc<Control>,
        done: Receiver<Result<Prepared, EngineError>>,
    },
}

/// The sequence import state across Searching -> Ask -> Reading, in one window.
pub struct SequenceImport {
    path: PathBuf,
    origin: Origin,
    phase: Phase,
    /// The tab and document the import is for: switching tabs or opening another document drops it
    /// in every phase.
    tab: u64,
    doc_origin: u64,
}

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

/// Starts searching the folder of `path` on another thread with Cancel: a slow folder holds up
/// neither the editor nor Cancel, and the window paints immediately.
pub(crate) fn start(app: &mut App, ctx: &egui::Context, path: PathBuf, origin: Origin) {
    if app.sequence_import.is_some() {
        return;
    }
    if matches!(origin, Origin::Sequence) {
        // Check timeline room, layer limit and group editability before listing the folder.
        if let Err(e) = cmds_sequence::ask(&app.s, &json!({"path": path.display().to_string()})) {
            let why = crate::i18n::t_dyn(&e.to_string()).into_owned();
            app.status_err(why);
            ctx.request_repaint();
            return;
        }
    }
    app.playing = false;
    let control = Arc::new(Control::default());
    let (tx, rx) = channel();
    let job = control.clone();
    let search_path = path.clone();
    let wake = ctx.clone();
    let started = std::thread::Builder::new().name("anicraft-sequence-search".into()).spawn(move || {
        let _ = tx.send(cmds_sequence::find_run(&search_path, Some(&job)));
        wake.request_repaint();
    });
    if started.is_err() {
        match origin {
            Origin::ImportToStage(orig) => {
                app.perform_here("file.import", orig);
            }
            Origin::Sequence => {
                app.status_err(tr!("The pictures could not be imported: this computer would not start another thread."));
            }
        }
        ctx.request_repaint();
        return;
    }
    app.sequence_import = Some(SequenceImport { path, origin, phase: Phase::Searching { control, done: rx }, tab: app.tabs.active_id(), doc_origin: app.s.origin });
    ctx.request_repaint();
}

/// Applies the person's answer from the Ask phase.
pub(crate) fn answer(app: &mut App, ctx: &egui::Context, choice: Answer) {
    let Some(mut d) = app.sequence_import.take() else { return };
    if choice == Answer::Cancel {
        app.status_ok(tr!("Import cancelled. Nothing was changed."));
        ctx.request_repaint();
        return;
    }
    if app.tabs.active_id() != d.tab || app.s.origin != d.doc_origin {
        app.status_err(tr!("The pictures were not imported: another document was opened. Import them again."));
        ctx.request_repaint();
        return;
    }
    if choice == Answer::OnlyThis {
        let params = match d.origin {
            Origin::ImportToStage(orig) => orig,
            Origin::Sequence => json!({"path": d.path.display().to_string()}),
        };
        app.perform_here("file.import", params);
        ctx.request_repaint();
        return;
    }
    let Phase::Ask { run, strict } = d.phase else {
        app.sequence_import = Some(d);
        return;
    };
    let from_picked = choice == Answer::FromPicked;
    let params = json!({"path": d.path.display().to_string(), "start": if from_picked { "picked" } else { "first" }, "gaps": !strict});
    let req = match cmds_sequence::ask(&app.s, &params).and_then(|req| cmds_sequence::resolve(req, &run)) {
        Ok(r) => r,
        Err(e) => {
            let why = crate::i18n::t_dyn(&e.to_string()).into_owned();
            app.status_err(why);
            ctx.request_repaint();
            return;
        }
    };
    let control = Arc::new(Control::default());
    let (tx, rx) = channel();
    let job = control.clone();
    let wake = ctx.clone();
    let started = std::thread::Builder::new().name("anicraft-sequence-import".into()).spawn(move || {
        let _ = tx.send(cmds_sequence::prepare(&req, Some(&job)));
        wake.request_repaint();
    });
    if started.is_err() {
        app.status_err(tr!("The pictures could not be imported: this computer would not start another thread."));
        ctx.request_repaint();
        return;
    }
    d.phase = Phase::Reading { params, control, done: rx };
    app.sequence_import = Some(d);
    ctx.request_repaint();
}

/// Takes what the worker thread finished, and drops the import if another document tab was opened.
fn poll(app: &mut App, ctx: &egui::Context) {
    let Some(mut d) = app.sequence_import.take() else { return };
    if app.tabs.active_id() != d.tab || app.s.origin != d.doc_origin {
        let user_cancelled = match &d.phase {
            Phase::Searching { control, .. } | Phase::Reading { control, .. } => {
                let was = control.cancelled();
                control.cancel();
                was
            }
            Phase::Ask { .. } => false,
        };
        if user_cancelled {
            app.status_ok(tr!("Import cancelled. Nothing was changed."));
        } else {
            let msg = match &d.phase {
                Phase::Searching { .. } => tr!("The pictures were not imported: another document was opened while searching for the sequence. Import them again."),
                Phase::Ask { .. } => tr!("The pictures were not imported: another document was opened. Import them again."),
                Phase::Reading { .. } => tr!("The pictures were not imported: another document was opened while they were being read. Import them again."),
            };
            app.status_err(msg);
        }
        ctx.request_repaint();
        return;
    }
    match d.phase {
        Phase::Searching { control, done } => {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            let result = match done.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => {
                    d.phase = Phase::Searching { control, done };
                    app.sequence_import = Some(d);
                    return;
                }
                // i18n-exempt: an engine-style message, translated where it is shown
                Err(TryRecvError::Disconnected) => Err(EngineError::State("the folder could not be searched".into())),
            };
            // Cancel wins, also over a search that finished before Cancel was pressed.
            let result = if control.cancelled() { Err(EngineError::Cancelled) } else { result };
            match (result, d.origin) {
                (Err(EngineError::Cancelled), _) => app.status_ok(tr!("Import cancelled. Nothing was changed.")),
                (Ok(run), origin) if run.files.len() >= 2 => {
                    d.origin = origin;
                    d.phase = Phase::Ask { run, strict: true };
                    app.sequence_import = Some(d);
                }
                (Ok(_), Origin::ImportToStage(orig)) | (Err(_), Origin::ImportToStage(orig)) => {
                    app.perform_here("file.import", orig);
                }
                (Ok(_), Origin::Sequence) => {
                    let why = crate::i18n::t_dyn(&cmds_sequence::only_picture_error(&d.path).to_string()).into_owned();
                    app.status_err(why);
                }
                (Err(e), Origin::Sequence) => {
                    let why = crate::i18n::t_dyn(&e.to_string()).into_owned();
                    app.status_err(why);
                }
            }
            ctx.request_repaint();
        }
        Phase::Ask { .. } => {
            app.sequence_import = Some(d);
        }
        Phase::Reading { params, control, done } => {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
            let result = match done.try_recv() {
                Ok(r) => r,
                Err(TryRecvError::Empty) => {
                    d.phase = Phase::Reading { params, control, done };
                    app.sequence_import = Some(d);
                    return;
                }
                // i18n-exempt: an engine-style message, translated where it is shown
                Err(TryRecvError::Disconnected) => Err(EngineError::State("the pictures could not be read".into())),
            };
            // Cancel wins, also over pictures that were all read before it was pressed.
            let result = if control.cancelled() { Err(EngineError::Cancelled) } else { result };
            match result {
                Ok(prepared) => {
                    app.s.staged_sequence = Some(prepared);
                    app.perform_here("file.import_image_sequence", params);
                    app.s.staged_sequence = None;
                }
                Err(EngineError::Cancelled) => app.status_ok(tr!("Import cancelled. Nothing was changed.")),
                Err(e) => {
                    let why = crate::i18n::t_dyn(&e.to_string()).into_owned();
                    app.status_err(why);
                }
            }
            ctx.request_repaint();
        }
    }
}

/// Cancels the import in any phase: searching or reading stops cleanly and nothing changes.
pub fn cancel(app: &mut App) {
    match app.sequence_import.as_ref().map(|d| &d.phase) {
        Some(Phase::Searching { control, .. } | Phase::Reading { control, .. }) => control.cancel(),
        Some(Phase::Ask { .. }) => {
            app.sequence_import = None;
            app.status_ok(tr!("Import cancelled. Nothing was changed."));
        }
        None => {}
    }
}

/// Count, first and last file names, missing count and cap note for one choice in Ask.
fn choice_summary(files: &[PathBuf], missing: u64, run: &Run, from_picked: bool, strict: bool, limit: usize) -> String {
    if files.len() >= 2 {
        let first = files.first().map_or_else(String::new, |p| file_name(p));
        let last = files.last().map_or_else(String::new, |p| file_name(p));
        let mut s = trn!("{n} image ({first} – {last})", "{n} images ({first} – {last})", files.len(), first = first, last = last);
        if missing > 0 {
            s.push_str(&format!(" · {}", trn!("{n} missing", "{n} missing", missing)));
        }
        if files.len() > limit {
            s.push_str(&format!(" · {}", trn!("takes first {n}", "takes first {n}", limit)));
        }
        return s;
    }
    let only = files.first().or_else(|| run.files.get(run.picked)).map_or_else(String::new, |p| file_name(p));
    let has_gapped = if from_picked { run.picked + 1 < run.files.len() } else { run.files.len() >= 2 };
    if strict && has_gapped {
        tr!("1 image ({first}) — numbers skip; uncheck to include across gaps", first = only)
    } else {
        tr!("1 image ({first}) — last picture in the sequence", first = only)
    }
}

/// Cancel for a phase that runs on a thread, and "Stopping…" once it was pressed. Whether to stop
/// (the button, or Esc).
fn cancel_row(ui: &mut egui::Ui, cancelling: bool, tip: &str) -> bool {
    ui.horizontal(|ui| {
        let stop = ui.add_enabled(!cancelling, crate::interface::Action::new(tr!("Cancel")).min_size(egui::vec2(96.0, TARGET))).on_hover_text(tip).clicked()
            || ui.input(|i| i.key_pressed(Key::Escape));
        if cancelling {
            ui.caption(text(Type::Caption, tr!("Stopping…")).color(T.text_dim));
        }
        stop
    })
    .inner
}

pub fn window(app: &mut App, ctx: &egui::Context) {
    // The Enter that chose the file may still be down when the question first shows: it answers nothing.
    let was_asking = matches!(app.sequence_import.as_ref().map(|d| &d.phase), Some(Phase::Ask { .. }));
    poll(app, ctx);
    let Some(mut d) = app.sequence_import.take() else { return };
    let title = match &d.phase {
        Phase::Reading { .. } => tr!("Importing Image Sequence"),
        Phase::Searching { .. } | Phase::Ask { .. } => tr!("Import Image Sequence"),
    };
    let name = file_name(&d.path);
    let limit = cmds_sequence::max_frames(&app.s) as usize;
    let mut chosen: Option<Answer> = None;
    let mut stop = false;
    let mut open = true;
    let shown = crate::windows::new(ctx, title).id(egui::Id::unique("sequence_import")).open(&mut open).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, -60.0]).show(ctx, |ui| {
        ui.set_min_width(480.0);
        ui.set_max_width(560.0);
        ui.caption(text(Type::Body, name.as_str()).strong());
        match &mut d.phase {
            Phase::Searching { control, .. } => {
                let cancelling = control.cancelled();
                ui.horizontal(|ui| {
                    let searching = tr!("Searching the folder for numbered pictures…");
                    // The busy mark keeps the square the row always gave it, so the sentence stays where it was.
                    let (id, slot) = ui.allocate_space(egui::Vec2::splat(ui.spacing().interact_size.y));
                    Spinner::new().label(searching).id(id).show_at(ui, slot);
                    ui.caption(text(Type::Body, searching));
                });
                ui.add_space(6.0);
                stop |= cancel_row(ui, cancelling, tr!("Stop searching the folder. The document stays as it is"));
            }
            Phase::Ask { run, strict } => {
                ui.caption(text(Type::Body, tr!("This picture looks like part of a numbered image sequence.")).color(T.text_dim));
                ui.add_space(4.0);
                let on_box = crate::theme::checkbox(ui, strict, tr!("Only import sequentially numbered images"))
                    .on_hover_text(tr!("On: only consecutive numbers around this image (+1). Off: include numbered images across gaps (such as 10, 20, 30)."))
                    .has_focus();
                ui.add_space(6.0);
                let (entire_files, entire_missing) = run.select(false, *strict);
                let (from_files, from_missing) = run.select(true, *strict);
                let entire_n = entire_files.len();
                let from_n = from_files.len();
                let can_entire = entire_n >= 2;
                let can_from = from_n >= 2;
                let entire_line = choice_summary(entire_files, entire_missing, run, false, *strict, limit);
                let from_line = choice_summary(from_files, from_missing, run, true, *strict, limit);
                form_row(ui, FORM_LABEL_DIALOG, tr!("Entire sequence"), |ui| {
                    ui.add(egui::Label::new(text(Type::DataSmall, entire_line).color(if can_entire { T.text } else { T.text_dim })).wrap());
                });
                form_row(ui, FORM_LABEL_DIALOG, tr!("From this image"), |ui| {
                    ui.add(egui::Label::new(text(Type::DataSmall, from_line).color(if can_from { T.text } else { T.text_dim })).wrap());
                });
                if entire_n > limit || from_n > limit {
                    ui.add_space(4.0);
                    ui.caption(
                        text(
                            Type::Caption,
                            trn!(
                                "One import takes at most {n} picture (the 2000-picture limit and room left on the timeline): the rest will be left out.",
                                "One import takes at most {n} pictures (the 2000-picture limit and room left on the timeline): the rest will be left out.",
                                limit
                            ),
                        )
                        .color(T.error),
                    );
                }
                ui.add_space(8.0);
                ui.horizontal_wrapped(|ui| {
                    let entire_btn = if can_entire {
                        crate::interface::Action::new(text(Type::Body, tr!("Import entire sequence")).strong().color(T.on_fill)).fill(T.accent).min_size(egui::vec2(0.0, TARGET))
                    } else {
                        crate::interface::Action::new(tr!("Import entire sequence")).min_size(egui::vec2(0.0, TARGET))
                    };
                    if ui.add_enabled(can_entire, entire_btn).on_disabled_hover_text(tr!("Fewer than 2 images match this choice.")).clicked() {
                        chosen = Some(Answer::Entire);
                    }
                    if ui.add_enabled(can_from, crate::interface::Action::new(tr!("Import from this image")).min_size(egui::vec2(0.0, TARGET))).on_disabled_hover_text(tr!("Fewer than 2 images match this choice.")).clicked() {
                        chosen = Some(Answer::FromPicked);
                    }
                    if ui.add(crate::interface::Action::new(tr!("Import only this image")).min_size(egui::vec2(0.0, TARGET))).clicked() {
                        chosen = Some(Answer::OnlyThis);
                    }
                    if ui.add(crate::interface::Action::new(tr!("Cancel")).min_size(egui::vec2(96.0, TARGET))).clicked() {
                        chosen = Some(Answer::Cancel);
                    }
                });
                if chosen.is_none() {
                    if ui.input(|i| i.key_pressed(Key::Escape)) {
                        chosen = Some(Answer::Cancel);
                    } else if can_entire && was_asking && !on_box && ui.input(|i| i.key_pressed(Key::Enter)) {
                        chosen = Some(Answer::Entire);
                    }
                }
                ui.add_space(2.0);
                let hint = if can_entire { tr!("Enter imports the entire sequence · Esc cancels") } else { tr!("Esc cancels") };
                ui.caption(text(Type::Caption, hint).color(T.text_dim));
            }
            Phase::Reading { control, .. } => {
                let (done, total) = control.progress();
                let frac = if total > 0 { (done as f32 / total as f32).clamp(0.0, 1.0) } else { 0.0 };
                let cancelling = control.cancelled();
                ui.caption(text(Type::Body, tr!("Reading the pictures. The document changes when it is done.")));
                // Craft's Progress is a thin track with no text: this bar, a control high with the count inside it,
                // stays egui's until the shared one can draw it (craft-libs #13372).
                ui.add(egui::ProgressBar::new(frac).desired_width(ui.available_width()).text(text(Type::DataSmall, format!("{done} / {total}")))).named(tr!("Pictures read"));
                ui.add_space(6.0);
                stop |= cancel_row(ui, cancelling, tr!("Stop reading the pictures. The document stays as it is"));
            }
        }
    });
    crate::a11y::name_title_bar(&shown, title);
    let asking = matches!(d.phase, Phase::Ask { .. });
    app.sequence_import = Some(d);
    if !open {
        if asking {
            chosen = Some(Answer::Cancel);
        } else {
            stop = true;
        }
    }
    if let Some(choice) = chosen {
        answer(app, ctx, choice);
    } else if stop {
        cancel(app);
        ctx.request_repaint();
    }
}

/// Holds the window in a phase whose thread never finishes (searching, or reading), for tests of
/// what the window shows meanwhile. Returns the thread's control.
#[cfg(test)]
pub(crate) fn hold(app: &mut App, reading: bool) -> Arc<Control> {
    let control = Arc::new(Control::default());
    let phase = if reading {
        let (tx, done) = channel();
        std::mem::forget(tx);
        Phase::Reading { params: json!({}), control: control.clone(), done }
    } else {
        let (tx, done) = channel();
        std::mem::forget(tx);
        Phase::Searching { control: control.clone(), done }
    };
    app.sequence_import = Some(SequenceImport { path: PathBuf::from("walk_004.png"), origin: Origin::Sequence, phase, tab: app.tabs.active_id(), doc_origin: app.s.origin });
    control
}

#[cfg(test)]
pub(crate) fn is_searching(app: &App) -> bool {
    matches!(app.sequence_import.as_ref().map(|d| &d.phase), Some(Phase::Searching { .. }))
}

#[cfg(test)]
pub(crate) fn is_asking(app: &App) -> bool {
    matches!(app.sequence_import.as_ref().map(|d| &d.phase), Some(Phase::Ask { .. }))
}

#[cfg(test)]
pub(crate) fn is_reading(app: &App) -> bool {
    matches!(app.sequence_import.as_ref().map(|d| &d.phase), Some(Phase::Reading { .. }))
}

#[cfg(test)]
pub(crate) fn set_strict(app: &mut App, strict: bool) {
    if let Some(SequenceImport { phase: Phase::Ask { strict: s, .. }, .. }) = app.sequence_import.as_mut() {
        *s = strict;
    }
}

#[cfg(test)]
pub(crate) fn ask_counts(app: &App) -> Option<(usize, usize, bool)> {
    match app.sequence_import.as_ref().map(|d| &d.phase) {
        Some(Phase::Ask { run, strict }) => Some((run.select(false, *strict).0.len(), run.select(true, *strict).0.len(), *strict)),
        _ => None,
    }
}

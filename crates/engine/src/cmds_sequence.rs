//! Importing a numbered image sequence as frames (P-037): the pictures of a run become bitmaps
//! on a new layer, one keyframe each from the playhead.
//!
//! As for video, the slow part ([`prepare`]) does not touch the document, so the editor runs
//! it on another thread with progress and Cancel and hands the result to the command.

use crate::cmds_file::{MAX_IMPORT_BYTES, is_image};
use crate::editing::Opened;
use crate::params::*;
use crate::publish::Control;
use crate::video::{EMBED_BUDGET, MAX_EMBED_FRAMES, MAX_STEP};
use crate::{CommandSpec, EngineError, MAX_FRAME, Result, Session};
use anicraft_doc::{Bitmap, BitmapId, ElementId, LayerId};
use anicraft_geom::Affine;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const ID: &str = "file.import_image_sequence";

/// Most folder entries looked at to find a run; a fuller folder is refused.
const MAX_LISTED: usize = 200_000;

/// Most stored picture files (the bytes kept as they are, not the decoded pixels) one import
/// holds. A run over this is refused, not cut short: the person would otherwise get a sequence
/// with a silent gap at the end.
pub const STORED_BUDGET: u64 = 512 * 1024 * 1024;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: ID,
        label: "Import Image Sequence…",
        menu: "File/Import",
        shortcut: None,
        params: "{path? (any one picture of a numbered sequence, such as walk0007.png: the files beside it with the same name and extension and other numbers come with it, in number order) or paths? (the pictures themselves, taken in natural number order), start? (with path only: \"first\" for the whole run, the default, or \"picked\" to start at path), gaps? (with path only: false, the default, takes only consecutively numbered pictures around path; true also takes pictures across skipped numbers), step? (one picture every 1–60 document frames; default 1)} → {layer, frames, step, from, width, height, missing, truncated, note}. PNG, JPEG, BMP, WebP or GIF pictures (first frame only) become bitmaps on a new layer from the playhead, one keyframe each, each at its own size in the middle of the stage. With gaps: true, numbers missing from a run are counted (missing), not filled; at most 2000 pictures and 1 GB of decoded pixels are taken, and the rest is left out (truncated); a run whose picture files together exceed 512 MB is refused",
        mutates: true,
        run: import_image_sequence,
    }]
}

/// Every numbered picture of one run in a folder, in natural number order, with the index of the
/// picture the user picked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub files: Vec<PathBuf>,
    pub numbers: Vec<u64>,
    pub picked: usize,
}

impl Run {
    /// The slice of this run to import, and how many numbers are missing inside it.
    /// `strict`: the contiguous block around `picked` where each number is at most 1 above the
    /// one before (equal numbers with different padding, such as 1 and 01, stay together).
    /// `from_picked`: start at `picked` instead of the first picture of the block or run.
    pub fn select(&self, from_picked: bool, strict: bool) -> (&[PathBuf], u64) {
        if self.files.is_empty() || self.files.len() != self.numbers.len() || self.picked >= self.files.len() {
            return (&[], 0);
        }
        let (mut lo, hi) = if strict {
            let (mut l, mut r) = (self.picked, self.picked);
            while l > 0 && self.numbers[l].saturating_sub(self.numbers[l - 1]) <= 1 {
                l -= 1;
            }
            while r + 1 < self.numbers.len() && self.numbers[r + 1].saturating_sub(self.numbers[r]) <= 1 {
                r += 1;
            }
            (l, r + 1)
        } else {
            (0, self.files.len())
        };
        if from_picked {
            lo = self.picked;
        }
        let files = self.files.get(lo..hi).unwrap_or(&[]);
        let missing = if strict {
            0
        } else {
            let nums = self.numbers.get(lo..hi).unwrap_or(&[]);
            nums.windows(2).fold(0u64, |sum, w| match w {
                [a, b] => sum.saturating_add(b.saturating_sub(*a).saturating_sub(1)),
                _ => sum,
            })
        };
        (files, missing)
    }
}

/// One import, as asked for. Equal requests give equal results,
/// which is how the editor hands the command a result it prepared on another thread.
#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    /// The pictures, in order; none while `picked` waits for [`find`] or [`resolve`].
    pub files: Vec<PathBuf>,
    /// The picture whose run is still to be found in its folder.
    picked: Option<PathBuf>,
    /// Start at the picked picture instead of the first of the run (`start: "picked"`).
    pub from_picked: bool,
    /// Include pictures across gaps in the numbering (`gaps: true`).
    pub gaps: bool,
    /// The layer's and the Library folder's name.
    pub name: String,
    pub step: u32,
    /// Most pictures taken: the cap, and the timeline's room from the playhead.
    pub max_frames: u32,
    /// Numbers of the run that have no file.
    pub missing: u64,
    /// Most decoded pixels taken, in bytes.
    pub budget: u64,
    /// Most stored picture files kept, in bytes ([`STORED_BUDGET`]).
    pub stored_budget: u64,
    /// The params, the playhead, the document and the timeline it was asked for: a result
    /// read on another thread goes there or nowhere.
    asked: Value,
    frame: u32,
    origin: u64,
    /// The identity (`Scene::uid`) of the scene it was asked in.
    scene: Option<u64>,
    opened: Vec<(Opened, Option<(LayerId, ElementId)>)>,
}

/// The identity of the open scene.
fn scene_uid(s: &Session) -> Option<u64> {
    s.doc.scenes.get(s.scene).map(|sc| sc.uid)
}

/// Whether the scene `uid` is still the open one, and the only scene with that identity.
fn still_open(s: &Session, uid: Option<u64>) -> bool {
    let Some(uid) = uid else { return false };
    s.doc.scenes.get(s.scene).is_some_and(|sc| sc.uid == uid) && s.doc.scenes.iter().filter(|sc| sc.uid == uid).count() == 1
}

/// What is open for editing above the scene.
fn opened(s: &Session) -> Vec<(Opened, Option<(LayerId, ElementId)>)> {
    s.editing.iter().map(|l| (l.open, l.instance)).collect()
}

/// The slow part of an import, done: ready to go into a document.
pub struct Prepared {
    pub request: Request,
    /// The pictures (ids not yet given).
    pub bitmaps: Vec<Bitmap>,
}

/// A file name as a sequence sees it: what comes before the number, and the number without its
/// leading zeros (empty when the name doesn't end in one).
struct Numbered {
    prefix: String,
    number: Option<String>,
}

fn numbered(path: &Path) -> Numbered {
    let stem = path.file_stem().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    let prefix = stem.trim_end_matches(|c: char| c.is_ascii_digit()).to_string();
    let digits = stem.get(prefix.len()..).unwrap_or("");
    let number = (!digits.is_empty()).then(|| digits.trim_start_matches('0').to_string());
    Numbered { prefix, number }
}

/// Natural order: by name, then by the number's value ("2" before "10", however padded).
fn order(path: &Path) -> (PathBuf, String, usize, String, PathBuf) {
    let n = numbered(path);
    let number = n.number.unwrap_or_default();
    (path.parent().map(Path::to_path_buf).unwrap_or_default(), n.prefix, number.len(), number, path.to_path_buf())
}

fn extension(path: &Path) -> String {
    path.extension().map_or_else(String::new, |e| e.to_string_lossy().to_ascii_lowercase())
}

/// Whether `path`'s stem ends in an ASCII digit (looks like part of a numbered run).
pub fn has_number(path: &Path) -> bool {
    path.file_stem().is_some_and(|s| s.to_string_lossy().ends_with(|c: char| c.is_ascii_digit()))
}

/// Most pictures one sequence import at `step = 1` can take from the current playhead.
pub fn max_frames(s: &Session) -> u32 {
    (MAX_FRAME + 1).saturating_sub(s.frame).min(MAX_EMBED_FRAMES)
}

/// The error shown when a picture is the only one of its sequence in its folder.
pub fn only_picture_error(picked: &Path) -> EngineError {
    EngineError::Param(format!(
        "{} is the only picture of its sequence: a sequence needs files in one folder with the same name and different numbers before the extension, such as walk0001.png and walk0002.png",
        picked.display()
    ))
}

fn not_a_picture(path: &Path) -> EngineError {
    EngineError::Param(format!("{}: an image sequence is made of PNG, JPEG, BMP, WebP or GIF pictures", path.display()))
}

/// Lists the folder of `picked` and returns every numbered picture of its run, in natural order.
pub fn find_run(picked: &Path, job: Option<&Control>) -> Result<Run> {
    run_of(picked, MAX_LISTED, job)
}

/// The run `picked` belongs to, in order, with the index of `picked`.
pub(crate) fn run_of(picked: &Path, limit: usize, job: Option<&Control>) -> Result<Run> {
    if !is_image(picked) {
        return Err(not_a_picture(picked));
    }
    if !crate::vfs::is_file(picked) {
        return Err(EngineError::Param(format!("{} is not a file", picked.display())));
    }
    let want = numbered(picked);
    if want.number.is_none() {
        return Err(EngineError::Param(format!("{} has no number before its extension: a sequence is pictures such as walk0001.png and walk0002.png", picked.display())));
    }
    let folder = picked.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let ext = extension(picked);
    let listed = crate::vfs::list_all(folder, limit.saturating_add(1)).map_err(|e| {
        EngineError::Param(format!("{}: the folder could not be read in full ({e}), so the sequence may be incomplete: give the pictures as 'paths'", folder.display()))
    })?;
    if listed.len() > limit {
        return Err(EngineError::Param(format!("{} holds more than {limit} files, too many to be sure of finding the whole sequence: give the pictures as 'paths'", folder.display())));
    }
    let mut files: Vec<PathBuf> = Vec::new();
    for f in listed {
        if job.is_some_and(Control::cancelled) {
            return Err(EngineError::Cancelled);
        }
        let n = numbered(&f);
        if n.number.is_some() && n.prefix == want.prefix && extension(&f) == ext && crate::vfs::is_file(&f) {
            files.push(f);
        }
    }
    files.sort_by_cached_key(|f| order(f));
    let picked_name = picked.file_name();
    let picked_idx = files
        .iter()
        .position(|f| f.file_name() == picked_name)
        .or_else(|| {
            let want_name = picked_name?.to_string_lossy();
            files.iter().position(|f| f.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(&want_name)))
        })
        .ok_or_else(|| EngineError::Param(format!("{} is not a file", picked.display())))?;
    let mut numbers: Vec<u64> = Vec::with_capacity(files.len());
    for f in &files {
        if job.is_some_and(Control::cancelled) {
            return Err(EngineError::Cancelled);
        }
        // No digits left: the number was all zeros.
        let digits = numbered(f).number.unwrap_or_default();
        let value = if digits.is_empty() { Ok(0) } else { digits.parse() };
        numbers.push(value.map_err(|_| EngineError::Param(format!("{}: its number is too large for a picture of a sequence", f.display())))?);
    }
    Ok(Run { files, numbers, picked: picked_idx })
}

fn layer_room(s: &Session) -> Result<()> {
    if s.timeline().layers.len() + 1 > 1000 {
        return Err(EngineError::State("too many layers (limit 1000)".into()));
    }
    Ok(())
}

/// The import the params ask for, checked: the run is found, no picture is read.
pub fn request(s: &Session, p: &Value) -> Result<Request> {
    find(ask(s, p)?, s.job.as_deref())
}

/// Fills `req` from an already-found `run` (no second folder listing).
pub fn resolve(mut req: Request, run: &Run) -> Result<Request> {
    let Some(picked) = req.picked.take() else {
        return Ok(req);
    };
    if run.files.len() < 2 {
        return Err(only_picture_error(&picked));
    }
    let (files, missing) = run.select(req.from_picked, !req.gaps);
    if files.len() < 2 {
        let more_with_gaps = if req.from_picked { run.picked + 1 < run.files.len() } else { run.files.len() >= 2 };
        if !req.gaps && more_with_gaps {
            return Err(EngineError::Param(format!(
                "{} has no consecutive neighbours because the sequence's numbers skip: pass gaps: true to import across gaps",
                picked.display()
            )));
        }
        return Err(EngineError::Param(format!(
            "{} is the last picture of its sequence: pass start: \"first\" to import the whole sequence",
            picked.display()
        )));
    }
    req.files = files.to_vec();
    req.missing = missing;
    Ok(req)
}

/// The slow half of [`request`]: lists the folder of the picked picture and finds its run there.
/// The document is not involved, so the editor does it on the thread that reads the pictures.
pub fn find(req: Request, job: Option<&Control>) -> Result<Request> {
    let Some(picked) = req.picked.as_deref() else {
        return Ok(req);
    };
    let run = find_run(picked, job)?;
    resolve(req, &run)
}

/// The quick half of [`request`]: the params and the timeline are checked, no file is looked at.
pub fn ask(s: &Session, p: &Value) -> Result<Request> {
    // The editor reads the pictures before the command runs: refused here, before that.
    if let Some(spec) = crate::find_command(ID) {
        s.group_allows(&spec)?;
    }
    let step = opt_u32(p, "step")?.unwrap_or(1);
    if !(1..=MAX_STEP).contains(&step) {
        return Err(EngineError::Param(format!("param 'step' must be between 1 and {MAX_STEP}")));
    }
    let start_param = opt_str(p, "start")?;
    let from_picked = match start_param {
        None | Some("first") => false,
        Some("picked") => true,
        Some(other) => return Err(EngineError::Param(format!("param 'start' must be \"first\" or \"picked\", not '{other}'"))),
    };
    let gaps_param = opt_bool(p, "gaps")?;
    let gaps = gaps_param.unwrap_or(false);
    let (files, picked) = match (opt_str(p, "path")?, p.get("paths").filter(|v| !v.is_null())) {
        (Some(path), None) => (Vec::new(), Some(PathBuf::from(path))),
        (None, Some(list)) => {
            if start_param.is_some() || gaps_param.is_some() {
                return Err(EngineError::Param("params 'start' and 'gaps' are only valid with 'path', not 'paths'".into()));
            }
            let bad = || EngineError::Param("param 'paths' must be a list of picture files".into());
            let list = list.as_array().filter(|a| !a.is_empty()).ok_or_else(bad)?;
            let mut files = list.iter().map(|v| v.as_str().map(PathBuf::from).ok_or_else(bad)).collect::<Result<Vec<_>>>()?;
            if let Some(f) = files.iter().find(|f| !is_image(f)) {
                return Err(not_a_picture(f));
            }
            files.sort_by_cached_key(|f| order(f));
            (files, None)
        }
        _ => return Err(EngineError::Param("give 'path' (one picture of a sequence) or 'paths' (the pictures), one of the two".into())),
    };
    // `MAX_FRAME` is the last frame, not one past it.
    let room = (MAX_FRAME + 1).saturating_sub(s.frame) / step;
    if room == 0 {
        return Err(EngineError::State("the playhead is at the end of the timeline: there is no room for a sequence".into()));
    }
    layer_room(s)?;
    // Every picture of a run has the name of the one picked, up to the number.
    let first = picked.as_deref().or(files.first().map(PathBuf::as_path)).unwrap_or(Path::new(""));
    let name: String = numbered(first).prefix.trim_end_matches([' ', '_', '-', '.', '(']).trim().chars().take(96).collect();
    let name = if name.is_empty() { "Sequence".into() } else { name };
    Ok(Request { files, picked, from_picked, gaps, name, step, max_frames: room.min(MAX_EMBED_FRAMES), missing: 0, budget: EMBED_BUDGET, stored_budget: STORED_BUDGET, asked: p.clone(), frame: s.frame, origin: s.origin, scene: scene_uid(s), opened: opened(s) })
}

/// One picture, checked from its header before it is decoded. Returns the bitmap, the decoded
/// bytes it costs and the stored bytes it keeps. `None`: its decoded pixels do not fit in what
/// is left of the memory budget. A refusal: its file does not fit in what is left of the stored
/// budget `stored_left`.
fn picture(path: &Path, left: u64, stored_left: u64) -> Result<Option<(Bitmap, u64, u64)>> {
    let failed = |why: &dyn std::fmt::Display| EngineError::Format(format!("{}: {why}", path.display()));
    let too_large = || EngineError::Format(format!("{} is too large to import", path.display()));
    if crate::vfs::len(path).map_err(|e| failed(&e))? > MAX_IMPORT_BYTES {
        return Err(too_large());
    }
    let bytes = crate::vfs::read_bounded(path, MAX_IMPORT_BYTES).map_err(|e| failed(&e))?;
    if bytes.len() as u64 > MAX_IMPORT_BYTES {
        return Err(too_large());
    }
    let stored = bytes.len() as u64;
    if stored > stored_left {
        return Err(EngineError::Format(format!(
            "{}: the pictures of this import would keep more than {} MB of picture files in memory, so the import is refused: import fewer pictures, or a shorter run",
            path.display(),
            STORED_BUDGET >> 20
        )));
    }
    let (w, h) = craft_image_codecs::probe_size(&bytes).map_err(|_| failed(&"a damaged or unsupported image"))?;
    let decoded = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
    if decoded > left {
        return Ok(None);
    }
    let name: String = path.file_name().map_or_else(|| "image".into(), |n| n.to_string_lossy().chars().take(128).collect());
    let bitmap = Bitmap::from_image_stored(BitmapId(0), name, bytes).map_err(|e| failed(&e))?;
    Ok(Some((bitmap, decoded, stored)))
}

/// Reads and decodes the pictures. `job` counts them and cancels. The document is not involved.
pub fn prepare(req: &Request, job: Option<&Control>) -> Result<Prepared> {
    let count = req.files.len().min(req.max_frames as usize);
    if let Some(j) = job {
        j.begin(count as u64);
    }
    let mut bitmaps = Vec::with_capacity(count);
    let mut left = req.budget;
    let mut stored_left = req.stored_budget;
    for path in req.files.iter().take(count) {
        if job.is_some_and(Control::cancelled) {
            return Err(EngineError::Cancelled);
        }
        let Some((bitmap, used, stored)) = picture(path, left, stored_left)? else {
            if bitmaps.is_empty() {
                return Err(EngineError::Format(format!("{} is too large to import", path.display())));
            }
            break;
        };
        left -= used;
        stored_left -= stored;
        bitmaps.push(bitmap);
        crate::publish::tick(job, 1)?;
    }
    Ok(Prepared { request: req.clone(), bitmaps })
}

fn import_image_sequence(s: &mut Session, p: &Value) -> Result<Value> {
    let prepared = match s.staged_sequence.take() {
        // Read on another thread: used as it is, or refused. Never read again here.
        Some(x) => {
            land(s, &x.request, p)?;
            x
        }
        None => {
            let req = request(s, p)?;
            prepare(&req, s.job.as_deref())?
        }
    };
    apply(s, prepared)
}

/// Whether pictures read earlier still have their place; the playhead goes back to the frame
/// the import started at.
fn land(s: &mut Session, req: &Request, p: &Value) -> Result<()> {
    let gone = if s.origin != req.origin {
        Some("another document was opened while the pictures were being read: import them again")
    } else if !still_open(s, req.scene) || opened(s) != req.opened {
        Some("another timeline was opened while the pictures were being read: import them again")
    } else if *p != req.asked {
        Some("the pictures that were read are for another import: import them again")
    } else {
        None
    };
    if let Some(why) = gone {
        return Err(EngineError::State(why.into()));
    }
    layer_room(s)?;
    s.frame = req.frame;
    Ok(())
}

/// Puts a prepared sequence in the document.
fn apply(s: &mut Session, prepared: Prepared) -> Result<Value> {
    let Prepared { request: req, bitmaps } = prepared;
    let (at, stage) = (s.frame, s.doc.stage);
    let frames = bitmaps.len();
    let left_out = req.files.len().saturating_sub(frames);
    let (width, height) = bitmaps.first().map_or((0, 0), |b| (b.width, b.height));
    // The Library keeps the pictures together in a folder.
    let folder = s.doc.ensure_folder_path(&s.doc.unique_name(None, &req.name));
    let layer = crate::cmds_video::place_pictures(s, &req.name, folder, bitmaps, req.step, |b| {
        Affine::translate((stage.width as f32 - b.width as f32) * 0.5, (stage.height as f32 - b.height as f32) * 0.5)
    })?;
    let mut notes = Vec::new();
    if req.missing > 0 {
        notes.push(format!("numbers missing from the sequence: {}", req.missing));
    }
    if left_out > 0 {
        notes.push(format!("pictures left out (the limit of pictures, memory or timeline): {left_out}"));
    }
    let note = (!notes.is_empty()).then(|| notes.join("; "));
    Ok(json!({"layer": layer.0, "frames": frames, "step": req.step, "from": at, "width": width, "height": height, "missing": req.missing, "truncated": left_out > 0, "note": note}))
}

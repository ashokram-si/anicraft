//! Animated stickers (`.tgs`, #756): the Lottie export with `"tgs": 1` as its first key,
//! gzipped (RFC 1952), after checking the rules published for the sticker format: a 512 × 512
//! canvas, 60 frames a second, at most 3 seconds and 64 KB, and none of the Lottie features a
//! sticker can't hold. Every broken rule is reported at once and nothing is written, because a
//! sticker that breaks one is refused where it is used.

use anicraft_doc::Stage;
use serde_json::Value;
use std::path::Path;

/// The canvas's width and height.
pub const SIDE: u32 = 512;
/// The only frame rate a sticker plays at.
pub const FPS: f32 = 60.0;
/// The longest a sticker plays, in seconds: 180 frames at 60 fps.
pub const MAX_SECONDS: u32 = 3;
/// The largest sticker file, in bytes (64 KB).
pub const MAX_BYTES: usize = 64 * 1024;

/// The rules the check can't see in the movie or the written file, reported with every sticker.
pub const NOT_CHECKED: [&str; 3] = ["artwork that leaves the 512 × 512 canvas", "a loop that runs on from the last frame to the first", "keys with automatic Bézier handles"];

/// Whether `path` asks for a sticker: a `.tgs` name, in any case.
pub fn is_sticker(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case("tgs"))
}

/// The rules the movie breaks before anything is made: the canvas, the frame rate and the
/// length of `frames` frames.
pub fn stage_problems(stage: &Stage, frames: u32) -> Vec<String> {
    let mut out = Vec::new();
    if (stage.width, stage.height) != (SIDE, SIDE) {
        out.push(format!("the stage is {} × {}, and a sticker is {SIDE} × {SIDE}", stage.width, stage.height));
    }
    // Exactly 60: the Lottie keeps the stage's rate to three decimals, so a rate a hair off
    // (59.9991) would be written as something other than 60.
    if stage.fps != FPS {
        out.push(format!("the frame rate is {} fps, and a sticker plays at {FPS}", stage.fps));
    }
    // Measured at the sticker's own rate, which the movie will play at once its rate is right.
    let most = MAX_SECONDS * FPS as u32;
    if frames > most {
        out.push(format!("it has {frames} frames, and a sticker plays at most {MAX_SECONDS} s ({most} frames at {FPS} fps)"));
    }
    out
}

/// What the written Lottie holds that a sticker can't, each kind once, in a fixed order.
pub fn content_problems(lottie: &Value) -> Vec<String> {
    let mut found = Found::default();
    let assets = lottie.get("assets").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    for layers in std::iter::once(lottie.get("layers")).chain(assets.iter().map(|a| a.get("layers"))) {
        for layer in layers.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            found.layer(layer);
        }
    }
    // An asset with a file and no layers is a picture.
    found.images |= assets.iter().any(|a| a.get("p").is_some_and(Value::is_string) && a.get("layers").is_none());
    found.expressions = has_expression(lottie);
    found.words()
}

/// The finished file's size against the limit.
pub fn size_problem(bytes: usize) -> Option<String> {
    (bytes > MAX_BYTES).then(|| format!("the sticker is {:.1} KB, and a sticker holds at most {} KB", bytes as f64 / 1024.0, MAX_BYTES / 1024))
}

/// The sticker file for the Lottie text `json`: `"tgs": 1` put in as its first key (the rest
/// of the text unchanged), gzipped.
pub fn tgs(json: &str) -> Vec<u8> {
    let rest = json.trim_start().strip_prefix('{').unwrap_or(json);
    let marked = if rest.trim_start().starts_with('}') { format!("{{\"tgs\":1{rest}") } else { format!("{{\"tgs\":1,{rest}") };
    gzip(marked.as_bytes())
}

/// RFC 1952: a 10-byte header (deflate, no name, no time, best compression), the deflated
/// data, then its CRC-32 and length.
fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 255];
    out.extend(miniz_oxide::deflate::compress_to_vec(data, 9));
    out.extend(anicraft_xfl::zip::crc32(data).to_le_bytes());
    out.extend((data.len() as u32).to_le_bytes());
    out
}

#[derive(Default)]
struct Found {
    stage: bool,
    solids: bool,
    images: bool,
    texts: bool,
    masks: bool,
    effects: bool,
    expressions: bool,
    three_d: bool,
    auto_orient: bool,
    time_remap: bool,
    time_stretch: bool,
    merge_paths: bool,
    stars: bool,
    gradient_strokes: bool,
    repeaters: bool,
}

impl Found {
    fn layer(&mut self, l: &Value) {
        let flag = |key: &str| l.get(key).and_then(Value::as_f64).is_some_and(|v| v != 0.0);
        let listed = |key: &str| l.get(key).and_then(Value::as_array).is_some_and(|a| !a.is_empty());
        match l.get("ty").and_then(Value::as_u64) {
            // The export's own solid is the stage colour behind the movie.
            Some(1) if l.get("nm").and_then(Value::as_str) == Some("Stage") => self.stage = true,
            Some(1) => self.solids = true,
            Some(2) => self.images = true,
            Some(5) => self.texts = true,
            _ => {}
        }
        // A mask the writer draws as a path is `masksProperties`; a soft one (alpha or luminance) is a
        // track matte: a `td` layer over the `tt` layer it mattes.
        self.masks |= listed("masksProperties") || flag("td") || flag("tt");
        self.effects |= listed("ef");
        self.three_d |= flag("ddd");
        self.auto_orient |= flag("ao");
        self.time_remap |= l.get("tm").is_some();
        self.time_stretch |= l.get("sr").and_then(Value::as_f64).is_some_and(|s| (s - 1.0).abs() > 1e-9);
        self.shapes(l.get("shapes"));
    }

    fn shapes(&mut self, items: Option<&Value>) {
        for item in items.and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            match item.get("ty").and_then(Value::as_str) {
                Some("mm") => self.merge_paths = true,
                // A polystar is a star with `sy` 1 and a polygon with 2.
                Some("sr") if item.get("sy").and_then(Value::as_u64) != Some(2) => self.stars = true,
                Some("gs") => self.gradient_strokes = true,
                Some("rp") => self.repeaters = true,
                Some("gr") => self.shapes(item.get("it")),
                _ => {}
            }
        }
    }

    fn words(&self) -> Vec<String> {
        [
            (self.stage, "the stage colour as a background (export it without one)"),
            (self.solids, "a solid layer"),
            (self.images, "an image"),
            (self.texts, "a text layer"),
            (self.masks, "a mask"),
            (self.effects, "a layer effect"),
            (self.expressions, "an expression"),
            (self.three_d, "a 3D layer"),
            (self.auto_orient, "an auto-oriented layer"),
            (self.time_remap, "time remapping"),
            (self.time_stretch, "a time-stretched layer"),
            (self.merge_paths, "merged paths"),
            (self.stars, "a star shape"),
            (self.gradient_strokes, "a gradient stroke"),
            (self.repeaters, "a repeater"),
        ]
        .into_iter()
        .filter(|(on, _)| *on)
        .map(|(_, what)| format!("it holds {what}, which a sticker can't"))
        .collect()
    }
}

/// Whether any property carries an expression: Lottie keeps one as text under `x`.
fn has_expression(v: &Value) -> bool {
    match v {
        Value::Object(m) => m.get("x").is_some_and(Value::is_string) || m.values().any(has_expression),
        Value::Array(a) => a.iter().any(has_expression),
        _ => false,
    }
}

//! Animated stickers (`.tgs`, #756): a movie that keeps the sticker rules becomes a gzipped,
//! marked Lottie; one that breaks any is refused with every rule it breaks, and nothing is
//! written.

use super::*;
use crate::sticker::{MAX_BYTES, content_problems, tgs};
use anicraft_doc::sample;
use serde_json::{Value, json};

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn temp(tag: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("anicraft-sticker-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// The demo on a sticker's stage: 512 × 512 at 60 fps (its 48 frames play 0.8 s).
fn sticker_stage() -> Session {
    let mut doc = sample::demo();
    doc.stage.width = 512;
    doc.stage.height = 512;
    doc.stage.fps = 60.0;
    Session::new(doc)
}

/// The JSON inside a .tgs, read the way RFC 1952 lays it out.
fn unpack(file: &[u8]) -> Value {
    assert_eq!(&file[..3], &[0x1f, 0x8b, 8], "gzip, deflate");
    let body = &file[10..file.len() - 8];
    let data = miniz_oxide::inflate::decompress_to_vec(body).expect("deflate data");
    let tail = &file[file.len() - 8..];
    assert_eq!(u32::from_le_bytes(tail[..4].try_into().unwrap()), anicraft_xfl::zip::crc32(&data), "its CRC-32");
    assert_eq!(u32::from_le_bytes(tail[4..].try_into().unwrap()) as usize, data.len(), "its length");
    serde_json::from_slice(&data).expect("JSON")
}

#[test]
fn a_movie_that_keeps_the_rules_becomes_a_sticker() {
    let dir = temp("ok");
    let path = dir.join("wave.tgs");
    let mut s = sticker_stage();
    let v = run(&mut s, "file.export_lottie", json!({"path": path.display().to_string()}));
    let file = std::fs::read(&path).unwrap();
    assert_eq!(v["bytes"].as_u64(), Some(file.len() as u64));
    assert!(v["sticker"].as_bool().unwrap() && file.len() <= MAX_BYTES && file.len() < v["json_bytes"].as_u64().unwrap() as usize, "{v}");
    assert!(v["not_checked"].as_array().is_some_and(|a| !a.is_empty()), "says what it can't check");
    let lottie = unpack(&file);
    assert_eq!((lottie["tgs"].as_u64(), lottie["w"].as_u64(), lottie["h"].as_u64(), lottie["fr"].as_f64()), (Some(1), Some(512), Some(512), Some(60.0)));
    // The same movie as a .json is the plain Lottie, unmarked and not packed.
    let plain = dir.join("wave.json");
    let v = run(&mut s, "file.export_lottie", json!({"path": plain.display().to_string()}));
    let text = std::fs::read_to_string(&plain).unwrap();
    assert!(!v["sticker"].as_bool().unwrap() && serde_json::from_str::<Value>(&text).unwrap().get("tgs").is_none());
    let mut marked = lottie;
    marked.as_object_mut().unwrap().remove("tgs");
    assert_eq!(marked, serde_json::from_str::<Value>(&text).unwrap(), "the sticker holds the same animation");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_movie_that_breaks_the_rules_is_refused_with_each_one_and_nothing_written() {
    let dir = temp("refused");
    let path = dir.join("big.tgs");
    // The demo as it is: 1280 × 720 at 24 fps.
    let mut s = Session::new(sample::demo());
    let e = s.execute("file.export_lottie", &json!({"path": path.display().to_string()})).unwrap_err().to_string();
    assert!(e.contains("1280 × 720") && e.contains("24 fps"), "{e}");
    assert!(!path.exists());
    // On a sticker's stage: too long, and with the stage colour behind it.
    let mut s = sticker_stage();
    let e = s.execute("file.export_lottie", &json!({"path": path.display().to_string(), "background": true})).unwrap_err().to_string();
    assert!(e.contains("stage colour") && !e.contains("fps"), "{e}");
    // A rate a hair off 60 would be written as 59.999: refused.
    let mut near = sticker_stage();
    near.doc.stage.fps = 59.9991;
    let e = near.execute("file.export_lottie", &json!({"path": path.display().to_string()})).unwrap_err().to_string();
    assert!(e.contains("59.9991 fps"), "{e}");
    let mut long = sample::stress(1, 1, 200);
    long.stage = s.doc.stage;
    let mut s = Session::new(long);
    let frames = s.doc.frame_count();
    let e = s.execute("file.export_lottie", &json!({"path": path.display().to_string()})).unwrap_err().to_string();
    assert!(frames > 180 && e.contains("at most 3 s"), "{frames} frames: {e}");
    // At 60 fps 180 frames play 3 s, which fits; 181 don't.
    run(&mut s, "file.export_lottie", json!({"path": path.display().to_string(), "from": 0, "to": 179}));
    assert!(path.exists());
    let e = s.execute("file.export_lottie", &json!({"path": dir.join("181.tgs").display().to_string(), "from": 0, "to": 180})).unwrap_err().to_string();
    assert!(e.contains("181 frames"), "{e}");
    // The length is counted at a sticker's rate: 120 frames at 30 fps are refused for the rate
    // only, since at 60 fps they play 2 s.
    let mut slow = sample::stress(1, 1, 120);
    slow.stage = anicraft_doc::Stage { fps: 30.0, ..s.doc.stage };
    let e = Session::new(slow).execute("file.export_lottie", &json!({"path": dir.join("slow.tgs").display().to_string()})).unwrap_err().to_string();
    assert!(e.contains("30 fps") && !e.contains("frames, and"), "{e}");
    // A masked shape: masks are among what a sticker can't hold.
    let mut s = Session::default();
    s.doc.stage = anicraft_doc::Stage { width: 512, height: 512, fps: 60.0, ..s.doc.stage };
    run(&mut s, "draw.rect", json!({"x": 0, "y": 0, "w": 200, "h": 200, "fill": "#3366ff"}));
    let mask = run(&mut s, "layer.new", json!({"name": "Mask"}))["layer"].clone();
    run(&mut s, "draw.ellipse", json!({"x": 50, "y": 50, "w": 40, "h": 40}));
    run(&mut s, "layer.toggle_mask", json!({}));
    let masked = dir.join("masked.tgs");
    let e = s.execute("file.export_lottie", &json!({"path": masked.display().to_string()})).unwrap_err().to_string();
    assert!(e.contains("a mask"), "{e}");
    assert!(!masked.exists());
    // A soft mask is written as a track matte, not a mask path: refused all the same.
    for mode in ["alpha", "luminance"] {
        run(&mut s, "layer.set_mask", json!({"layer": mask, "mask": mode}));
        let e = s.execute("file.export_lottie", &json!({"path": masked.display().to_string()})).unwrap_err().to_string();
        assert!(e.contains("a mask"), "{mode}: {e}");
        assert!(!masked.exists());
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn the_content_check_names_each_thing_a_sticker_cant_hold() {
    // The export's own output passes.
    let s = sticker_stage();
    let out = anicraft_render::lottie::to_lottie(&s.doc, "ok", 0, 47, false);
    assert_eq!(content_problems(&serde_json::from_str(&out.json).unwrap()), Vec::<String>::new());
    // Each kind is named once, also inside a precomposition.
    let layer = |extra: Value| {
        let mut l = json!({"ty": 4, "ddd": 0, "sr": 1, "ao": 0, "shapes": []});
        l.as_object_mut().unwrap().extend(extra.as_object().unwrap().clone());
        l
    };
    let lottie = json!({
        "layers": [
            layer(json!({"ty": 1, "nm": "Backdrop"})),
            layer(json!({"ty": 5})),
            layer(json!({"masksProperties": [{"mode": "a"}]})),
            // A soft mask: the matte layer over the layer it mattes.
            layer(json!({"td": 1})),
            layer(json!({"tt": 3})),
            layer(json!({"ef": [{"ty": 5}]})),
            layer(json!({"ddd": 1, "ao": 1, "sr": 2, "tm": {"a": 0, "k": 0}})),
            layer(json!({"ks": {"o": {"a": 0, "k": 100, "x": "value * 2"}}})),
            layer(json!({"shapes": [{"ty": "gr", "it": [{"ty": "mm"}, {"ty": "sr", "sy": 1}, {"ty": "gs"}, {"ty": "rp"}, {"ty": "sr", "sy": 2}]}]})),
        ],
        "assets": [{"id": "img", "p": "photo.png"}, {"id": "comp", "layers": [layer(json!({"ty": 2}))]}],
    });
    let found = content_problems(&lottie);
    for what in ["a solid layer", "an image", "a text layer", "a mask", "a layer effect", "an expression", "a 3D layer", "an auto-oriented layer", "time remapping", "a time-stretched layer", "merged paths", "a star shape", "a gradient stroke", "a repeater"] {
        assert_eq!(found.iter().filter(|p| p.contains(what)).count(), 1, "{what}: {found:?}");
    }
    assert!(!found.iter().any(|p| p.contains("stage colour")), "a solid of its own is not the stage");
    // The writer keeps x and y apart under `x` as numbers and keys, and mask expansion too:
    // only text under `x` is an expression.
    let separated = json!({"layers": [layer(json!({"ks": {"p": {"s": true, "x": {"a": 0, "k": 10}, "y": {"a": 0, "k": 20}}, "o": {"x": [0.5], "k": 100}}}))]});
    assert_eq!(content_problems(&separated), Vec::<String>::new());
}

#[test]
fn the_marker_leaves_the_rest_as_written() {
    let text = r#"{"v":"5.7.0","fr":60,"layers":[]}"#;
    let v = unpack(&tgs(text));
    assert_eq!(v, json!({"tgs": 1, "v": "5.7.0", "fr": 60, "layers": []}));
    assert_eq!(unpack(&tgs("{}")), json!({"tgs": 1}));
}

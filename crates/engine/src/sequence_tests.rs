//! Import Image Sequence (P-037): a numbered run becomes keyframes in natural order, within the
//! import limits, in one undo step; a bad file leaves the document alone.

use super::*;
use crate::cmds_sequence;
use anicraft_doc::{Bitmap, BitmapId, ElementKind};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Dir(PathBuf);
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn dir(tag: &str) -> Dir {
    let d = std::env::temp_dir().join(format!("anicraft-sequence-{tag}-{}-{}", std::process::id(), crate::vfs::random_suffix()));
    std::fs::create_dir_all(&d).unwrap();
    Dir(d)
}

/// A PNG `w` × 2 (the width tells the pictures apart).
fn png(dir: &Dir, name: &str, w: u32) -> String {
    let b = Bitmap::from_rgba(BitmapId(1), "p", w, 2, vec![200; (w * 2 * 4) as usize]).unwrap();
    let path = dir.0.join(name);
    std::fs::write(&path, b.png.as_slice()).unwrap();
    path.display().to_string()
}

fn run(s: &mut Session, p: Value) -> Value {
    match s.execute("file.import_image_sequence", &p) {
        Ok(v) => v,
        Err(e) => panic!("{p}: {e}"),
    }
}

fn snap(doc: &anicraft_doc::Document) -> String {
    serde_json::to_string(doc).unwrap()
}

/// (first frame, frames, picture width, left edge) of every keyframe with a picture on the
/// active layer.
fn keys(s: &Session) -> Vec<(u32, u32, u32, f32)> {
    let layer = s.active_layer().unwrap();
    layer
        .keyframes
        .iter()
        .filter_map(|k| {
            let el = k.elements.first()?;
            let ElementKind::Shape(shape) = &el.kind else { return None };
            let Some(anicraft_doc::Paint::Bitmap { bitmap, .. }) = shape.fill else { return None };
            let b = s.doc.bitmaps.iter().find(|b| b.id == bitmap)?;
            Some((k.start, k.duration, b.width, el.transform.apply(anicraft_geom::Vec2::new(0.0, 0.0)).x))
        })
        .collect()
}

fn widths(s: &Session) -> Vec<u32> {
    keys(s).iter().map(|k| k.2).collect()
}

#[test]
fn a_run_picked_from_the_middle_comes_in_natural_order() {
    // Unpadded: "2" before "10".
    let d = dir("unpadded");
    for n in [1, 2, 10, 11] {
        png(&d, &format!("walk{n}.png"), n);
    }
    let middle = d.0.join("walk10.png").display().to_string();
    // Neither another name, nor another extension, nor a name without a number is in the run.
    png(&d, "run3.png", 30);
    png(&d, "walk3.bmp", 31);
    png(&d, "walk.png", 32);
    png(&d, "walk3x.png", 33);
    let mut s = Session::default();
    let out = run(&mut s, json!({"path": middle, "gaps": true}));
    assert_eq!(widths(&s), [1, 2, 10, 11]);
    assert_eq!(out["missing"], 7, "3 to 9");
    assert!(out["note"].as_str().unwrap().contains('7'), "{out}");
    assert_eq!(s.active_layer().unwrap().name, "walk");

    // Padded, and an extension in another case.
    let d = dir("padded");
    png(&d, "f_0008.PNG", 8);
    png(&d, "f_0009.png", 9);
    let picked = png(&d, "f_0010.png", 10);
    let mut s = Session::default();
    let out = run(&mut s, json!({"path": picked}));
    assert_eq!(widths(&s), [8, 9, 10]);
    assert_eq!((out["missing"].as_u64(), out["note"].is_null()), (Some(0), true), "{out}");
    assert_eq!(s.active_layer().unwrap().name, "f");
}

#[test]
fn pictures_land_from_the_playhead_each_at_its_own_size_in_one_step_and_are_saved() {
    let d = dir("place");
    png(&d, "a1.png", 4);
    let picked = png(&d, "a2.png", 20);
    let mut s = Session { frame: 5, ..Default::default() };
    let before = snap(&s.doc);
    let layers = s.timeline().layers.len();
    let out = run(&mut s, json!({"path": picked, "step": 3}));
    let middle = s.doc.stage.width as f32 * 0.5;
    assert_eq!(keys(&s), [(5, 3, 4, middle - 2.0), (8, 3, 20, middle - 10.0)]);
    assert_eq!((out["frames"].as_u64(), out["from"].as_u64()), (Some(2), Some(5)));
    assert_eq!(s.timeline().layers.len(), layers + 1);

    let file = d.0.join("seq.anicraft").display().to_string();
    s.execute("file.save", &json!({"path": file})).unwrap();
    let mut again = Session::default();
    again.execute("file.open", &json!({"path": file})).unwrap();
    assert_eq!(again.doc.bitmaps.len(), 2);
    assert!(again.doc.bitmaps.iter().all(|b| b.pixels().is_some()));

    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(snap(&s.doc), before, "one undo step");
}

#[test]
fn listed_files_are_put_in_number_order() {
    let d = dir("paths");
    let paths: Vec<String> = [10, 2, 1].iter().map(|n| png(&d, &format!("p{n}.png"), *n)).collect();
    let mut s = Session::default();
    run(&mut s, json!({"paths": paths}));
    assert_eq!(widths(&s), [1, 2, 10]);
}

#[test]
fn a_file_without_a_sequence_is_refused_with_what_is_needed() {
    let d = dir("alone");
    let plain = png(&d, "plain.png", 1);
    let alone = png(&d, "only1.png", 1);
    let mut s = Session::default();
    let before = snap(&s.doc);
    for (p, says) in [(json!({"path": plain}), "no number"), (json!({"path": alone}), "only picture"), (json!({"paths": []}), "paths"), (json!({}), "one of the two")] {
        let e = s.execute("file.import_image_sequence", &p).unwrap_err().to_string();
        assert!(e.contains(says), "{p}: {e}");
    }
    assert_eq!(snap(&s.doc), before);
}

#[test]
fn a_bad_file_is_named_and_nothing_changes() {
    let d = dir("corrupt");
    let first = png(&d, "c1.png", 2);
    let mut bytes = std::fs::read(&first).unwrap();
    bytes.truncate(bytes.len() / 2);
    std::fs::write(d.0.join("c2.png"), &bytes).unwrap();
    let mut s = Session::default();
    let before = snap(&s.doc);
    let e = s.execute("file.import_image_sequence", &json!({"path": first})).unwrap_err().to_string();
    assert!(e.contains("c2.png"), "{e}");

    // Over the file size limit: refused without being read.
    std::fs::File::create(d.0.join("c2.png")).unwrap().set_len(crate::cmds_file::MAX_IMPORT_BYTES + 1).unwrap();
    let e = s.execute("file.import_image_sequence", &json!({"path": first})).unwrap_err().to_string();
    assert!(e.contains("c2.png") && e.contains("too large"), "{e}");
    assert_eq!(snap(&s.doc), before);
    assert!(!s.can_undo());
}

#[test]
fn limits_leave_the_rest_out_and_say_so() {
    let d = dir("limits");
    for n in 1..=4 {
        png(&d, &format!("l{n}.png"), n);
    }
    let picked = d.0.join("l1.png").display().to_string();
    // Room on the timeline for two pictures of two frames.
    let mut s = Session { frame: MAX_FRAME - 3, ..Default::default() };
    let out = run(&mut s, json!({"path": picked, "step": 2}));
    assert_eq!((out["frames"].as_u64(), out["truncated"].as_bool()), (Some(2), Some(true)), "{out}");
    assert_eq!(widths(&s), [1, 2]);
    assert!(out["note"].as_str().unwrap().contains("left out"));

    // Decoded memory: widths 1, 2, 3, 4 at 2 high are 8, 16, 24, 32 bytes.
    let s = Session::default();
    let mut req = cmds_sequence::request(&s, &json!({"path": picked})).unwrap();
    req.budget = 48;
    assert_eq!(cmds_sequence::prepare(&req, None).unwrap().bitmaps.len(), 3);

    // The layer limit and the end of the timeline, before anything is read.
    let mut s = Session { frame: MAX_FRAME, ..Default::default() };
    assert!(s.execute("file.import_image_sequence", &json!({"path": picked, "step": 2})).is_err());
    let mut s = Session::default();
    let scene = Arc::make_mut(&mut s.doc.scenes[0]);
    let layer = scene.timeline.layers[0].clone();
    while scene.timeline.layers.len() < 1000 {
        scene.timeline.layers.push(layer.clone());
    }
    let e = cmds_sequence::request(&s, &json!({"path": picked})).unwrap_err().to_string();
    assert!(e.contains("too many layers"), "{e}");
}

#[test]
fn the_last_frames_of_the_timeline_take_pictures() {
    let d = dir("end");
    png(&d, "e1.png", 1);
    let picked = png(&d, "e2.png", 2);
    // `MAX_FRAME` is the last frame: one picture of two frames fits before it, one of one on it.
    for (frame, step) in [(MAX_FRAME - 1, 2), (MAX_FRAME, 1)] {
        let mut s = Session { frame, ..Default::default() };
        assert_eq!(run(&mut s, json!({"path": picked, "step": step}))["frames"], 1);
        assert_eq!(keys(&s).iter().map(|k| (k.0, k.1)).collect::<Vec<_>>(), [(frame, step)]);
    }
}

#[test]
fn an_open_group_refuses_before_anything_is_read() {
    let d = dir("group");
    png(&d, "g1.png", 1);
    let picked = png(&d, "g2.png", 2);
    let mut s = Session::default();
    s.execute("draw.rect", &json!({"x": 10, "y": 10, "w": 20, "h": 20})).unwrap();
    s.execute("modify.group", &json!({})).unwrap();
    s.execute("symbol.edit", &json!({})).unwrap();
    assert!(s.editing_group());
    let before = snap(&s.doc);
    let asked = cmds_sequence::request(&s, &json!({"path": picked})).map(|_| ()).unwrap_err().to_string();
    assert!(asked.contains("group"), "{asked}");
    // Video has the same place to go wrong.
    for id in ["file.import_image_sequence", "file.import_video"] {
        let e = s.execute(id, &json!({"path": picked})).unwrap_err().to_string();
        assert!(e.contains("group"), "{id}: {e}");
    }
    assert_eq!(snap(&s.doc), before);
}

/// The pictures read as the editor reads them, ahead of the command.
fn read_ahead(s: &Session, p: &Value) -> cmds_sequence::Prepared {
    cmds_sequence::prepare(&cmds_sequence::request(s, p).unwrap(), None).unwrap()
}

#[test]
fn pictures_read_ahead_are_used_as_read_where_they_were_asked_for() {
    let d = dir("staged");
    png(&d, "r1.png", 1);
    let picked = png(&d, "r2.png", 2);
    let p = json!({"path": picked});
    let mut s = Session::default();
    s.staged_sequence = Some(read_ahead(&s, &p));
    // The folder changes and the playhead moves while the result waits.
    png(&d, "r3.png", 3);
    std::fs::remove_file(d.0.join("r1.png")).unwrap();
    s.set_frame(7);
    assert_eq!(run(&mut s, p)["from"], 0);
    assert_eq!(keys(&s).iter().map(|k| (k.0, k.2)).collect::<Vec<_>>(), [(0, 1), (1, 2)]);
}

#[test]
fn pictures_read_for_another_document_or_timeline_are_refused() {
    let d = dir("moved");
    png(&d, "n1.png", 1);
    let picked = png(&d, "n2.png", 2);
    let p = json!({"path": picked});
    let changes: [(&str, Value, &str); 2] = [("file.new", json!({"confirm": true}), "another document"), ("scene.new", json!({}), "another timeline")];
    for (id, params, says) in changes {
        let mut s = Session::default();
        let ready = read_ahead(&s, &p);
        s.execute(id, &params).unwrap();
        let before = snap(&s.doc);
        s.staged_sequence = Some(ready);
        let e = s.execute("file.import_image_sequence", &p).unwrap_err().to_string();
        assert!(e.contains(says), "{id}: {e}");
        assert_eq!(snap(&s.doc), before, "{id}");
    }
}

#[test]
fn pictures_land_only_in_the_scene_they_were_read_for() {
    let d = dir("scene");
    png(&d, "s1.png", 1);
    let picked = png(&d, "s2.png", 2);
    let p = json!({"path": picked});
    // Two scenes, the first one open.
    let two = || {
        let mut s = Session::default();
        s.execute("scene.new", &json!({})).unwrap();
        s.execute("scene.select", &json!({"scene": 0})).unwrap();
        s
    };
    // Deleted: the other scene takes its index.
    let mut s = two();
    let ready = read_ahead(&s, &p);
    s.execute("scene.delete", &json!({"scene": 0})).unwrap();
    let before = snap(&s.doc);
    s.staged_sequence = Some(ready);
    let e = s.execute("file.import_image_sequence", &p).unwrap_err().to_string();
    assert!(e.contains("another timeline"), "{e}");
    assert_eq!(snap(&s.doc), before);
    // Only moved: it is the same scene at another index.
    let mut s = two();
    s.staged_sequence = Some(read_ahead(&s, &p));
    s.execute("scene.move_down", &json!({})).unwrap();
    assert_eq!(run(&mut s, p.clone())["frames"], 2);
}

#[test]
fn a_number_too_large_to_count_is_refused_by_name() {
    let d = dir("huge");
    let picked = png(&d, "h1.png", 1);
    png(&d, "h99999999999999999999.png", 2);
    let s = Session::default();
    let e = cmds_sequence::request(&s, &json!({"path": picked})).map(|_| ()).unwrap_err().to_string();
    assert!(e.contains("h99999999999999999999.png") && e.contains("too large"), "{e}");
}

#[test]
fn a_folder_too_full_to_list_is_refused_pointing_to_paths() {
    let d = dir("full");
    png(&d, "f1.png", 1);
    png(&d, "f2.png", 2);
    let picked = png(&d, "f3.png", 3);
    assert_eq!(cmds_sequence::run_of(Path::new(&picked), 3, None).unwrap().files.len(), 3);
    let e = cmds_sequence::run_of(Path::new(&picked), 2, None).unwrap_err().to_string();
    assert!(e.contains("'paths'"), "{e}");
}

#[test]
fn the_folder_is_looked_at_only_by_the_half_that_runs_on_another_thread() {
    let d = dir("halves");
    let picked = png(&d, "h1.png", 1);
    let s = Session::default();
    // Not there yet: the quick half doesn't ask the disk.
    let late = cmds_sequence::ask(&s, &json!({"path": d.0.join("nowhere").join("h1.png")})).unwrap();
    assert!(cmds_sequence::find(late, None).unwrap_err().to_string().contains("not a file"));
    let asked = cmds_sequence::ask(&s, &json!({"path": picked, "gaps": true})).unwrap();
    assert!(asked.files.is_empty());
    assert_eq!(asked.name, "h");
    png(&d, "h3.png", 3);
    // Cancel stops the search too.
    let job = publish::Control::default();
    job.cancel();
    assert!(matches!(cmds_sequence::find(asked.clone(), Some(&job)), Err(EngineError::Cancelled)));
    let found = cmds_sequence::find(asked, None).unwrap();
    assert_eq!((found.files.len(), found.missing), (2, 1));
    assert_eq!(found, cmds_sequence::request(&s, &json!({"path": picked, "gaps": true})).unwrap());
}

#[test]
fn a_cancelled_import_changes_nothing() {
    let d = dir("cancel");
    png(&d, "k1.png", 1);
    let picked = png(&d, "k2.png", 2);
    let mut s = Session::default();
    let before = snap(&s.doc);
    let job = Arc::new(publish::Control::default());
    job.cancel();
    s.job = Some(job);
    assert!(matches!(s.execute("file.import_image_sequence", &json!({"path": picked})), Err(EngineError::Cancelled)));
    assert_eq!(snap(&s.doc), before);
}

#[test]
fn in_memory_the_run_is_found_among_the_files_put_there() {
    std::thread::spawn(|| {
        crate::vfs::use_memory();
        let b = Bitmap::from_rgba(BitmapId(1), "p", 2, 2, vec![9; 16]).unwrap();
        for name in ["in/m1.png", "in/m2.png"] {
            crate::vfs::put(Path::new(name), b.png.to_vec()).unwrap();
        }
        let mut s = Session::default();
        assert_eq!(run(&mut s, json!({"path": "in/m2.png"}))["frames"], 2);
    })
    .join()
    .unwrap();
}

#[test]
fn strict_takes_only_the_contiguous_block_around_the_picked_file() {
    let d = dir("strict-block");
    for n in [1, 2, 5, 6, 7, 10, 11] {
        png(&d, &format!("walk{n}.png"), n);
    }
    let picked = d.0.join("walk6.png").display().to_string();
    // Default (strict, from first of block): only 5, 6, 7 with 0 missing.
    let mut s = Session::default();
    let out = run(&mut s, json!({"path": picked}));
    assert_eq!(widths(&s), [5, 6, 7]);
    assert_eq!((out["missing"].as_u64(), out["note"].is_null()), (Some(0), true), "{out}");

    // start: "picked" (strict): 6, 7 with 0 missing.
    let mut s = Session::default();
    let out = run(&mut s, json!({"path": picked, "start": "picked"}));
    assert_eq!(widths(&s), [6, 7]);
    assert_eq!((out["missing"].as_u64(), out["note"].is_null()), (Some(0), true), "{out}");

    // gaps: true, start: "first": 1, 2, 5, 6, 7, 10, 11 with missing 4 (3, 4, 8, 9).
    let mut s = Session::default();
    let out = run(&mut s, json!({"path": picked, "gaps": true}));
    assert_eq!(widths(&s), [1, 2, 5, 6, 7, 10, 11]);
    assert_eq!(out["missing"], 4);

    // gaps: true, start: "picked": 6, 7, 10, 11 with missing 2 (8, 9).
    let mut s = Session::default();
    let out = run(&mut s, json!({"path": picked, "start": "picked", "gaps": true}));
    assert_eq!(widths(&s), [6, 7, 10, 11]);
    assert_eq!(out["missing"], 2);
}

#[test]
fn equal_numbers_with_other_padding_stay_in_the_strict_block() {
    let d = dir("dup-padding");
    png(&d, "dup01.png", 10);
    let picked = png(&d, "dup1.png", 11);
    png(&d, "dup2.png", 12);
    png(&d, "dup5.png", 15);
    let mut s = Session::default();
    let out = run(&mut s, json!({"path": picked}));
    assert_eq!(widths(&s), [10, 11, 12]);
    assert_eq!(out["missing"], 0);
    // Pure Run::select matches without listing the folder again.
    let found = cmds_sequence::find_run(Path::new(&picked), None).unwrap();
    let (strict_all, m0) = found.select(false, true);
    let (strict_from, m1) = found.select(true, true);
    let (gapped_all, m2) = found.select(false, false);
    assert_eq!((strict_all.len(), m0), (3, 0));
    assert_eq!((strict_from.len(), m1), (2, 0));
    assert_eq!((gapped_all.len(), m2), (4, 2));
}

#[test]
fn strict_with_only_gapped_neighbours_names_gaps_true() {
    let d = dir("only-gapped");
    png(&d, "step10.png", 10);
    let picked = png(&d, "step20.png", 20);
    png(&d, "step30.png", 30);
    let mut s = Session::default();
    let before = snap(&s.doc);
    let e = s.execute("file.import_image_sequence", &json!({"path": picked})).unwrap_err().to_string();
    assert!(e.contains("skip") && e.contains("gaps: true"), "{e}");
    assert_eq!(snap(&s.doc), before);
    // With gaps: true it imports the whole run in one undo step.
    let out = run(&mut s, json!({"path": picked, "gaps": true}));
    assert_eq!(widths(&s), [10, 20, 30]);
    assert_eq!(out["missing"], 18);
    s.execute("edit.undo", &json!({})).unwrap();
    assert_eq!(snap(&s.doc), before, "one undo step");
}

#[test]
fn start_and_gaps_are_validated_and_refused_with_paths() {
    let d = dir("bad-params");
    let p1 = png(&d, "b1.png", 1);
    let p2 = png(&d, "b2.png", 2);
    let mut s = Session::default();
    for bad in [
        json!({"paths": [p1, p2], "start": "picked"}),
        json!({"paths": [p1, p2], "gaps": true}),
        json!({"paths": [p1, p2], "start": "first", "gaps": false}),
        json!({"path": p1, "start": "middle"}),
        json!({"path": p1, "start": 2}),
        json!({"path": p1, "gaps": "yes"}),
    ] {
        let err = s.execute("file.import_image_sequence", &bad).unwrap_err();
        assert!(matches!(err, EngineError::Param(_)), "{bad}: {err:?}");
    }
}

#[test]
fn resolved_run_matches_request_and_lands_with_final_params() {
    let d = dir("resolve");
    for n in [10, 20, 30] {
        png(&d, &format!("r{n}.png"), n);
    }
    let picked = d.0.join("r20.png").display().to_string();
    let mut s = Session::default();
    let found = cmds_sequence::find_run(Path::new(&picked), None).unwrap();
    let params = json!({"path": picked, "start": "picked", "gaps": true});
    let asked = cmds_sequence::ask(&s, &params).unwrap();
    let resolved = cmds_sequence::resolve(asked, &found).unwrap();
    assert_eq!(resolved, cmds_sequence::request(&s, &params).unwrap());
    s.staged_sequence = Some(cmds_sequence::prepare(&resolved, None).unwrap());
    let out = run(&mut s, params);
    assert_eq!(widths(&s), [20, 30]);
    assert_eq!(out["missing"], 9);
}

#[test]
fn stored_picture_files_are_bounded_across_the_whole_run() {
    let d = dir("stored");
    for n in 1..=3 {
        png(&d, &format!("b{n}.png"), n);
    }
    let picked = d.0.join("b1.png").display().to_string();
    let req = cmds_sequence::request(&Session::default(), &json!({"path": picked})).unwrap();
    let total: u64 = (1..=3).map(|n| std::fs::metadata(d.0.join(format!("b{n}.png"))).unwrap().len()).sum();
    // The files' bytes together fit exactly; one byte less refuses the run, not just its last picture.
    let mut fits = req.clone();
    fits.stored_budget = total;
    assert_eq!(cmds_sequence::prepare(&fits, None).unwrap().bitmaps.len(), 3);
    let mut short = req;
    short.stored_budget = total - 1;
    let e = cmds_sequence::prepare(&short, None).map(|_| ()).unwrap_err().to_string();
    assert!(e.contains("in memory") && e.contains("refused"), "{e}");
}

#[test]
fn pictures_read_before_a_scene_is_undone_and_made_again_are_refused() {
    let d = dir("undo-scene");
    png(&d, "u1.png", 1);
    let picked = png(&d, "u2.png", 2);
    let p = json!({"path": picked});
    let mut s = Session::default();
    s.execute("scene.new", &json!({})).unwrap();
    let ready = read_ahead(&s, &p);
    // Undo gives back the layer ids, so the next scene's layer can take the id the first one had.
    s.execute("edit.undo", &json!({})).unwrap();
    s.execute("scene.new", &json!({})).unwrap();
    let before = snap(&s.doc);
    s.staged_sequence = Some(ready);
    let e = s.execute("file.import_image_sequence", &p).unwrap_err().to_string();
    assert!(e.contains("another timeline"), "{e}");
    assert_eq!(snap(&s.doc), before);
}

#[test]
fn pictures_read_survive_ordinary_layer_replacement_in_their_scene() {
    let d = dir("replace");
    png(&d, "v1.png", 1);
    let picked = png(&d, "v2.png", 2);
    let p = json!({"path": picked});
    let mut s = Session::default();
    s.staged_sequence = Some(read_ahead(&s, &p));
    // A new layer is added and the original deleted: still the same scene.
    let original = s.timeline().layers[0].id.0;
    s.execute("layer.new", &json!({})).unwrap();
    s.execute("layer.delete", &json!({"layer": original})).unwrap();
    assert_eq!(run(&mut s, p)["frames"], 2);
}

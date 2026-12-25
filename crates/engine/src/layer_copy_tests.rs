//! Copy, Paste and Duplicate Layers (#979): what a copy keeps, where it lands, and the Library
//! items it takes into another document.

use crate::Session;
use anicraft_doc::{ElementKind, FrameSound, LayerId, LayerKind, MAX_LAYER_DEPTH, Sound, SoundId, Timeline};
use anicraft_geom::Affine;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id} {p}: {e}"))
}

fn made(v: &Value) -> LayerId {
    LayerId(v["layer"].as_u64().unwrap())
}

fn new_layer(s: &mut Session, name: &str) -> LayerId {
    made(&run(s, "layer.new", json!({"name": name})))
}

fn new_folder(s: &mut Session, name: &str) -> LayerId {
    made(&run(s, "layer.new_folder", json!({"name": name})))
}

/// The stack top down, each name indented by a dot per level of nesting.
fn stack(s: &Session) -> Vec<String> {
    let tl = s.timeline();
    (0..tl.layers.len()).map(|i| format!("{}{}", ".".repeat(tl.depth(i)), tl.layers[i].name)).collect()
}

/// Plain layers, top down: C, B, A.
fn three() -> (Session, [LayerId; 3]) {
    let mut s = Session::default();
    let a = s.layer;
    run(&mut s, "layer.rename", json!({"name": "A"}));
    let b = new_layer(&mut s, "B");
    let c = new_layer(&mut s, "C");
    (s, [a, b, c])
}

/// A 40 × 40 box on `layer` with its corner at `x`, 100.
fn draw_box(s: &mut Session, layer: LayerId, x: f32) {
    run(s, "layer.select", json!({"layer": layer.0}));
    run(s, "draw.rect", json!({"x": x, "y": 100, "w": 40, "h": 40, "object": true}));
}

/// Where the artwork of `layer` shows on the stage at `frame`.
fn shown(s: &Session, layer: LayerId, frame: u32) -> Affine {
    let l = s.timeline().layer(layer).unwrap();
    let k = &l.keyframes[l.keyframe_index_at(frame).unwrap()];
    s.timeline().rig_space(layer, frame, s.doc.stage.fps).mul(&k.elements[0].transform)
}

fn unique_ids(s: &Session) {
    let layers: Vec<LayerId> = s.timeline().layers.iter().map(|l| l.id).collect();
    assert_eq!(layers.iter().collect::<HashSet<_>>().len(), layers.len(), "layer ids");
    let mut owner = std::collections::HashMap::new();
    for l in &s.timeline().layers {
        for e in l.keyframes.iter().flat_map(|k| &k.elements) {
            assert_eq!(*owner.entry(e.id).or_insert(l.id), l.id, "an element id on two layers");
        }
    }
}

#[test]
fn duplicated_layers_keep_their_frames_and_land_together_in_one_undo_step() {
    let (mut s, [a, _, c]) = three();
    draw_box(&mut s, a, 10.0);
    run(&mut s, "timeline.insert_keyframe", json!({"frame": 9}));
    run(&mut s, "timeline.create_tween", json!({"frame": 0}));
    run(&mut s, "timeline.set_label", json!({"frame": 9, "label": "end"}));
    run(&mut s, "layer.toggle_lock", json!({"layer": c.0}));
    let before = s.doc.clone();
    let v = run(&mut s, "layer.duplicate", json!({"layers": [a.0, c.0]}));
    assert_eq!(stack(&s), ["C", "A", "C", "B", "A"]);
    unique_ids(&s);
    assert_eq!(
        s.picked_layers().iter().map(|l| l.0).collect::<Vec<_>>(),
        v["layers"].as_array().unwrap().iter().map(|x| x.as_u64().unwrap()).collect::<Vec<_>>(),
        "the copies are selected"
    );
    let tl = s.timeline();
    assert!(tl.layers[0].locked);
    let (copy, was) = (&tl.layers[1], tl.layer(a).unwrap());
    assert_eq!(
        copy.keyframes.iter().map(|k| (k.start, k.duration, k.label.clone(), k.tween.clone())).collect::<Vec<_>>(),
        was.keyframes.iter().map(|k| (k.start, k.duration, k.label.clone(), k.tween.clone())).collect::<Vec<_>>()
    );
    let ids: HashSet<_> = copy.keyframes.iter().map(|k| k.elements[0].id).collect();
    assert_eq!(ids.len(), 1, "one id across the keyframes, so the tween still pairs them");
    run(&mut s, "edit.undo", json!({}));
    assert_eq!(s.doc.scenes, before.scenes);
}

#[test]
fn a_folder_goes_with_everything_in_it() {
    let (mut s, [a, b, _]) = three();
    let outer = new_folder(&mut s, "Outer");
    let inner = new_folder(&mut s, "Inner");
    run(&mut s, "layer.move", json!({"layer": inner.0, "into": outer.0}));
    run(&mut s, "layer.move", json!({"layer": b.0, "into": inner.0}));
    assert_eq!(stack(&s), ["Outer", ".Inner", "..B", "C", "A"]);
    // Something in it selected as well is copied once.
    assert_eq!(run(&mut s, "layer.copy", json!({"layers": [outer.0, b.0]}))["copied"], 3);
    let v = run(&mut s, "layer.paste", json!({"layer": a.0}));
    assert_eq!(v["count"], 3);
    assert_eq!(stack(&s), ["Outer", ".Inner", "..B", "C", "Outer", ".Inner", "..B", "A"]);
    unique_ids(&s);
    // Pasted beside a layer in a folder, it goes in that folder.
    run(&mut s, "layer.copy", json!({"layer": a.0}));
    run(&mut s, "layer.paste", json!({"layer": b.0}));
    assert_eq!(stack(&s)[..4], ["Outer", ".Inner", "..A", "..B"]);
}

#[test]
fn copies_of_layers_in_different_folders_stay_in_them() {
    let (mut s, [a, b, c]) = three();
    let f = new_folder(&mut s, "F");
    run(&mut s, "layer.move", json!({"layers": [b.0, c.0], "into": f.0}));
    assert_eq!(stack(&s), ["F", ".C", ".B", "A"]);
    run(&mut s, "layer.duplicate", json!({"layers": [a.0, b.0, c.0]}));
    assert_eq!(stack(&s), ["F", ".C", ".B", ".C", ".B", "A", "A"]);
}

#[test]
fn a_copied_mask_masks_the_copies_and_never_lands_under_another_mask() {
    let (mut s, [_, b, c]) = three();
    run(&mut s, "layer.toggle_mask", json!({"layer": c.0}));
    assert_eq!(stack(&s), ["C", ".B", "A"]);
    run(&mut s, "layer.copy", json!({"layers": [c.0, b.0]}));
    run(&mut s, "layer.paste", json!({"layer": b.0}));
    assert_eq!(stack(&s), ["C", ".B", "C", ".B", "A"]);
    let tl = s.timeline();
    assert_eq!((tl.layers[0].kind, tl.layers[1].parent), (LayerKind::Mask, Some(tl.layers[0].id)));
    assert_eq!(tl.layer(b).unwrap().parent, Some(c), "the first mask keeps its own");
    // Without its mask, a copy joins the mask it lands under.
    run(&mut s, "layer.duplicate", json!({"layer": b.0}));
    assert_eq!(stack(&s), ["C", ".B", "C", ".B", ".B", "A"]);
}

#[test]
fn a_copied_layer_follows_the_copy_of_its_parent_or_else_the_parent_itself() {
    let (mut s, [arm, hand, _]) = three();
    draw_box(&mut s, arm, 100.0);
    draw_box(&mut s, hand, 200.0);
    run(&mut s, "layer.set_parent", json!({"layer": hand.0, "parent": arm.0}));
    run(&mut s, "layer.duplicate", json!({"layers": [arm.0, hand.0]}));
    let copies = s.picked_layers();
    assert_eq!(s.timeline().layer(copies[0]).unwrap().rig_parent, Some(copies[1]));
    run(&mut s, "layer.duplicate", json!({"layer": hand.0}));
    assert_eq!(s.timeline().layer(s.layer).unwrap().rig_parent, Some(arm));
}

#[test]
fn a_layer_pasted_without_its_parent_stays_where_it_showed() {
    let (mut s, [arm, hand, _]) = three();
    draw_box(&mut s, arm, 100.0);
    draw_box(&mut s, hand, 200.0);
    run(&mut s, "layer.set_parent", json!({"layer": hand.0, "parent": arm.0}));
    run(&mut s, "layer.select", json!({"layer": arm.0, "select": true}));
    run(&mut s, "element.set_transform", json!({"rotation": 30, "x": 150}));
    let want = shown(&s, hand, 0);
    assert_ne!(want, s.timeline().layer(hand).unwrap().keyframes[0].elements[0].transform, "the parent moves it");
    run(&mut s, "layer.copy", json!({"layer": hand.0}));
    let mut other = Session::default();
    other.take_shared(&mut s);
    let id = made(&run(&mut other, "layer.paste", json!({})));
    assert_eq!(other.timeline().layer(id).unwrap().rig_parent, None);
    assert_eq!(shown(&other, id, 0), want);
    // The same when the parent is still there but can't lead any more.
    s.take_shared(&mut other);
    run(&mut s, "layer.set_type", json!({"layer": arm.0, "type": "guide"}));
    let id = made(&run(&mut s, "layer.paste", json!({"layer": hand.0})));
    assert_eq!(s.timeline().layer(id).unwrap().rig_parent, None);
    assert_eq!(shown(&s, id, 0), want);
}

/// A layer that follows another one, copied without it: the document, the layer, the one it
/// follows, and where it shows.
fn copied_without_its_parent() -> (Session, LayerId, Affine) {
    let (mut s, [_, hand, _]) = three();
    draw_box(&mut s, hand, 200.0);
    let arm = new_layer(&mut s, "Arm");
    draw_box(&mut s, arm, 100.0);
    run(&mut s, "layer.set_parent", json!({"layer": hand.0, "parent": arm.0}));
    run(&mut s, "layer.select", json!({"layer": arm.0, "select": true}));
    run(&mut s, "element.set_transform", json!({"rotation": 30, "x": 150}));
    let want = shown(&s, hand, 0);
    run(&mut s, "layer.copy", json!({"layer": hand.0}));
    (s, arm, want)
}

/// Goes back to before the layer `id` was made, and says how many steps that took.
fn undo_layer(s: &mut Session, id: LayerId) -> usize {
    let mut steps = 0;
    while s.timeline().layer(id).is_some() {
        s.undo().unwrap();
        steps += 1;
    }
    steps
}

/// Redo brings the parent itself back, however often Undo took it away.
#[test]
fn a_pasted_layer_follows_its_parent_again_after_undo_and_redo() {
    let (mut s, arm, _) = copied_without_its_parent();
    for _ in 0..2 {
        for _ in 0..undo_layer(&mut s, arm) {
            s.redo().unwrap();
        }
    }
    // Edits made while it is there change nothing, the first paste included.
    new_layer(&mut s, "New");
    for _ in 0..2 {
        let id = made(&run(&mut s, "layer.paste", json!({})));
        assert_eq!(s.timeline().layer(id).unwrap().rig_parent, Some(arm));
    }
}

/// The commands of a macro or a plug-in are one step, which is recorded only at its end.
#[test]
fn a_new_layer_of_the_same_step_is_not_followed_either() {
    let (mut s, arm, want) = copied_without_its_parent();
    undo_layer(&mut s, arm);
    let new = made(&s.execute_nested("layer.new", &json!({})).unwrap());
    assert_eq!(new, arm, "the new layer has the id the parent had");
    let id = made(&s.execute_nested("layer.paste", &json!({})).unwrap());
    assert_eq!(s.timeline().layer(id).unwrap().rig_parent, None);
    assert_eq!(shown(&s, id, 0), want);
}

/// Undo takes the parent's id back, and the next new layer gets it.
#[test]
fn a_pasted_layer_never_follows_a_layer_that_took_the_id_of_its_parent() {
    let (mut s, arm, want) = copied_without_its_parent();
    // One step back the parent is still there, and a paste follows it.
    s.undo().unwrap();
    let id = made(&run(&mut s, "layer.paste", json!({})));
    assert_eq!(s.timeline().layer(id).unwrap().rig_parent, Some(arm));
    undo_layer(&mut s, arm);
    let new = new_layer(&mut s, "New");
    assert_eq!(new, arm, "the new layer has the id the parent had");
    let id = made(&run(&mut s, "layer.paste", json!({})));
    assert_eq!(s.timeline().layer(id).unwrap().rig_parent, None);
    assert_eq!(shown(&s, id, 0), want);
}

/// The stage shows a reference video only on a scene's timeline.
#[test]
fn a_layer_with_a_reference_video_is_not_pasted_into_a_symbol() {
    let (mut s, [a, b, _]) = three();
    let id = anicraft_doc::ElementId(s.doc.alloc_id());
    let video = anicraft_doc::video::VideoRef { id, path: "walk.mp4".into(), width: 640, height: 360, transform: Affine::default(), start: 0, offset: 0.0, duration: 2.0 };
    let tl = &mut Arc::make_mut(&mut s.doc.scenes[0]).timeline;
    Arc::make_mut(tl.layers.iter_mut().find(|l| l.id == a).unwrap()).video = Some(Arc::new(video));
    run(&mut s, "layer.copy", json!({"layer": a.0}));
    run(&mut s, "layer.paste", json!({}));
    draw_box(&mut s, b, 10.0);
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Box"}));
    let symbol = s.doc.library[0].id.0;
    run(&mut s, "symbol.edit", json!({"symbol": symbol}));
    let before = s.doc.clone();
    let err = s.execute("layer.paste", &json!({})).unwrap_err().to_string();
    assert!(err.contains("reference video"), "{err}");
    assert_eq!(s.doc, before);
}

/// Bone commands go by the bone's id alone, so a copy with the same ids would take the poses
/// meant for the original.
#[test]
fn a_copied_armature_has_its_own_bones() {
    let (mut s, bone, _) = crate::tests_bone::rigged();
    let original = s.layer;
    let hand = |s: &Session, l: LayerId| {
        let (_, els) = anicraft_doc::evaluate_layer_elements(s.timeline().layer(l).unwrap(), 0).unwrap();
        els[2].transform
    };
    run(&mut s, "bone.pose", json!({"bone": bone, "angle": 20}));
    let before = hand(&s, original);
    let copy = made(&run(&mut s, "layer.duplicate", json!({"layer": original.0})));
    assert_eq!(hand(&s, copy), before, "the pose is copied");
    run(&mut s, "bone.pose", json!({"bone": bone, "angle": 60}));
    assert_ne!(hand(&s, original), before);
    assert_eq!(hand(&s, copy), before, "the copy keeps its pose");
}

#[test]
fn layers_take_their_library_items_into_another_document_but_not_into_themselves() {
    let (mut s, [a, _, _]) = three();
    draw_box(&mut s, a, 10.0);
    run(&mut s, "edit.select_all", json!({}));
    let sym = run(&mut s, "modify.convert_to_symbol", json!({"name": "Box"}));
    run(&mut s, "layer.copy", json!({"layer": a.0}));
    let mut other = Session::default();
    other.take_shared(&mut s);
    run(&mut other, "layer.paste", json!({}));
    assert_eq!(other.doc.library.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Box"]);
    assert_eq!(anicraft_doc::evaluate(&other.doc, 0).items.len(), 1);
    // New and Open keep what was copied, as they keep copied artwork.
    run(&mut other, "file.new", json!({"confirm": true}));
    run(&mut other, "layer.paste", json!({}));
    assert_eq!(other.doc.library.len(), 1);
    // Back in the first document, inside the symbol the layer shows.
    s.take_shared(&mut other);
    run(&mut s, "symbol.edit", json!({"symbol": sym["symbol"]}));
    let before = s.doc.clone();
    let err = s.execute("layer.paste", &json!({})).unwrap_err().to_string();
    assert!(err.contains("inside itself"), "{err}");
    assert_eq!(s.doc, before);
}

#[test]
fn copies_that_cannot_land_are_refused_and_change_nothing() {
    let mut s = Session::default();
    assert!(s.execute("layer.paste", &json!({})).is_err(), "nothing copied yet");
    let bottom = s.layer;
    // Folders one inside the next, as deep as they go.
    let mut into = new_folder(&mut s, "F");
    let top = into;
    for _ in 2..MAX_LAYER_DEPTH {
        let f = new_folder(&mut s, "F");
        run(&mut s, "layer.move", json!({"layer": f.0, "into": into.0}));
        into = f;
    }
    run(&mut s, "layer.move", json!({"layer": bottom.0, "into": into.0}));
    // A layer from the deepest folder fits beside itself.
    run(&mut s, "layer.copy", json!({"layer": bottom.0}));
    let id = made(&run(&mut s, "layer.paste", json!({"layer": bottom.0})));
    assert_eq!(s.timeline().layer(id).unwrap().parent, Some(into));
    run(&mut s, "layer.copy", json!({"layer": top.0}));
    let before = s.doc.clone();
    let err = s.execute("layer.paste", &json!({"layer": bottom.0})).unwrap_err().to_string();
    assert!(err.contains("deep"), "{err}");
    assert_eq!(s.doc, before);
    run(&mut s, "camera.add", json!({}));
    let camera = s.timeline().layers[0].id;
    assert!(s.execute("layer.duplicate", &json!({"layer": camera.0})).is_err());
    // With other layers, the camera is left out.
    assert_eq!(run(&mut s, "layer.copy", json!({"layers": [camera.0, bottom.0]}))["copied"], 1);
}

/// What a pasted layer joins is a layer of the timeline it lands in, also when a copied layer has
/// (or had) the same id.
#[test]
fn a_folder_pasted_inside_itself_is_a_folder_in_the_folder() {
    let (mut s, [a, ..]) = three();
    let f = new_folder(&mut s, "F");
    run(&mut s, "layer.move", json!({"layer": a.0, "into": f.0}));
    assert_eq!(stack(&s), ["F", ".A", "C", "B"]);
    run(&mut s, "layer.copy", json!({"layer": f.0}));
    let v = run(&mut s, "layer.paste", json!({"layer": a.0}));
    assert_eq!(stack(&s), ["F", ".F", "..A", ".A", "C", "B"]);
    assert_eq!((v["count"].clone(), v["layers"].as_array().unwrap().len()), (json!(2), 1));
    unique_ids(&s);
    // Two documents made the same way count their ids alike.
    let (mut other, [b, ..]) = three();
    let g = new_folder(&mut other, "G");
    run(&mut other, "layer.move", json!({"layer": b.0, "into": g.0}));
    assert_eq!((g, b), (f, a), "the same ids there");
    other.take_shared(&mut s);
    run(&mut other, "layer.paste", json!({"layer": b.0}));
    assert_eq!(stack(&other), ["G", ".F", "..A", ".A", "C", "B"]);
    unique_ids(&other);
}

/// Pasting again uses the symbol brought in the first time, which can be open by then.
#[test]
fn layers_from_another_document_never_go_inside_the_symbol_they_show() {
    let (mut s, [a, _, _]) = three();
    draw_box(&mut s, a, 10.0);
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Box"}));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Crate"}));
    run(&mut s, "layer.copy", json!({"layer": a.0}));
    let mut other = Session::default();
    other.take_shared(&mut s);
    run(&mut other, "layer.paste", json!({}));
    for name in ["Box", "Crate"] {
        let id = other.doc.library.iter().find(|x| x.name == name).unwrap().id;
        run(&mut other, "symbol.edit", json!({"symbol": id.0}));
        let before = other.doc.clone();
        let err = other.execute("layer.paste", &json!({})).unwrap_err().to_string();
        assert!(err.contains("inside itself"), "{name}: {err}");
        assert_eq!(other.doc, before);
        run(&mut other, "symbol.exit", json!({"all": true}));
    }
    // Outside them, a second paste still uses the same symbols.
    run(&mut other, "layer.paste", json!({}));
    assert_eq!(other.doc.library.len(), 2);
}

/// A symbol deleted after the copy comes back with it, and what it holds counts.
#[test]
fn a_deleted_symbol_does_not_come_back_inside_what_it_holds() {
    let (mut s, [a, b, _]) = three();
    draw_box(&mut s, a, 10.0);
    run(&mut s, "edit.select_all", json!({}));
    let inner = run(&mut s, "modify.convert_to_symbol", json!({"name": "Box"}))["symbol"].clone();
    run(&mut s, "edit.select_all", json!({}));
    let outer = run(&mut s, "modify.convert_to_symbol", json!({"name": "Crate"}))["symbol"].clone();
    run(&mut s, "layer.copy", json!({"layer": a.0}));
    run(&mut s, "layer.delete", json!({"layer": a.0}));
    run(&mut s, "library.delete", json!({"items": [{"symbol": outer}]}));
    run(&mut s, "symbol.edit", json!({"symbol": inner}));
    let err = s.execute("layer.paste", &json!({})).unwrap_err().to_string();
    assert!(err.contains("inside itself"), "{err}");
    run(&mut s, "symbol.exit", json!({"all": true}));
    run(&mut s, "layer.paste", json!({"layer": b.0}));
    assert_eq!(s.doc.library.len(), 2, "it is back");
}

/// A copy that couldn't carry everything stays in its own document, where nothing is missing.
#[test]
fn layers_that_use_more_than_a_copy_carries_are_not_pasted_elsewhere() {
    let (mut s, [a, ..]) = three();
    run(&mut s, "layer.copy", json!({"layer": a.0}));
    s.layer_clipboard.carried.cut = true;
    run(&mut s, "layer.paste", json!({}));
    let mut other = Session::default();
    other.take_shared(&mut s);
    let before = other.doc.clone();
    let err = other.execute("layer.paste", &json!({})).unwrap_err().to_string();
    assert!(err.contains("only be pasted into their own document"), "{err}");
    assert_eq!(other.doc, before);
}

/// Artwork can name a Library item that isn't there. In another document that id is something
/// else, so the layers stay where they were copied.
#[test]
fn layers_that_use_a_missing_library_item_are_not_pasted_elsewhere() {
    let (mut s, [a, ..]) = three();
    draw_box(&mut s, a, 10.0);
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Box"}));
    s.doc.library.clear();
    run(&mut s, "layer.copy", json!({"layer": a.0}));
    let mut other = Session::default();
    other.take_shared(&mut s);
    let before = other.doc.clone();
    let err = other.execute("layer.paste", &json!({})).unwrap_err().to_string();
    assert!(err.contains("only be pasted into their own document"), "{err}");
    assert_eq!(other.doc, before);
    s.take_shared(&mut other);
    run(&mut s, "layer.paste", json!({}));
}

/// What a group holds is renewed with it, and a sound that only its keyframes use comes along.
#[test]
fn a_pasted_group_has_ids_of_its_own_and_its_sounds() {
    fn ids(tl: &Timeline, out: &mut Vec<u64>) {
        for l in &tl.layers {
            out.push(l.id.0);
            for e in l.keyframes.iter().flat_map(|k| &k.elements) {
                out.push(e.id.0);
                if let ElementKind::Group { members } = &e.kind {
                    ids(members, out);
                }
            }
        }
    }
    let of = |s: &Session, id: LayerId| {
        let mut out = Vec::new();
        ids(&Timeline { layers: vec![s.timeline().layers.iter().find(|l| l.id == id).unwrap().clone()] }, &mut out);
        out
    };
    let (mut s, [a, ..]) = three();
    draw_box(&mut s, a, 10.0);
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.group", json!({}));
    let sound = SoundId(s.doc.alloc_id());
    s.doc.sounds.push(Arc::new(Sound::from_data(sound, "Beat", crate::cmds_sound::test_wav(8000, &[0.5; 8])).unwrap()));
    let layer = Arc::make_mut(&mut s.doc.scenes[0]).timeline.layers.iter_mut().find(|l| l.id == a).unwrap();
    let k = Arc::make_mut(&mut Arc::make_mut(layer).keyframes[0]);
    let ElementKind::Group { members } = &mut Arc::make_mut(&mut k.elements[0]).kind else { panic!("no group") };
    Arc::make_mut(&mut Arc::make_mut(&mut members.layers[0]).keyframes[0]).sound = Some(FrameSound::new(sound));
    let own = of(&s, a);
    assert!(own.len() > 3, "the layer, the group, and what it holds: {own:?}");
    let copy = made(&run(&mut s, "layer.duplicate", json!({"layer": a.0})));
    let came = of(&s, copy);
    assert_eq!(came.len(), own.len());
    assert!(came.iter().all(|id| !own.contains(id)), "{own:?} {came:?}");
    run(&mut s, "layer.copy", json!({"layer": a.0}));
    let mut other = Session::default();
    other.take_shared(&mut s);
    let pasted = made(&run(&mut other, "layer.paste", json!({})));
    assert!(of(&other, pasted).iter().all(|id| *id < other.doc.next_id), "nothing made later takes an id inside the group");
    assert_eq!(other.doc.sounds.len(), 1);
}

//! Copy in one document, paste in another (ADR 0112): the Library items come along.

use crate::Session;
use anicraft_doc::video::VideoRef;
use anicraft_doc::{BitmapId, ElementId, ElementKind, FrameSound, LibraryItem, Paint, Sound, SoundId, SymbolId};
use serde_json::{Value, json};
use std::sync::Arc;

fn run(s: &mut Session, id: &str, p: Value) -> Value {
    s.execute(id, &p).unwrap_or_else(|e| panic!("{id}: {e}"))
}

/// A document with one symbol, "Box", a square of `colour` at (100, 100), selected.
fn with_box(colour: &str) -> Session {
    let mut s = Session::default();
    run(&mut s, "draw.rect", json!({"x": 100, "y": 100, "w": 100, "h": 100, "fill": colour, "stroke": null}));
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Box"}));
    s
}

fn px(s: &Session, x: u32, y: u32) -> [f32; 4] {
    anicraft_render::render_frame(&s.doc, 0, 1.0).unwrap().pixel(x, y).unwrap()
}

fn placed(s: &Session) -> Vec<SymbolId> {
    s.elements_on(s.layer).iter().filter_map(|e| if let ElementKind::Symbol { symbol, .. } = e.kind { Some(symbol) } else { None }).collect()
}

const RED: [f32; 4] = [1.0, 0.0, 0.0, 1.0];
const BLUE: [f32; 4] = [0.0, 0.0, 1.0, 1.0];

#[test]
fn a_symbol_pasted_into_another_document_comes_along_renamed_on_a_clash() {
    let mut a = with_box("#ff0000");
    let mut b = with_box("#0000ff");
    // Each document counts its own ids: the two symbols have the same one.
    assert_eq!(a.doc.library[0].id, b.doc.library[0].id);
    run(&mut a, "edit.copy", json!({}));
    b.take_shared(&mut a);
    assert!(a.clipboard.is_empty(), "the copy went with the editor");
    let before = b.history_len();
    run(&mut b, "edit.paste", json!({"x": 400, "y": 300}));
    let names: Vec<&str> = b.doc.library.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Box", "Box 2"], "its own Box is untouched, the other came under a new name");
    assert_ne!(b.doc.library[0].id, b.doc.library[1].id);
    assert_eq!(placed(&b), vec![b.doc.library[0].id, b.doc.library[1].id], "the pasted instance places the one that came");
    assert_eq!(px(&b, 150, 150), BLUE, "this document's box");
    assert_eq!(px(&b, 400, 300), RED, "the pasted one looks as it did where it was copied");
    // One undo step takes the instance and the Library item away again.
    assert_eq!(b.history_len(), before + 1);
    run(&mut b, "edit.undo", json!({}));
    assert_eq!(b.doc.library.len(), 1);
    // Ids stay unique: nothing made later takes one the pasted symbol uses inside.
    run(&mut b, "edit.redo", json!({}));
    let inside: Vec<u64> = b.doc.library[1].timeline.layers.iter().flat_map(|l| std::iter::once(l.id.0).chain(l.keyframes.iter().flat_map(|k| k.elements.iter().map(|e| e.id.0)))).collect();
    assert!(inside.iter().all(|id| *id < b.doc.next_id), "{inside:?} < {}", b.doc.next_id);
}

/// Two documents count ids alike, so what a symbol holds gets ids of its own here: a reference video's pictures are kept
/// by its id, and two with the same one would show each other's.
#[test]
fn what_a_pasted_symbol_holds_has_ids_of_its_own() {
    let with_video = |colour| {
        let mut s = with_box(colour);
        let id = ElementId(s.doc.alloc_id());
        let video = VideoRef { id, path: "walk.mp4".into(), width: 640, height: 360, transform: Default::default(), start: 0, offset: 0.0, duration: 2.0 };
        Arc::make_mut(&mut Arc::make_mut(&mut s.doc.library[0]).timeline.layers[0]).video = Some(Arc::new(video));
        s
    };
    let (mut a, mut b) = (with_video("#ff0000"), with_video("#0000ff"));
    let inside = |s: &Session, i: usize| -> Vec<u64> {
        let layers = &s.doc.library[i].timeline.layers;
        layers.iter().flat_map(|l| [l.id.0, l.video.as_ref().unwrap().id.0].into_iter().chain(l.keyframes.iter().flat_map(|k| k.elements.iter().map(|e| e.id.0)))).collect()
    };
    assert_eq!(inside(&a, 0), inside(&b, 0));
    run(&mut a, "edit.copy", json!({}));
    b.take_shared(&mut a);
    run(&mut b, "edit.paste", json!({}));
    let (own, came) = (inside(&b, 0), inside(&b, 1));
    assert_eq!(own.len(), came.len());
    assert!(came.iter().all(|id| !own.contains(id) && *id < b.doc.next_id), "{own:?} {came:?}");
}

#[test]
fn pasting_the_same_symbol_twice_brings_it_once() {
    let mut a = with_box("#ff0000");
    let mut b = with_box("#0000ff");
    run(&mut a, "edit.copy", json!({}));
    b.take_shared(&mut a);
    run(&mut b, "edit.paste", json!({"x": 400, "y": 300}));
    run(&mut b, "edit.paste", json!({"x": 500, "y": 300}));
    assert_eq!(b.doc.library.len(), 2, "one Box 2, placed twice");
    let ids = placed(&b);
    assert_eq!(ids.len(), 3);
    assert_eq!(ids[1], ids[2]);
    // Changed here since: the next paste brings the original again rather than the changed one.
    b.doc.library[1] = std::sync::Arc::new(anicraft_doc::Symbol { name: "Mine".into(), ..(*b.doc.library[1]).clone() });
    run(&mut b, "edit.paste", json!({"x": 300, "y": 300}));
    let names: Vec<&str> = b.doc.library.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["Box", "Mine", "Box 2"]);
    // Undone, the item is gone, and a paste brings it back rather than pointing at nothing.
    run(&mut b, "edit.undo", json!({}));
    run(&mut b, "edit.paste", json!({"x": 300, "y": 300}));
    assert!(placed(&b).iter().all(|id| b.doc.symbol(*id).is_some()));
}

/// Pasting again uses what came before only when it all belongs together: an edited symbol comes in once more, and so
/// does what holds it, but never something that nothing uses.
#[test]
fn an_edited_symbol_and_what_holds_it_come_in_once_more() {
    let library = |s: &Session| s.doc.library.iter().map(|x| x.name.clone()).collect::<Vec<_>>();
    let edit = |s: &mut Session, name: &str| {
        let sym = s.doc.library.iter_mut().find(|x| x.name == name).unwrap();
        *sym = Arc::new(anicraft_doc::Symbol { name: format!("Edited {name}"), ..(**sym).clone() });
    };
    // Outer, which holds Box, beside a Box of its own.
    let mut a = with_box("#ff0000");
    let inner = placed(&a)[0];
    run(&mut a, "modify.convert_to_symbol", json!({"name": "Outer"}));
    run(&mut a, "library.place", json!({"symbol": inner.0, "x": 400, "y": 300}));
    run(&mut a, "edit.select_all", json!({}));
    run(&mut a, "edit.copy", json!({}));
    let mut b = Session::default();
    b.take_shared(&mut a);
    let paste = |b: &mut Session| {
        run(b, "edit.paste_in_place", json!({}));
        let uses = b.doc.library_uses();
        // What the last paste placed: the Outer and the Box beside it, which is the one inside that Outer.
        let last = placed(b).split_off(placed(b).len() - 2);
        let holds: Vec<_> = last.iter().map(|id| {
            let mut held = Vec::new();
            anicraft_doc::library::visit_refs(&b.doc.symbol(*id).unwrap().timeline, |i| held.push(i));
            held
        }).collect();
        assert!(holds.contains(&vec![LibraryItem::Symbol(last[0])]) || holds.contains(&vec![LibraryItem::Symbol(last[1])]), "one version of Box in a paste: {last:?} {holds:?}");
        uses
    };
    paste(&mut b);
    paste(&mut b);
    assert_eq!(b.doc.library.len(), 2);

    // The Box edited here: a new one comes, with an Outer that holds it, and the edited one stays in the first Outer.
    edit(&mut b, "Box");
    paste(&mut b);
    assert_eq!(b.doc.library.len(), 4, "{:?}", library(&b));
    paste(&mut b);
    paste(&mut b);
    assert_eq!(b.doc.library.len(), 4, "the latest ones are used again: {:?}", library(&b));

    // The latest Outer edited: the Box it holds is unchanged and is used again.
    let outer = b.doc.library.iter().rev().find(|x| x.name.starts_with("Outer")).unwrap().name.clone();
    edit(&mut b, &outer);
    let uses = paste(&mut b);
    assert_eq!(b.doc.library.len(), 5, "{:?}", library(&b));
    paste(&mut b);
    assert_eq!(b.doc.library.len(), 5);
    assert!(b.doc.library.iter().all(|x| uses.contains_key(&LibraryItem::Symbol(x.id))), "nothing came that nothing uses: {uses:?}");
}

#[test]
fn symbols_inside_symbols_and_groups_follow() {
    let mut a = with_box("#ff0000");
    // Box inside Outer, Outer inside a group.
    run(&mut a, "modify.convert_to_symbol", json!({"name": "Outer"}));
    run(&mut a, "draw.rect", json!({"x": 300, "y": 100, "w": 50, "h": 50, "fill": "#00ff00", "stroke": null}));
    run(&mut a, "edit.select_all", json!({}));
    run(&mut a, "modify.group", json!({}));
    run(&mut a, "edit.copy", json!({}));
    assert_eq!(a.clipboard.carried.symbols.len(), 2, "both symbols travel");
    let mut b = with_box("#0000ff");
    run(&mut b, "edit.delete", json!({}));
    // Something else under the ids the copied symbols have.
    run(&mut b, "draw.rect", json!({"x": 0, "y": 0, "w": 20, "h": 20, "fill": "#000000", "stroke": null}));
    run(&mut b, "modify.convert_to_symbol", json!({"name": "Dot"}));
    b.take_shared(&mut a);
    run(&mut b, "edit.paste_in_place", json!({}));
    assert_eq!(b.doc.library.len(), 4, "Box, Dot, and the two that came");
    assert_eq!(px(&b, 150, 150), RED, "the box inside Outer inside the group");
    // Every reference resolves, and to a symbol that came (not to this document's own).
    let uses = b.doc.library_uses();
    let came: Vec<SymbolId> = b.doc.library.iter().filter(|s| s.name == "Outer" || s.name == "Box 2").map(|s| s.id).collect();
    assert_eq!(came.len(), 2);
    assert!(came.iter().all(|id| uses.get(&anicraft_doc::LibraryItem::Symbol(*id)) == Some(&1)), "{uses:?}");
}

#[test]
fn a_paste_into_the_same_document_uses_what_is_there() {
    let mut a = with_box("#ff0000");
    run(&mut a, "edit.copy", json!({}));
    run(&mut a, "edit.paste", json!({"x": 400, "y": 300}));
    assert_eq!(a.doc.library.len(), 1);
    let ids = placed(&a);
    assert_eq!(ids[0], ids[1]);
    // After New in the same session (the CLI's one document), the copy still pastes.
    run(&mut a, "file.new", json!({"confirm": true}));
    run(&mut a, "edit.paste", json!({"x": 400, "y": 300}));
    assert_eq!(a.doc.library.len(), 1);
    assert_eq!(px(&a, 400, 300), RED);
}

#[test]
fn a_bitmap_fill_comes_along_once() {
    let dir = std::env::temp_dir().join(format!("anicraft-transfer-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("dot.png");
    let rgba: Vec<u8> = [255u8, 0, 0, 255].repeat(16);
    std::fs::write(&file, anicraft_render::encode_png(4, 4, &rgba).unwrap()).unwrap();
    let mut a = Session::default();
    run(&mut a, "file.import", json!({"path": file.display().to_string()}));
    run(&mut a, "edit.select_all", json!({}));
    run(&mut a, "edit.copy", json!({}));
    assert_eq!(a.clipboard.carried.bitmaps.len(), 1);
    // The other document already has a picture under that id.
    let mut b = Session::default();
    let other = dir.join("other.png");
    std::fs::write(&other, anicraft_render::encode_png(4, 4, &[0u8, 0, 255, 255].repeat(16)).unwrap()).unwrap();
    run(&mut b, "file.import", json!({"path": other.display().to_string()}));
    let _ = std::fs::remove_dir_all(&dir);
    b.take_shared(&mut a);
    run(&mut b, "edit.paste", json!({"x": 300, "y": 300}));
    run(&mut b, "edit.paste", json!({"x": 350, "y": 300}));
    assert_eq!(b.doc.bitmaps.len(), 2, "the red picture came, once");
    let fills: Vec<_> = b
        .doc
        .timeline(0)
        .layers
        .iter()
        .flat_map(|l| b.elements_on(l.id))
        .filter_map(|e| if let ElementKind::Shape(s) = &e.kind && let Some(Paint::Bitmap { bitmap, .. }) = &s.fill { Some(*bitmap) } else { None })
        .collect();
    assert_eq!(fills.len(), 3);
    assert!(fills.iter().all(|id| b.doc.bitmap(*id).is_some()));
    assert_eq!(px(&b, 300, 300), RED);
}

/// A document with a symbol, "Dot", that holds the picture "dot.png" in `colour` and the sound "Blip".
fn with_picture(dir: &std::path::Path, colour: [u8; 4]) -> Session {
    std::fs::create_dir_all(dir).unwrap();
    let file = dir.join("dot.png");
    std::fs::write(&file, anicraft_render::encode_png(4, 4, &colour.repeat(16)).unwrap()).unwrap();
    let mut s = Session::default();
    run(&mut s, "file.import", json!({"path": file.display().to_string()}));
    let id = SoundId(s.doc.alloc_id());
    s.doc.sounds.push(Arc::new(Sound::from_data(id, "Blip", crate::cmds_sound::test_wav(8000, &[f32::from(colour[0]) / 510.0; 8])).unwrap()));
    run(&mut s, "edit.select_all", json!({}));
    run(&mut s, "modify.convert_to_symbol", json!({"name": "Dot"}));
    let tl = &mut Arc::make_mut(&mut s.doc.library[0]).timeline;
    Arc::make_mut(&mut Arc::make_mut(&mut tl.layers[0]).keyframes[0]).sound = Some(FrameSound::new(id));
    s
}

/// A picture or sound gets another name when the document has a different one with its name. The symbol that holds it is
/// still used again.
#[test]
fn a_symbol_is_used_again_when_what_it_holds_got_another_name() {
    let dir = std::env::temp_dir().join(format!("anicraft-transfer-names-{}", std::process::id()));
    let (mut a, mut b) = (with_picture(&dir, [255, 0, 0, 255]), with_picture(&dir, [0, 0, 255, 255]));
    let _ = std::fs::remove_dir_all(&dir);
    run(&mut a, "edit.select_all", json!({}));
    run(&mut a, "edit.copy", json!({}));
    b.take_shared(&mut a);
    let count = |s: &Session| (s.doc.library.len(), s.doc.bitmaps.len(), s.doc.sounds.len());
    run(&mut b, "edit.paste", json!({"x": 300, "y": 300}));
    assert_ne!(b.doc.bitmaps[0].name, b.doc.bitmaps[1].name);
    assert_ne!(b.doc.sounds[0].name, b.doc.sounds[1].name);
    assert_eq!(count(&b), (2, 2, 2));
    run(&mut b, "edit.paste", json!({"x": 350, "y": 300}));
    assert_eq!(count(&b), (2, 2, 2), "the second paste uses what the first brought");
    // The picture replaced here: the symbol would show another one, so both come in once more.
    let picture = Arc::make_mut(&mut b.doc.bitmaps[1]);
    picture.smoothing = !picture.smoothing;
    run(&mut b, "edit.paste", json!({"x": 400, "y": 300}));
    assert_eq!(count(&b), (3, 3, 2));
    run(&mut b, "edit.paste", json!({"x": 450, "y": 300}));
    assert_eq!(count(&b), (3, 3, 2));
}

/// The session can forget what it brought in while a paste brings in more. One paste still uses one copy of an item.
#[test]
fn a_paste_that_fills_the_memory_uses_one_copy_of_each_item() {
    let dir = std::env::temp_dir().join(format!("anicraft-transfer-full-{}", std::process::id()));
    let (mut a, mut b) = (with_picture(&dir, [255, 0, 0, 255]), with_picture(&dir, [0, 0, 255, 255]));
    let _ = std::fs::remove_dir_all(&dir);
    run(&mut a, "edit.select_all", json!({}));
    run(&mut a, "edit.copy", json!({}));
    b.take_shared(&mut a);
    run(&mut b, "edit.paste", json!({"x": 300, "y": 300}));
    let (picture, sound) = (b.doc.bitmaps[1].id, b.doc.sounds[1].id);
    b.brought.fill();
    // A new picture and a new sound come first, then those the symbol holds.
    let mut carried = b.clipboard.carried.clone();
    let mut new = (*carried.bitmaps[0]).clone();
    (new.id, new.name) = (BitmapId(9001), "new.png".into());
    carried.bitmaps.insert(0, Arc::new(new));
    let mut new = (*carried.sounds[0]).clone();
    (new.id, new.name) = (SoundId(9002), "New".into());
    carried.sounds.insert(0, Arc::new(new));
    let symbols = b.doc.library.len();
    crate::transfer::bring(&mut b, &carried);
    assert_eq!(b.doc.library.len(), symbols, "the symbol is used again");
    assert_eq!((b.doc.bitmaps.len(), b.doc.sounds.len()), (3, 3), "only the new picture and sound came");
    assert_eq!((b.doc.bitmaps[1].id, b.doc.sounds[1].id), (picture, sound));
}

#[test]
fn copied_frames_bring_their_symbols() {
    let mut a = with_box("#ff0000");
    run(&mut a, "timeline.copy_frames", json!({"frame": 0, "count": 1}));
    let mut b = with_box("#0000ff");
    b.take_shared(&mut a);
    run(&mut b, "layer.new", json!({}));
    run(&mut b, "timeline.paste_frames", json!({"frame": 0}));
    assert_eq!(b.doc.library.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Box", "Box 2"]);
    let uses = b.doc.library_uses();
    assert!(b.doc.library.iter().all(|s| uses.get(&anicraft_doc::LibraryItem::Symbol(s.id)) == Some(&1)), "{uses:?}");
    // After New in the same session, the copied frames still paste.
    run(&mut b, "file.new", json!({"confirm": true}));
    run(&mut b, "timeline.paste_frames", json!({"frame": 0}));
    assert_eq!(b.doc.library.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["Box"]);
}

#[test]
fn taking_the_editors_share_leaves_each_document_its_own() {
    let mut a = with_box("#ff0000");
    let mut b = Session::default();
    a.style.stroke_width = 7.0;
    let (a_state, a_steps, a_sel) = (a.state, a.history_len(), a.selection.len());
    assert_ne!(a.origin, b.origin);
    b.take_shared(&mut a);
    assert_eq!(b.style.stroke_width, 7.0, "the tools stay as they were");
    assert_eq!((a.state, a.history_len(), a.selection.len()), (a_state, a_steps, a_sel));
    assert!(b.doc.library.is_empty() && b.history_len() == 0);
    // New and Open make it another document: a copy from before is from elsewhere.
    let was = a.origin;
    run(&mut a, "file.new", json!({"confirm": true}));
    assert_ne!(a.origin, was);
}

/// #1079: a data binding finds its instance by id, so what is inside a pasted symbol can't keep
/// ids this document already uses.
#[test]
fn a_binding_here_leaves_the_inside_of_a_pasted_symbol_alone() {
    for (copy, paste) in [("edit.copy", "edit.paste_in_place"), ("timeline.copy_frames", "timeline.paste_frames")] {
        let mut a = with_box("#ff0000");
        let inner = a.elements_on(a.layer)[0].id;
        run(&mut a, "modify.convert_to_symbol", json!({"name": "Outer"}));
        run(&mut a, copy, json!({}));
        let mut b = with_box("#0000ff");
        assert_eq!(b.elements_on(b.layer)[0].id, inner, "each document counts its own ids");
        run(&mut b, "data.set_table", json!({"name": "T", "columns": [{"name": "x", "values": [900]}]}));
        run(&mut b, "data.bind", json!({"property": "x", "table": "T", "column": "x"}));
        assert_ne!(px(&b, 150, 150), BLUE, "the binding moves this document's box");
        run(&mut b, "layer.new", json!({}));
        b.take_shared(&mut a);
        run(&mut b, paste, json!({}));
        assert_eq!(px(&b, 150, 150), RED, "{paste}: the pasted box stays where it was copied");
    }
}

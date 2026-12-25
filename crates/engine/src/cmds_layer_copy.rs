//! Copy, paste and duplicate whole layers (#979).
//!
//! * Layers have their own clipboard, as frames do: copying layers never replaces copied artwork
//!   or frames, and the reverse. It follows the editor from one open document to the next, and
//!   the Library items the layers use come along (ADR 0112).
//! * A folder goes with everything in it. A mask or a guide goes with the layers under it that
//!   are selected too, as Delete Layer leaves the others where they are.
//! * The copies get new ids, and what joins them (folders, masks, layer parents, tweens, bones)
//!   joins the copies. A layer that follows one that wasn't copied keeps following it where it
//!   can, else it stays where it showed when it was copied (ADR 0113).

use crate::cmds_timeline::layer_targets;
use crate::params::*;
use crate::{CommandSpec, EngineError, Result, Session};
use anicraft_doc::{Document, Element, Layer, LayerId, LayerKind, SoundId, Timeline, library::fresh_ids};
use anicraft_geom::Affine;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::sync::Arc;

/// The most layers a timeline takes.
const MAX_LAYERS: usize = 1000;

pub fn specs() -> Vec<CommandSpec> {
    let c = |id, label, menu, params, mutates, run| CommandSpec { id, label, menu, shortcut: None, params, mutates, run };
    vec![
        c(
            "layer.copy",
            "Copy Layers",
            "Edit/Timeline",
            "{layer? | layers?: [ids] (default: every layer selected in the layer list; a folder goes with its contents)}",
            false,
            copy as crate::RunFn,
        ),
        c(
            "layer.paste",
            "Paste Layers",
            "Edit/Timeline",
            "{layer?: the copied layers land above it, beside it (default: the active layer)} → {layer, layers: the pasted layers, count: with what they hold}",
            true,
            paste,
        ),
        c(
            "layer.duplicate",
            "Duplicate Layers",
            "Edit/Timeline",
            "{layer? | layers?: [ids] (default: every layer selected in the layer list; a folder goes with its contents)}: each copy lands beside the layer it was made from, above the top one there → {layer, layers: the copies, count: with what they hold}",
            true,
            duplicate,
        ),
    ]
}

/// Copied layers, top to bottom, as they were in their timeline.
#[derive(Clone, Debug, Default)]
pub struct LayerClipboard {
    pub layers: Vec<Arc<Layer>>,
    /// Where a layer's own space was on the stage, for each one that followed a layer that wasn't
    /// copied with it.
    spaces: Vec<(LayerId, Affine)>,
    pub(crate) carried: crate::transfer::Carried,
}

impl LayerClipboard {
    /// The document went back to `doc`, in its history. A layer that isn't there any more gives
    /// its id to the next new one, which the copies must not follow instead: they stay where they
    /// showed.
    pub(crate) fn restored(&mut self, origin: u64, doc: &Document) {
        if self.carried.origin != origin || self.spaces.is_empty() {
            return;
        }
        let timelines = || doc.scenes.iter().map(|x| &x.timeline).chain(doc.library.iter().map(|x| &x.timeline));
        for l in &mut self.layers {
            if let Some(r) = l.rig_parent
                && self.spaces.iter().any(|(id, _)| *id == l.id)
                && !timelines().any(|tl| tl.layer(r).is_some())
            {
                stop_following(Arc::make_mut(l), &self.spaces);
            }
        }
    }
}

/// Makes `l` stay where it showed instead of following a layer that wasn't copied with it.
fn stop_following(l: &mut Layer, spaces: &[(LayerId, Affine)]) {
    l.rig_parent = None;
    if let Some((_, space)) = spaces.iter().find(|(id, _)| *id == l.id) {
        l.place_all(space);
    }
}

/// The layers a copy takes, top to bottom: the targets, and everything in the folders among them.
/// The camera stays: a timeline has one.
fn gather(s: &Session, p: &Value) -> Result<Vec<Arc<Layer>>> {
    let picked: HashSet<LayerId> = layer_targets(s, p)?.into_iter().collect();
    let tl = s.timeline();
    let mut out = Vec::new();
    // Rows above this one are taken: a folder's contents.
    let mut taken = 0;
    for (i, l) in tl.layers.iter().enumerate() {
        if i >= taken && picked.contains(&l.id) {
            taken = if l.kind == LayerKind::Folder { tl.group_range(i).end } else { i + 1 };
        }
        if i < taken && l.kind != LayerKind::Camera {
            out.push(l.clone());
        }
    }
    if out.is_empty() {
        return Err(EngineError::State("the camera layer can't be copied: select another layer".into()));
    }
    Ok(out)
}

fn ids(layers: &[Arc<Layer>]) -> HashSet<LayerId> {
    layers.iter().map(|l| l.id).collect()
}

fn check_room(s: &Session, more: usize) -> Result<()> {
    if s.timeline().layers.len() + more > MAX_LAYERS {
        return Err(EngineError::State(format!("too many layers (limit {MAX_LAYERS})")));
    }
    Ok(())
}

fn copy(s: &mut Session, p: &Value) -> Result<Value> {
    let layers = gather(s, p)?;
    let copied = ids(&layers);
    let spaces = layers.iter().filter(|l| l.rig_parent.is_some_and(|r| !copied.contains(&r))).map(|l| (l.id, s.layer_space(l.id))).collect();
    let keys = || layers.iter().flat_map(|l| &l.keyframes);
    let elements: Vec<Element> = keys().flat_map(|k| k.elements.iter().map(|e| (**e).clone())).collect();
    let sounds: Vec<SoundId> = keys().filter_map(|k| k.sound.as_ref().map(|f| f.sound)).collect();
    let carried = crate::transfer::carry(s, &elements, sounds);
    let count = layers.len();
    s.layer_clipboard = LayerClipboard { layers, spaces, carried };
    Ok(json!({"copied": count}))
}

fn paste(s: &mut Session, p: &Value) -> Result<Value> {
    let clip = s.layer_clipboard.clone();
    if clip.layers.is_empty() {
        return Err(EngineError::State("no layers have been copied".into()));
    }
    let here = clip.carried.origin == s.origin;
    if clip.carried.cut && !here {
        return Err(EngineError::State("these layers use Library items that couldn't be copied with them, so they can only be pasted into their own document".into()));
    }
    if crate::transfer::would_nest(s, &clip.carried) {
        return Err(EngineError::State("a symbol can't be pasted inside itself".into()));
    }
    if !s.editing.is_empty() && clip.layers.iter().any(|l| l.video.is_some()) {
        return Err(EngineError::State("a reference video goes on a scene's timeline: leave the symbol first".into()));
    }
    check_room(s, clip.layers.len())?;
    let beside = opt_u64(p, "layer")?.map_or(s.layer, LayerId);
    let copied = ids(&clip.layers);
    let is_head = |l: &Layer| l.parent.is_none_or(|x| !copied.contains(&x));
    let (at, parent) = landing(s.timeline(), beside, &clip.layers, is_head)?;
    let map = crate::transfer::bring(s, &clip.carried);
    let mut layers = clip.layers;
    for l in &mut layers {
        let l = Arc::make_mut(l);
        for k in &mut l.keyframes {
            map.keyframe(Arc::make_mut(k));
        }
        if let Some(r) = l.rig_parent.filter(|r| !copied.contains(r))
            && !(here && s.timeline().layer(r).is_some_and(Layer::can_lead))
        {
            stop_following(l, &clip.spaces);
        }
    }
    land(s, layers, |_| Some((at, parent)))
}

/// Where layers pasted at `beside` go: the row, and the folder, mask or guide they join. They
/// join what `beside` is in, but only plain layers go under a mask or a guide: with anything
/// else among them they all land above it.
fn landing(tl: &Timeline, beside: LayerId, layers: &[Arc<Layer>], is_head: impl Fn(&Layer) -> bool) -> Result<(usize, Option<LayerId>)> {
    let row = |id: LayerId| tl.layers.iter().position(|l| l.id == id).ok_or_else(|| EngineError::State(format!("no layer with id {}", id.0)));
    let mut at = row(beside)?;
    let mut parent = tl.layers.get(at).and_then(|l| l.parent);
    if layers.iter().any(|l| is_head(l) && l.kind != LayerKind::Normal) {
        while let Some(m) = parent.and_then(|x| tl.layer(x)).filter(|m| matches!(m.kind, LayerKind::Mask | LayerKind::Guide)) {
            at = row(m.id)?;
            parent = m.parent;
        }
    }
    // Folders nest so deep and no deeper: refuse rather than flatten what was copied.
    let around = match parent {
        Some(x) => tl.depth(row(x)?) + 1,
        None => 0,
    };
    let mut alone = Timeline { layers: layers.to_vec() };
    for l in alone.layers.iter_mut().filter(|l| l.parent.is_some() && is_head(l)) {
        Arc::make_mut(l).parent = None;
    }
    let deepest = (0..layers.len()).map(|i| alone.depth(i)).max().unwrap_or(0);
    if around + deepest >= anicraft_doc::MAX_LAYER_DEPTH {
        return Err(EngineError::State(format!("Folders nest at most {} deep", anicraft_doc::MAX_LAYER_DEPTH)));
    }
    Ok((at, parent))
}

fn duplicate(s: &mut Session, p: &Value) -> Result<Value> {
    let layers = gather(s, p)?;
    check_room(s, layers.len())?;
    let copied = ids(&layers);
    // The copies in one folder or mask land together, above the top one of their originals.
    let mut rows: Vec<(Option<LayerId>, usize)> = Vec::new();
    for l in layers.iter().filter(|l| l.parent.is_none_or(|x| !copied.contains(&x))) {
        if !rows.iter().any(|(parent, _)| *parent == l.parent)
            && let Some(i) = s.timeline().layers.iter().position(|x| x.id == l.id)
        {
            rows.push((l.parent, i));
        }
    }
    land(s, layers, |l| rows.iter().find(|(parent, _)| *parent == l.parent).map(|(parent, i)| (*i, *parent)))
}

/// Puts copies of `layers` into the timeline and selects them. `place` says where one that isn't
/// inside another of them goes: the row, and what it joins there (an id of this timeline, so it is
/// set once the copies have their own). Those with the same row land together, in the order they
/// have.
fn land(s: &mut Session, layers: Vec<Arc<Layer>>, place: impl Fn(&Layer) -> Option<(usize, Option<LayerId>)>) -> Result<Value> {
    let copied = ids(&layers);
    let count = layers.len();
    let old = Timeline { layers };
    let fresh = fresh_ids(&old, &mut || s.doc.alloc_id());
    let mut heads = Vec::new();
    let mut runs: Vec<(usize, Vec<Arc<Layer>>)> = Vec::new();
    // The run the layer above went to: what is inside it follows.
    let mut run = 0;
    for (was, mut new) in old.layers.iter().zip(fresh.layers) {
        if was.parent.is_none_or(|x| !copied.contains(&x)) {
            let (at, parent) = place(was).ok_or_else(|| EngineError::State("no layer to copy".into()))?;
            Arc::make_mut(&mut new).parent = parent;
            run = runs.iter().position(|(r, _)| *r == at).unwrap_or_else(|| {
                runs.push((at, Vec::new()));
                runs.len() - 1
            });
            heads.push(new.id);
        }
        if let Some((_, r)) = runs.get_mut(run) {
            r.push(new);
        }
    }
    // From the bottom up, so the rows above stay where they were counted.
    runs.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let tl = crate::editing::edited_mut(&mut s.doc, s.scene, &s.editing)?;
    for (at, r) in runs {
        let at = at.min(tl.layers.len());
        tl.layers.splice(at..at, r);
    }
    tl.repair_masks();
    s.selection.clear();
    if let Some(first) = heads.first() {
        s.layer = *first;
    }
    let out = json!({"layer": s.layer.0, "layers": heads.iter().map(|l| l.0).collect::<Vec<_>>(), "count": count});
    s.layer_sel = heads;
    Ok(out)
}

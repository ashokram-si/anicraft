//! Library items that travel with copied artwork into another document (ADR 0112).
//!
//! A copy keeps the symbols, bitmaps and sounds the artwork uses, and which document it was made
//! in ([`Session::origin`]). Pasted back into that document, the artwork uses the items that are
//! already there. Pasted into another one, ids mean nothing (each document counts its own), so
//! every item comes along under a new id, with a new name where the Library's top level already
//! has that name, and the pasted artwork is pointed at the new ids:
//!
//! * a bitmap or sound the document already has, name and data alike, is used as it is;
//! * a symbol this session already brought in, unchanged on both sides since with everything it
//!   holds, is used again, so pasting the same thing twice doesn't fill the Library with copies.

use crate::Session;
use anicraft_doc::{Bitmap, BitmapId, Element, ElementKind, Keyframe, LibraryItem, Paint, Sound, SoundId, Symbol, SymbolId, Timeline};
use anicraft_doc::library::fresh_ids;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ORIGIN: AtomicU64 = AtomicU64::new(1);

/// A number no other open document has (in this process): what a copy remembers of where it
/// was made.
pub(crate) fn fresh_origin() -> u64 {
    NEXT_ORIGIN.fetch_add(1, Ordering::Relaxed)
}

/// The most Library items one copy carries (a bounded walk; libraries may be cyclic).
const MAX_CARRIED: usize = 10_000;
/// The most brought-in symbols a session remembers; past it, it starts over.
const MAX_REMEMBERED: usize = 4096;

/// The Library items copied artwork uses, and the document they are from.
#[derive(Clone, Debug, Default)]
pub struct Carried {
    /// [`Session::origin`] of the document the copy was made in.
    pub origin: u64,
    /// The symbols the artwork itself places, not what they hold.
    placed: Vec<SymbolId>,
    pub symbols: Vec<Arc<Symbol>>,
    pub bitmaps: Vec<Arc<Bitmap>>,
    pub sounds: Vec<Arc<Sound>>,
    /// The artwork uses something that isn't here: more than a copy carries, or an item the
    /// Library didn't have.
    pub cut: bool,
}

/// A symbol brought in from another document: the symbol as it was there, and as it is here.
pub(crate) struct Brought {
    origin: u64,
    from: Arc<Symbol>,
    here: Arc<Symbol>,
}

/// Calls `f` for each Library item `e` uses itself (not what its symbols use), groups included.
fn element_refs(e: &Element, f: &mut impl FnMut(LibraryItem), depth: usize) {
    match &e.kind {
        ElementKind::Symbol { symbol, .. } => f(LibraryItem::Symbol(*symbol)),
        ElementKind::Shape(s) => {
            if let Some(Paint::Bitmap { bitmap, .. }) = &s.fill {
                f(LibraryItem::Bitmap(*bitmap));
            }
        }
        ElementKind::Group { members } if depth < anicraft_doc::MAX_GROUP_DEPTH => {
            for k in members.layers.iter().flat_map(|l| l.keyframes.iter()) {
                for m in &k.elements {
                    element_refs(m, f, depth + 1);
                }
                if let Some(snd) = &k.sound {
                    f(LibraryItem::Sound(snd.sound));
                }
            }
        }
        ElementKind::Group { .. } | ElementKind::Text(_) | ElementKind::Camera => {}
    }
}

/// Everything in the Library that `roots` and the keyframe sounds `sounds` reach: the symbols
/// placed (and the ones inside them), the bitmaps filling shapes and the sounds on keyframes, on
/// the copied artwork and inside those symbols.
pub(crate) fn carry(s: &Session, roots: &[Element], sounds: impl IntoIterator<Item = SoundId>) -> Carried {
    let mut items: Vec<LibraryItem> = sounds.into_iter().map(LibraryItem::Sound).collect();
    for e in roots {
        element_refs(e, &mut |i| items.push(i), 0);
    }
    let mut seen: HashSet<LibraryItem> = HashSet::new();
    let placed = items.iter().filter_map(|i| if let LibraryItem::Symbol(id) = i { Some(*id) } else { None }).collect();
    let mut out = Carried { origin: s.origin, placed, ..Carried::default() };
    while let Some(item) = items.pop() {
        if seen.contains(&item) {
            continue;
        }
        if seen.len() >= MAX_CARRIED {
            out.cut = true;
            break;
        }
        seen.insert(item);
        match item {
            LibraryItem::Symbol(id) => {
                let Some(sym) = s.doc.library.iter().find(|x| x.id == id) else {
                    out.cut = true;
                    continue;
                };
                anicraft_doc::library::visit_refs(&sym.timeline, |i| items.push(i));
                out.symbols.push(sym.clone());
            }
            LibraryItem::Bitmap(id) => match s.doc.bitmaps.iter().find(|b| b.id == id) {
                Some(b) => out.bitmaps.push(b.clone()),
                None => out.cut = true,
            },
            LibraryItem::Sound(id) => match s.doc.sounds.iter().find(|x| x.id == id) {
                Some(x) => out.sounds.push(x.clone()),
                None => out.cut = true,
            },
            // Artwork never refers to a data table (bindings do, and they aren't copied).
            LibraryItem::Data(_) => {}
        }
    }
    out
}

/// What each carried item is called in the document it was brought into. Empty for a paste into
/// the document the copy came from: nothing changes there.
#[derive(Default)]
pub(crate) struct IdMap {
    symbols: HashMap<SymbolId, SymbolId>,
    bitmaps: HashMap<BitmapId, BitmapId>,
    sounds: HashMap<SoundId, SoundId>,
}

impl IdMap {
    fn is_empty(&self) -> bool {
        self.symbols.is_empty() && self.bitmaps.is_empty() && self.sounds.is_empty()
    }

    /// Points `e` (and a group's members) at the items as they are here.
    pub(crate) fn element(&self, e: &mut Element) {
        if !self.is_empty() {
            self.element_in(e, 0);
        }
    }

    fn element_in(&self, e: &mut Element, depth: usize) {
        match &mut e.kind {
            ElementKind::Symbol { symbol, .. } => {
                if let Some(to) = self.symbols.get(symbol) {
                    *symbol = *to;
                }
            }
            ElementKind::Shape(s) => {
                if let Some(Paint::Bitmap { bitmap, .. }) = &mut s.fill
                    && let Some(to) = self.bitmaps.get(bitmap)
                {
                    *bitmap = *to;
                }
            }
            ElementKind::Group { members } if depth < anicraft_doc::MAX_GROUP_DEPTH => self.timeline_in(members, depth + 1),
            ElementKind::Group { .. } | ElementKind::Text(_) | ElementKind::Camera => {}
        }
    }

    /// Points a copied keyframe's artwork and sound at the items as they are here.
    pub(crate) fn keyframe(&self, k: &mut Keyframe) {
        if !self.is_empty() {
            self.keyframe_in(k, 0);
        }
    }

    fn keyframe_in(&self, k: &mut Keyframe, depth: usize) {
        for e in &mut k.elements {
            // Only what refers to the Library is copied to be changed.
            if matches!(e.kind, ElementKind::Symbol { .. } | ElementKind::Group { .. }) || matches!(&e.kind, ElementKind::Shape(s) if matches!(s.fill, Some(Paint::Bitmap { .. }))) {
                self.element_in(Arc::make_mut(e), depth);
            }
        }
        if let Some(snd) = &mut k.sound
            && let Some(to) = self.sounds.get(&snd.sound)
        {
            snd.sound = *to;
        }
    }

    fn timeline_in(&self, tl: &mut Timeline, depth: usize) {
        for l in &mut tl.layers {
            for k in &mut Arc::make_mut(l).keyframes {
                self.keyframe_in(Arc::make_mut(k), depth);
            }
        }
    }
}

/// Moves the document's id counter past every id `sym` uses inside, so new ids stay unique.
fn ids_past(max_id: &mut u64, sym: &Symbol) {
    *max_id = (*max_id).max(sym.id.0);
    timeline_ids_past(max_id, &sym.timeline, 0);
}

fn timeline_ids_past(max_id: &mut u64, tl: &Timeline, depth: usize) {
    for l in &tl.layers {
        *max_id = (*max_id).max(l.id.0);
        if let Some(v) = &l.video {
            *max_id = (*max_id).max(v.id.0);
        }
        for b in l.armature.iter().flat_map(|a| &a.bones) {
            *max_id = (*max_id).max(b.id.0).max(b.child.0);
        }
        for e in l.keyframes.iter().flat_map(|k| k.elements.iter()) {
            *max_id = (*max_id).max(e.id.0);
            if let ElementKind::Group { members } = &e.kind
                && depth < anicraft_doc::MAX_GROUP_DEPTH
            {
                timeline_ids_past(max_id, members, depth + 1);
            }
        }
    }
}

/// Whether `a` and `b` are the same picture under the same name: the same Library item.
fn same_bitmap(a: &Bitmap, b: &Bitmap) -> bool {
    a.name == b.name && a.width == b.width && a.height == b.height && a.smoothing == b.smoothing && (Arc::ptr_eq(&a.png, &b.png) || a.png == b.png)
}

fn same_sound(a: &Sound, b: &Sound) -> bool {
    a.name == b.name && a.format == b.format && a.frames == b.frames && (Arc::ptr_eq(&a.data, &b.data) || a.data == b.data)
}

/// A symbol brought in before, by what it is called here.
struct Earlier {
    here: SymbolId,
    /// What the carried symbol holds, each with what the copy holds in its place.
    held: Vec<(LibraryItem, LibraryItem)>,
}

/// The carried symbols that were brought in before and are used again, with what they are called
/// here. Such a symbol is the same there and here as it was then, and so is everything it holds:
/// a changed one inside it would come in beside the old one, and one paste would show both.
fn reused(s: &Session, c: &Carried) -> HashMap<SymbolId, SymbolId> {
    let library: HashSet<*const Symbol> = s.doc.library.iter().map(Arc::as_ptr).collect();
    let mut before: HashMap<*const Symbol, Vec<&Arc<Symbol>>> = HashMap::new();
    for b in s.brought.iter().filter(|b| b.origin == c.origin && library.contains(&Arc::as_ptr(&b.here))) {
        before.entry(Arc::as_ptr(&b.from)).or_default().push(&b.here);
    }
    let refs = |sym: &Symbol| {
        let mut out = Vec::new();
        anicraft_doc::library::visit_refs(&sym.timeline, |i| out.push(i));
        out
    };
    // For each symbol, the copies it may be here, the latest last.
    // A copy lists a symbol before what it holds, so backwards the loop below is soon done.
    let mut may_be: Vec<(SymbolId, Vec<Earlier>)> = Vec::new();
    for sym in c.symbols.iter().rev() {
        if let Some(here) = before.get(&Arc::as_ptr(sym)) {
            let there = refs(sym);
            may_be.push((sym.id, here.iter().map(|h| Earlier { here: h.id, held: there.iter().copied().zip(refs(h)).collect() }).collect()));
        }
    }
    let same_media = |there: LibraryItem, here: LibraryItem| match (there, here) {
        (LibraryItem::Bitmap(a), LibraryItem::Bitmap(b)) => c.bitmaps.iter().find(|x| x.id == a).zip(s.doc.bitmap(b)).is_some_and(|(a, b)| same_bitmap(a, b)),
        (LibraryItem::Sound(a), LibraryItem::Sound(b)) => c.sounds.iter().find(|x| x.id == a).zip(s.doc.sounds.iter().find(|x| x.id == b)).is_some_and(|(a, b)| same_sound(a, b)),
        _ => true,
    };
    for (_, m) in &mut may_be {
        m.retain(|x| x.held.iter().all(|(there, here)| same_media(*there, *here)));
    }
    let mut is: HashMap<SymbolId, SymbolId> = may_be.iter().filter_map(|(id, m)| Some((*id, m.last()?.here))).collect();
    // Drops what holds a symbol that is something else here, until nothing more goes.
    let mut dropped = true;
    while dropped {
        dropped = false;
        for (id, m) in &mut may_be {
            while let Some(copy) = m.last() {
                let fits = copy.held.iter().all(|(there, here)| match (there, here) {
                    (LibraryItem::Symbol(a), LibraryItem::Symbol(b)) => is.get(a) == Some(b),
                    _ => true,
                });
                if fits {
                    break;
                }
                m.pop();
                dropped = true;
                match m.last() {
                    Some(copy) => is.insert(*id, copy.here),
                    None => is.remove(id),
                };
            }
        }
    }
    is
}

/// Whether pasting the artwork `c` was copied with would put an open symbol inside itself. Goes by
/// the symbols [`bring`] will use, and changes nothing.
pub(crate) fn would_nest(s: &Session, c: &Carried) -> bool {
    if s.editing.is_empty() {
        return false;
    }
    let carried: HashMap<SymbolId, &Arc<Symbol>> = c.symbols.iter().map(|x| (x.id, x)).collect();
    let reused = reused(s, c);
    let mut todo = c.placed.clone();
    let mut seen = HashSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id) {
            continue;
        }
        let sym = carried.get(&id);
        let here = if c.origin == s.origin { s.doc.symbol(id).map(|x| x.id) } else { reused.get(&id).copied() };
        match (here, sym) {
            (Some(id), _) if crate::editing::would_nest(s, id) => return true,
            // It comes in, or back, as it was copied: what it holds decides.
            (None, Some(sym)) => anicraft_doc::library::visit_refs(&sym.timeline, |i| {
                if let LibraryItem::Symbol(x) = i {
                    todo.push(x);
                }
            }),
            _ => {}
        }
    }
    false
}

/// Makes sure the document has what `c` carries, and says what each item is called here.
pub(crate) fn bring(s: &mut Session, c: &Carried) -> IdMap {
    if c.origin == s.origin {
        same_document(s, c);
        return IdMap::default();
    }
    let mut map = IdMap { symbols: reused(s, c), ..IdMap::default() };
    for b in &c.bitmaps {
        let here = s.doc.bitmaps.iter().find(|x| same_bitmap(x, b)).map(|x| x.id);
        let id = here.unwrap_or_else(|| {
            let mut copy = (**b).clone();
            copy.id = BitmapId(s.doc.alloc_id());
            copy.name = s.doc.unique_name(None, &b.name);
            let id = copy.id;
            s.doc.bitmaps.push(Arc::new(copy));
            id
        });
        map.bitmaps.insert(b.id, id);
    }
    for x in &c.sounds {
        let here = s.doc.sounds.iter().find(|y| same_sound(y, x)).map(|y| y.id);
        let id = here.unwrap_or_else(|| {
            let mut copy = (**x).clone();
            copy.id = SoundId(s.doc.alloc_id());
            copy.name = s.doc.unique_name(None, &x.name);
            let id = copy.id;
            s.doc.sounds.push(Arc::new(copy));
            id
        });
        map.sounds.insert(x.id, id);
    }
    // Symbols: first what each is called here (they refer to each other), then the symbols.
    let mut fresh: Vec<(&Arc<Symbol>, SymbolId)> = Vec::new();
    for sym in &c.symbols {
        map.symbols.entry(sym.id).or_insert_with(|| {
            let id = SymbolId(s.doc.alloc_id());
            fresh.push((sym, id));
            id
        });
    }
    for (sym, id) in fresh {
        let mut copy = (**sym).clone();
        copy.id = id;
        copy.name = s.doc.unique_name(None, &sym.name);
        map.timeline_in(&mut copy.timeline, 0);
        // What it holds has ids of the other document, which this one may use for something else.
        copy.timeline = fresh_ids(&copy.timeline, &mut || s.doc.alloc_id());
        let here = Arc::new(copy);
        s.doc.library.push(here.clone());
        if s.brought.len() >= MAX_REMEMBERED {
            s.brought.clear();
        }
        s.brought.push(Brought { origin: c.origin, from: sym.clone(), here });
    }
    map
}

/// A paste into the document the copy was made in: only what was deleted since comes back,
/// under the id it had.
fn same_document(s: &mut Session, c: &Carried) {
    let mut max_id = 0u64;
    for sym in &c.symbols {
        if s.doc.symbol(sym.id).is_none() {
            ids_past(&mut max_id, sym);
            s.doc.library.push(sym.clone());
        }
    }
    for b in &c.bitmaps {
        if s.doc.bitmap(b.id).is_none() {
            max_id = max_id.max(b.id.0);
            s.doc.bitmaps.push(b.clone());
        }
    }
    for x in &c.sounds {
        if s.doc.sound(x.id).is_none() {
            max_id = max_id.max(x.id.0);
            s.doc.sounds.push(x.clone());
        }
    }
    s.doc.next_id = s.doc.next_id.max(max_id.saturating_add(1));
}

#[cfg(test)]
#[path = "transfer_tests.rs"]
mod tests;

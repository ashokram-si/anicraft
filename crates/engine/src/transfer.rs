//! Library items that travel with copied artwork into another document (ADR 0112).
//!
//! A copy keeps the symbols, bitmaps and sounds the artwork uses, and which document it was made
//! in ([`Session::origin`]). Pasted back into that document, the artwork uses the items that are
//! already there. Pasted into another one, ids mean nothing (each document counts its own), so
//! every item comes along under a new id, with a new name where the Library's top level already
//! has that name, and the pasted artwork is pointed at the new ids:
//!
//! * a bitmap or sound the document already has, name and data alike, is used as it is;
//! * an item this session already brought in, unchanged on both sides since, is used again, so
//!   pasting the same thing twice doesn't fill the Library with copies. For a symbol, everything
//!   it holds has to be used again too.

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
/// The most brought-in items of a kind a session remembers; past it, it starts over.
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

/// What pastes brought in from other documents.
#[derive(Default)]
pub(crate) struct Brought {
    symbols: Vec<Pair<Symbol>>,
    bitmaps: Vec<Pair<Bitmap>>,
    sounds: Vec<Pair<Sound>>,
}

#[cfg(test)]
impl Brought {
    /// Fills the memory of bitmaps and sounds: the next one of each makes the session forget the others.
    pub(crate) fn fill(&mut self) {
        while let Some(Pair { from, here, .. }) = self.bitmaps.first().filter(|_| self.bitmaps.len() < MAX_REMEMBERED) {
            self.bitmaps.push(Pair { origin: 0, from: from.clone(), here: here.clone() });
        }
        while let Some(Pair { from, here, .. }) = self.sounds.first().filter(|_| self.sounds.len() < MAX_REMEMBERED) {
            self.sounds.push(Pair { origin: 0, from: from.clone(), here: here.clone() });
        }
    }
}

/// An item brought in from the document `origin`: as it was there, and as it is here.
struct Pair<T> {
    origin: u64,
    from: Arc<T>,
    here: Arc<T>,
}

fn remember<T>(all: &mut Vec<Pair<T>>, origin: u64, from: &Arc<T>, here: Arc<T>) {
    if all.len() >= MAX_REMEMBERED {
        all.clear();
    }
    all.push(Pair { origin, from: from.clone(), here });
}

/// The latest copy of `from`, a bitmap or sound of the document `origin`, that is still in
/// `library` as it came. It can have another name here, where the Library had that name already.
fn known<T>(all: &[Pair<T>], origin: u64, from: &Arc<T>, library: &[Arc<T>]) -> Option<Arc<T>> {
    let b = all.iter().rev().find(|b| b.origin == origin && Arc::ptr_eq(&b.from, from) && library.iter().any(|x| Arc::ptr_eq(x, &b.here)))?;
    Some(b.here.clone())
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

/// What the bitmap `b`, copied in the document `origin`, is called here, if it is here: brought in
/// before, or the same picture under the same name.
fn bitmap_here(s: &Session, origin: u64, b: &Arc<Bitmap>) -> Option<BitmapId> {
    let same = |x: &&Arc<Bitmap>| x.name == b.name && x.width == b.width && x.height == b.height && x.smoothing == b.smoothing && (Arc::ptr_eq(&x.png, &b.png) || x.png == b.png);
    known(&s.brought.bitmaps, origin, b, &s.doc.bitmaps).map(|x| x.id).or_else(|| s.doc.bitmaps.iter().find(same).map(|x| x.id))
}

/// What the sound `x` is called here, if it is here, as [`bitmap_here`].
fn sound_here(s: &Session, origin: u64, x: &Arc<Sound>) -> Option<SoundId> {
    let same = |y: &&Arc<Sound>| y.name == x.name && y.format == x.format && y.frames == x.frames && (Arc::ptr_eq(&y.data, &x.data) || y.data == x.data);
    known(&s.brought.sounds, origin, x, &s.doc.sounds).map(|y| y.id).or_else(|| s.doc.sounds.iter().find(same).map(|y| y.id))
}

/// A symbol brought in before, by what it is called here.
struct Earlier {
    here: SymbolId,
    /// What the carried symbol holds, each with what the copy holds in its place.
    held: Vec<(LibraryItem, LibraryItem)>,
}

/// What is here already of what `c` carries, and what it is called here: the bitmaps and sounds,
/// and the symbols that were brought in before and are used again. Such a symbol is the same there and here as it was then, and so is everything it holds:
/// a changed one inside it would come in beside the old one, and one paste would show both.
fn here_already(s: &Session, c: &Carried) -> IdMap {
    let library: HashSet<*const Symbol> = s.doc.library.iter().map(Arc::as_ptr).collect();
    let mut before: HashMap<*const Symbol, Vec<&Arc<Symbol>>> = HashMap::new();
    for b in s.brought.symbols.iter().filter(|b| b.origin == c.origin && library.contains(&Arc::as_ptr(&b.here))) {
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
    let bitmaps: HashMap<BitmapId, BitmapId> = c.bitmaps.iter().filter_map(|b| Some((b.id, bitmap_here(s, c.origin, b)?))).collect();
    let sounds: HashMap<SoundId, SoundId> = c.sounds.iter().filter_map(|x| Some((x.id, sound_here(s, c.origin, x)?))).collect();
    let same_media = |there: LibraryItem, here: LibraryItem| match (there, here) {
        (LibraryItem::Bitmap(a), LibraryItem::Bitmap(b)) => bitmaps.get(&a) == Some(&b),
        (LibraryItem::Sound(a), LibraryItem::Sound(b)) => sounds.get(&a) == Some(&b),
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
    IdMap { symbols: is, bitmaps, sounds }
}

/// Whether pasting the artwork `c` was copied with would put an open symbol inside itself. Goes by
/// the symbols [`bring`] will use, and changes nothing.
pub(crate) fn would_nest(s: &Session, c: &Carried) -> bool {
    if s.editing.is_empty() {
        return false;
    }
    let carried: HashMap<SymbolId, &Arc<Symbol>> = c.symbols.iter().map(|x| (x.id, x)).collect();
    let reused = here_already(s, c).symbols;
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
    // Decided once: what comes in below can make the session forget what it brought in before.
    let mut map = here_already(s, c);
    for b in &c.bitmaps {
        map.bitmaps.entry(b.id).or_insert_with(|| {
            let mut copy = (**b).clone();
            copy.id = BitmapId(s.doc.alloc_id());
            copy.name = s.doc.unique_name(None, &b.name);
            let id = copy.id;
            let here = Arc::new(copy);
            s.doc.bitmaps.push(here.clone());
            remember(&mut s.brought.bitmaps, c.origin, b, here);
            id
        });
    }
    for x in &c.sounds {
        map.sounds.entry(x.id).or_insert_with(|| {
            let mut copy = (**x).clone();
            copy.id = SoundId(s.doc.alloc_id());
            copy.name = s.doc.unique_name(None, &x.name);
            let id = copy.id;
            let here = Arc::new(copy);
            s.doc.sounds.push(here.clone());
            remember(&mut s.brought.sounds, c.origin, x, here);
            id
        });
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
        remember(&mut s.brought.symbols, c.origin, sym, here);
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

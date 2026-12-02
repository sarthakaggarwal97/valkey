//! JSONPath: compiled once into a flat step array, cached (keyed by the
//! path text), and evaluated by walking the document in place. A match is a
//! `Ref` into the document, so nothing is allocated per matched node; a
//! locator is recorded only for write commands.
//!
//! Supported: `$`, `.key`, `['key']`, `["key"]`, `[n]`, `[-n]`, `[*]`, `.*`,
//! `..key`, `..[*]`, `..[n]`, and the legacy forms (`.a.b[0]`, `a.b`, `.`).
//! Not supported (see DESIGN.md): slices, unions, filters.

use crate::edit::{bytes_no_escape, Step};
use crate::keys;
use crate::read::*;
use crate::small::Small;
use std::cell::RefCell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PErr {
    Syntax,
    NotExist,
    IndexRange,
    NotArray,
    InsertArray,
    TooLong,
}

impl PErr {
    pub fn msg(self) -> &'static str {
        match self {
            PErr::Syntax => "SYNTAXERR Invalid JSON path",
            PErr::NotExist => "NONEXISTENT JSON path does not exist",
            PErr::IndexRange => "OUTOFBOUNDARIES Array index is out of bounds",
            PErr::NotArray => "WRONGTYPE JSON element is not an array",
            PErr::InsertArray => "ERROR Cannot insert a member into a non-object value",
            PErr::TooLong => "LIMIT Query string size limit is exceeded",
        }
    }
    pub fn is_syntax(self) -> bool {
        matches!(self, PErr::Syntax | PErr::TooLong)
    }
}

#[derive(Clone, Debug)]
pub enum Sel {
    Key { name: Vec<u8>, id: u32 },
    Idx(i64),
    Wild,
}

#[derive(Clone, Debug)]
pub struct Seg {
    pub desc: bool,
    pub sel: Sel,
}

pub struct Path {
    pub segs: Vec<Seg>,
    pub v2: bool,
    pub root: bool,
    pub err: Option<PErr>,
    pub singular: bool,
}

impl Drop for Path {
    fn drop(&mut self) {
        let main = keys::on_main();
        for s in &self.segs {
            if let Sel::Key { id, .. } = &s.sel {
                if *id != 0 {
                    keys::decr(*id, main);
                }
            }
        }
    }
}

fn key_sel(name: Vec<u8>) -> Sel {
    let id = keys::intern(&name, bytes_no_escape(&name));
    Sel::Key { name, id }
}

fn is_name_end(c: u8) -> bool {
    c == b'.' || c == b'['
}

/// Compiles a path in either syntax.
pub fn compile(s: &[u8]) -> Path {
    // the path ends at the first NUL
    let s = match s.iter().position(|&c| c == 0) {
        Some(p) => &s[..p],
        None => s,
    };
    let mut p = Path { segs: Vec::new(), v2: s.first() == Some(&b'$'), root: false, err: None, singular: true };
    if s.len() > 128 * 1024 {
        p.err = Some(PErr::TooLong);
        return p;
    }
    if s == b"$" || s == b"." {
        p.root = true;
        return p;
    }
    let mut i = 0usize;
    if p.v2 {
        i = 1;
    }
    let n = s.len();
    if n == 0 {
        p.err = Some(PErr::Syntax);
        return p;
    }
    let mut first = true;
    while i < n {
        let c = s[i];
        let mut desc = false;
        if c == b'.' {
            if i + 1 < n && s[i + 1] == b'.' {
                desc = true;
                i += 2;
                if i < n && s[i] == b'.' {
                    p.err = Some(PErr::Syntax);
                    return p;
                }
            } else {
                i += 1;
            }
            if i >= n {
                // trailing '.': legacy "a." or "." handled above
                p.err = Some(PErr::Syntax);
                return p;
            }
            if s[i] == b'[' {
                // `.[0]` / `..[*]`
            } else if s[i] == b'*' {
                i += 1;
                p.segs.push(Seg { desc, sel: Sel::Wild });
                p.singular = false;
                first = false;
                continue;
            } else {
                let st = i;
                while i < n && !is_name_end(s[i]) {
                    i += 1;
                }
                if i == st {
                    p.err = Some(PErr::Syntax);
                    return p;
                }
                p.segs.push(Seg { desc, sel: key_sel(s[st..i].to_vec()) });
                if desc {
                    p.singular = false;
                }
                first = false;
                continue;
            }
        } else if c != b'[' {
            // legacy: a leading bare name
            if !first || p.v2 {
                p.err = Some(PErr::Syntax);
                return p;
            }
            let st = i;
            while i < n && !is_name_end(s[i]) {
                i += 1;
            }
            p.segs.push(Seg { desc: false, sel: key_sel(s[st..i].to_vec()) });
            first = false;
            continue;
        }
        // bracket
        if s[i] != b'[' {
            p.err = Some(PErr::Syntax);
            return p;
        }
        i += 1;
        while i < n && s[i] == b' ' {
            i += 1;
        }
        if i >= n {
            p.err = Some(PErr::Syntax);
            return p;
        }
        let sel;
        match s[i] {
            b'*' => {
                i += 1;
                sel = Sel::Wild;
                p.singular = false;
            }
            q @ (b'\'' | b'"') => {
                i += 1;
                let mut name = Vec::new();
                loop {
                    if i >= n {
                        p.err = Some(PErr::Syntax);
                        return p;
                    }
                    let ch = s[i];
                    if ch == q {
                        i += 1;
                        break;
                    }
                    if ch == b'\\' && i + 1 < n {
                        i += 1;
                        name.push(s[i]);
                        i += 1;
                        continue;
                    }
                    name.push(ch);
                    i += 1;
                }
                sel = key_sel(name);
            }
            b'-' | b'0'..=b'9' => {
                let st = i;
                if s[i] == b'-' {
                    i += 1;
                }
                let ds = i;
                while i < n && s[i].is_ascii_digit() {
                    i += 1;
                }
                if i == ds {
                    p.err = Some(PErr::Syntax);
                    return p;
                }
                match std::str::from_utf8(&s[st..i]).unwrap().parse::<i64>() {
                    Ok(v) => sel = Sel::Idx(v),
                    Err(_) => {
                        p.err = Some(PErr::Syntax);
                        return p;
                    }
                }
            }
            _ => {
                p.err = Some(PErr::Syntax);
                return p;
            }
        }
        while i < n && s[i] == b' ' {
            i += 1;
        }
        if i >= n || s[i] != b']' {
            // unions, slices and filters are not supported
            p.err = Some(PErr::Syntax);
            return p;
        }
        i += 1;
        if desc {
            p.singular = false;
        }
        p.segs.push(Seg { desc, sel });
        first = false;
    }
    p
}

// ---------------------------------------------------------------------------
// Cache
// ---------------------------------------------------------------------------

const CACHE_SLOTS: usize = 512;
const CACHE_MAX_LEN: usize = 128;

/// One slot of the cache. The key buffer is kept when the slot is replaced.
struct Slot {
    key: Vec<u8>,
    path: Option<Rc<Path>>,
}

thread_local! {
    static CACHE: RefCell<Vec<Slot>> = const { RefCell::new(Vec::new()) };
}

#[inline]
fn cache_hash(s: &[u8]) -> usize {
    // FNV-1a: paths are short, so a byte loop is cheaper than a keyed hash.
    let mut h: u64 = 0xcbf29ce484222325;
    for &b in s {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    (h ^ (h >> 32)) as usize
}

/// Compiled path for `s`. Paths of up to 128 bytes are cached in a
/// direct-mapped table: a hit compares one key, and a miss replaces the slot
/// it hashes to, so neither searches the table.
pub fn get_path(s: &[u8]) -> Rc<Path> {
    if s.len() > CACHE_MAX_LEN {
        return Rc::new(compile(s));
    }
    CACHE.with(|c| {
        let mut c = c.borrow_mut();
        if c.is_empty() {
            c.resize_with(CACHE_SLOTS, || Slot { key: Vec::new(), path: None });
        }
        let slot = &mut c[cache_hash(s) & (CACHE_SLOTS - 1)];
        if let Some(p) = &slot.path {
            if slot.key == s {
                return p.clone();
            }
        }
        let p = Rc::new(compile(s));
        slot.key.clear();
        slot.key.extend_from_slice(s);
        slot.path = Some(p.clone());
        p
    })
}

pub fn cache_clear() {
    CACHE.with(|c| c.borrow_mut().clear());
}

// ---------------------------------------------------------------------------
// Evaluation
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Read,
    Update,
    Insert,
    Delete,
}

#[derive(Default)]
pub struct Matches {
    pub refs: Vec<Ref>,
    /// (start, len) into `steps` per match, only when locators were requested.
    pub locs: Vec<(u32, u32)>,
    pub steps: Vec<Step>,
    /// Members an INSERT would add: (parent start, parent len, name).
    pub inserts: Vec<(u32, u32, Vec<u8>)>,
    pub raw_err: Option<PErr>,
    pub v2: bool,
}

impl Matches {
    pub fn loc(&self, i: usize) -> &[Step] {
        let (s, l) = self.locs[i];
        &self.steps[s as usize..(s + l) as usize]
    }
    pub fn insert_parent(&self, i: usize) -> &[Step] {
        let (s, l, _) = &self.inserts[i];
        &self.steps[*s as usize..(*s + *l) as usize]
    }
}

struct Ev<'a> {
    m: &'a mut Matches,
    track: bool,
    mode: Mode,
    steps: Small<Step, 16>,
    visits: u64,
}

const MAX_VISITS: u64 = 50_000_000;

impl Ev<'_> {
    #[inline]
    fn emit(&mut self, r: Ref) {
        self.m.refs.push(r);
        if self.track {
            let start = self.m.steps.len() as u32;
            self.m.steps.extend_from_slice(&self.steps);
            self.m.locs.push((start, self.steps.len() as u32));
        }
    }

    fn err(&mut self, e: PErr) {
        if self.m.raw_err.is_none() {
            self.m.raw_err = Some(e);
        }
    }

    fn walk(&mut self, segs: &[Seg], r: Ref) {
        if segs.is_empty() {
            self.emit(r);
            return;
        }
        let seg = &segs[0];
        if seg.desc {
            self.descend(segs, r);
        } else {
            self.apply(segs, r);
        }
    }

    /// `..sel`: apply the selector at r and at every descendant container.
    fn descend(&mut self, segs: &[Seg], r: Ref) {
        self.visits += 1;
        if self.visits > MAX_VISITS {
            return;
        }
        let Some(c) = cont(&r) else { return };
        self.apply_quiet(segs, r);
        for (n, (id, child)) in iter(&c).enumerate() {
            if cont(&child).is_some() {
                if self.track {
                    self.steps.push(Step { pos: n as u32, keyid: id });
                }
                self.descend(segs, child);
                if self.track {
                    self.steps.pop();
                }
            }
        }
    }

    /// Applies the first selector at r without recording errors (used under `..`).
    fn apply_quiet(&mut self, segs: &[Seg], r: Ref) {
        let saved = self.m.raw_err;
        self.apply(segs, r);
        self.m.raw_err = saved;
    }

    fn apply(&mut self, segs: &[Seg], r: Ref) {
        let seg = &segs[0];
        let rest = &segs[1..];
        let c = cont(&r);
        match &seg.sel {
            Sel::Key { id, .. } => {
                let Some(c) = c.filter(is_object) else {
                    if matches!(self.mode, Mode::Insert | Mode::Delete) && !seg.desc {
                        self.err(PErr::InsertArray);
                    } else {
                        self.err(PErr::NotExist);
                    }
                    return;
                };
                match object_get(&c, *id) {
                    Some(child) => {
                        if self.track {
                            self.steps.push(Step { pos: 0, keyid: *id });
                        }
                        self.walk(rest, child);
                        if self.track {
                            self.steps.pop();
                        }
                    }
                    None => {
                        if self.mode == Mode::Insert && rest.is_empty() && !seg.desc {
                            let Sel::Key { name, .. } = &seg.sel else { unreachable!() };
                            let start = self.m.steps.len() as u32;
                            self.m.steps.extend_from_slice(&self.steps);
                            self.m.inserts.push((start, self.steps.len() as u32, name.clone()));
                        } else {
                            self.err(PErr::NotExist);
                        }
                    }
                }
            }
            Sel::Idx(i) => {
                let Some(c) = c.filter(|c| !is_object(c)) else {
                    self.err(PErr::NotArray);
                    return;
                };
                let n = count(&c) as i64;
                let idx = if *i < 0 { n + *i } else { *i };
                if idx < 0 || idx >= n {
                    self.err(PErr::IndexRange);
                    return;
                }
                if let Some(child) = array_get(&c, idx as u32) {
                    if self.track {
                        self.steps.push(Step { pos: idx as u32, keyid: 0 });
                    }
                    self.walk(rest, child);
                    if self.track {
                        self.steps.pop();
                    }
                }
            }
            Sel::Wild => {
                let Some(c) = c else {
                    return;
                };
                let obj = is_object(&c);
                for (n, (id, child)) in iter(&c).enumerate() {
                    if self.track {
                        self.steps.push(if obj { Step { pos: n as u32, keyid: id } } else { Step { pos: n as u32, keyid: 0 } });
                    }
                    self.walk(rest, child);
                    if self.track {
                        self.steps.pop();
                    }
                }
            }
        }
    }
}

/// Evaluates a compiled path against the document word `d` (0 = no document).
/// Returns the error to report, if any; matches found are in `out`.
pub fn eval(p: &Path, d: u64, mode: Mode, track: bool, out: &mut Matches) -> Option<PErr> {
    out.refs.clear();
    out.locs.clear();
    out.steps.clear();
    out.inserts.clear();
    out.raw_err = None;
    out.v2 = p.v2;
    if let Some(e) = p.err {
        return Some(e);
    }
    if d == 0 {
        return None;
    }
    let track = track || mode == Mode::Insert;
    let mut ev = Ev { m: out, track, mode, steps: Small::new(), visits: 0 };
    ev.walk(&p.segs, doc_root(d));
    let raw = ev.m.raw_err;
    // A `$` read or update reports only syntax-class errors; a legacy path every error.
    if let Some(e) = raw {
        if mode == Mode::Insert || mode == Mode::Delete || !p.v2 {
            if !(e == PErr::NotExist && mode != Mode::Insert) {
                return Some(e);
            }
        }
    }
    None
}

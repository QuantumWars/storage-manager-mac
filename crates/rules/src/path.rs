//! Comparing paths by their parts. Letter case is ignored, as APFS does on a
//! startup disk.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Same,
    /// The path lies in the other one.
    Inside,
    /// The path contains the other one.
    Above,
    Apart,
}

fn lower(b: u8) -> u8 {
    if b >= b'A' && b <= b'Z' { b + 32 } else { b }
}

pub fn same_name(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if lower(a[i]) != lower(b[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// Tells if `text` is found in `name`, starting at `at` or, if `anywhere`, later.
fn found(name: &[u8], text: &[u8], anywhere: bool, to_end: bool) -> bool {
    let mut at = 0;
    while at + text.len() <= name.len() {
        let end = at + text.len();
        if same_name(&name[at..end], text) && (!to_end || end == name.len()) {
            return true;
        }
        if !anywhere {
            return false;
        }
        at += 1;
    }
    false
}

/// A `*` at the start or the end of a pattern stands for any text, also none.
fn matches(name: &[u8], pattern: &[u8]) -> bool {
    let mut from = 0;
    let mut to = pattern.len();
    let open_start = to > 0 && pattern[0] == b'*';
    if open_start {
        from = 1;
    }
    let open_end = to > from && pattern[to - 1] == b'*';
    if open_end {
        to -= 1;
    }
    found(name, &pattern[from..to], open_start, !open_end)
}

/// The end of the part that starts at `from`.
fn part_end(path: &[u8], from: usize) -> usize {
    let mut i = from;
    while i < path.len() && path[i] != b'/' {
        i += 1;
    }
    i
}

/// Tells if `path` is absolute and has no empty part, no `.`, no `..` and no NUL.
pub fn is_clean(path: &[u8]) -> bool {
    if path.len() < 2 || path[0] != b'/' {
        return false;
    }
    let mut at = 1;
    loop {
        let end = part_end(path, at);
        let part = &path[at..end];
        if part.is_empty() || same_name(part, b".") || same_name(part, b"..") {
            return false;
        }
        let mut i = 0;
        while i < part.len() {
            if part[i] == 0 {
                return false;
            }
            i += 1;
        }
        if end == path.len() {
            return true;
        }
        at = end + 1;
    }
}

/// How `path` lies to `pattern`. Both are relative, with no slash at the ends.
/// The parts of the pattern may start and end with `*`.
pub fn relation(path: &[u8], pattern: &[u8]) -> Relation {
    let mut p = 0;
    let mut q = 0;
    loop {
        let p_done = p >= path.len();
        let q_done = q >= pattern.len();
        if p_done && q_done {
            return Relation::Same;
        }
        if p_done {
            return Relation::Above;
        }
        if q_done {
            return Relation::Inside;
        }
        let p_end = part_end(path, p);
        let q_end = part_end(pattern, q);
        if !matches(&path[p..p_end], &pattern[q..q_end]) {
            return Relation::Apart;
        }
        p = p_end + 1;
        q = q_end + 1;
    }
}

/// The part of `path` below `home`, or `None` if it lies elsewhere. The home
/// itself gives an empty path. Here letter case counts, since both come from
/// the file system.
pub fn strip<'a>(path: &'a [u8], home: &[u8]) -> Option<&'a [u8]> {
    if path.len() < home.len() {
        return None;
    }
    let mut i = 0;
    while i < home.len() {
        if path[i] != home[i] {
            return None;
        }
        i += 1;
    }
    if path.len() == home.len() {
        return Some(&path[path.len()..]);
    }
    if path[home.len()] != b'/' {
        return None;
    }
    Some(&path[home.len() + 1..])
}

pub fn last_name(path: &[u8]) -> &[u8] {
    let mut i = path.len();
    while i > 0 && path[i - 1] != b'/' {
        i -= 1;
    }
    &path[i..]
}

/// Tells if a part of `path` starts with a dot.
pub fn has_hidden_part(path: &[u8]) -> bool {
    let mut at = 0;
    while at < path.len() {
        if path[at] == b'.' {
            return true;
        }
        at = part_end(path, at) + 1;
    }
    false
}

/// Tells if a part of `path` is `name`.
pub fn has_part(path: &[u8], name: &[u8]) -> bool {
    let mut at = 0;
    while at < path.len() {
        let end = part_end(path, at);
        if same_name(&path[at..end], name) {
            return true;
        }
        at = end + 1;
    }
    false
}

fn ends_with(name: &[u8], ending: &[u8]) -> bool {
    name.len() >= ending.len() && same_name(&name[name.len() - ending.len()..], ending)
}

/// Tells if a part of `path` is a package with one of these endings.
pub fn has_package(path: &[u8], endings: &[&str]) -> bool {
    let mut at = 0;
    while at < path.len() {
        let end = part_end(path, at);
        let mut i = 0;
        while i < endings.len() {
            if ends_with(&path[at..end], endings[i].as_bytes()) {
                return true;
            }
            i += 1;
        }
        at = end + 1;
    }
    false
}

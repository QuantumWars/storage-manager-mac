//! Decides what may be deleted. Nothing in the app deletes without asking here.
//!
//! This crate is plain Rust with no dependencies and no `unsafe`, and it does no
//! input or output, so that Rattle can check these same files.
//!
//! Paths are bytes. A caller passes the path as the file system spells it (see
//! `F_GETPATH`), and not as someone typed it.

#![forbid(unsafe_code)]

pub mod catalog;
pub mod path;

use catalog::{CACHES, PROTECTED, PROTECTED_PACKAGES, TOP_FOLDERS, TRASHABLE_LIBRARY};
use path::{Relation, is_clean, last_name, relation, same_name, strip};

/// Who proposes to remove the path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The cache at this index of `catalog::CACHES`.
    Cache(usize),
    /// A folder in a project that a tool makes again.
    Build,
    /// The person picked it, such as a duplicate or an old file.
    Choice,
}

/// What the caller found out about the path just before asking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Facts {
    /// It is still the file or folder that the scan saw.
    pub same_file: bool,
    pub is_link: bool,
    /// The app that owns it is running, or a process works in its project.
    pub in_use: bool,
    /// The project file that proves a tool can make it again is beside it.
    pub has_marker: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct Request<'a> {
    pub path: &'a [u8],
    pub home: &'a [u8],
    pub origin: Origin,
    pub facts: Facts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Changed,
    Link,
    BadPath,
    OutsideHome,
    Protected,
    InUse,
    NotOnList,
    NoProjectFile,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Delete at once: a tool or an app makes it again.
    Delete,
    /// Move to the Trash, from where it can be put back.
    Trash,
    Refuse(Refusal),
}

/// The only way to a deletion.
pub fn decide(request: &Request) -> Verdict {
    let facts = request.facts;
    if !facts.same_file {
        return Verdict::Refuse(Refusal::Changed);
    }
    if facts.is_link {
        return Verdict::Refuse(Refusal::Link);
    }
    if !is_clean(request.path) || !is_clean(request.home) {
        return Verdict::Refuse(Refusal::BadPath);
    }
    let Some(inside) = strip(request.path, request.home) else {
        return Verdict::Refuse(Refusal::OutsideHome);
    };
    if is_protected(inside) {
        return Verdict::Refuse(Refusal::Protected);
    }
    if facts.in_use {
        return Verdict::Refuse(Refusal::InUse);
    }
    match request.origin {
        Origin::Cache(index) => decide_cache(inside, index),
        Origin::Build => decide_build(inside, facts.has_marker),
        Origin::Choice => decide_choice(inside),
    }
}

fn decide_cache(inside: &[u8], index: usize) -> Verdict {
    if index >= CACHES.len() {
        return Verdict::Refuse(Refusal::NotOnList);
    }
    match relation(inside, CACHES[index].path.as_bytes()) {
        Relation::Same | Relation::Inside => Verdict::Delete,
        Relation::Above | Relation::Apart => Verdict::Refuse(Refusal::NotOnList),
    }
}

fn decide_build(inside: &[u8], has_marker: bool) -> Verdict {
    if !has_marker {
        return Verdict::Refuse(Refusal::NoProjectFile);
    }
    // Apps keep their own `node_modules` in the Library.
    if relation(inside, b"Library") != Relation::Apart {
        return Verdict::Refuse(Refusal::NotOnList);
    }
    // A tool that was installed also has a `node_modules` and a project file,
    // but it lies in a hidden folder or in another `node_modules`.
    let name = last_name(inside);
    let project = &inside[..inside.len() - name.len()];
    if path::has_hidden_part(project) || path::has_part(project, b"node_modules") {
        return Verdict::Refuse(Refusal::NotOnList);
    }
    let mut i = 0;
    while i < catalog::BUILD_FOLDERS.len() {
        if same_name(name, catalog::BUILD_FOLDERS[i].as_bytes()) {
            return Verdict::Delete;
        }
        i += 1;
    }
    Verdict::Refuse(Refusal::NotOnList)
}

fn decide_choice(inside: &[u8]) -> Verdict {
    if relation(inside, b".Trash") != Relation::Apart {
        return Verdict::Refuse(Refusal::NotOnList);
    }
    let mut i = 0;
    while i < TOP_FOLDERS.len() {
        if relation(inside, TOP_FOLDERS[i].as_bytes()) == Relation::Same {
            return Verdict::Refuse(Refusal::Protected);
        }
        i += 1;
    }
    if relation(inside, b"Library") == Relation::Apart {
        return Verdict::Trash;
    }
    let mut i = 0;
    while i < TRASHABLE_LIBRARY.len() {
        if relation(inside, TRASHABLE_LIBRARY[i].as_bytes()) == Relation::Inside {
            return Verdict::Trash;
        }
        i += 1;
    }
    Verdict::Refuse(Refusal::NotOnList)
}

/// Tells if removing `inside`, a path relative to the home, would touch a
/// protected path: it is one, lies in one, or contains one.
pub fn is_protected(inside: &[u8]) -> bool {
    if inside.is_empty() {
        return true;
    }
    let mut i = 0;
    while i < PROTECTED.len() {
        if relation(inside, PROTECTED[i].as_bytes()) != Relation::Apart {
            return true;
        }
        i += 1;
    }
    path::has_package(inside, PROTECTED_PACKAGES)
}

/// Tells if what lies in `inside`, a path relative to the home, is nobody else's
/// business: it is a protected path or lies in one. An assistant may hear how
/// large such a folder is, and nothing about its contents.
pub fn is_private(inside: &[u8]) -> bool {
    let mut i = 0;
    while i < PROTECTED.len() {
        if is_in(inside, PROTECTED[i]) {
            return true;
        }
        i += 1;
    }
    let mut i = 0;
    while i < catalog::PRIVATE.len() {
        if is_in(inside, catalog::PRIVATE[i]) {
            return true;
        }
        i += 1;
    }
    path::has_package(inside, PROTECTED_PACKAGES)
}

fn is_in(inside: &[u8], place: &str) -> bool {
    match relation(inside, place.as_bytes()) {
        Relation::Same | Relation::Inside => true,
        Relation::Above | Relation::Apart => false,
    }
}

#[cfg(test)]
mod tests;

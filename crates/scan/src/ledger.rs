//! Splits the whole disk into named parts that add up to its size.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::volume::Container;
use crate::walk::{Node, Scan};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize)]
pub enum Category {
    YourFiles,
    Code,
    ProjectBuilds,
    Apps,
    AppData,
    Caches,
    DeveloperTools,
    Trash,
    SystemFiles,
    MacOs,
    Swap,
    NotReadable,
    Free,
}

impl Category {
    pub const ALL: [Category; 13] = [
        Category::YourFiles,
        Category::Code,
        Category::ProjectBuilds,
        Category::Apps,
        Category::AppData,
        Category::Caches,
        Category::DeveloperTools,
        Category::Trash,
        Category::SystemFiles,
        Category::MacOs,
        Category::Swap,
        Category::NotReadable,
        Category::Free,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::YourFiles => "Your files",
            Category::Code => "Code projects",
            Category::ProjectBuilds => "Project build folders",
            Category::Apps => "Applications",
            Category::AppData => "App data",
            Category::Caches => "Caches",
            Category::DeveloperTools => "Developer tools",
            Category::Trash => "Trash",
            Category::SystemFiles => "System and shared files",
            Category::MacOs => "macOS",
            Category::Swap => "Swap",
            Category::NotReadable => "Not readable or shared",
            Category::Free => "Free",
        }
    }

    pub fn explain(self) -> &'static str {
        match self {
            Category::YourFiles => "Documents, downloads, media and other folders you made",
            Category::Code => "Source, history and assets of your projects",
            Category::ProjectBuilds => "node_modules, target and similar. Your tools make them again",
            Category::Apps => "Installed apps",
            Category::AppData => "Settings, databases and downloads that apps keep in your Library",
            Category::Caches => "Copies that apps and tools make again when they need them",
            Category::DeveloperTools => "Toolchains, simulators, Homebrew and package managers",
            Category::Trash => "Deleted files that still use space until you empty the Trash",
            Category::SystemFiles => "Logs, temporary files and support files outside your home",
            Category::MacOs => "The system, its startup files and recovery",
            Category::Swap => "Memory that macOS moved to the disk",
            Category::NotReadable => {
                "Folders this app may not open, snapshots and file system records"
            }
            Category::Free => "Not in use",
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Line {
    pub category: Category,
    pub bytes: u64,
    /// The largest folders in it.
    pub top: Vec<(PathBuf, u64)>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Ledger {
    pub size: u64,
    pub lines: Vec<Line>,
}

impl Ledger {
    pub fn bytes(&self, category: Category) -> u64 {
        self.lines.iter().find(|l| l.category == category).map_or(0, |l| l.bytes)
    }
}

/// Folders of a home, by path. The longest match wins.
const HOME: &[(&str, Category)] = &[
    ("", Category::YourFiles),
    ("code", Category::Code),
    ("Developer", Category::Code),
    ("Projects", Category::Code),
    ("Applications", Category::Apps),
    (".Trash", Category::Trash),
    ("Library", Category::AppData),
    ("Library/Caches", Category::Caches),
    ("Library/Logs", Category::Caches),
    ("Library/Developer", Category::DeveloperTools),
    ("Library/Android", Category::DeveloperTools),
    ("Library/pnpm", Category::DeveloperTools),
    (".cache", Category::Caches),
    (".npm", Category::Caches),
    (".bun/install/cache", Category::Caches),
    (".gradle/caches", Category::Caches),
    (".cargo", Category::DeveloperTools),
    (".cargo/registry", Category::Caches),
    (".rustup", Category::DeveloperTools),
    (".gradle", Category::DeveloperTools),
    (".nvm", Category::DeveloperTools),
    (".pyenv", Category::DeveloperTools),
    (".bun", Category::DeveloperTools),
    (".docker", Category::DeveloperTools),
    (".vscode", Category::DeveloperTools),
    (".local", Category::DeveloperTools),
    (".venvs", Category::DeveloperTools),
    ("go", Category::DeveloperTools),
];

/// Folders of the Data volume outside the homes.
const VOLUME: &[(&str, Category)] = &[
    ("", Category::SystemFiles),
    ("Applications", Category::Apps),
    ("opt/homebrew", Category::DeveloperTools),
    ("usr/local", Category::DeveloperTools),
    ("Library/Developer", Category::DeveloperTools),
    ("Library/Caches", Category::Caches),
    ("private/var/folders", Category::Caches),
];

fn is_code_or_hidden_tool(name: &OsStr) -> Option<Category> {
    // A hidden folder at the top of a home is a tool's own, never a document.
    name.as_encoded_bytes().starts_with(b".").then_some(Category::AppData)
}

struct Sorter {
    totals: Vec<(Category, u64, Vec<(PathBuf, u64)>)>,
}

impl Sorter {
    fn add(&mut self, category: Category, path: PathBuf, bytes: u64) {
        if bytes == 0 {
            return;
        }
        if let Some(t) = self.totals.iter_mut().find(|t| t.0 == category) {
            t.1 += bytes;
            t.2.push((path, bytes));
        } else {
            self.totals.push((category, bytes, vec![(path, bytes)]));
        }
    }

    /// Charges `node` to the table's categories. Descends only where a deeper
    /// entry of the table needs it.
    fn sort(
        &mut self,
        node: &Node,
        base: &Path,
        relative: &str,
        inherited: Category,
        table: &[(&str, Category)],
        builds: &dyn Fn(&Path) -> u64,
    ) {
        let own = table.iter().find(|(p, _)| p.eq_ignore_ascii_case(relative)).map(|(_, c)| *c);
        let category = own.unwrap_or(inherited);
        let prefix = if relative.is_empty() { String::new() } else { format!("{relative}/") };
        let deeper = |rel: &str| {
            let below = format!("{rel}/");
            table.iter().any(|(p, _)| {
                p.eq_ignore_ascii_case(rel)
                    || (p.len() > below.len()
                        && p.is_char_boundary(below.len())
                        && p[..below.len()].eq_ignore_ascii_case(&below))
            })
        };
        let mut rest = node.sizes.on_disk;
        for child in &node.children {
            let Some(name) = child.name.to_str() else { continue };
            let rel = format!("{prefix}{name}");
            if child.is_dir() && deeper(&rel) {
                rest = rest.saturating_sub(child.sizes.on_disk);
                self.sort(child, &base.join(name), &rel, category, table, builds);
            } else if relative.is_empty() && child.is_dir() {
                // Show the top folders of a home or a volume one by one.
                rest = rest.saturating_sub(child.sizes.on_disk);
                let mut c = category;
                if category == Category::YourFiles {
                    c = is_code_or_hidden_tool(&child.name).unwrap_or(c);
                }
                self.charge(c, base.join(name), child.sizes.on_disk, builds);
            }
        }
        self.charge(category, base.to_path_buf(), rest, builds);
    }

    /// Takes the build folders inside `path` out of its own category.
    fn charge(
        &mut self,
        category: Category,
        path: PathBuf,
        bytes: u64,
        builds: &dyn Fn(&Path) -> u64,
    ) {
        let in_builds = match category {
            Category::Code | Category::YourFiles => builds(&path).min(bytes),
            _ => 0,
        };
        self.add(Category::ProjectBuilds, path.clone(), in_builds);
        self.add(category, path, bytes - in_builds);
    }
}

/// The path that a person knows, for one on the Data volume.
pub fn display_path(path: &Path) -> PathBuf {
    match path.strip_prefix("/System/Volumes/Data") {
        Ok(rest) => Path::new("/").join(rest),
        Err(_) => path.to_path_buf(),
    }
}

/// The category of a folder or a file, only by where it is.
pub fn category_of(path: &Path, home: &Path) -> Category {
    let (table, relative) = match path.strip_prefix(home) {
        Ok(below) => (HOME, below),
        Err(_) => (VOLUME, path.strip_prefix("/").unwrap_or(path)),
    };
    let is_in = |place: &str| {
        let mut parts = relative.components();
        Path::new(place).components().all(|c| {
            parts
                .next()
                .is_some_and(|p| p.as_os_str().eq_ignore_ascii_case(c.as_os_str()))
        })
    };
    // The entry for the top of the table is always in it.
    let place = table
        .iter()
        .filter(|(p, _)| is_in(p))
        .max_by_key(|(p, _)| p.len());
    let category = place.map_or(Category::SystemFiles, |(_, c)| *c);
    match relative.components().next() {
        Some(first) if category == Category::YourFiles => {
            is_code_or_hidden_tool(first.as_os_str()).unwrap_or(category)
        }
        _ => category,
    }
}

/// Splits the disk. `scan` must be of the whole Data volume.
pub fn ledger(scan: &Scan, container: &Container, home: &Path) -> Ledger {
    let mut sorter = Sorter { totals: Vec::new() };
    let artifacts: Vec<(PathBuf, u64)> = scan
        .artifacts
        .iter()
        .map(|a| (display_path(&a.path), a.sizes.on_disk))
        .collect();
    let home = display_path(home);
    let builds = |path: &Path| {
        artifacts
            .iter()
            .filter(|(p, _)| {
                p.starts_with(path)
                    // The home itself is charged after its folders.
                    && (path != home || p.parent().is_some_and(|d| d == home))
            })
            .map(|(_, b)| *b)
            .sum()
    };
    let none = |_: &Path| 0;

    let relative_home = home.strip_prefix("/").unwrap_or(&home);
    let home_node = scan.tree.at(relative_home);
    if let Some(node) = home_node {
        sorter.sort(node, &home, "", Category::YourFiles, HOME, &builds);
    }

    // The rest of the volume, with this home taken out.
    let mut rest = scan.tree.clone_without(relative_home);
    rest.sizes.on_disk = rest.sizes.on_disk.saturating_sub(home_node.map_or(0, |n| n.sizes.on_disk));
    sorter.sort(&rest, Path::new("/"), "", Category::SystemFiles, VOLUME, &none);

    let mut macos = container.overhead();
    for v in &container.volumes {
        match v.role.as_str() {
            "Data" => {
                let unknown = v.used.saturating_sub(scan.tree.sizes.on_disk);
                sorter.add(Category::NotReadable, PathBuf::from("/"), unknown);
            }
            "VM" => sorter.add(Category::Swap, PathBuf::from("/System/Volumes/VM"), v.used),
            _ => macos += v.used,
        }
    }
    sorter.add(Category::MacOs, PathBuf::from("/System"), macos);
    sorter.add(Category::Free, PathBuf::from("/"), container.free);

    let mut lines: Vec<Line> = sorter
        .totals
        .into_iter()
        .map(|(category, bytes, mut top)| {
            top.sort_unstable_by(|a, b| b.1.cmp(&a.1));
            top.truncate(12);
            Line { category, bytes, top }
        })
        .collect();
    lines.sort_unstable_by_key(|l| std::cmp::Reverse(l.bytes));
    Ledger { size: container.size, lines }
}

impl Node {
    /// A copy without the folder at `relative`. Its parents lose its size.
    fn clone_without(&self, relative: &Path) -> Node {
        let mut parts = relative.components();
        let Some(first) = parts.next() else { return self.clone() };
        let below = parts.as_path();
        let mut copy = Node {
            name: self.name.clone(),
            sizes: self.sizes,
            newest: self.newest,
            file: self.file,
            children: Vec::with_capacity(self.children.len()),
        };
        for child in &self.children {
            if child.name.eq_ignore_ascii_case(first.as_os_str()) {
                if below.as_os_str().is_empty() {
                    continue;
                }
                let mut inner = child.clone_without(below);
                if let Some(gone) = child.at(below) {
                    inner.sizes.on_disk =
                        inner.sizes.on_disk.saturating_sub(gone.sizes.on_disk);
                }
                copy.children.push(inner);
            } else {
                copy.children.push(child.clone());
            }
        }
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_have_categories() {
        let of = |path: &str| category_of(Path::new(path), Path::new("/Users/me"));
        assert_eq!(of("/Users/me/Movies/a.mov"), Category::YourFiles);
        assert_eq!(of("/Users/me/Library/caches/x"), Category::Caches);
        assert_eq!(of("/Users/me/Library/Mail"), Category::AppData);
        assert_eq!(of("/Users/me/.cargo/registry/src"), Category::Caches);
        assert_eq!(of("/Users/me/.cargo/bin"), Category::DeveloperTools);
        assert_eq!(of("/Users/me/.claude"), Category::AppData);
        assert_eq!(of("/Applications/Xcode.app"), Category::Apps);
        assert_eq!(of("/opt/homebrew/Cellar"), Category::DeveloperTools);
        assert_eq!(of("/private/var/db"), Category::SystemFiles);
        assert_eq!(of("/"), Category::SystemFiles);
    }
}

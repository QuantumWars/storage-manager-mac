//! Redundant data in a made-up home.

use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::AtomicU64;

use clean::{finds, true_path};
use scan::{Progress, Scan};

const MB: usize = 1 << 20;

struct Home {
    _dir: tempfile::TempDir,
    path: PathBuf,
}

impl Home {
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let path = true_path(dir.path()).unwrap();
        Home { _dir: dir, path }
    }

    fn file(&self, relative: &str, bytes: usize, seed: u8) -> PathBuf {
        let path = self.path.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let data: Vec<u8> = (0..bytes).map(|i| (i / 7) as u8 ^ seed).collect();
        fs::write(&path, data).unwrap();
        path
    }

    fn age(&self, relative: &str, days: u64) {
        let then = std::time::SystemTime::now() - std::time::Duration::from_secs(days * 86_400);
        fs::File::open(self.path.join(relative)).unwrap().set_modified(then).unwrap();
    }

    fn scan(&self) -> Scan {
        scan::scan(&self.path, &Progress::default()).unwrap()
    }
}

#[test]
fn only_true_and_wasteful_copies_count() {
    let home = Home::new();
    let first = home.file("Movies/a.mov", 3 * MB, 1);
    home.age("Movies/a.mov", 9);
    let second = home.file("Downloads/a copy.mov", 3 * MB, 1);
    // The same size and the same ends, but another middle.
    let near = home.file("Downloads/near.mov", 3 * MB, 1);
    let mut data = fs::read(&near).unwrap();
    data[3 * MB / 2] ^= 0xFF;
    fs::write(&near, data).unwrap();
    // A clone and a hard link use no extra space.
    let single = home.file("Documents/one.zip", 2 * MB, 2);
    let done = std::process::Command::new("/bin/cp")
        .args(["-c".as_ref(), single.as_os_str(), home.path.join("Documents/clone.zip").as_os_str()])
        .status();
    assert!(done.unwrap().success());
    fs::hard_link(&single, home.path.join("Documents/link.zip")).unwrap();
    // Copies in places that a person doesn't manage.
    for hidden in [".cache/x/a.mov", "Library/x/a.mov", "code/node_modules/a.mov", "Apps/T.app/a.mov"] {
        home.file(hidden, 3 * MB, 1);
    }

    let found = finds::duplicates(&home.scan(), &home.path, MB as u64, &AtomicU64::new(0));
    assert_eq!(found.len(), 1);
    let paths: Vec<_> = found[0].files.iter().map(|f| f.item.target.path.clone()).collect();
    assert_eq!(paths, [first, second], "the oldest is the one to keep");
    assert_eq!(found[0].wasted(), 3 * MB as u64);
}

#[test]
fn old_files_need_size_and_age() {
    let home = Home::new();
    home.file("Movies/old.mov", 4 * MB, 1);
    home.age("Movies/old.mov", 400);
    home.file("Movies/new.mov", 4 * MB, 2);
    home.file("Movies/small.mov", 2 * MB, 3);
    home.age("Movies/small.mov", 400);
    let found = finds::old_files(&home.scan(), &home.path, 3 * MB as u64, 180);
    let titles: Vec<_> = found.iter().map(|f| f.item.title.as_str()).collect();
    assert_eq!(titles, ["Movies/old.mov"]);
}

#[test]
fn leftovers_need_a_missing_maker() {
    let home = Home::new();
    for name in [
        "Containers/org.gone.app",
        "Containers/com.spotify.client",
        "Containers/com.apple.Notes",
        "Group Containers/ABCDE12345.org.gone.shared",
        "Application Support/Plain Name",
        "Caches/org.swift.swiftpm",
    ] {
        home.file(&format!("Library/{name}/data"), 2 * MB, 1);
    }
    let installed: HashSet<String> = ["com.spotify.other".to_string()].into();
    let mut found: Vec<_> = finds::leftovers(&home.scan(), &home.path, &installed, MB as u64)
        .into_iter()
        .map(|i| i.title)
        .collect();
    found.sort();
    assert_eq!(
        found,
        [
            "ABCDE12345.org.gone.shared in Group Containers",
            "org.gone.app in Containers"
        ]
    );
}

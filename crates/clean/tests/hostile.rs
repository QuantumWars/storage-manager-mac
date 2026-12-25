//! Tries to make the cleaner remove the wrong thing. Every home is made up and
//! lies in a temporary folder.

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;

use clean::{Item, Origin, Outcome, Plan, Refusal, Running, Verdict, clean_item, propose, true_path};
use scan::Progress;

const BIG: usize = 25_000_000;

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

    fn file(&self, relative: &str, bytes: usize) -> PathBuf {
        let path = self.path.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, vec![7u8; bytes]).unwrap();
        path
    }

    fn plan(&self, running: &Running) -> Plan {
        let scan = scan::scan(&self.path, &Progress::default()).unwrap();
        propose(&scan, &self.path, running)
    }

    fn item(&self, title: &str) -> Item {
        let plan = self.plan(&Running::default());
        let found = plan.items.into_iter().find(|i| i.title.contains(title));
        let mut item = found.unwrap_or_else(|| panic!("no item {title}"));
        // Never run a real tool from a test.
        item.tool = None;
        item
    }

    fn clean(&self, item: &Item) -> Outcome {
        clean_item(item, &self.path, &Running::default(), &AtomicU64::new(0))
    }
}

const AE: &str = "Library/Caches/Adobe/After Effects";

#[test]
fn a_cache_is_emptied_and_its_neighbours_stay() {
    let home = Home::new();
    home.file(&format!("{AE}/27.0/Disk Cache/a/b/frame"), BIG);
    let near = home.file("Library/Caches/Adobe/Other/keep", 10);
    let item = home.item("After Effects");
    assert!(item.suggested);
    assert!(matches!(home.clean(&item), Outcome::Deleted { left: 0, .. }));
    assert_eq!(fs::read_dir(home.path.join(AE)).unwrap().count(), 0);
    assert!(near.exists());
}

#[test]
fn links_inside_a_cache_are_removed_and_not_followed() {
    let home = Home::new();
    let precious = home.file("Documents/precious/thesis", 10);
    home.file(&format!("{AE}/frame"), BIG);
    symlink(precious.parent().unwrap(), home.path.join(AE).join("to-folder")).unwrap();
    symlink(&precious, home.path.join(AE).join("to-file")).unwrap();
    assert!(home.clean(&home.item("After Effects")).worked());
    assert!(precious.exists());
    assert_eq!(fs::read_dir(home.path.join(AE)).unwrap().count(), 0);
}

#[test]
fn a_cache_swapped_for_a_link_is_refused() {
    let home = Home::new();
    let precious = home.file("Documents/precious/thesis", 10);
    home.file(&format!("{AE}/frame"), BIG);
    let item = home.item("After Effects");
    fs::rename(home.path.join(AE), home.path.join("moved")).unwrap();
    symlink(precious.parent().unwrap(), home.path.join(AE)).unwrap();
    assert_eq!(home.clean(&item), Outcome::Refused(Refusal::Link));
    assert!(precious.exists());
}

#[test]
fn a_parent_swapped_for_a_link_is_refused() {
    let home = Home::new();
    let precious = home.file("Documents/After Effects/project.aep", 10);
    home.file(&format!("{AE}/frame"), BIG);
    let item = home.item("After Effects");
    fs::rename(home.path.join("Library/Caches/Adobe"), home.path.join("moved")).unwrap();
    symlink(home.path.join("Documents"), home.path.join("Library/Caches/Adobe")).unwrap();
    assert_eq!(home.clean(&item), Outcome::Refused(Refusal::Link));
    assert!(precious.exists());
}

#[test]
fn another_folder_at_the_same_path_is_refused() {
    let home = Home::new();
    home.file(&format!("{AE}/frame"), BIG);
    let item = home.item("After Effects");
    fs::rename(home.path.join(AE), home.path.join("moved")).unwrap();
    let new = home.file(&format!("{AE}/new"), 10);
    assert_eq!(home.clean(&item), Outcome::Refused(Refusal::Changed));
    assert!(new.exists());
}

#[test]
fn a_running_owner_stops_it() {
    let home = Home::new();
    let frame = home.file(&format!("{AE}/frame"), BIG);
    let busy = Running::of(
        vec!["/Applications/Adobe After Effects 2026.app/Contents/MacOS/AfterFX".into()],
        vec![],
    );
    let plan = home.plan(&busy);
    let item = plan.items.iter().find(|i| i.title.contains("After Effects")).unwrap();
    assert_eq!(item.verdict, Verdict::Refuse(Refusal::InUse));
    assert!(!item.suggested);
    // It also counts if the app starts after the scan.
    let item = home.item("After Effects");
    let outcome = clean_item(&item, &home.path, &busy, &AtomicU64::new(0));
    assert_eq!(outcome, Outcome::Refused(Refusal::InUse));
    assert!(frame.exists());
}

#[test]
fn build_folders_go_only_with_their_project_file() {
    let home = Home::new();
    let source = home.file("code/web/index.js", 10);
    let manifest = home.file("code/web/package.json", 2);
    let module = home.file("code/web/node_modules/x/big", BIG);
    let item = home.item("node_modules");
    assert!(!item.suggested, "the project changed today");
    fs::rename(&manifest, home.path.join("gone")).unwrap();
    assert_eq!(home.clean(&item), Outcome::Refused(Refusal::NoProjectFile));
    assert!(module.exists());
    fs::rename(home.path.join("gone"), &manifest).unwrap();
    assert!(home.clean(&item).worked());
    assert!(!home.path.join("code/web/node_modules").exists());
    assert!(source.exists() && manifest.exists());
}

#[test]
fn a_project_with_a_program_in_it_is_left_alone() {
    let home = Home::new();
    home.file("code/web/package.json", 2);
    home.file("code/web/node_modules/x/big", BIG);
    let busy = Running::of(vec![], vec![home.path.join("code/web/server")]);
    let outcome = clean_item(&home.item("node_modules"), &home.path, &busy, &AtomicU64::new(0));
    assert_eq!(outcome, Outcome::Refused(Refusal::InUse));
}

#[test]
fn a_forged_item_for_a_protected_folder_is_refused() {
    let home = Home::new();
    let key = home.file(".ssh/id_ed25519", 10);
    let chain = home.file("Library/Keychains/login.keychain-db", 10);
    home.file(&format!("{AE}/frame"), BIG);
    let genuine = home.item("After Effects");
    for path in [".ssh", ".SSH", ".ssh/id_ed25519", "Library/Keychains", "Library", "library/keychains"] {
        for origin in [genuine.origin, Origin::Build, Origin::Choice] {
            let target = clean::Target::now(&home.path.join(path)).unwrap();
            let forged = Item { target, origin, verdict: Verdict::Delete, ..genuine.clone() };
            assert_eq!(home.clean(&forged), Outcome::Refused(Refusal::Protected), "{path}");
        }
    }
    let whole = clean::Target::now(&home.path).unwrap();
    let forged = Item { target: whole, ..genuine };
    assert_eq!(home.clean(&forged), Outcome::Refused(Refusal::Protected));
    assert!(key.exists() && chain.exists());
}

#[test]
fn an_owners_command_never_runs_for_another_home() {
    let home = Home::new();
    home.file(&format!("{AE}/frame"), BIG);
    let mut item = home.item("After Effects");
    item.tool = Some(vec!["npm".into(), "--version".into()]);
    assert!(matches!(home.clean(&item), Outcome::Deleted { .. }));
}

#[test]
fn a_changed_file_is_not_trashed() {
    let home = Home::new();
    let file = home.file("Downloads/movie.mp4", 100);
    let item = clean::item_for_choice(&file, &home.path, 100, "movie".into()).unwrap();
    assert_eq!(item.verdict, Verdict::Trash);
    fs::write(&file, b"edited since").unwrap();
    assert_eq!(home.clean(&item), Outcome::Refused(Refusal::Changed));
    assert!(file.exists());
}

#[test]
fn unknown_caches_are_never_deleted_at_once() {
    let home = Home::new();
    home.file(".cache/mystery/data", 120_000_000);
    let item = home.item("mystery");
    assert_eq!(item.verdict, Verdict::Trash);
    assert!(!item.suggested);
}

#[test]
fn a_locked_file_is_counted_and_not_hidden() {
    let home = Home::new();
    let frame = home.file(&format!("{AE}/sub/frame"), BIG);
    let set = |flag: &str| {
        let done = std::process::Command::new("/usr/bin/chflags").arg(flag).arg(&frame).status();
        assert!(done.unwrap().success());
    };
    set("uchg");
    let outcome = home.clean(&home.item("After Effects"));
    set("nouchg");
    assert!(matches!(outcome, Outcome::Deleted { left: 1.., .. }), "{outcome:?}");
    assert!(Path::new(&frame).exists());
}

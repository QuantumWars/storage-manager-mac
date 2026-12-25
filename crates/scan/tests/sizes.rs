//! Sizes on real APFS files. The temporary folder is on the internal disk.

use std::ffi::CString;
use std::fs;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use scan::{ArtifactKind, Progress, Scan};

const MB: u64 = 1 << 20;

fn write(path: &Path, bytes: u64, seed: u8) {
    let block: Vec<u8> = (0..MB).map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed)).collect();
    let mut f = fs::File::create(path).unwrap();
    for _ in 0..bytes / MB {
        f.write_all(&block).unwrap();
    }
    f.sync_all().unwrap();
}

fn clone(from: &Path, to: &Path) {
    let from = CString::new(from.as_os_str().as_bytes()).unwrap();
    let to = CString::new(to.as_os_str().as_bytes()).unwrap();
    // SAFETY: both strings are valid for the call.
    let done = unsafe { libc::clonefile(from.as_ptr(), to.as_ptr(), 0) };
    assert_eq!(done, 0, "{}", std::io::Error::last_os_error());
}

fn scan(path: &Path) -> Scan {
    scan::scan(path, &Progress::default()).unwrap()
}

/// `slack` allows for the blocks that hold extended attributes.
fn near(got: u64, want: u64) {
    assert!(got.abs_diff(want) < MB / 4, "got {got}, want {want}");
}

#[test]
fn plain_files_add_up() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir(dir.path().join("sub")).unwrap();
    write(&dir.path().join("a"), 3 * MB, 1);
    write(&dir.path().join("sub/b"), 5 * MB, 2);
    let s = scan(dir.path());
    near(s.tree.sizes.on_disk, 8 * MB);
    near(s.tree.sizes.logical, 8 * MB);
    assert_eq!(s.tree.sizes.files, 2);
    assert_eq!(s.tree.children[0].name, "sub");
}

#[test]
fn clones_use_space_once() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("a"), 4 * MB, 1);
    for name in ["b", "c"] {
        clone(&dir.path().join("a"), &dir.path().join(name));
    }
    let s = scan(dir.path());
    near(s.tree.sizes.on_disk, 4 * MB);
    near(s.tree.sizes.allocated, 12 * MB);
}

#[test]
fn hard_links_use_space_once() {
    let dir = tempfile::tempdir().unwrap();
    write(&dir.path().join("a"), 4 * MB, 1);
    fs::hard_link(dir.path().join("a"), dir.path().join("b")).unwrap();
    let s = scan(dir.path());
    near(s.tree.sizes.on_disk, 4 * MB);
    near(s.tree.sizes.allocated, 4 * MB);
}

#[test]
fn sparse_files_count_their_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let mut f = fs::File::create(dir.path().join("sparse")).unwrap();
    f.seek(SeekFrom::Start(200 * MB)).unwrap();
    f.write_all(b"end").unwrap();
    f.sync_all().unwrap();
    let s = scan(dir.path());
    assert!(s.tree.sizes.on_disk < 20 * MB, "{}", s.tree.sizes.on_disk);
    assert!(s.tree.sizes.logical > 199 * MB);
}

#[test]
fn symbolic_links_are_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    write(&other.path().join("big"), 6 * MB, 1);
    std::os::unix::fs::symlink(other.path(), dir.path().join("link")).unwrap();
    assert!(scan(dir.path()).tree.sizes.on_disk < MB);
}

#[test]
fn many_entries_all_arrive() {
    let dir = tempfile::tempdir().unwrap();
    for i in 0..5000 {
        fs::write(dir.path().join(format!("a-rather-long-file-name-number-{i:06}")), b"x").unwrap();
    }
    assert_eq!(scan(dir.path()).tree.sizes.files, 5000);
}

#[test]
fn unreadable_folders_are_reported() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let shut = dir.path().join("shut");
    fs::create_dir(&shut).unwrap();
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o000)).unwrap();
    let s = scan(dir.path());
    fs::set_permissions(&shut, fs::Permissions::from_mode(0o755)).unwrap();
    assert_eq!(s.tree.sizes.unreadable, 1);
    assert!(s.unreadable[0].ends_with("shut"));
}

#[test]
fn build_folders_need_their_project_file() {
    let dir = tempfile::tempdir().unwrap();
    for p in ["web/node_modules/x/node_modules", "stray/node_modules", "rusty/target/debug"] {
        fs::create_dir_all(dir.path().join(p)).unwrap();
    }
    fs::write(dir.path().join("web/package.json"), "{}").unwrap();
    fs::write(dir.path().join("web/node_modules/x/package.json"), "{}").unwrap();
    fs::write(dir.path().join("rusty/Cargo.toml"), "").unwrap();
    let mut found: Vec<_> = scan(dir.path())
        .artifacts
        .iter()
        .map(|a| (a.kind, a.path.parent().unwrap().file_name().unwrap().to_os_string()))
        .collect();
    found.sort();
    assert_eq!(
        found,
        [(ArtifactKind::NodeModules, "web".into()), (ArtifactKind::RustTarget, "rusty".into())]
    );
}

#[test]
fn a_projects_age_ignores_its_build_output() {
    let dir = tempfile::tempdir().unwrap();
    fs::create_dir_all(dir.path().join("p/target")).unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let toml = fs::File::create(dir.path().join("p/Cargo.toml")).unwrap();
    toml.set_modified(old).unwrap();
    fs::write(dir.path().join("p/target/new"), "x").unwrap();
    let s = scan(dir.path());
    assert_eq!(s.artifacts[0].project_newest, 1_000_000_000);
}

#[test]
fn a_deletion_frees_only_what_nothing_else_shares() {
    let dir = tempfile::tempdir().unwrap();
    let [one, two] = ["one", "two"].map(|n| dir.path().join(n));
    for d in [&one, &two] {
        fs::create_dir(d).unwrap();
    }
    write(&one.join("own"), 2 * MB, 1);
    write(&one.join("cloned"), 4 * MB, 2);
    clone(&one.join("cloned"), &two.join("cloned"));
    write(&one.join("linked"), 3 * MB, 3);
    fs::hard_link(one.join("linked"), two.join("linked")).unwrap();

    use scan::measure::freed_by;
    near(freed_by(&[one.clone()]), 2 * MB);
    near(freed_by(&[two.clone()]), 0);
    near(freed_by(&[one.clone(), two]), 9 * MB);
    near(scan(&one).tree.sizes.private, 2 * MB);
}

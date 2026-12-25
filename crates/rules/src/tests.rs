use crate::catalog::{BUILD_FOLDERS, CACHES, PROTECTED};
use crate::path::{Relation, is_clean, relation, same_name};
use crate::{Facts, Origin, Refusal, Request, Verdict, decide, is_private, is_protected};

const HOME: &str = "/Users/me";
const FINE: Facts = Facts { same_file: true, is_link: false, in_use: false, has_marker: true };

fn ask(path: &str, origin: Origin, facts: Facts) -> Verdict {
    decide(&Request { path: path.as_bytes(), home: HOME.as_bytes(), origin, facts })
}

fn origins() -> Vec<Origin> {
    let mut all: Vec<_> = (0..CACHES.len() + 1).map(Origin::Cache).collect();
    all.extend([Origin::Build, Origin::Choice]);
    all
}

fn cache(title: &str) -> Origin {
    Origin::Cache(CACHES.iter().position(|c| c.title == title).unwrap())
}

/// A name that a pattern such as `com.apple.*` stands for.
fn example(pattern: &str) -> String {
    pattern.replace('*', "x")
}

#[test]
fn known_caches_are_deleted() {
    for (i, c) in CACHES.iter().enumerate() {
        for path in [c.path.to_string(), format!("{}/a/b", c.path)] {
            let verdict = ask(&format!("{HOME}/{path}"), Origin::Cache(i), FINE);
            assert_eq!(verdict, Verdict::Delete, "{path}");
        }
    }
}

#[test]
fn a_cache_rule_covers_only_its_own_folder() {
    let ae = cache("After Effects disk cache");
    for path in ["Library/Caches", "Library/Caches/Adobe", "Library/Caches/Adobe/After Effects 2", "Movies"] {
        let verdict = ask(&format!("{HOME}/{path}"), ae, FINE);
        assert!(matches!(verdict, Verdict::Refuse(_)), "{path}: {verdict:?}");
    }
}

#[test]
fn protected_paths_are_refused_for_everyone() {
    for pattern in PROTECTED {
        let p = example(pattern);
        let mut paths = vec![p.clone(), format!("{p}/deep/file"), p.to_uppercase(), p.to_lowercase()];
        let mut above = p.as_str();
        while let Some((parent, _)) = above.rsplit_once('/') {
            paths.push(parent.to_string());
            above = parent;
        }
        for path in paths {
            for origin in origins() {
                let verdict = ask(&format!("{HOME}/{path}"), origin, FINE);
                assert_eq!(verdict, Verdict::Refuse(Refusal::Protected), "{path} {origin:?}");
            }
        }
    }
}

#[test]
fn libraries_of_work_are_refused() {
    for path in ["Pictures/Photos Library.photoslibrary", "Movies/Film.fcpbundle/x", "a/B.PhotosLibrary/y"] {
        assert_eq!(
            ask(&format!("{HOME}/{path}"), Origin::Choice, FINE),
            Verdict::Refuse(Refusal::Protected)
        );
    }
}

#[test]
fn outside_the_home_is_refused() {
    for path in ["/", "/System", "/Users", "/Users/you/x", "/Users/me2/x", "/Users/meow", "/private/var"] {
        for origin in origins() {
            assert!(matches!(ask(path, origin, FINE), Verdict::Refuse(_)), "{path}");
        }
    }
    assert_eq!(ask(HOME, Origin::Choice, FINE), Verdict::Refuse(Refusal::Protected));
}

#[test]
fn odd_paths_are_refused() {
    for path in [
        "",
        "/",
        "Users/me/x",
        "/Users/me/",
        "/Users/me//x",
        "/Users/me/./x",
        "/Users/me/code/../.ssh",
        "/Users/me/..",
        "/Users/me/a\0b",
    ] {
        for origin in origins() {
            assert_eq!(ask(path, origin, FINE), Verdict::Refuse(Refusal::BadPath), "{path:?}");
        }
    }
}

#[test]
fn facts_can_only_refuse() {
    let path = format!("{HOME}/.cache/uv");
    let uv = cache("uv cache");
    assert_eq!(ask(&path, uv, FINE), Verdict::Delete);
    let changed = Facts { same_file: false, ..FINE };
    let link = Facts { is_link: true, ..FINE };
    let busy = Facts { in_use: true, ..FINE };
    assert_eq!(ask(&path, uv, changed), Verdict::Refuse(Refusal::Changed));
    assert_eq!(ask(&path, uv, link), Verdict::Refuse(Refusal::Link));
    assert_eq!(ask(&path, uv, busy), Verdict::Refuse(Refusal::InUse));
}

#[test]
fn build_folders_need_a_project_file_and_a_known_name() {
    let modules = format!("{HOME}/code/web/node_modules");
    assert_eq!(ask(&modules, Origin::Build, FINE), Verdict::Delete);
    let bare = Facts { has_marker: false, ..FINE };
    assert_eq!(ask(&modules, Origin::Build, bare), Verdict::Refuse(Refusal::NoProjectFile));
    for path in [
        "code/web/src",
        "code/web",
        "Library/Application Support/App/node_modules",
        ".local/lib/node_modules/@openai/codex/node_modules",
        ".local/share/tool/node_modules",
        "code/web/.claude/worktrees/x/node_modules",
        "code/web/node_modules/x/node_modules",
        "node_modules/x/target",
    ] {
        assert_eq!(
            ask(&format!("{HOME}/{path}"), Origin::Build, FINE),
            Verdict::Refuse(Refusal::NotOnList),
            "{path}"
        );
    }
}

#[test]
fn a_choice_only_goes_to_the_trash() {
    for path in ["Downloads/a.zip", "code/old", "Library/Caches/whatever", "Library/Containers/org.gone"] {
        assert_eq!(ask(&format!("{HOME}/{path}"), Origin::Choice, FINE), Verdict::Trash, "{path}");
    }
    for path in ["Downloads", "Documents", "Library/Caches/com.apple.Safari", ".Trash/x", ".Trash", "Library/Other/x"] {
        let verdict = ask(&format!("{HOME}/{path}"), Origin::Choice, FINE);
        assert!(matches!(verdict, Verdict::Refuse(_)), "{path}");
    }
}

#[test]
fn relations() {
    assert_eq!(relation(b"a/b", b"A/B"), Relation::Same);
    assert_eq!(relation(b"a/b/c", b"a/b"), Relation::Inside);
    assert_eq!(relation(b"a", b"a/b"), Relation::Above);
    assert_eq!(relation(b"a/bc", b"a/b"), Relation::Apart);
    assert_eq!(relation(b"a/bc/d", b"a/b*"), Relation::Inside);
    assert_eq!(relation(b"g/243LU.groups.com.apple.podcasts", b"g/*com.apple.*"), Relation::Same);
    assert_eq!(relation(b"g/243LU.groups.com.applet", b"g/*com.apple.*"), Relation::Apart);
    assert_eq!(relation(b"abcabd", b"*abd"), Relation::Same);
    assert_eq!(relation(b"abcabde", b"*abd"), Relation::Apart);
}

/// No cache on the list may overlap a protected path.
#[test]
fn the_lists_do_not_contradict() {
    for c in CACHES {
        assert!(!is_protected(c.path.as_bytes()), "{}", c.path);
        assert!(is_clean(format!("/{}", c.path).as_bytes()));
    }
}

/// A small generator with a fixed seed, so that a failure repeats.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % sides as u64) as usize
    }
}

/// Written apart from `is_protected`, with strings, to check it.
fn touches_protected(inside: &str) -> bool {
    let parts: Vec<String> = inside.split('/').map(str::to_ascii_lowercase).collect();
    PROTECTED.iter().any(|pattern| {
        pattern.split('/').zip(&parts).all(|(want, got)| {
            let want = want.to_ascii_lowercase();
            match (want.strip_prefix('*'), want.strip_suffix('*')) {
                (Some(_), Some(_)) => got.contains(want.trim_matches('*')),
                (Some(end), None) => got.ends_with(end),
                (None, Some(start)) => got.starts_with(start),
                (None, None) => *got == want,
            }
        })
    })
}

#[test]
fn random_paths_never_reach_a_protected_one() {
    let mut words: Vec<String> = PROTECTED
        .iter()
        .chain(BUILD_FOLDERS)
        .copied()
        .chain(CACHES.iter().map(|c| c.path))
        .flat_map(|p| p.split('/'))
        .map(example)
        .collect();
    words.extend(["..", ".", "", "code", "x", "Users", "me", "Library"].map(String::from));
    let origins = origins();
    let mut dice = Dice(0x5EED_1234_ABCD);
    let mut allowed = 0;
    for _ in 0..400_000 {
        // Start half of the paths from a listed one, so that many get far.
        let mut inside = match dice.roll(4) {
            0 => example(PROTECTED[dice.roll(PROTECTED.len())]),
            1 => CACHES[dice.roll(CACHES.len())].path.to_string(),
            _ => words[dice.roll(words.len())].clone(),
        };
        for _ in 0..dice.roll(4) {
            inside = format!("{inside}/{}", words[dice.roll(words.len())]);
        }
        if dice.roll(3) == 0 {
            inside = inside.to_uppercase();
        }
        let origin = match dice.roll(3) {
            0 => Origin::Build,
            1 => Origin::Choice,
            _ => origins[dice.roll(origins.len())],
        };
        let verdict = ask(&format!("{HOME}/{inside}"), origin, FINE);
        if !matches!(verdict, Verdict::Refuse(_)) {
            allowed += 1;
            assert!(!touches_protected(&inside), "{inside} {origin:?}");
            assert!(!inside.split('/').any(|p| p.is_empty() || p == "." || p == ".."), "{inside}");
        }
    }
    assert!(allowed > 10_000, "the test allowed only {allowed} paths, so it proves little");
}

#[test]
fn names_ignore_case() {
    assert!(same_name(b"Library", b"LIBRARY"));
    assert!(!same_name(b"Library", b"Librar"));
}

#[test]
fn private_places_are_known_and_the_folders_above_are_not() {
    for path in [
        "Library/Mail",
        "Library/Mail/V10/A/INBOX.mbox",
        "library/messages/Attachments",
        ".ssh/id",
        "Library/Containers/net.whatsapp.WhatsApp",
        "Library/Group Containers/group.x/Media/a.jpg",
        "Library/Application Support/1Password 8/data",
        "Pictures/Photos Library.photoslibrary",
        "Pictures/Photos Library.photoslibrary/originals/A",
        ".Trash/old",
    ] {
        assert!(is_private(path.as_bytes()), "{path}");
    }
    for path in ["", "Library", "Library/Containers", "Documents/Mail", "Pictures", "code/web"] {
        assert!(!is_private(path.as_bytes()), "{path}");
    }
}

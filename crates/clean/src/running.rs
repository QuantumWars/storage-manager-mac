//! What is running, so that nothing in use is cleaned.

use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Running {
    programs: Vec<PathBuf>,
    /// Folders that processes work in, and files that their arguments name.
    folders: Vec<PathBuf>,
}

impl Running {
    pub fn now() -> Running {
        let me = std::process::id() as i32;
        let mut running = Running::default();
        for p in memory::processes() {
            if p.pid != me {
                running.folders.extend(memory::folder_of(p.pid));
                let arguments = memory::arguments_of(p.pid);
                running.folders.extend(arguments.iter().filter_map(|a| {
                    // Also `--config=/some/path`.
                    let start = a.iter().position(|b| *b == b'/')?;
                    let before = start.checked_sub(1).map(|i| a[i]);
                    let path = matches!(before, None | Some(b'=' | b':'));
                    path.then(|| PathBuf::from(OsStr::from_bytes(&a[start..])))
                }));
                running.programs.push(p.path);
            }
        }
        // A process at the top of the disk says nothing about a project.
        running.folders.retain(|f| f.components().count() > 3);
        running
    }

    pub fn of(programs: Vec<PathBuf>, folders: Vec<PathBuf>) -> Running {
        Running { programs, folders }
    }

    /// The first of `owners` that is running. An owner is the name of a program,
    /// or that of an app with or without a version after it.
    pub fn owner<'a>(&self, owners: &[&'a str]) -> Option<&'a str> {
        owners.iter().copied().find(|owner| self.programs.iter().any(|p| belongs(p, owner)))
    }

    /// Tells if a process works in `folder`, runs a program from it, or was
    /// started with a file in it. A `node` that runs a script is caught so.
    pub fn works_in(&self, folder: &Path) -> bool {
        self.folders.iter().chain(&self.programs).any(|p| p.starts_with(folder))
    }
}

fn belongs(program: &Path, owner: &str) -> bool {
    if program.file_name() == Some(OsStr::new(owner)) {
        return true;
    }
    program.ancestors().skip(1).any(|folder| {
        folder.extension().is_some_and(|e| e == "app")
            && folder.file_stem().and_then(OsStr::to_str).is_some_and(|name| {
                name.strip_prefix(owner).is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
            })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_script_in_a_cache_counts_as_use() {
        let dir = tempfile::tempdir().unwrap();
        let folder = crate::true_path(dir.path()).unwrap();
        let script = folder.join("wait.sh");
        std::fs::write(&script, "read line").unwrap();
        assert!(!Running::now().works_in(&folder));
        let mut child = std::process::Command::new("/bin/sh")
            .arg(&script)
            .current_dir("/")
            .stdin(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let seen = (0..50).any(|_| {
            std::thread::sleep(std::time::Duration::from_millis(20));
            Running::now().works_in(&folder)
        });
        child.kill().unwrap();
        child.wait().unwrap();
        assert!(seen);
    }

    #[test]
    fn owners_match_by_app_or_program() {
        let r = Running::of(
            vec![
                "/Applications/Adobe After Effects 2026/Adobe After Effects 2026.app/Contents/MacOS/After Effects".into(),
                "/opt/homebrew/bin/uv".into(),
            ],
            vec!["/Users/me/code/web/src".into()],
        );
        assert_eq!(r.owner(&["Xcode", "Adobe After Effects"]), Some("Adobe After Effects"));
        assert_eq!(r.owner(&["uv"]), Some("uv"));
        assert_eq!(r.owner(&["Adobe After", "u", "After"]), Some("Adobe After"));
        assert_eq!(r.owner(&["Slack"]), None);
        assert!(r.works_in(Path::new("/Users/me/code/web")));
        assert!(!r.works_in(Path::new("/Users/me/code/we")));
    }
}

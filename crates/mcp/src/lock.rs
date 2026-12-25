//! Gives up all access that the server does not need, for good.
//!
//! A terminal may have Full Disk Access and pass it on to what runs in it. After
//! this lock it does not matter what the server was given: macOS refuses the
//! network, other programs and every file outside the app's own folder, also if a
//! flaw in the server lets someone else take it over.

use std::ffi::{CStr, CString, c_char, c_int};
use std::fs::File;
use std::io;
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::process::Command;
use std::ptr;
use std::time::Duration;

unsafe extern "C" {
    /// Apple calls it deprecated and gives nothing in its place for a program that
    /// is not an app. Browsers and Homebrew rely on it.
    fn sandbox_init(profile: *const c_char, flags: u64, error: *mut *mut c_char) -> c_int;
    fn sandbox_free_error(error: *mut c_char);
}

/// A path as text in a profile.
fn quoted(path: &Path) -> io::Result<String> {
    let text = path.to_str().ok_or(io::ErrorKind::InvalidInput)?;
    if text.chars().any(|c| c.is_control()) {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    Ok(format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\"")))
}

fn profile(folder: &Path, writable: &Path) -> io::Result<String> {
    let (folder, writable) = (quoted(folder)?, quoted(writable)?);
    Ok(format!(
        r#"(version 1)
(deny default)
(allow file-read-metadata (path-ancestors {folder}) (literal "/System/Volumes/Data"))
(allow file-read* (subpath {folder}))
(allow file-write* (require-all (subpath {writable}) (require-not (literal {writable}))))
(allow file-read* (literal "/dev/null") (literal "/dev/urandom") (literal "/dev/random"))
(allow file-read* (subpath "/usr/share/zoneinfo") (subpath "/private/var/db/timezone"))
(allow sysctl-read)
(allow signal (target self))
"#
    ))
}

/// Locks this program in. It can read `folder` and write in `writable`, a folder
/// that must be there already.
pub fn lock(folder: &Path, writable: &Path) -> io::Result<()> {
    let profile = CString::new(profile(folder, writable)?)?;
    let mut error = ptr::null_mut();
    // SAFETY: the profile is NUL-terminated, and `error` has room for a pointer.
    if unsafe { sandbox_init(profile.as_ptr(), 0, &mut error) } != 0 {
        let mut text = "macOS refused it".to_string();
        if !error.is_null() {
            // SAFETY: macOS gave a NUL-terminated text, which is freed once.
            unsafe {
                text = CStr::from_ptr(error).to_string_lossy().into_owned();
                sandbox_free_error(error);
            }
        }
        return Err(io::Error::other(text));
    }
    Ok(())
}

/// Tries what must not work any more. An error tells what macOS did not refuse.
pub fn check(home: &Path) -> Result<(), &'static str> {
    fn refused<T>(result: io::Result<T>) -> bool {
        result.is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
    }
    let nobody = SocketAddr::from(([127, 0, 0, 1], 9));
    let tries = [
        (refused(std::fs::read_dir(home)), "the home folder is open"),
        (refused(File::open("/bin/ls")), "other files are open"),
        (refused(File::create(home.join(".storage-manager-test"))), "it can write"),
        (refused(TcpStream::connect_timeout(&nobody, Duration::from_secs(1))), "it has a network"),
        (refused(TcpListener::bind("127.0.0.1:0")), "it can open a port"),
        (refused(Command::new("/usr/bin/true").status()), "it can start programs"),
    ];
    tries.into_iter().find(|(refused, _)| !refused).map_or(Ok(()), |(_, what)| Err(what))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_cannot_break_out_of_the_profile() {
        let text = quoted(Path::new(r#"/a")(allow default)(x "\"#)).unwrap();
        assert_eq!(text, r#""/a\")(allow default)(x \"\\""#);
        assert!(quoted(Path::new("/a\nb")).is_err());
    }

    const HOME: &str = "SM_LOCK_TEST_HOME";

    /// A lock can't be taken off, so this runs in a program of its own.
    #[test]
    fn the_lock_holds() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().canonicalize().unwrap();
        assert!(check(&home).is_err(), "nothing is refused before the lock");
        std::fs::remove_file(home.join(".storage-manager-test")).unwrap();
        std::fs::create_dir_all(home.join("app \"x\" (y)/ai")).unwrap();
        std::fs::write(home.join("app \"x\" (y)/data"), "data").unwrap();
        std::fs::write(home.join("letter"), "private").unwrap();
        let done = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "lock::tests::inside", "--ignored", "--nocapture"])
            .env(HOME, &home)
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
        assert_eq!(std::fs::read(home.join("app \"x\" (y)/ai/new")).unwrap(), b"new");
    }

    #[test]
    #[ignore = "the_lock_holds starts it"]
    fn inside() {
        let home = std::path::PathBuf::from(std::env::var_os(HOME).unwrap());
        let folder = home.join("app \"x\" (y)");
        lock(&folder, &folder.join("ai")).unwrap();
        assert_eq!(check(&home), Ok(()));
        assert_eq!(std::fs::read(folder.join("data")).unwrap(), b"data");
        std::fs::write(folder.join("ai/new"), "new").unwrap();
        let refused = |r: io::Result<()>| {
            assert_eq!(r.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        };
        refused(std::fs::read(home.join("letter")).map(drop));
        refused(std::fs::write(folder.join("data"), "changed"));
        refused(std::fs::write(folder.join("settings.json"), "{}"));
        refused(std::fs::rename(folder.join("ai/new"), folder.join("new")));
        refused(std::fs::rename(folder.join("ai"), folder.join("other")));
        refused(std::fs::hard_link(home.join("letter"), folder.join("ai/letter")));
        // A link to a closed file doesn't open it.
        std::os::unix::fs::symlink(home.join("letter"), folder.join("ai/link")).unwrap();
        refused(std::fs::read(folder.join("ai/link")).map(drop));
        // SAFETY: signal 0 only asks if a signal could be sent.
        assert_ne!(unsafe { libc::kill(libc::getppid(), 0) }, 0);
    }
}

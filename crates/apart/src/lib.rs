//! Starts a program without the access to files that this app has.
//!
//! macOS lets a program into protected folders if the app that is *responsible*
//! for it may go there, and that is the app that started it. This app has Full
//! Disk Access, and tools such as `npm` lie in folders that any program can write
//! to. So they are started as responsible for themselves, as Homebrew, LLDB and
//! Chromium do. The call for that is private to macOS. Without it nothing starts.

use std::ffi::{CString, OsStr, c_char, c_int, c_void};
use std::io::{self, PipeReader, Read};
use std::os::fd::AsRawFd;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::ptr;
use std::time::{Duration, Instant};

/// What a program said and how it ended.
#[derive(Debug)]
pub struct Done {
    pub success: bool,
    /// Both of its outputs, cut after `KEPT` bytes.
    pub text: String,
}

const KEPT: usize = 64 << 10;

unsafe extern "C" {
    fn posix_spawn_file_actions_addchdir_np(
        actions: *mut libc::posix_spawn_file_actions_t,
        path: *const c_char,
    ) -> c_int;
}

type Disclaim = unsafe extern "C" fn(*mut libc::posix_spawnattr_t, c_int) -> c_int;

fn disclaim() -> io::Result<Disclaim> {
    let name = c"responsibility_spawnattrs_setdisclaim";
    // SAFETY: the name is NUL-terminated.
    let found = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if found.is_null() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    // SAFETY: this is the signature that the programs named above use.
    Ok(unsafe { std::mem::transmute::<*mut c_void, Disclaim>(found) })
}

/// These calls give the error itself, and not through `errno`.
fn check(error: c_int) -> io::Result<()> {
    if error == 0 { Ok(()) } else { Err(io::Error::from_raw_os_error(error)) }
}

struct Attributes(libc::posix_spawnattr_t);

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: `start` set it up.
        unsafe { libc::posix_spawnattr_destroy(&mut self.0) };
    }
}

struct Files(libc::posix_spawn_file_actions_t);

impl Drop for Files {
    fn drop(&mut self) {
        // SAFETY: `start` set it up.
        unsafe { libc::posix_spawn_file_actions_destroy(&mut self.0) };
    }
}

fn start(program: &Path, args: &[&OsStr], path: &OsStr) -> io::Result<(libc::pid_t, PipeReader)> {
    let disclaim = disclaim()?;
    let c = |s: &OsStr| CString::new(s.as_bytes()).map_err(io::Error::from);
    let program = c(program.as_os_str())?;
    let mut words = vec![program.clone()];
    for a in args {
        words.push(c(a)?);
    }
    let mut settings = vec![c(&[OsStr::new("PATH="), path].join(OsStr::new("")))?];
    for (key, value) in std::env::vars_os().filter(|(key, _)| key != "PATH") {
        settings.push(c(&[key.as_os_str(), &value].join(OsStr::new("=")))?);
    }
    let list = |all: &[CString]| -> Vec<*mut c_char> {
        all.iter().map(|s| s.as_ptr().cast_mut()).chain([ptr::null_mut()]).collect()
    };
    let (words, settings) = (list(&words), list(&settings));

    let (reader, writer) = io::pipe()?;
    let mut pid = 0;
    // SAFETY: each object is set up before it is used, and goes away after the
    // call. The lists end with a null and point to strings that outlive the call.
    unsafe {
        let mut attributes = Attributes(ptr::null_mut());
        check(libc::posix_spawnattr_init(&mut attributes.0))?;
        // A group of its own, so that it can be stopped with all that it started.
        // Rust ignores SIGPIPE, which other programs don't expect.
        let flags = libc::POSIX_SPAWN_SETPGROUP
            | libc::POSIX_SPAWN_SETSIGDEF
            | libc::POSIX_SPAWN_SETSIGMASK
            | libc::POSIX_SPAWN_CLOEXEC_DEFAULT;
        check(libc::posix_spawnattr_setflags(&mut attributes.0, flags as _))?;
        let mut signals: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut signals);
        check(libc::posix_spawnattr_setsigmask(&mut attributes.0, &signals))?;
        libc::sigaddset(&mut signals, libc::SIGPIPE);
        check(libc::posix_spawnattr_setsigdefault(&mut attributes.0, &signals))?;
        check(disclaim(&mut attributes.0, 1))?;

        let mut files = Files(ptr::null_mut());
        check(libc::posix_spawn_file_actions_init(&mut files.0))?;
        let nothing = c"/dev/null";
        check(libc::posix_spawn_file_actions_addopen(
            &mut files.0,
            0,
            nothing.as_ptr(),
            libc::O_RDONLY,
            0,
        ))?;
        // It may not be allowed to look at the folder that this program is in.
        check(posix_spawn_file_actions_addchdir_np(&mut files.0, c"/".as_ptr()))?;
        for output in [1, 2] {
            let from = writer.as_raw_fd();
            check(libc::posix_spawn_file_actions_adddup2(&mut files.0, from, output))?;
        }
        check(libc::posix_spawn(
            &mut pid,
            program.as_ptr(),
            &files.0,
            &attributes.0,
            words.as_ptr(),
            settings.as_ptr(),
        ))?;
    }
    Ok((pid, reader))
}

/// Tells how the program ended, or `None` while it runs.
fn ended(pid: libc::pid_t) -> io::Result<Option<bool>> {
    let mut status = 0;
    // SAFETY: `status` is valid, and `pid` is a child that was not waited for.
    match unsafe { libc::waitpid(pid, &mut status, libc::WNOHANG) } {
        0 => Ok(None),
        p if p == pid => Ok(Some(libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 0)),
        _ => match io::Error::last_os_error() {
            e if e.kind() == io::ErrorKind::Interrupted => Ok(None),
            e => Err(e),
        },
    }
}

/// Runs a program to its end in the folder `/`, with nothing to read and `path` as
/// its `PATH`.
/// It is stopped after `limit`, which gives an error.
pub fn run(program: &Path, args: &[&OsStr], path: &OsStr, limit: Duration) -> io::Result<Done> {
    let (pid, mut reader) = start(program, args, path)?;
    let begin = Instant::now();
    let mut text = Vec::new();
    // Something that it left running may keep the pipe open, so the end of the
    // program counts, and not that of the pipe.
    let mut open = true;
    let mut success = None;
    loop {
        let mut fd = libc::pollfd { fd: reader.as_raw_fd(), events: libc::POLLIN, revents: 0 };
        let wait = if success.is_some() { 0 } else { 50 };
        // SAFETY: `fd` is one valid entry. Without a pipe this only waits.
        let ready = unsafe { libc::poll(&mut fd, open.into(), wait) } > 0;
        if ready {
            let mut buffer = [0; 4096];
            match reader.read(&mut buffer)? {
                0 => open = false,
                n => text.extend(&buffer[..n.min(KEPT - text.len().min(KEPT))]),
            }
            // One that never stops talking has to end, too.
            if begin.elapsed() <= limit {
                continue;
            }
        }
        if let Some(success) = success {
            return Ok(Done { success, text: String::from_utf8_lossy(&text).into_owned() });
        }
        success = ended(pid)?;
        if success.is_none() && begin.elapsed() > limit {
            // SAFETY: the group is that of the child, which was not waited for.
            unsafe {
                libc::kill(-pid, libc::SIGKILL);
                libc::waitpid(pid, ptr::null_mut(), 0);
            }
            return Err(io::ErrorKind::TimedOut.into());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LONG: Duration = Duration::from_secs(20);

    fn sh(script: &str, limit: Duration) -> io::Result<Done> {
        let args = [OsStr::new("-c"), OsStr::new(script)];
        run(Path::new("/bin/sh"), &args, OsStr::new("/usr/bin:/bin"), limit)
    }

    #[test]
    fn a_program_is_responsible_for_itself() {
        type Responsible = unsafe extern "C" fn(libc::pid_t) -> libc::pid_t;
        let name = c"responsibility_get_pid_responsible_for_pid";
        // SAFETY: as for `disclaim` above.
        let responsible = unsafe {
            let found = libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr());
            assert!(!found.is_null());
            std::mem::transmute::<*mut c_void, Responsible>(found)
        };
        let args = [OsStr::new("20")];
        let mut usual = std::process::Command::new("/bin/sleep").args(args).spawn().unwrap();
        let (pid, _reader) = start(Path::new("/bin/sleep"), &args, OsStr::new("")).unwrap();
        // SAFETY: both are running children of this test.
        let (of_usual, of_apart) = unsafe { (responsible(usual.id() as i32), responsible(pid)) };
        usual.kill().unwrap();
        usual.wait().unwrap();
        // SAFETY: as above.
        unsafe {
            libc::kill(pid, libc::SIGKILL);
            libc::waitpid(pid, ptr::null_mut(), 0);
        }
        assert_eq!(of_apart, pid);
        assert_ne!(of_usual, usual.id() as i32);
    }

    #[test]
    fn output_and_result_come_back() {
        let done = sh("echo out; echo err >&2; echo $PATH; pwd; cat", LONG).unwrap();
        assert!(done.success);
        assert_eq!(done.text, "out\nerr\n/usr/bin:/bin\n/\n");
        assert!(!sh("exit 3", LONG).unwrap().success);
        assert!(!sh("kill -9 $$", LONG).unwrap().success);
        let missing = run(Path::new("/nowhere"), &[], OsStr::new(""), LONG);
        assert_eq!(missing.unwrap_err().kind(), io::ErrorKind::NotFound);
    }

    #[test]
    fn a_lot_of_output_is_cut() {
        let done = sh("head -c 300000 /dev/zero", LONG).unwrap();
        assert!(done.success);
        assert_eq!(done.text.len(), KEPT);
    }

    #[test]
    fn what_never_ends_is_stopped() {
        let short = Duration::from_millis(300);
        for script in ["sleep 20", "yes"] {
            let begin = Instant::now();
            assert_eq!(sh(script, short).unwrap_err().kind(), io::ErrorKind::TimedOut);
            assert!(begin.elapsed() < Duration::from_secs(10));
        }
        // Something left behind does not hold it up.
        let begin = Instant::now();
        assert!(sh("sleep 20 & exit 0", LONG).unwrap().success);
        assert!(begin.elapsed() < Duration::from_secs(10));
    }
}

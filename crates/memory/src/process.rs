//! Processes, and the apps that they belong to.

use std::collections::HashMap;
use std::ffi::OsStr;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Clone, Debug)]
pub struct Process {
    pub pid: i32,
    pub path: PathBuf,
    /// What Activity Monitor calls Memory. `None` for another user's process.
    pub footprint: Option<u64>,
}

/// An app with all of its helpers.
#[derive(Clone, Debug)]
pub struct App {
    pub name: String,
    /// The `.app` folder, or the program itself if it is in none.
    pub path: PathBuf,
    pub is_app: bool,
    /// Largest first.
    pub processes: Vec<Process>,
    pub footprint: u64,
}

/// The numbers of all processes.
pub fn pids() -> Vec<i32> {
    // SAFETY: a null buffer asks only for the number of processes.
    let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) };
    // Leave room for processes that start in between.
    let mut pids = vec![0i32; usize::try_from(count).unwrap_or(0) + 64];
    let bytes = i32::try_from(size_of_val(pids.as_slice())).unwrap_or(i32::MAX);
    // SAFETY: the buffer holds `bytes` bytes.
    let count = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(count).unwrap_or(0));
    pids.retain(|p| *p > 0);
    pids
}

/// The program that a process runs.
pub fn path_of(pid: i32) -> Option<PathBuf> {
    let mut buffer = vec![0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    // SAFETY: the buffer has the length that is passed.
    let len = unsafe {
        libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), libc::PROC_PIDPATHINFO_MAXSIZE as u32)
    };
    let len = usize::try_from(len).ok().filter(|l| *l > 0)?;
    Some(PathBuf::from(OsStr::from_bytes(&buffer[..len])))
}

fn footprint_of(pid: i32) -> Option<u64> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v4>::zeroed();
    // SAFETY: `info` is the struct that goes with this flavor.
    let done =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, info.as_mut_ptr().cast()) };
    // SAFETY: the struct holds only integers.
    (done == 0).then(|| unsafe { info.assume_init() }.ri_phys_footprint)
}

/// The folder that a process works in. `None` for another user's process.
pub fn folder_of(pid: i32) -> Option<PathBuf> {
    let mut info = std::mem::MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    let size = size_of::<libc::proc_vnodepathinfo>() as i32;
    // SAFETY: `info` is the struct that goes with this flavor, and has this size.
    let got = unsafe {
        libc::proc_pidinfo(pid, libc::PROC_PIDVNODEPATHINFO, 0, info.as_mut_ptr().cast(), size)
    };
    if got != size {
        return None;
    }
    // SAFETY: it holds only integers and arrays of them.
    let info = unsafe { info.assume_init() };
    let path = info.pvi_cdir.vip_path;
    let bytes: Vec<u8> =
        path.as_flattened().iter().take_while(|c| **c != 0).map(|c| *c as u8).collect();
    (!bytes.is_empty()).then(|| PathBuf::from(OsStr::from_bytes(&bytes)))
}

/// The arguments of a process, without its program. Empty for another user's.
pub fn arguments_of(pid: i32) -> Vec<Vec<u8>> {
    let mut name = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
    let mut len = 0usize;
    let mut ask = |buffer: *mut libc::c_void, len: &mut usize| {
        // SAFETY: `buffer` is null or has room for `len` bytes.
        unsafe { libc::sysctl(name.as_mut_ptr(), 3, buffer, len, std::ptr::null_mut(), 0) }
    };
    if ask(std::ptr::null_mut(), &mut len) != 0 || len < 4 {
        return Vec::new();
    }
    let mut buffer = vec![0u8; len];
    if ask(buffer.as_mut_ptr().cast(), &mut len) != 0 {
        return Vec::new();
    }
    buffer.truncate(len);
    parse_arguments(&buffer)
}

/// A count, the program, some NULs, and then the arguments, each with a NUL.
/// The environment follows and is left out.
fn parse_arguments(buffer: &[u8]) -> Vec<Vec<u8>> {
    let Some((count, rest)) = buffer.split_first_chunk::<4>() else { return Vec::new() };
    let count = usize::try_from(i32::from_ne_bytes(*count)).unwrap_or(0);
    let Some(end) = rest.iter().position(|b| *b == 0) else { return Vec::new() };
    let after = &rest[end..];
    let start = after.iter().position(|b| *b != 0).unwrap_or(after.len());
    after[start..].split(|b| *b == 0).take(count).skip(1).map(<[u8]>::to_vec).collect()
}

pub fn processes() -> Vec<Process> {
    pids()
        .into_iter()
        .filter_map(|pid| Some(Process { pid, path: path_of(pid)?, footprint: footprint_of(pid) }))
        .collect()
}

/// Footprints of every process, also of other users such as WindowServer's.
/// `top` may read them all. It takes a moment, so don't ask often.
pub fn footprints_of_all() -> HashMap<i32, u64> {
    let Ok(out) = Command::new("/usr/bin/top").args(["-l", "1", "-stats", "pid,mem"]).output()
    else {
        return HashMap::new();
    };
    let text = String::from_utf8_lossy(&out.stdout);
    text.lines()
        .skip_while(|l| !l.trim_start().starts_with("PID"))
        .skip(1)
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some((words.next()?.trim_end_matches('*').parse().ok()?, parse_size(words.next()?)?))
        })
        .collect()
}

/// Reads sizes such as `362M`, `1234K+` or `1.2G-`.
fn parse_size(text: &str) -> Option<u64> {
    let text = text.trim_end_matches(['+', '-']);
    let digits = text.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let unit = match &text[digits.len()..] {
        "" | "B" => 1u64,
        "K" => 1 << 10,
        "M" => 1 << 20,
        "G" => 1 << 30,
        _ => return None,
    };
    Some((digits.parse::<f64>().ok()? * unit as f64) as u64)
}

/// The outermost `.app` folder that `path` lies in.
fn app_folder(path: &Path) -> Option<PathBuf> {
    let mut found = None;
    for folder in path.ancestors().skip(1) {
        if folder.extension().is_some_and(|e| e.eq_ignore_ascii_case("app")) {
            found = Some(folder.to_path_buf());
        }
    }
    found
}

/// What a program belongs to: an app with its helpers, or only itself.
pub struct Group {
    pub name: String,
    pub path: PathBuf,
    pub is_app: bool,
}

pub fn group_of(program: &Path) -> Group {
    let folder = app_folder(program);
    let is_app = folder.is_some();
    let path = folder.unwrap_or_else(|| program.to_path_buf());
    let name = if is_app { path.file_stem() } else { path.file_name() };
    Group { name: name.unwrap_or_default().to_string_lossy().into_owned(), path, is_app }
}

/// Groups processes by app, the largest first.
pub fn apps(processes: Vec<Process>) -> Vec<App> {
    let mut groups: HashMap<PathBuf, App> = HashMap::new();
    for p in processes {
        let group = group_of(&p.path);
        let app = groups.entry(group.path.clone()).or_insert_with(|| App {
            name: group.name,
            path: group.path,
            is_app: group.is_app,
            processes: Vec::new(),
            footprint: 0,
        });
        app.footprint += p.footprint.unwrap_or(0);
        app.processes.push(p);
    }
    let mut apps: Vec<App> = groups.into_values().collect();
    for app in &mut apps {
        app.processes.sort_unstable_by_key(|p| std::cmp::Reverse(p.footprint));
    }
    apps.sort_unstable_by(|a, b| b.footprint.cmp(&a.footprint).then_with(|| a.name.cmp(&b.name)));
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_belong_to_the_outer_app() {
        let helper = "/Applications/A.app/Contents/Frameworks/A Helper.app/Contents/MacOS/A Helper";
        assert_eq!(app_folder(Path::new(helper)), Some("/Applications/A.app".into()));
        assert_eq!(app_folder(Path::new("/usr/bin/top")), None);
        let make = |pid, path: &str, mb: u64| Process {
            pid,
            path: path.into(),
            footprint: Some(mb << 20),
        };
        let apps = apps(vec![
            make(1, "/usr/bin/tool", 5),
            make(2, helper, 30),
            make(3, "/Applications/A.app/Contents/MacOS/A", 10),
        ]);
        assert_eq!(apps[0].name, "A");
        assert_eq!(apps[0].footprint, 40 << 20);
        assert_eq!(apps[0].processes[0].pid, 2);
        assert!(!apps[1].is_app);
    }

    #[test]
    fn arguments_stop_before_the_environment() {
        let mut raw = 3i32.to_ne_bytes().to_vec();
        raw.extend(b"/bin/node\0\0\0\0node\0/x/server.js\0--port\0SECRET=1\0");
        assert_eq!(parse_arguments(&raw), [b"/x/server.js".to_vec(), b"--port".to_vec()]);
        assert!(parse_arguments(b"\0").is_empty());
    }

    #[test]
    fn sizes_of_top() {
        assert_eq!(parse_size("362M"), Some(362 << 20));
        assert_eq!(parse_size("1234K+"), Some(1234 << 10));
        assert_eq!(parse_size("1.5G-"), Some(3 << 29));
        assert_eq!(parse_size("0B"), Some(0));
        assert_eq!(parse_size("N/A"), None);
    }

    #[test]
    fn this_process_is_found() {
        let me = std::process::id() as i32;
        let all = processes();
        let mine = all.iter().find(|p| p.pid == me).unwrap();
        assert!(mine.footprint.unwrap() > 100_000);
        let here = std::env::current_dir().unwrap().canonicalize().unwrap();
        assert_eq!(folder_of(me).unwrap().canonicalize().unwrap(), here);
    }

    #[test]
    fn the_parts_fit_in_the_memory() {
        let s = crate::system().unwrap();
        assert!(s.total >= 8 << 30);
        assert!(s.used() + s.cached <= s.total + (s.total >> 4), "{s:?}");
        assert!(s.used() > s.total / 50);
    }
}

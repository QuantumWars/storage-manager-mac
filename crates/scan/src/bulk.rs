//! Directory listing through `getattrlistbulk(2)`: one system call returns the
//! names and the sizes of many entries, so no `stat` per file is needed.

use std::ffi::CString;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

const ATTR_BIT_MAP_COUNT: u16 = 5;

const CMN_NAME: u32 = 0x0000_0001;
const CMN_DEVID: u32 = 0x0000_0002;
const CMN_OBJTYPE: u32 = 0x0000_0008;
const CMN_MODTIME: u32 = 0x0000_0400;
const CMN_FLAGS: u32 = 0x0004_0000;
const CMN_FILEID: u32 = 0x0200_0000;
const CMN_ERROR: u32 = 0x2000_0000;
const CMN_RETURNED: u32 = 0x8000_0000;

const DIR_MOUNTSTATUS: u32 = 0x0000_0004;
const DIR_IS_MOUNT_POINT: u32 = 0x0000_0001;

const FILE_LINKCOUNT: u32 = 0x0000_0001;
const FILE_TOTALSIZE: u32 = 0x0000_0002;
const FILE_ALLOCSIZE: u32 = 0x0000_0004;

const NEXT_PRIVATESIZE: u32 = 0x0000_0008;
const NEXT_CLONEID: u32 = 0x0000_0100;
const NEXT_CLONE_REFCNT: u32 = 0x0000_1000;

const FSOPT_NOFOLLOW: u64 = 0x1;
const FSOPT_ATTR_CMN_EXTENDED: u64 = 0x20;

/// The file's data lives in iCloud (or another provider) and not on this disk.
const SF_DATALESS: u32 = 0x4000_0000;

const VREG: u32 = 1;
const VDIR: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Dir,
    Other,
}

/// One directory entry. `name` borrows from the listing's buffer.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    pub name: &'a [u8],
    pub kind: Kind,
    pub dev: i32,
    pub inode: u64,
    pub mtime: i64,
    pub links: u32,
    pub logical: u64,
    pub allocated: u64,
    /// Bytes that no clone and no snapshot shares.
    pub private: u64,
    pub clone_id: u64,
    pub clone_refs: u32,
    pub dataless: bool,
    pub mount_point: bool,
    pub error: u32,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn u32(&mut self) -> Option<u32> {
        let v = self.bytes.get(self.at..self.at + 4)?;
        self.at += 4;
        Some(u32::from_ne_bytes(v.try_into().ok()?))
    }

    fn u64(&mut self) -> Option<u64> {
        let v = self.bytes.get(self.at..self.at + 8)?;
        self.at += 8;
        Some(u64::from_ne_bytes(v.try_into().ok()?))
    }
}

/// Reads one packed record. Attributes come in the order of their bits, except
/// that the error follows the set of returned attributes.
fn parse(record: &[u8]) -> Option<Entry<'_>> {
    let mut r = Reader { bytes: record, at: 4 };
    let common = r.u32()?;
    let _volume = r.u32()?;
    let dir = r.u32()?;
    let file = r.u32()?;
    let next = r.u32()?;

    let mut e = Entry {
        name: &[],
        kind: Kind::Other,
        dev: 0,
        inode: 0,
        mtime: 0,
        links: 1,
        logical: 0,
        allocated: 0,
        private: 0,
        clone_id: 0,
        clone_refs: 0,
        dataless: false,
        mount_point: false,
        error: 0,
    };
    if common & CMN_ERROR != 0 {
        e.error = r.u32()?;
    }
    if common & CMN_NAME != 0 {
        let base = r.at;
        let offset = r.u32()? as i32;
        let len = r.u32()? as usize;
        let start = usize::try_from(i64::try_from(base).ok()? + i64::from(offset)).ok()?;
        // The length counts the closing NUL.
        e.name = record.get(start..start + len.checked_sub(1)?)?;
    }
    if common & CMN_DEVID != 0 {
        e.dev = r.u32()? as i32;
    }
    if common & CMN_OBJTYPE != 0 {
        e.kind = match r.u32()? {
            VREG => Kind::File,
            VDIR => Kind::Dir,
            _ => Kind::Other,
        };
    }
    if common & CMN_MODTIME != 0 {
        e.mtime = r.u64()? as i64;
        r.u64()?;
    }
    if common & CMN_FLAGS != 0 {
        e.dataless = r.u32()? & SF_DATALESS != 0;
    }
    if common & CMN_FILEID != 0 {
        e.inode = r.u64()?;
    }
    if dir & DIR_MOUNTSTATUS != 0 {
        e.mount_point = r.u32()? & DIR_IS_MOUNT_POINT != 0;
    }
    if file & FILE_LINKCOUNT != 0 {
        e.links = r.u32()?;
    }
    if file & FILE_TOTALSIZE != 0 {
        e.logical = r.u64()?;
    }
    if file & FILE_ALLOCSIZE != 0 {
        e.allocated = r.u64()?;
    }
    e.private = e.allocated;
    if next & NEXT_PRIVATESIZE != 0 {
        e.private = r.u64()?.min(e.allocated);
    }
    if next & NEXT_CLONEID != 0 {
        e.clone_id = r.u64()?;
    }
    if next & NEXT_CLONE_REFCNT != 0 {
        e.clone_refs = r.u32()?;
    }
    Some(e)
}

/// Opens a directory without following a symbolic link in its last component.
pub fn open_dir(path: &Path) -> io::Result<OwnedFd> {
    let c = CString::new(path.as_os_str().as_bytes())?;
    let flags = libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC;
    // SAFETY: `c` is a valid NUL-terminated string for the whole call.
    let fd = unsafe { libc::open(c.as_ptr(), flags) };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: `fd` was just opened and nothing else owns it.
    Ok(unsafe { OwnedFd::from_raw_fd(fd) })
}

/// A reusable buffer, aligned for the records that the kernel writes into it.
pub struct Buffer(Vec<u64>);

impl Default for Buffer {
    fn default() -> Self {
        Buffer(vec![0; 16 * 1024])
    }
}

/// Calls `each` for every entry of the directory.
pub fn list(dir: &OwnedFd, buffer: &mut Buffer, mut each: impl FnMut(Entry<'_>)) -> io::Result<()> {
    let mut wanted = libc::attrlist {
        bitmapcount: ATTR_BIT_MAP_COUNT,
        reserved: 0,
        commonattr: CMN_RETURNED
            | CMN_ERROR
            | CMN_NAME
            | CMN_DEVID
            | CMN_OBJTYPE
            | CMN_MODTIME
            | CMN_FLAGS
            | CMN_FILEID,
        volattr: 0,
        dirattr: DIR_MOUNTSTATUS,
        fileattr: FILE_LINKCOUNT | FILE_TOTALSIZE | FILE_ALLOCSIZE,
        forkattr: NEXT_PRIVATESIZE | NEXT_CLONEID | NEXT_CLONE_REFCNT,
    };
    let mut options = FSOPT_NOFOLLOW | FSOPT_ATTR_CMN_EXTENDED;
    let mut grown = false;

    loop {
        let size = buffer.0.len() * 8;
        // SAFETY: the attribute list and the buffer outlive the call, and
        // `size` is the buffer's length in bytes.
        let count = unsafe {
            libc::getattrlistbulk(
                dir.as_raw_fd(),
                (&raw mut wanted).cast(),
                buffer.0.as_mut_ptr().cast(),
                size,
                options,
            )
        };
        if count < 0 {
            let error = io::Error::last_os_error();
            match error.raw_os_error() {
                Some(libc::EINTR) => continue,
                // Not every file system knows the extended attributes.
                Some(libc::EINVAL | libc::ENOTSUP) if wanted.forkattr != 0 => {
                    wanted.forkattr = 0;
                    options = FSOPT_NOFOLLOW;
                    continue;
                }
                // APFS reports this instead of the end of the directory when
                // the previous batch filled the buffer exactly.
                Some(libc::ERANGE) if !grown => {
                    grown = true;
                    let doubled = buffer.0.len() * 2;
                    buffer.0.resize(doubled, 0);
                    continue;
                }
                Some(libc::ERANGE) => return Ok(()),
                _ => return Err(error),
            }
        }
        if count == 0 {
            return Ok(());
        }
        // SAFETY: the buffer holds `size` initialised bytes, and `u8` has no
        // alignment requirement.
        let bytes = unsafe { std::slice::from_raw_parts(buffer.0.as_ptr().cast::<u8>(), size) };
        let mut at = 0;
        for _ in 0..count {
            let Some(head) = bytes.get(at..at + 4) else { break };
            let len = u32::from_ne_bytes([head[0], head[1], head[2], head[3]]) as usize;
            if len < 24 {
                break;
            }
            let Some(record) = bytes.get(at..at + len) else { break };
            if let Some(entry) = parse(record) {
                each(entry);
            }
            at += len;
        }
    }
}

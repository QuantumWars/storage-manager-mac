//! Writing files that only this person may read.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;

/// Replaces a file at once, so that nobody sees half of it.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let new = path.with_extension("new");
    // One left over may be a link to another file.
    match fs::remove_file(&new) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
        _ => {}
    }
    let mut file = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&new)?;
    file.write_all(bytes)?;
    drop(file);
    fs::rename(&new, path)
}

/// Reads a small file that another program may have written. It follows no link
/// and gives up on a file larger than `most` bytes.
pub fn read_small(path: &Path, most: u64) -> io::Result<Vec<u8>> {
    let flags = libc::O_NOFOLLOW | libc::O_NONBLOCK;
    let file: File = OpenOptions::new().read(true).custom_flags(flags).open(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut bytes = Vec::new();
    file.take(most + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > most {
        return Err(io::ErrorKind::FileTooLarge.into());
    }
    Ok(bytes)
}

/// Makes a folder and closes it, with the files in it, to other people.
pub fn make_private(folder: &Path) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    fs::set_permissions(folder, fs::Permissions::from_mode(0o700))?;
    for entry in fs::read_dir(folder)?.flatten() {
        if entry.file_type().is_ok_and(|t| t.is_file()) {
            // One that goes away meanwhile needs no mode.
            let _ = fs::set_permissions(entry.path(), fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn files_are_private() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("app");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("old"), "x").unwrap();
        fs::set_permissions(folder.join("old"), fs::Permissions::from_mode(0o644)).unwrap();
        make_private(&folder).unwrap();
        write(&folder.join("new.json"), b"y").unwrap();
        assert_eq!(mode(&folder), 0o700);
        assert_eq!((mode(&folder.join("old")), mode(&folder.join("new.json"))), (0o600, 0o600));
        make_private(&dir.path().join("a/b")).unwrap();
        assert_eq!(mode(&dir.path().join("a/b")), 0o700);
    }

    #[test]
    fn a_planted_link_is_not_followed() {
        let dir = tempfile::tempdir().unwrap();
        let (other, path) = (dir.path().join("other"), dir.path().join("file.json"));
        fs::write(&other, "precious").unwrap();
        std::os::unix::fs::symlink(&other, dir.path().join("file.new")).unwrap();
        write(&path, b"mine").unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"precious");
        assert_eq!(read_small(&path, 4).unwrap(), b"mine");
        assert!(read_small(&path, 3).is_err());
        std::os::unix::fs::symlink(&other, dir.path().join("link")).unwrap();
        assert!(read_small(&dir.path().join("link"), 100).is_err());
        assert!(read_small(dir.path(), 100).is_err());
    }
}

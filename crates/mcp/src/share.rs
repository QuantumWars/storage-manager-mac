//! What an assistant may hear about a path. Every name that leaves this program
//! goes through here.

use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path, PathBuf};

use shared::assist::plain;

const NAME_MOST: usize = 120;
const PATH_MOST: usize = 400;

/// Tells if the contents of a folder are nobody else's business.
pub fn is_private(path: &Path, home: &Path) -> bool {
    match path.strip_prefix(home) {
        Ok(inside) => rules::is_private(inside.as_os_str().as_bytes()),
        // The homes of other people.
        Err(_) => path.strip_prefix("/Users").is_ok_and(|p| {
            let first = p.components().next().map(Component::as_os_str);
            first.is_some_and(|f| f != "Shared")
        }),
    }
}

/// The path itself, or the private folder that it lies in.
pub fn public_part(path: &Path, home: &Path) -> PathBuf {
    let mut above: Vec<&Path> = path.ancestors().collect();
    above.reverse();
    let private = above.into_iter().find(|p| is_private(p, home));
    private.unwrap_or(path).to_path_buf()
}

/// The path with `~` for the home, which has the name of the person.
pub fn shown(path: &Path, home: &Path) -> String {
    let path = public_part(path, home);
    let text = match path.strip_prefix(home) {
        Ok(inside) if inside.as_os_str().is_empty() => "~".into(),
        Ok(inside) => format!("~/{}", inside.display()),
        Err(_) => path.display().to_string(),
    };
    plain(&text, PATH_MOST)
}

pub fn name(name: &str) -> String {
    plain(name, NAME_MOST)
}

/// The folder that an assistant asks about, if the text is a proper path.
pub fn asked_for(text: &str, home: &Path) -> Option<PathBuf> {
    let text = text.trim();
    let text = if text.len() > 1 { text.trim_end_matches('/') } else { text };
    let path = match text.strip_prefix('~') {
        Some("") => home.to_path_buf(),
        Some(rest) => home.join(rest.strip_prefix('/')?),
        None if text == "/" => return Some(text.into()),
        None => text.into(),
    };
    rules::path::is_clean(path.as_os_str().as_bytes()).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "/Users/me";

    fn show(path: &str) -> String {
        shown(Path::new(path), Path::new(HOME))
    }

    #[test]
    fn paths_end_where_it_gets_private() {
        assert_eq!(show("/Users/me/code/web"), "~/code/web");
        assert_eq!(show("/Users/me"), "~");
        assert_eq!(show("/Users/me/Library/Mail/V10/Boss"), "~/Library/Mail");
        assert_eq!(
            show("/Users/me/Library/Containers/net.whatsapp.WhatsApp/Data/x"),
            "~/Library/Containers/net.whatsapp.WhatsApp"
        );
        assert_eq!(show("/Users/me/Pictures/A.photoslibrary/b/c"), "~/Pictures/A.photoslibrary");
        assert_eq!(show("/Users/you/secret"), "/Users/you");
        assert_eq!(show("/Users/Shared/game"), "/Users/Shared/game");
        assert_eq!(show("/Applications/Xcode.app"), "/Applications/Xcode.app");
        assert_eq!(show("/Users/me/a\u{202e}b\n"), "~/ab");
    }

    #[test]
    fn only_proper_paths_are_looked_up() {
        let ask = |text| asked_for(text, Path::new(HOME)).map(|p| p.display().to_string());
        assert_eq!(ask("~").as_deref(), Some(HOME));
        assert_eq!(ask("~/code/").as_deref(), Some("/Users/me/code"));
        assert_eq!(ask("/").as_deref(), Some("/"));
        assert_eq!(ask("/opt/homebrew").as_deref(), Some("/opt/homebrew"));
        for bad in ["", "code", "~you/x", "~/../you", "/Users/me/./x", "/a//b", "/a\0b", "//"] {
            assert_eq!(ask(bad), None, "{bad:?}");
        }
    }
}

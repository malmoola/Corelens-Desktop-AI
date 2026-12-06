//! What a sandboxed Mac app needs to keep a folder the person picked.
//!
//! Inside the App Store's sandbox a folder chosen in an open panel can be
//! used until the app quits, and not after. To have it again at the next
//! start, the app keeps a *security-scoped bookmark* of it, made while it
//! still has access, and at the next start resolves the bookmark and starts
//! accessing what it names. That is all this crate does, through Apple's
//! `NSURL`.
//!
//! On every other platform there is nothing to keep: both functions say so,
//! and the caller does without.
//!
//! Written from Apple's documentation ("Accessing files from the macOS App
//! Sandbox", `NSURL` bookmarks). Compile-checked for macOS; not yet run on a
//! Mac.

use std::path::{Path, PathBuf};

/// A bookmark resolved and opened again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reopened {
    /// Where the folder is now (it may have been moved or renamed).
    pub path: PathBuf,
    /// The bookmark still worked but should be made again: keep a fresh
    /// one from `bookmark(&path)`.
    pub stale: bool,
}

/// A security-scoped bookmark of a folder or file this process can use now.
#[cfg(target_os = "macos")]
pub fn bookmark(path: &Path) -> Result<Vec<u8>, String> {
    use objc2_foundation::{NSString, NSURLBookmarkCreationOptions, NSURL};
    let path = path.to_str().ok_or("the folder's name is not valid text")?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    url.bookmarkDataWithOptions_includingResourceValuesForKeys_relativeToURL_error(
        NSURLBookmarkCreationOptions::WithSecurityScope,
        None,
        None,
    )
    .map(|data| data.to_vec())
    .map_err(|e| e.localizedDescription().to_string())
}

/// Resolves a bookmark and starts accessing what it names, for the rest of
/// this process's life.
#[cfg(target_os = "macos")]
pub fn reopen(bookmark: &[u8]) -> Result<Reopened, String> {
    use objc2::runtime::Bool;
    use objc2_foundation::{NSData, NSURLBookmarkResolutionOptions, NSURL};
    let data = NSData::with_bytes(bookmark);
    let mut stale = Bool::NO;
    // SAFETY: `stale` is a valid, writable Bool for the length of the call.
    let url = unsafe {
        NSURL::URLByResolvingBookmarkData_options_relativeToURL_bookmarkDataIsStale_error(
            &data,
            NSURLBookmarkResolutionOptions::WithSecurityScope,
            None,
            &mut stale,
        )
    }
    .map_err(|e| e.localizedDescription().to_string())?;
    // SAFETY: a plain message to a URL this process holds. Access lasts until
    // `stopAccessingSecurityScopedResource`, which is never sent: the folder
    // is wanted until the app quits.
    if !unsafe { url.startAccessingSecurityScopedResource() } {
        return Err("macOS would not open the folder again".into());
    }
    let path = url.path().ok_or("the bookmark names no path")?.to_string();
    Ok(Reopened {
        path: PathBuf::from(path),
        stale: stale.as_bool(),
    })
}

/// Elsewhere there is no sandbox to keep folders through.
#[cfg(not(target_os = "macos"))]
pub fn bookmark(_path: &Path) -> Result<Vec<u8>, String> {
    Err(NOT_HERE.into())
}

#[cfg(not(target_os = "macos"))]
pub fn reopen(_bookmark: &[u8]) -> Result<Reopened, String> {
    Err(NOT_HERE.into())
}

#[cfg(not(target_os = "macos"))]
const NOT_HERE: &str = "security-scoped bookmarks exist only on macOS";

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder this process may use, kept and opened again. On a Mac
    /// outside a sandbox the bookmark is made and resolved all the same.
    #[cfg(target_os = "macos")]
    #[test]
    fn a_folder_kept_is_opened_again_where_it_is() {
        let dir = std::env::temp_dir().join(format!("corelens-bookmark-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let kept = bookmark(&dir).expect("bookmark");
        assert!(!kept.is_empty());
        let back = reopen(&kept).expect("reopen");
        assert_eq!(
            back.path.canonicalize().unwrap(),
            dir.canonicalize().unwrap()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(not(target_os = "macos"))]
    #[test]
    fn elsewhere_there_is_nothing_to_keep_and_it_says_so() {
        assert!(bookmark(Path::new("/tmp"))
            .unwrap_err()
            .contains("only on macOS"));
        assert!(reopen(b"x").unwrap_err().contains("only on macOS"));
    }
}

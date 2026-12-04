//! Filesystem path helpers shared by the scanner, resolver, and engine.

use std::path::{Path, PathBuf};

/// Returns the canonical absolute path for `path`, or `path` unchanged when it
/// cannot be canonicalized.
///
/// The result never carries the Windows verbatim (`\\?\`) prefix that
/// [`std::fs::canonicalize`] adds. Every canonical path compared against
/// user- or JS-supplied paths (`ESLint`'s `filename`, project roots, git
/// workdir paths) must go through this helper so those comparisons stay
/// separator- and prefix-consistent.
#[must_use]
pub fn canonicalize(path: &Path) -> PathBuf {
    match std::fs::canonicalize(path) {
        Ok(canonical) => strip_verbatim_prefix(canonical),
        Err(_) => path.to_path_buf(),
    }
}

/// Converts a verbatim Windows path into its plain equivalent.
///
/// Verbatim paths that are neither drive paths nor UNC paths
/// (e.g. `\\?\Volume{GUID}\dir`) are returned unchanged, since stripping
/// their prefix would turn them into invalid relative paths.
#[must_use]
pub fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };

    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }

    let Some(rest) = text.strip_prefix(r"\\?\") else {
        return path;
    };

    let mut chars = rest.chars();
    let is_drive_path = chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.next() == Some(':')
        && chars.next() == Some('\\');

    if is_drive_path {
        PathBuf::from(rest)
    } else {
        path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strip_verbatim_drive() {
        let verbatim = PathBuf::from(r"\\?\D:\a\archlint\src\a.ts");
        assert_eq!(
            strip_verbatim_prefix(verbatim),
            PathBuf::from(r"D:\a\archlint\src\a.ts")
        );
    }

    #[test]
    fn test_strip_verbatim_unc_share() {
        let verbatim = PathBuf::from(r"\\?\UNC\server\share\src\a.ts");
        assert_eq!(
            strip_verbatim_prefix(verbatim),
            PathBuf::from(r"\\server\share\src\a.ts")
        );
    }

    #[test]
    fn test_volume_guid_path_unchanged() {
        let verbatim = PathBuf::from(r"\\?\Volume{0e8c1f11-1234-5678-9abc-def012345678}\src\a.ts");
        assert_eq!(strip_verbatim_prefix(verbatim.clone()), verbatim);
    }

    #[test]
    fn test_plain_path_unchanged() {
        let plain = PathBuf::from("/home/user/project/src/a.ts");
        assert_eq!(strip_verbatim_prefix(plain.clone()), plain);
    }
}

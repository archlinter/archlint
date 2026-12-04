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

/// Converts a verbatim Windows path (`\\?\C:\dir`, `\\?\UNC\server\share`)
/// into its plain equivalent. No-op for non-verbatim paths and other platforms.
#[must_use]
pub fn strip_verbatim_prefix(path: PathBuf) -> PathBuf {
    let Some(text) = path.to_str() else {
        return path;
    };

    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    if let Some(drive) = text.strip_prefix(r"\\?\") {
        return PathBuf::from(drive);
    }
    path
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
    fn test_plain_path_unchanged() {
        let plain = PathBuf::from("/home/user/project/src/a.ts");
        assert_eq!(strip_verbatim_prefix(plain.clone()), plain);
    }
}

//! The application's own source, as the tests that read it see it: the same
//! text and the same paths on every system. A Windows checkout may end lines
//! with CR LF and writes paths with backslashes; a scan that looks for a
//! line break or a `/` reads both the same as on any other system.

use std::path::Path;

/// Source text with its line ends made LF.
pub fn text(source: &str) -> String {
    source.replace("\r\n", "\n")
}

/// A source file, read with its line ends made LF.
pub fn read(path: &Path) -> String {
    text(&std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display())))
}

/// A path with forward slashes, however the system writes it.
pub fn path(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cr_lf_source_reads_as_lf() {
        let crlf = "fn a() {\r\n    b();\r\n}\r\n";
        assert_eq!(text(crlf), "fn a() {\n    b();\n}\n");
        assert_eq!(text(crlf).find("\n}\n"), Some(17));
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("crlf.rs");
        std::fs::write(&file, crlf).unwrap();
        assert_eq!(read(&file), text(crlf));
    }

    #[test]
    fn a_path_reads_with_forward_slashes() {
        assert_eq!(
            path(Path::new(r"src\mcp\investigations.rs")),
            "src/mcp/investigations.rs"
        );
        assert_eq!(
            path(Path::new("src/mcp/investigations.rs")),
            "src/mcp/investigations.rs"
        );
    }
}

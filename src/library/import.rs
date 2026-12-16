//! File-system side of the library: which files can be imported and whether
//! stored paths are still reachable. Runs on worker threads, never on the UI.

use std::path::{Path, PathBuf};

/// Extensions accepted for import (lower case, without dot).
pub const SUPPORTED_EXTENSIONS: [&str; 9] = [
    "mp3", "wav", "ogg", "oga", "flac", "m4a", "mp4", "aac", "wave",
];

/// Directory recursion limit for dropped/selected folders.
const MAX_DEPTH: usize = 8;

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .map(|e| SUPPORTED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
        .unwrap_or(false)
}

/// Result of expanding user-provided paths into importable audio files.
#[derive(Debug, Default)]
pub struct Collected {
    pub files: Vec<PathBuf>,
    /// Files skipped because their extension is not supported.
    pub unsupported: Vec<PathBuf>,
}

/// Expands files and (recursively) folders into the list of supported audio
/// files, in a stable, sorted order.
pub fn collect_audio_files(inputs: &[PathBuf]) -> Collected {
    let mut out = Collected::default();
    for input in inputs {
        visit(input, 0, &mut out);
    }
    out
}

fn visit(path: &Path, depth: usize, out: &mut Collected) {
    if path.is_dir() {
        if depth >= MAX_DEPTH {
            return;
        }
        let Ok(entries) = std::fs::read_dir(path) else {
            log::warn!("cannot read directory {}", path.display());
            return;
        };
        let mut children: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        children.sort();
        for child in children {
            visit(&child, depth + 1, out);
        }
    } else if is_supported(path) {
        out.files.push(path.to_path_buf());
    } else if depth == 0 {
        // Only report files the user explicitly picked, not every
        // non-audio file inside a dropped folder.
        out.unsupported.push(path.to_path_buf());
    }
}

/// `true` when the file exists and is a regular, readable file.
pub fn is_available(path: &Path) -> bool {
    std::fs::metadata(path)
        .map(|m| m.is_file())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_filter_is_case_insensitive() {
        assert!(is_supported(Path::new("a/B.MP3")));
        assert!(is_supported(Path::new("x.flac")));
        assert!(is_supported(Path::new("x.m4a")));
        assert!(!is_supported(Path::new("x.txt")));
        assert!(!is_supported(Path::new("noext")));
    }

    #[test]
    fn collects_recursively_and_reports_unsupported_top_level() {
        let dir = tempfile::tempdir().unwrap();
        let sub = dir.path().join("sub");
        std::fs::create_dir(&sub).unwrap();
        for f in ["a.mp3", "notes.txt"] {
            std::fs::write(dir.path().join(f), b"x").unwrap();
        }
        std::fs::write(sub.join("b.wav"), b"x").unwrap();
        let loose = dir.path().join("readme.md");
        std::fs::write(&loose, b"x").unwrap();

        let c = collect_audio_files(&[dir.path().to_path_buf(), loose.clone()]);
        let names: Vec<_> = c
            .files
            .iter()
            .map(|p| p.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(names, ["a.mp3", "b.wav"]);
        assert_eq!(c.unsupported, vec![loose]);
    }
}

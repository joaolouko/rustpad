//! In-memory cache of *encoded* audio files.
//!
//! Keeping the compressed bytes in RAM removes disk I/O from the trigger
//! path (lower, more predictable latency) while costing only the file size,
//! not the size of decoded PCM. Large files are streamed from disk instead.
//! Entries are invalidated when the file's size or modification time changes.

use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::io::{self, BufReader, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

/// Total memory the cache may use.
pub const DEFAULT_BUDGET: usize = 96 * 1024 * 1024;
/// Files larger than this are always streamed from disk.
pub const MAX_CACHED_FILE: u64 = 16 * 1024 * 1024;

struct Entry {
    data: Arc<[u8]>,
    len: u64,
    modified: Option<SystemTime>,
    last_used: u64,
}

pub struct ByteCache {
    entries: HashMap<PathBuf, Entry>,
    total: usize,
    budget: usize,
    clock: u64,
}

impl ByteCache {
    pub fn new(budget: usize) -> Self {
        Self {
            entries: HashMap::new(),
            total: 0,
            budget,
            clock: 0,
        }
    }

    #[cfg(test)]
    pub fn total_bytes(&self) -> usize {
        self.total
    }

    /// Returns cached bytes if they are still valid for `meta`.
    pub fn get(&mut self, path: &Path, meta: &Metadata) -> Option<Arc<[u8]>> {
        self.clock += 1;
        let clock = self.clock;
        let valid = self
            .entries
            .get(path)
            .is_some_and(|e| e.len == meta.len() && e.modified == meta.modified().ok());
        if !valid {
            self.remove(path);
            return None;
        }
        let e = self.entries.get_mut(path)?;
        e.last_used = clock;
        Some(e.data.clone())
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.entries.contains_key(path)
    }

    /// Inserts bytes, evicting least-recently-used entries to stay in budget.
    /// Returns `false` (and stores nothing) if the data cannot fit at all.
    pub fn insert(&mut self, path: PathBuf, data: Arc<[u8]>, meta: &Metadata) -> bool {
        if data.len() > self.budget {
            return false;
        }
        self.remove(&path);
        while self.total + data.len() > self.budget {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, e)| e.last_used)
                .map(|(p, _)| p.clone())
            else {
                break;
            };
            self.remove(&oldest);
        }
        self.clock += 1;
        self.total += data.len();
        self.entries.insert(
            path,
            Entry {
                len: meta.len(),
                modified: meta.modified().ok(),
                data,
                last_used: self.clock,
            },
        );
        true
    }

    pub fn has_room_for(&self, len: u64) -> bool {
        self.total as u64 + len <= self.budget as u64
    }

    fn remove(&mut self, path: &Path) {
        if let Some(e) = self.entries.remove(path) {
            self.total -= e.data.len();
        }
    }
}

/// Reader over either cached bytes or a buffered file.
pub enum MediaReader {
    Memory(Cursor<Arc<[u8]>>),
    File(BufReader<File>),
}

impl Read for MediaReader {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            MediaReader::Memory(c) => c.read(buf),
            MediaReader::File(f) => f.read(buf),
        }
    }
}

impl Seek for MediaReader {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self {
            MediaReader::Memory(c) => c.seek(pos),
            MediaReader::File(f) => f.seek(pos),
        }
    }
}

/// Reads a whole file into a shared byte buffer.
pub fn read_all(path: &Path) -> io::Result<Arc<[u8]>> {
    Ok(std::fs::read(path)?.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_least_recently_used_and_invalidates_on_change() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> = (0..3)
            .map(|i| dir.path().join(format!("{i}.bin")))
            .collect();
        for p in &paths {
            std::fs::write(p, vec![0u8; 40]).unwrap();
        }
        let meta = |p: &Path| std::fs::metadata(p).unwrap();

        let mut cache = ByteCache::new(100);
        for p in &paths[..2] {
            assert!(cache.insert(p.clone(), read_all(p).unwrap(), &meta(p)));
        }
        // Touch #0 so #1 becomes the LRU entry.
        assert!(cache.get(&paths[0], &meta(&paths[0])).is_some());
        cache.insert(
            paths[2].clone(),
            read_all(&paths[2]).unwrap(),
            &meta(&paths[2]),
        );
        assert!(cache.contains(&paths[0]));
        assert!(!cache.contains(&paths[1]));
        assert_eq!(cache.total_bytes(), 80);

        // A modified file (different length) is not served from cache.
        std::fs::write(&paths[0], vec![0u8; 10]).unwrap();
        assert!(cache.get(&paths[0], &meta(&paths[0])).is_none());
        assert_eq!(cache.total_bytes(), 40);
    }

    #[test]
    fn rejects_oversized() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("big.bin");
        std::fs::write(&p, vec![0u8; 200]).unwrap();
        let mut cache = ByteCache::new(100);
        assert!(!cache.insert(
            p.clone(),
            read_all(&p).unwrap(),
            &std::fs::metadata(&p).unwrap()
        ));
    }
}

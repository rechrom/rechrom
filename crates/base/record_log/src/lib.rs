//! A checksummed, append-only record log: the storage idea under the
//! profile's on-disk stores (the IndexedDB backing store, the persistent
//! cookie store). Chromium keeps those in LevelDB and SQLite; Rechrom adds
//! no database library and instead keeps LevelDB's write-ahead log
//! (third_party/leveldatabase/src/db/log_writer.cc, log_reader.cc) with
//! LevelDB's compaction reduced to rewriting the live state as one
//! snapshot.
//!
//! File format: a caller-chosen magic, then records `[u32 length][u32
//! CRC-32 of payload][payload]` (little-endian). A record is written with
//! one `write_all` and only counts once complete and checksummed, so a
//! crash mid-write loses only that record: opening stops at the first torn
//! or corrupt record and cuts it away (leveldb::log::Reader's tail
//! handling). A failed append is cut off before the next one. A new file
//! and a compaction are written aside (`<name>.compact`), synced, then
//! renamed into place, so the file under its name is always whole.

// Chromium identifiers keep their source spelling.
#![allow(non_snake_case)]

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// A record larger than this is corrupt, not data.
pub const MAX_RECORD_BYTES: u32 = 1 << 30;

/// The suffix of a file being written aside before its rename; one left
/// behind is a creation or compaction that never finished.
pub const STAGING_SUFFIX: &str = ".compact";

/// `payload` framed as one record.
pub fn Frame(payload: &[u8]) -> Vec<u8> {
    let mut record = Vec::with_capacity(payload.len() + 8);
    record.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    record.extend_from_slice(&crc32fast::hash(payload).to_le_bytes());
    record.extend_from_slice(payload);
    record
}

/// Where `path` is written aside before its rename.
pub fn StagingPath(path: &Path) -> PathBuf {
    let mut name = path.file_name().map(|name| name.to_os_string()).unwrap_or_default();
    name.push(STAGING_SUFFIX);
    path.with_file_name(name)
}

/// Write `magic` and `payloads` (framed) to `path`'s staging file, sync it
/// and rename it over `path`. Returns the file's length.
fn WriteAside(path: &Path, magic: &[u8], payloads: &[&[u8]]) -> io::Result<u64> {
    let mut bytes = magic.to_vec();
    for payload in payloads {
        bytes.extend_from_slice(&Frame(payload));
    }
    let staging = StagingPath(path);
    let written = (|| -> io::Result<()> {
        let mut file = File::create(&staging)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        Ok(())
    })();
    if let Err(error) = written {
        let _ = fs::remove_file(&staging);
        return Err(error);
    }
    Ok(bytes.len() as u64)
}

/// One log file open for appending.
pub struct AppendLog {
    path: PathBuf,
    /// None only after a failed compaction could not reopen the file.
    file: Option<File>,
    /// Its length: where the next record goes.
    length: u64,
    /// Its length right after its last snapshot (or creation).
    snapshot_length: u64,
}

impl AppendLog {
    fn OpenForAppend(path: &Path) -> io::Result<File> {
        OpenOptions::new().read(true).write(true).open(path)
    }

    /// Create the log `path` holding `magic` and `payloads`, atomically:
    /// written aside, synced, then renamed into place. `payloads` are its
    /// snapshot.
    pub fn Create(path: &Path, magic: &[u8], payloads: &[&[u8]]) -> io::Result<Self> {
        let length = WriteAside(path, magic, payloads)?;
        if let Err(error) = fs::rename(StagingPath(path), path) {
            let _ = fs::remove_file(StagingPath(path));
            return Err(error);
        }
        Ok(Self {
            path: path.to_owned(),
            file: Some(Self::OpenForAppend(path)?),
            length,
            snapshot_length: length,
        })
    }

    /// Open the existing log `path`, whose file must start with `magic`.
    /// `read` sees each whole, checksummed record payload in order and
    /// returns whether it accepts it; reading stops at the first torn,
    /// corrupt or rejected record, and everything from there is cut off.
    /// The first `snapshot_records` accepted records are the log's
    /// snapshot. Returns the log and the number of bytes cut off.
    pub fn Open(
        path: &Path,
        magic: &[u8],
        snapshot_records: usize,
        mut read: impl FnMut(&[u8]) -> bool,
    ) -> io::Result<(Self, u64)> {
        let mut file = Self::OpenForAppend(path)?;
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes)?;
        if bytes.len() < magic.len() || &bytes[..magic.len()] != magic {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "unexpected log file magic"));
        }
        let mut offset = magic.len();
        let mut snapshot_length = offset as u64;
        let mut accepted = 0usize;
        while bytes.len() - offset >= 8 {
            let length = u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap());
            let checksum = u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap());
            if length > MAX_RECORD_BYTES || bytes.len() - offset - 8 < length as usize {
                break;
            }
            let payload = &bytes[offset + 8..offset + 8 + length as usize];
            if crc32fast::hash(payload) != checksum || !read(payload) {
                break;
            }
            offset += 8 + length as usize;
            accepted += 1;
            if accepted <= snapshot_records {
                snapshot_length = offset as u64;
            }
        }
        let cut = (bytes.len() - offset) as u64;
        if cut > 0 {
            file.set_len(offset as u64)?;
        }
        Ok((
            Self {
                path: path.to_owned(),
                file: Some(file),
                length: offset as u64,
                snapshot_length,
            },
            cut,
        ))
    }

    pub fn Path(&self) -> &Path {
        &self.path
    }

    /// The log's length in bytes.
    pub fn Length(&self) -> u64 {
        self.length
    }

    /// Close the log, returning its path.
    pub fn IntoPath(self) -> PathBuf {
        self.path
    }

    /// Append `payload` as one record. With `sync` the record reaches the
    /// disk before this returns (leveldb WriteOptions::sync); otherwise it
    /// is handed to the operating system.
    pub fn Append(&mut self, payload: &[u8], sync: bool) -> io::Result<()> {
        let length = self.length;
        let Some(file) = self.file.as_mut() else {
            return Err(io::Error::other("log file is closed"));
        };
        let record = Frame(payload);
        let written = (|| -> io::Result<()> {
            file.seek(SeekFrom::Start(length))?;
            file.write_all(&record)?;
            if sync {
                file.sync_data()?;
            }
            Ok(())
        })();
        match written {
            Ok(()) => {
                self.length += record.len() as u64;
                Ok(())
            }
            Err(error) => {
                // Cut a partial record off so the next append follows the
                // last whole one.
                let _ = file.set_len(length);
                Err(error)
            }
        }
    }

    /// Whether the log is at least `min_bytes` long and has at least
    /// doubled since its last snapshot.
    pub fn NeedsCompaction(&self, min_bytes: u64) -> bool {
        self.length >= min_bytes && self.length >= self.snapshot_length * 2
    }

    /// Replace the log with `magic` and `payloads` (its live state):
    /// written aside, synced, then renamed over the log. On failure the
    /// log keeps its old contents.
    pub fn Compact(&mut self, magic: &[u8], payloads: &[&[u8]]) -> io::Result<()> {
        let length = WriteAside(&self.path, magic, payloads)?;
        // Windows renames over a file only once no handle holds it.
        self.file = None;
        let renamed = fs::rename(StagingPath(&self.path), &self.path);
        if renamed.is_err() {
            let _ = fs::remove_file(StagingPath(&self.path));
        }
        self.file = Some(Self::OpenForAppend(&self.path)?);
        renamed?;
        self.length = length;
        self.snapshot_length = length;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appends_reopens_and_cuts_torn_tail() {
        let directory = std::env::temp_dir().join(format!("record_log_test_{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("log");
        let mut log = AppendLog::Create(&path, b"MAGIC", &[b"a".as_slice()]).unwrap();
        log.Append(b"bb", false).unwrap();
        drop(log);
        // A torn record at the end.
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&[9, 0, 0, 0, 1]).unwrap();
        drop(file);
        let mut seen = Vec::new();
        let (mut log, cut) = AppendLog::Open(&path, b"MAGIC", 1, |payload| {
            seen.push(payload.to_vec());
            true
        })
        .unwrap();
        assert_eq!(seen, vec![b"a".to_vec(), b"bb".to_vec()]);
        assert_eq!(cut, 5);
        log.Compact(b"MAGIC", &[b"c".as_slice()]).unwrap();
        drop(log);
        let mut seen = Vec::new();
        AppendLog::Open(&path, b"MAGIC", 1, |payload| {
            seen.push(payload.to_vec());
            true
        })
        .unwrap();
        assert_eq!(seen, vec![b"c".to_vec()]);
        let _ = fs::remove_dir_all(&directory);
    }
}

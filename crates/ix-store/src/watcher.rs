use ix_core::NoteFormat;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileStamp {
    pub modified: Option<SystemTime>,
    pub len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WatchEvent {
    Created(PathBuf),
    Modified(PathBuf),
    Removed(PathBuf),
}

/// Lightweight zero-dependency flat-directory watcher comparing `(mtime, size)` fingerprints.
#[derive(Debug, Clone)]
pub struct DirWatcher {
    root: PathBuf,
    snapshot: BTreeMap<PathBuf, FileStamp>,
}

impl DirWatcher {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        let root = root.into();
        let snapshot = take_snapshot(&root);
        Self { root, snapshot }
    }

    /// Refreshes internal stamp for `path` after Ix itself writes a file so it won't self-trigger.
    pub fn record_self_write(&mut self, path: &Path) {
        if let Some(stamp) = read_stamp(path) {
            self.snapshot.insert(path.to_path_buf(), stamp);
        }
    }

    pub fn record_self_remove(&mut self, path: &Path) {
        self.snapshot.remove(path);
    }

    pub fn poll(&mut self) -> Vec<WatchEvent> {
        let next = take_snapshot(&self.root);
        let mut events = Vec::new();

        for (path, stamp) in &next {
            match self.snapshot.get(path) {
                None => events.push(WatchEvent::Created(path.clone())),
                Some(old) if old != stamp => events.push(WatchEvent::Modified(path.clone())),
                _ => {}
            }
        }
        for path in self.snapshot.keys() {
            if !next.contains_key(path) {
                events.push(WatchEvent::Removed(path.clone()));
            }
        }

        self.snapshot = next;
        events
    }
}

fn take_snapshot(root: &Path) -> BTreeMap<PathBuf, FileStamp> {
    let mut map = BTreeMap::new();
    let Ok(entries) = fs::read_dir(root) else {
        return map;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if name.starts_with('.') || name.ends_with(".ix.tmp") {
            continue;
        }
        if NoteFormat::from_path(&path).is_none() {
            continue;
        }
        if let Some(stamp) = read_stamp(&path) {
            map.insert(path, stamp);
        }
    }
    map
}

fn read_stamp(path: &Path) -> Option<FileStamp> {
    let meta = fs::metadata(path).ok()?;
    Some(FileStamp {
        modified: meta.modified().ok(),
        len: meta.len(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn detects_external_create_modify_and_remove() {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ix-watch-test-{nanos}"));
        fs::create_dir_all(&dir).unwrap();

        let mut watcher = DirWatcher::new(&dir);
        let note_path = dir.join("hello.md");

        fs::write(&note_path, "first").unwrap();
        assert_eq!(watcher.poll(), vec![WatchEvent::Created(note_path.clone())]);

        // Self-write suppression
        fs::write(&note_path, "second version").unwrap();
        watcher.record_self_write(&note_path);
        assert!(watcher.poll().is_empty());

        // External modify with different length triggers event immediately even on coarse mtime FS
        fs::write(&note_path, "third much longer version").unwrap();
        assert_eq!(
            watcher.poll(),
            vec![WatchEvent::Modified(note_path.clone())]
        );

        fs::remove_file(&note_path).unwrap();
        assert_eq!(watcher.poll(), vec![WatchEvent::Removed(note_path)]);

        let _ = fs::remove_dir_all(&dir);
    }
}

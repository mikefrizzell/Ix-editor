use crate::links::{extract_markdown_links, extract_org_links, rewrite_links_in_body};
use crate::markdown::{parse_markdown, serialize_markdown};
use crate::org::{parse_org, serialize_org};
use crate::slug::unique_note_path;
use ix_core::{
    Note, NoteFormat, NoteId, NoteMetadata, NoteState, NoteSummary, format_note_id, now_timestamp,
};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum StoreError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("metadata error: {0}")]
    Metadata(String),
    #[error("unsupported note format for path: {0}")]
    UnsupportedFormat(PathBuf),
    #[error("note not found: {0}")]
    NotFound(String),
}

pub type StoreResult<T> = Result<T, StoreError>;

/// Flat-directory storage for Markdown and Org notes.
#[derive(Debug, Clone)]
pub struct GardenStore {
    root: PathBuf,
}

impl GardenStore {
    pub fn open(root: impl Into<PathBuf>) -> StoreResult<Self> {
        let root = root.into();
        fs::create_dir_all(&root)?;
        Ok(Self { root })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Scans top-level `.md` and `.org` files (flat directory layout; skips dotfiles and subdirs).
    /// Returns `(summaries, warnings)` so one malformed note never prevents loading the garden.
    pub fn scan(&self) -> StoreResult<(Vec<NoteSummary>, Vec<String>)> {
        let mut summaries = Vec::new();
        let mut warnings = Vec::new();

        for entry in fs::read_dir(&self.root)? {
            let entry = entry?;
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with('.'))
            {
                continue;
            }
            let Some(format) = NoteFormat::from_path(&path) else {
                continue;
            };
            match self.load_path(&path) {
                Ok(note) => {
                    let inline_links = match format {
                        NoteFormat::Markdown => extract_markdown_links(&note.body),
                        NoteFormat::Org => extract_org_links(&note.body),
                    };
                    summaries.push(NoteSummary {
                        path,
                        format,
                        metadata: note.metadata,
                        inline_links,
                        body_lower: note.body.to_ascii_lowercase(),
                    });
                }
                Err(err) => {
                    warnings.push(format!("{}: {err}", path.display()));
                }
            }
        }

        summaries.sort_by(|a, b| a.metadata.name.cmp(&b.metadata.name));
        Ok((summaries, warnings))
    }

    pub fn load_path(&self, path: &Path) -> StoreResult<Note> {
        let format = NoteFormat::from_path(path)
            .ok_or_else(|| StoreError::UnsupportedFormat(path.to_path_buf()))?;
        let content = fs::read_to_string(path)?;
        match format {
            NoteFormat::Markdown => parse_markdown(&content, Some(path)),
            NoteFormat::Org => parse_org(&content, Some(path)),
        }
    }

    /// Creates a new note file with a clean slug filename and stable timestamp ID.
    pub fn create(&self, name: &str, format: NoteFormat, state: NoteState) -> StoreResult<Note> {
        let ts = now_timestamp();
        let id = self.unique_id(format_note_id(ts))?;
        let path = unique_note_path(&self.root, name, format, None);
        let metadata = NoteMetadata::new(id, name.trim(), ts, state);
        let body = match format {
            NoteFormat::Markdown => format!("\n# {}\n\n", metadata.name),
            NoteFormat::Org => format!("\n* {}\n\n", metadata.name),
        };
        let note = Note {
            path: Some(path),
            format,
            metadata,
            body,
        };
        self.save(&note)?;
        Ok(note)
    }

    /// Atomically writes a note using a sibling temp file followed by rename.
    pub fn save(&self, note: &Note) -> StoreResult<PathBuf> {
        let target = match &note.path {
            Some(p) => p.clone(),
            None => unique_note_path(&self.root, &note.metadata.name, note.format, None),
        };

        let serialized = match note.format {
            NoteFormat::Markdown => serialize_markdown(&note.metadata, &note.body)?,
            NoteFormat::Org => serialize_org(&note.metadata, &note.body)?,
        };

        let parent = target.parent().unwrap_or(&self.root);
        let file_name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("note");
        let tmp_path = parent.join(format!(".{file_name}.ix.tmp"));

        {
            let mut file = fs::File::create(&tmp_path)?;
            file.write_all(serialized.as_bytes())?;
            file.sync_all()?;
        }
        fs::rename(&tmp_path, &target)?;
        Ok(target)
    }

    /// Renames a note's title and clean-slug filename while keeping its immutable `id`.
    pub fn rename(&self, note: &mut Note, new_name: &str) -> StoreResult<PathBuf> {
        let old_path = note.path.clone();
        let new_path = unique_note_path(&self.root, new_name, note.format, old_path.as_deref());
        note.metadata.name = new_name.trim().to_string();
        note.metadata.updated = Some(now_timestamp());
        note.path = Some(new_path.clone());

        self.save(note)?;
        if let Some(old) = old_path
            && old != new_path
            && old.exists()
        {
            fs::remove_file(old)?;
        }
        Ok(new_path)
    }

    /// Renames a note's title and clean-slug filename while keeping its immutable `id`,
    /// and rewrites matching title/file links in other notes inside the flat directory.
    /// Returns `(new_path, rewritten_note_paths)`.
    pub fn rename_and_rewrite(
        &self,
        note: &mut Note,
        new_name: &str,
    ) -> StoreResult<(PathBuf, Vec<PathBuf>)> {
        let old_title = note.metadata.name.clone();
        let old_stem = note
            .path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        let new_path = self.rename(note, new_name)?;
        let new_stem = new_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        let mut updated_paths = Vec::new();
        if !old_title.eq_ignore_ascii_case(&note.metadata.name)
            || !old_stem.eq_ignore_ascii_case(&new_stem)
        {
            let (summaries, _) = self.scan()?;
            for summary in summaries {
                if summary.path == new_path || summary.metadata.id == note.metadata.id {
                    continue;
                }
                let Ok(mut other) = self.load_path(&summary.path) else {
                    continue;
                };
                let (new_body, count) = rewrite_links_in_body(
                    &other.body,
                    &old_title,
                    &old_stem,
                    &note.metadata.name,
                    &new_stem,
                );
                if count > 0 {
                    other.body = new_body;
                    self.save(&other)?;
                    updated_paths.push(summary.path);
                }
            }
        }

        Ok((new_path, updated_paths))
    }

    fn unique_id(&self, base: NoteId) -> StoreResult<NoteId> {
        let (existing, _) = self.scan()?;
        if !existing.iter().any(|s| s.metadata.id == base) {
            return Ok(base);
        }
        let mut n = 2usize;
        loop {
            let candidate = NoteId(format!("{}-{n}", base.as_str()));
            if !existing.iter().any(|s| s.metadata.id == candidate) {
                return Ok(candidate);
            }
            n += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn temp_garden(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ix-store-test-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn creates_clean_slugs_with_collision_suffix_and_scans() {
        let dir = temp_garden("slugs");
        let store = GardenStore::open(&dir).unwrap();

        let n1 = store
            .create("Spice Ecology", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        let n2 = store
            .create("Spice Ecology", NoteFormat::Markdown, NoteState::Sandworm)
            .unwrap();
        let n3 = store
            .create("Org Checklist", NoteFormat::Org, NoteState::Maker)
            .unwrap();

        assert_eq!(
            n1.path.as_ref().unwrap().file_name().unwrap(),
            "spice-ecology.md"
        );
        assert_eq!(
            n2.path.as_ref().unwrap().file_name().unwrap(),
            "spice-ecology-2.md"
        );
        assert_eq!(
            n3.path.as_ref().unwrap().file_name().unwrap(),
            "org-checklist.org"
        );

        let (summaries, warnings) = store.scan().unwrap();
        assert!(warnings.is_empty());
        assert_eq!(summaries.len(), 3);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_updates_slug_and_preserves_id() {
        let dir = temp_garden("rename");
        let store = GardenStore::open(&dir).unwrap();

        let mut note = store
            .create("Initial Title", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        let original_id = note.metadata.id.clone();
        let old_path = note.path.clone().unwrap();

        let new_path = store.rename(&mut note, "Refined Concept").unwrap();
        assert_eq!(note.metadata.id, original_id);
        assert_eq!(new_path.file_name().unwrap(), "refined-concept.md");
        assert!(!old_path.exists());
        assert!(new_path.exists());

        let reloaded = store.load_path(&new_path).unwrap();
        assert_eq!(reloaded.metadata.id, original_id);
        assert_eq!(reloaded.metadata.name, "Refined Concept");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn rename_and_rewrite_updates_incoming_links() {
        let dir = temp_garden("rewrite");
        let store = GardenStore::open(&dir).unwrap();

        let mut target = store
            .create("Old Name", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        let mut referrer = store
            .create("Referrer", NoteFormat::Markdown, NoteState::Sandworm)
            .unwrap();
        referrer.body = "Links to [[Old Name]] and [[old-name|here]].\n".into();
        store.save(&referrer).unwrap();

        let (_new_path, rewritten) = store.rename_and_rewrite(&mut target, "New Name").unwrap();
        assert_eq!(rewritten.len(), 1);

        let ref_reloaded = store.load_path(referrer.path.as_ref().unwrap()).unwrap();
        assert_eq!(
            ref_reloaded.body,
            "Links to [[New Name]] and [[new-name|here]].\n"
        );

        let _ = fs::remove_dir_all(&dir);
    }
}

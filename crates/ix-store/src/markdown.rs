use crate::store::{StoreError, StoreResult};
use ix_core::model::{NoteFormat, NoteId, NoteMetadata, NoteState, parse_flexible_timestamp};
use ix_core::{Note, format_note_id, now_timestamp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
struct RawFrontmatter {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    updated: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    projects: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    related: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    state: Option<String>,
    #[serde(default, flatten)]
    extra: BTreeMap<String, serde_json::Value>,
}

/// Splits optional leading YAML frontmatter (`--- ... ---`) from the Markdown body.
pub fn split_frontmatter(content: &str) -> (Option<&str>, &str) {
    let trimmed = content.strip_prefix('\u{feff}').unwrap_or(content);
    let Some(after_open) = trimmed
        .strip_prefix("---\n")
        .or_else(|| trimmed.strip_prefix("---\r\n"))
    else {
        return (None, content);
    };

    let mut pos = 0usize;
    for line in after_open.split_inclusive('\n') {
        let stripped = line.trim_end_matches(['\r', '\n']);
        if stripped == "---" {
            let yaml = &after_open[..pos];
            let body = &after_open[pos + line.len()..];
            return (Some(yaml), body);
        }
        pos += line.len();
    }

    // No closing delimiter found; keep entire file as body to avoid losing data.
    (None, content)
}

pub fn parse_markdown(content: &str, path: Option<&Path>) -> StoreResult<Note> {
    let (yaml_opt, body) = split_frontmatter(content);
    let fallback_name = path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled")
        .replace(['-', '_'], " ");

    let metadata = match yaml_opt {
        Some(yaml) if !yaml.trim().is_empty() => {
            let raw: RawFrontmatter = serde_saphyr::from_str(yaml)
                .map_err(|e| StoreError::Metadata(format!("invalid YAML frontmatter: {e}")))?;
            let date = raw
                .date
                .as_deref()
                .and_then(parse_flexible_timestamp)
                .unwrap_or_else(now_timestamp);
            let updated = raw.updated.as_deref().and_then(parse_flexible_timestamp);
            let id = raw.id.map(NoteId).unwrap_or_else(|| format_note_id(date));
            let name = raw.name.or(raw.title).unwrap_or(fallback_name);
            let state = raw
                .state
                .as_deref()
                .and_then(|s| s.parse::<NoteState>().ok())
                .unwrap_or_default();

            NoteMetadata {
                id,
                name,
                date,
                updated,
                projects: raw.projects,
                tags: raw.tags,
                related: raw.related.into_iter().map(NoteId).collect(),
                state,
                extra: raw.extra,
            }
        }
        _ => {
            let ts = now_timestamp();
            NoteMetadata::new(format_note_id(ts), fallback_name, ts, NoteState::Sandtrout)
        }
    };

    Ok(Note {
        path: path.map(Path::to_path_buf),
        format: NoteFormat::Markdown,
        metadata,
        body: body.to_string(),
    })
}

pub fn serialize_markdown(metadata: &NoteMetadata, body: &str) -> StoreResult<String> {
    let raw = RawFrontmatter {
        id: Some(metadata.id.0.clone()),
        name: Some(metadata.name.clone()),
        title: None,
        date: Some(metadata.date.to_string()),
        updated: metadata.updated.map(|t| t.to_string()),
        projects: metadata.projects.clone(),
        tags: metadata.tags.clone(),
        related: metadata.related.iter().map(|id| id.0.clone()).collect(),
        state: Some(metadata.state.label().to_string()),
        extra: metadata.extra.clone(),
    };

    let yaml = serde_saphyr::to_string(&raw)
        .map_err(|e| StoreError::Metadata(format!("failed to serialize YAML frontmatter: {e}")))?;

    let mut out = String::with_capacity(yaml.len() + body.len() + 16);
    out.push_str("---\n");
    out.push_str(&yaml);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str("---\n");
    out.push_str(body);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_round_trip_preserves_metadata_and_extra_fields() {
        let src = "\
---
id: 20261221T215532
name: Hydraulic Despotism
date: 2026-12-21T21:55:32Z
projects:
  - ix
tags:
  - pkm
  - dune
related:
  - 20261220T183000
state: sandworm
custom_key: keep-me
---
Body with [[20261220T183000|link]].
";
        let note = parse_markdown(src, None).unwrap();
        assert_eq!(note.metadata.name, "Hydraulic Despotism");
        assert_eq!(note.metadata.state, NoteState::Sandworm);
        assert_eq!(note.metadata.tags, vec!["pkm", "dune"]);
        assert_eq!(note.metadata.projects, vec!["ix"]);
        assert!(note.metadata.extra.contains_key("custom_key"));

        let written = serialize_markdown(&note.metadata, &note.body).unwrap();
        let reparsed = parse_markdown(&written, None).unwrap();
        assert_eq!(reparsed.metadata, note.metadata);
        assert_eq!(reparsed.body, note.body);
    }

    #[test]
    fn markdown_without_frontmatter_keeps_body() {
        let src = "# Just a heading\n\nNo frontmatter here.\n";
        let note = parse_markdown(src, Some(Path::new("my-note.md"))).unwrap();
        assert_eq!(note.metadata.name, "my note");
        assert_eq!(note.body, src);
    }
}

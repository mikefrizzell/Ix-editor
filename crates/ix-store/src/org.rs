use crate::store::StoreResult;
use ix_core::model::{NoteFormat, NoteId, NoteMetadata, NoteState, parse_flexible_timestamp};
use ix_core::{Note, format_note_id, now_timestamp};
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;

/// Parses an Org-mode note's `:PROPERTIES:` drawer and top-level `#+keyword:` header lines.
///
/// v1 intentionally focuses on basic metadata, headings, checkboxes, and links,
/// preserving unrecognized properties and keywords across round-trip saves.
pub fn parse_org(content: &str, path: Option<&Path>) -> StoreResult<Note> {
    let fallback_name = path
        .and_then(|p| p.file_stem())
        .and_then(|s| s.to_str())
        .unwrap_or("Untitled")
        .replace(['-', '_'], " ");

    let mut lines = content.split_inclusive('\n').peekable();
    let mut id: Option<String> = None;
    let mut name: Option<String> = None;
    let mut date = None;
    let mut updated = None;
    let mut projects = Vec::new();
    let mut tags = Vec::new();
    let mut related = Vec::new();
    let mut state = NoteState::Sandtrout;
    let mut extra_props: BTreeMap<String, String> = BTreeMap::new();
    let mut extra_keywords: BTreeMap<String, String> = BTreeMap::new();
    let mut body_start = 0usize;

    // Optional leading :PROPERTIES: ... :END: drawer
    if let Some(first) = lines.peek().copied()
        && first.trim().eq_ignore_ascii_case(":PROPERTIES:")
    {
        body_start += first.len();
        lines.next();
        let mut closed = false;
        for line in lines.by_ref() {
            body_start += line.len();
            let trimmed = line.trim();
            if trimmed.eq_ignore_ascii_case(":END:") {
                closed = true;
                break;
            }
            if let Some((key, val)) = parse_property_line(trimmed) {
                match key.to_ascii_uppercase().as_str() {
                    "ID" => id = Some(val.to_string()),
                    "STATE" => {
                        if let Ok(parsed) = val.parse::<NoteState>() {
                            state = parsed;
                        }
                    }
                    "PROJECTS" => projects = split_space_or_comma(val),
                    "RELATED" => {
                        related = split_space_or_comma(val).into_iter().map(NoteId).collect()
                    }
                    "UPDATED" => updated = parse_flexible_timestamp(val),
                    _ => {
                        extra_props.insert(key.to_string(), val.to_string());
                    }
                }
            }
        }
        if !closed {
            body_start = 0;
        }
    }

    // Top-level #+keyword: value lines
    while let Some(line) = lines.peek().copied() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            // Keep blank line right after metadata with header consumption only if followed by more keywords?
            // Consume a single blank line only as part of header separation later.
            break;
        }
        if let Some(rest) = trimmed.strip_prefix("#+")
            && let Some((key, val)) = rest.split_once(':')
        {
            let key_clean = key.trim();
            let val_clean = val.trim();
            match key_clean.to_ascii_lowercase().as_str() {
                "title" => name = Some(val_clean.to_string()),
                "date" => date = parse_flexible_timestamp(val_clean),
                "filetags" => tags = parse_org_filetags(val_clean),
                "identifier" => {
                    if id.is_none() {
                        id = Some(val_clean.to_string());
                    }
                }
                _ => {
                    extra_keywords.insert(key_clean.to_string(), val_clean.to_string());
                }
            }
            body_start += line.len();
            lines.next();
        } else {
            break;
        }
    }

    let date = date.unwrap_or_else(now_timestamp);
    let mut extra = BTreeMap::new();
    if !extra_props.is_empty() {
        extra.insert(
            "_org_props".to_string(),
            Value::Object(
                extra_props
                    .into_iter()
                    .map(|(k, v)| (k, Value::String(v)))
                    .collect(),
            ),
        );
    }
    if !extra_keywords.is_empty() {
        extra.insert(
            "_org_keywords".to_string(),
            Value::Object(
                extra_keywords
                    .into_iter()
                    .map(|(k, v)| (k, Value::String(v)))
                    .collect(),
            ),
        );
    }

    let metadata = NoteMetadata {
        id: id.map(NoteId).unwrap_or_else(|| format_note_id(date)),
        name: name.unwrap_or(fallback_name),
        date,
        updated,
        projects,
        tags,
        related,
        state,
        extra,
    };

    Ok(Note {
        path: path.map(Path::to_path_buf),
        format: NoteFormat::Org,
        metadata,
        body: content[body_start..].to_string(),
    })
}

pub fn serialize_org(metadata: &NoteMetadata, body: &str) -> StoreResult<String> {
    let mut out = String::new();
    out.push_str(":PROPERTIES:\n");
    out.push_str(&format!(":ID:       {}\n", metadata.id));
    out.push_str(&format!(":STATE:    {}\n", metadata.state.label()));
    if !metadata.projects.is_empty() {
        out.push_str(&format!(":PROJECTS: {}\n", metadata.projects.join(" ")));
    }
    if !metadata.related.is_empty() {
        let rel = metadata
            .related
            .iter()
            .map(NoteId::as_str)
            .collect::<Vec<_>>()
            .join(" ");
        out.push_str(&format!(":RELATED:  {rel}\n"));
    }
    if let Some(updated) = metadata.updated {
        out.push_str(&format!(":UPDATED:  {updated}\n"));
    }
    if let Some(Value::Object(props)) = metadata.extra.get("_org_props") {
        for (k, v) in props {
            if let Some(s) = v.as_str() {
                out.push_str(&format!(":{k}: {s}\n"));
            }
        }
    }
    out.push_str(":END:\n");

    out.push_str(&format!("#+title: {}\n", metadata.name));
    out.push_str(&format!("#+date: {}\n", metadata.formatted_org_date()));
    if !metadata.tags.is_empty() {
        out.push_str(&format!("#+filetags: :{}:", metadata.tags.join(":")));
        out.push('\n');
    }
    if let Some(Value::Object(kws)) = metadata.extra.get("_org_keywords") {
        for (k, v) in kws {
            if let Some(s) = v.as_str() {
                out.push_str(&format!("#+{k}: {s}\n"));
            }
        }
    }

    out.push_str(body);
    Ok(out)
}

fn parse_property_line(trimmed: &str) -> Option<(&str, &str)> {
    let rest = trimmed.strip_prefix(':')?;
    let (key, val) = rest.split_once(':')?;
    let key = key.trim();
    if key.is_empty() {
        return None;
    }
    Some((key, val.trim()))
}

fn split_space_or_comma(val: &str) -> Vec<String> {
    val.split(|c: char| c.is_whitespace() || c == ',')
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

fn parse_org_filetags(val: &str) -> Vec<String> {
    val.split(':')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(ToString::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn org_round_trip_preserves_drawer_keywords_and_body() {
        let src = "\
:PROPERTIES:
:ID:       20261221T215532
:STATE:    sandworm
:PROJECTS: ix dune
:RELATED:  20261220T183000
:CUSTOM:   preserve-me
:END:
#+title: Dune Notes
#+date: [2026-12-21 Mon 21:55]
#+filetags: :pkm:rust:
#+author: Paul

* Heading
- [ ] Write parser
- [X] Add [[id:20261220T183000][link]]
";
        let note = parse_org(src, None).unwrap();
        assert_eq!(note.metadata.name, "Dune Notes");
        assert_eq!(note.metadata.state, NoteState::Sandworm);
        assert_eq!(note.metadata.projects, vec!["ix", "dune"]);
        assert_eq!(note.metadata.tags, vec!["pkm", "rust"]);
        assert_eq!(
            note.metadata.related,
            vec![NoteId("20261220T183000".into())]
        );

        let serialized = serialize_org(&note.metadata, &note.body).unwrap();
        let reparsed = parse_org(&serialized, None).unwrap();
        assert_eq!(reparsed.metadata, note.metadata);
        assert_eq!(reparsed.body, note.body);
        assert!(serialized.contains(":CUSTOM: preserve-me"));
        assert!(serialized.contains("#+author: Paul"));
    }
}

use ix_core::{LinkRef, LinkTarget, NoteId};

/// Extracts inline wiki-links (`[[target]]`, `[[target|display]]`) from Markdown body text.
pub fn extract_markdown_links(body: &str) -> Vec<LinkRef> {
    let mut links = Vec::new();
    let mut rest = body;

    while let Some(open) = rest.find("[[") {
        let after_open = &rest[open + 2..];
        let Some(close) = after_open.find("]]") else {
            break;
        };
        let inner = &after_open[..close];
        if !inner.contains('\n') && !inner.trim().is_empty() {
            let (raw_target, display) = match inner.split_once('|') {
                Some((t, d)) => (t.trim(), Some(d.trim().to_string())),
                None => (inner.trim(), None),
            };
            links.push(LinkRef {
                target: parse_raw_target(raw_target),
                display,
                is_explicit_related: false,
            });
        }
        rest = &after_open[close + 2..];
    }

    links
}

/// Extracts Org-mode links (`[[id:...][desc]]`, `[[file:...][desc]]`, `[[target]]`).
pub fn extract_org_links(body: &str) -> Vec<LinkRef> {
    let mut links = Vec::new();
    let mut rest = body;

    while let Some(open) = rest.find("[[") {
        let after_open = &rest[open + 2..];
        let Some(close) = after_open.find("]]") else {
            break;
        };
        let inner = &after_open[..close];
        if !inner.contains('\n') && !inner.trim().is_empty() {
            let (raw_target, display) = match inner.split_once("][") {
                Some((t, d)) => (t.trim(), Some(d.trim().to_string())),
                None => match inner.split_once('|') {
                    Some((t, d)) => (t.trim(), Some(d.trim().to_string())),
                    None => (inner.trim(), None),
                },
            };
            links.push(LinkRef {
                target: parse_raw_target(raw_target),
                display,
                is_explicit_related: false,
            });
        }
        rest = &after_open[close + 2..];
    }

    links
}

/// Returns the link target if `char_col` sits inside a `[[...]]` link on `line`.
pub fn link_at_char_col(line: &str, char_col: usize) -> Option<LinkTarget> {
    let mut offset_bytes = 0usize;
    let mut offset_chars = 0usize;
    let mut rest = line;

    while let Some(open) = rest.find("[[") {
        let after_open = &rest[open + 2..];
        let close = after_open.find("]]")?;
        let start_byte = offset_bytes + open;
        let end_byte = start_byte + 2 + close + 2;
        let start_chars = offset_chars + line[offset_bytes..start_byte].chars().count();
        let end_chars = start_chars + line[start_byte..end_byte].chars().count();

        if char_col >= start_chars && char_col < end_chars {
            let inner = &after_open[..close];
            let raw_target = inner
                .split_once("][")
                .or_else(|| inner.split_once('|'))
                .map_or(inner.trim(), |(t, _)| t.trim());
            if !raw_target.is_empty() {
                return Some(parse_raw_target(raw_target));
            }
        }

        offset_bytes = end_byte;
        offset_chars = end_chars;
        rest = &line[offset_bytes..];
    }

    None
}

fn parse_raw_target(raw: &str) -> LinkTarget {
    if let Some(id) = raw.strip_prefix("id:") {
        LinkTarget::Id(NoteId(id.trim().to_string()))
    } else if let Some(file) = raw.strip_prefix("file:") {
        let stem = std::path::Path::new(file.trim())
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(file.trim());
        LinkTarget::Title(stem.to_string())
    } else {
        LinkTarget::Title(raw.to_string())
    }
}

/// Rewrites inline `[[...]]` links referencing `old_title` or `old_stem` to `new_title` / `new_stem`.
/// Leaves `[[id:...]]` links untouched because note IDs are immutable across renames.
/// Returns `(rewritten_body, replacements_count)`.
pub fn rewrite_links_in_body(
    body: &str,
    old_title: &str,
    old_stem: &str,
    new_title: &str,
    new_stem: &str,
) -> (String, usize) {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    let mut count = 0usize;

    while let Some(open) = rest.find("[[") {
        out.push_str(&rest[..open]);
        let after_open = &rest[open + 2..];
        let Some(close) = after_open.find("]]") else {
            out.push_str(&rest[open..]);
            return (out, count);
        };
        let inner = &after_open[..close];
        if inner.contains('\n') || inner.trim().is_empty() {
            out.push_str("[[");
            out.push_str(inner);
            out.push_str("]]");
            rest = &after_open[close + 2..];
            continue;
        }

        let (raw_target, sep, display) = if let Some((t, d)) = inner.split_once("][") {
            (t, "][", Some(d))
        } else if let Some((t, d)) = inner.split_once('|') {
            (t, "|", Some(d))
        } else {
            (inner, "", None)
        };

        let target_trimmed = raw_target.trim();
        let replacement = if let Some(file_part) = target_trimmed.strip_prefix("file:") {
            let path = std::path::Path::new(file_part.trim());
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(file_part.trim());
            if stem.eq_ignore_ascii_case(old_stem) {
                let ext = path.extension().and_then(|e| e.to_str());
                let new_file = match ext {
                    Some(e) => format!("file:{new_stem}.{e}"),
                    None => format!("file:{new_stem}"),
                };
                Some(new_file)
            } else {
                None
            }
        } else if target_trimmed.starts_with("id:") {
            None
        } else if target_trimmed.eq_ignore_ascii_case(old_title) {
            Some(new_title.to_string())
        } else if target_trimmed.eq_ignore_ascii_case(old_stem) {
            Some(new_stem.to_string())
        } else {
            None
        };

        out.push_str("[[");
        if let Some(new_target) = replacement {
            out.push_str(&new_target);
            if let Some(d) = display {
                out.push_str(sep);
                out.push_str(d);
            }
            count += 1;
        } else {
            out.push_str(inner);
        }
        out.push_str("]]");
        rest = &after_open[close + 2..];
    }

    out.push_str(rest);
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rewrites_title_and_file_links_but_preserves_id_links() {
        let body = "See [[Old Title]], [[Old Title|alias]], [[id:123][Keep]], and [[file:old-title.org][Doc]].";
        let (rewritten, count) =
            rewrite_links_in_body(body, "Old Title", "old-title", "New Title", "new-title");
        assert_eq!(count, 3);
        assert_eq!(
            rewritten,
            "See [[New Title]], [[New Title|alias]], [[id:123][Keep]], and [[file:new-title.org][Doc]]."
        );
    }

    #[test]
    fn extracts_markdown_and_org_links() {
        let md = "See [[Arrakis]] and [[20261221T000000|Spice]].";
        let md_links = extract_markdown_links(md);
        assert_eq!(md_links.len(), 2);
        assert_eq!(md_links[0].target, LinkTarget::Title("Arrakis".into()));
        assert_eq!(md_links[1].display.as_deref(), Some("Spice"));

        let org = "Read [[id:20261221T000000][Spice]] and [[file:arrakis.org][Dune]].";
        let org_links = extract_org_links(org);
        assert_eq!(org_links.len(), 2);
        assert_eq!(
            org_links[0].target,
            LinkTarget::Id(NoteId("20261221T000000".into()))
        );
        assert_eq!(org_links[1].target, LinkTarget::Title("arrakis".into()));
    }

    #[test]
    fn detects_link_under_cursor() {
        let line = "Check [[id:42][Answer]] now";
        assert_eq!(
            link_at_char_col(line, 10),
            Some(LinkTarget::Id(NoteId("42".into())))
        );
        assert_eq!(link_at_char_col(line, 1), None);
    }
}

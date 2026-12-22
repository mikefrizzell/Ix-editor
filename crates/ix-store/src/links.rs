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

#[cfg(test)]
mod tests {
    use super::*;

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

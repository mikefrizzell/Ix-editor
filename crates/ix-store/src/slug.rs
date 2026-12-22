use ix_core::NoteFormat;
use std::path::{Path, PathBuf};

/// Produces a clean, lowercase, ASCII kebab-case slug suitable for flat-directory filenames.
pub fn slugify(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    let mut last_dash = true;

    for ch in title.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if ch.is_alphanumeric() {
            // Keep non-ASCII letters lowercase rather than dropping whole words.
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }

    while out.ends_with('-') {
        out.pop();
    }

    if out.is_empty() {
        "untitled".to_string()
    } else {
        out
    }
}

/// Returns a non-colliding clean-slug path in `root` (e.g. `my-note.md`, `my-note-2.md`).
pub fn unique_note_path(
    root: &Path,
    title: &str,
    format: NoteFormat,
    existing_path: Option<&Path>,
) -> PathBuf {
    let base = slugify(title);
    let ext = format.extension();

    let candidate = root.join(format!("{base}.{ext}"));
    if !candidate.exists() || existing_path == Some(candidate.as_path()) {
        return candidate;
    }

    let mut n = 2usize;
    loop {
        let next = root.join(format!("{base}-{n}.{ext}"));
        if !next.exists() || existing_path == Some(next.as_path()) {
            return next;
        }
        n += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugifies_titles_cleanly() {
        assert_eq!(slugify("Hello, World!"), "hello-world");
        assert_eq!(slugify("  Sandtrout -> Maker  "), "sandtrout-maker");
        assert_eq!(slugify("///"), "untitled");
        assert_eq!(slugify("Café Notes"), "café-notes");
    }
}

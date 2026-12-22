use ix_core::NoteFormat;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

pub struct Palette;

impl Palette {
    pub const SAND: Color = Color::Rgb(218, 185, 130); // Sandtrout
    pub const TERRACOTTA: Color = Color::Rgb(214, 122, 74); // Sandworm
    pub const SPICE_BLUE: Color = Color::Rgb(86, 178, 214); // Maker / links
    pub const MUTED: Color = Color::Rgb(130, 132, 145);
    pub const SELECTION_BG: Color = Color::Rgb(62, 72, 92);
    pub const CURSOR_BG: Color = Color::Rgb(218, 185, 130);
    pub const CURSOR_FG: Color = Color::Rgb(20, 22, 28);
    pub const BAR_BG: Color = Color::Rgb(30, 33, 42);
    pub const NORMAL_BG: Color = Color::Rgb(86, 178, 214);
    pub const INSERT_BG: Color = Color::Rgb(126, 198, 134);
    pub const SELECT_BG: Color = Color::Rgb(214, 122, 74);
    pub const HEADING: Color = Color::Rgb(236, 200, 132);
    pub const CHECKBOX: Color = Color::Rgb(136, 206, 162);
    pub const TAG: Color = Color::Rgb(186, 152, 222);
    pub const WARN: Color = Color::Rgb(229, 192, 123);
}

/// Applies lightweight syntax styling for Markdown or v1 Org-mode lines,
/// plus selection/cursor highlighting over `[sel_start, sel_end)` (in line-local char offsets).
pub fn style_line(
    line: &str,
    format: NoteFormat,
    sel_range: Option<(usize, usize)>,
    cursor_col_char: Option<usize>,
) -> Vec<Span<'static>> {
    let base_style = classify_line_style(line, format);
    let chars: Vec<(usize, char)> = line.char_indices().collect();
    let char_len = chars.len();

    // Compute byte-level syntax overrides for [[links]] and inline #tags.
    let mut styles = vec![base_style; char_len];
    apply_inline_link_styles(line, &chars, &mut styles);

    // Apply selection range highlight.
    if let Some((s, e)) = sel_range {
        let s = s.min(char_len);
        let e = e.min(char_len);
        for st in styles.iter_mut().take(e).skip(s) {
            *st = st.bg(Palette::SELECTION_BG);
        }
    }

    // Apply cursor highlight on its character (or append a trailing space cursor at EOL).
    let mut spans = Vec::new();
    let mut i = 0usize;
    while i < char_len {
        let mut st = styles[i];
        if cursor_col_char == Some(i) {
            st = st
                .bg(Palette::CURSOR_BG)
                .fg(Palette::CURSOR_FG)
                .add_modifier(Modifier::BOLD);
        }
        let start_byte = chars[i].0;
        let mut j = i + 1;
        if cursor_col_char != Some(i) {
            while j < char_len && cursor_col_char != Some(j) && styles[j] == st {
                j += 1;
            }
        }
        let end_byte = if j < char_len { chars[j].0 } else { line.len() };
        spans.push(Span::styled(line[start_byte..end_byte].to_string(), st));
        i = j;
    }

    if cursor_col_char == Some(char_len) {
        spans.push(Span::styled(
            " ",
            Style::default()
                .bg(Palette::CURSOR_BG)
                .fg(Palette::CURSOR_FG),
        ));
    }

    spans
}

fn classify_line_style(line: &str, format: NoteFormat) -> Style {
    let trimmed = line.trim_start();
    match format {
        NoteFormat::Markdown => {
            if trimmed.starts_with('#') {
                let is_heading = trimmed.bytes().take_while(|b| *b == b'#').count() <= 6
                    && trimmed.trim_start_matches('#').starts_with(' ');
                if is_heading {
                    return Style::default()
                        .fg(Palette::HEADING)
                        .add_modifier(Modifier::BOLD);
                }
            }
            if trimmed.starts_with("- [ ] ")
                || trimmed.starts_with("- [x] ")
                || trimmed.starts_with("- [X] ")
                || trimmed.starts_with("* [ ] ")
                || trimmed.starts_with("* [x] ")
            {
                return Style::default().fg(Palette::CHECKBOX);
            }
            if trimmed.starts_with('>') {
                return Style::default()
                    .fg(Palette::MUTED)
                    .add_modifier(Modifier::ITALIC);
            }
            Style::default()
        }
        NoteFormat::Org => {
            if trimmed.starts_with('*') && trimmed.trim_start_matches('*').starts_with(' ') {
                return Style::default()
                    .fg(Palette::HEADING)
                    .add_modifier(Modifier::BOLD);
            }
            if trimmed.starts_with("- [ ] ")
                || trimmed.starts_with("- [X] ")
                || trimmed.starts_with("- [x] ")
                || trimmed.starts_with("- [-] ")
            {
                return Style::default().fg(Palette::CHECKBOX);
            }
            if trimmed.starts_with("#+") || trimmed.starts_with(':') {
                return Style::default().fg(Palette::MUTED);
            }
            Style::default()
        }
    }
}

fn apply_inline_link_styles(line: &str, chars: &[(usize, char)], styles: &mut [Style]) {
    let byte_to_char = |byte_idx: usize| -> usize {
        chars
            .binary_search_by_key(&byte_idx, |(b, _)| *b)
            .unwrap_or_else(|i| i)
    };

    let mut pos = 0usize;
    while let Some(open_rel) = line[pos..].find("[[") {
        let open_byte = pos + open_rel;
        let after_open = open_byte + 2;
        let Some(close_rel) = line[after_open..].find("]]") else {
            break;
        };
        let end_byte = after_open + close_rel + 2;
        let start_c = byte_to_char(open_byte);
        let end_c = byte_to_char(end_byte).min(styles.len());
        for st in styles.iter_mut().take(end_c).skip(start_c) {
            *st = Style::default()
                .fg(Palette::SPICE_BLUE)
                .add_modifier(Modifier::UNDERLINED);
        }
        pos = end_byte;
    }

    // Highlight inline #tag tokens preceded by whitespace or line start.
    let mut in_tag = false;
    let mut start = 0usize;
    for (idx, (_, ch)) in chars.iter().enumerate() {
        let prev_boundary = idx == 0 || chars[idx - 1].1.is_whitespace();
        if !in_tag && *ch == '#' && prev_boundary {
            if idx + 1 < chars.len() && chars[idx + 1].1.is_alphanumeric() {
                in_tag = true;
                start = idx;
            }
        } else if in_tag && !(ch.is_alphanumeric() || *ch == '-' || *ch == '_') {
            for st in styles.iter_mut().take(idx).skip(start) {
                *st = Style::default().fg(Palette::TAG);
            }
            in_tag = false;
        }
    }
    if in_tag {
        for st in styles.iter_mut().skip(start) {
            *st = Style::default().fg(Palette::TAG);
        }
    }
}

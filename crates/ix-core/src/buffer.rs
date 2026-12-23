use crate::mode::Mode;
use crate::model::{NoteFormat, NoteMetadata};
use crate::selection::Selection;
use ropey::Rope;
use std::path::PathBuf;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

#[derive(Debug, Clone)]
struct EditOp {
    pos: usize,
    deleted: String,
    inserted: String,
    before: Selection,
    after: Selection,
}

#[derive(Debug, Clone)]
struct Transaction {
    ops: Vec<EditOp>,
}

/// Core text buffer backed by `ropey::Rope` with Helix-style selection-first editing.
#[derive(Debug, Clone)]
pub struct Buffer {
    pub rope: Rope,
    pub selection: Selection,
    pub dirty: bool,
    pub path: Option<PathBuf>,
    pub format: NoteFormat,
    pub metadata: NoteMetadata,
    pub register: String,
    sticky_col: Option<usize>,
    undo_stack: Vec<Transaction>,
    redo_stack: Vec<Transaction>,
    active_group: Option<Transaction>,
}

impl Buffer {
    pub fn new(
        path: Option<PathBuf>,
        format: NoteFormat,
        metadata: NoteMetadata,
        body: &str,
    ) -> Self {
        Self {
            rope: Rope::from_str(body),
            selection: Selection::point(0),
            dirty: false,
            path,
            format,
            metadata,
            register: String::new(),
            sticky_col: None,
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            active_group: None,
        }
    }

    pub fn len_chars(&self) -> usize {
        self.rope.len_chars()
    }

    pub fn is_empty(&self) -> bool {
        self.rope.len_chars() == 0
    }

    pub fn text(&self) -> String {
        self.rope.to_string()
    }

    pub fn selected_text(&self) -> String {
        let (start, end) = self.selection.clamped(self.len_chars()).range();
        self.rope.slice(start..end).to_string()
    }

    /// Returns 1-based `(line, col)` where `col` is display width from line start.
    pub fn cursor_line_col(&self) -> (usize, usize) {
        let head = self.selection.head.min(self.len_chars());
        let line_idx = self.rope.char_to_line(head);
        let line_start = self.rope.line_to_char(line_idx);
        let prefix = self.rope.slice(line_start..head).to_string();
        let col = UnicodeWidthStr::width(prefix.as_str());
        (line_idx + 1, col + 1)
    }

    pub fn set_selection(&mut self, anchor: usize, head: usize, mode: Mode) {
        let max = self.len_chars();
        let head = head.min(max);
        self.selection = match mode {
            Mode::Select => self.selection.extend_to(head),
            Mode::Normal | Mode::Insert => Selection::new(anchor.min(max), head),
        };
    }

    fn move_head(&mut self, new_head: usize, mode: Mode) {
        let new_head = new_head.min(self.len_chars());
        self.selection = match mode {
            Mode::Select => self.selection.extend_to(new_head),
            Mode::Normal | Mode::Insert => Selection::point(new_head),
        };
    }

    fn move_select(&mut self, anchor: usize, head: usize, mode: Mode) {
        let max = self.len_chars();
        let head = head.min(max);
        self.selection = match mode {
            Mode::Select => self.selection.extend_to(head),
            Mode::Normal | Mode::Insert => Selection::new(anchor.min(max), head),
        };
    }

    pub fn collapse_selection(&mut self) {
        self.selection = Selection::point(self.selection.head.min(self.len_chars()));
    }

    pub fn select_all(&mut self) {
        self.selection = Selection::new(0, self.len_chars());
        self.sticky_col = None;
    }

    pub fn move_left(&mut self, mode: Mode) {
        let head = self.selection.head.min(self.len_chars());
        let next = prev_grapheme_boundary(&self.rope, head);
        self.move_head(next, mode);
        self.sticky_col = None;
    }

    pub fn move_right(&mut self, mode: Mode) {
        let head = self.selection.head.min(self.len_chars());
        let next = next_grapheme_boundary(&self.rope, head);
        self.move_head(next, mode);
        self.sticky_col = None;
    }

    pub fn move_up(&mut self, mode: Mode) {
        self.move_vertical(-1, mode);
    }

    pub fn move_down(&mut self, mode: Mode) {
        self.move_vertical(1, mode);
    }

    /// Moves up by one soft-wrapped visual row for a pane width of `wrap_width` terminal columns.
    pub fn move_up_wrapped(&mut self, mode: Mode, wrap_width: usize) {
        self.move_vertical_wrapped(-1, mode, wrap_width);
    }

    /// Moves down by one soft-wrapped visual row for a pane width of `wrap_width` terminal columns.
    pub fn move_down_wrapped(&mut self, mode: Mode, wrap_width: usize) {
        self.move_vertical_wrapped(1, mode, wrap_width);
    }

    fn move_vertical_wrapped(&mut self, delta: isize, mode: Mode, wrap_width: usize) {
        let width = wrap_width.max(1);
        let head = self.selection.head.min(self.len_chars());
        let line_idx = self.rope.char_to_line(head);
        let line_start = self.rope.line_to_char(line_idx);
        let line_text = line_without_newline(&self.rope, line_idx);
        let segments = visual_wrap_segments(&line_text, width);

        let local_char = head.saturating_sub(line_start);
        let (cur_seg, cur_col) = segment_and_col(&line_text, &segments, local_char);
        let target_col = match self.sticky_col {
            Some(c) => c,
            None => {
                self.sticky_col = Some(cur_col);
                cur_col
            }
        };

        let next_seg = cur_seg as isize + delta;
        if next_seg >= 0 && (next_seg as usize) < segments.len() {
            let (s_start, s_end) = segments[next_seg as usize];
            let offset = col_to_char_in_range(&line_text, s_start, s_end, target_col);
            self.move_head(line_start + offset, mode);
            return;
        }

        let line_count = self.rope.len_lines().max(1);
        let target_line = if delta < 0 {
            if line_idx == 0 {
                self.move_head(line_start, mode);
                return;
            }
            line_idx - 1
        } else if line_idx + 1 >= line_count {
            self.move_head(line_start + line_text.chars().count(), mode);
            return;
        } else {
            line_idx + 1
        };

        let t_start = self.rope.line_to_char(target_line);
        let t_text = line_without_newline(&self.rope, target_line);
        let t_segments = visual_wrap_segments(&t_text, width);
        let (s_start, s_end) = if delta < 0 {
            *t_segments.last().unwrap_or(&(0, 0))
        } else {
            *t_segments.first().unwrap_or(&(0, 0))
        };
        let offset = col_to_char_in_range(&t_text, s_start, s_end, target_col);
        self.move_head(t_start + offset, mode);
    }

    fn move_vertical(&mut self, delta: isize, mode: Mode) {
        let head = self.selection.head.min(self.len_chars());
        let line_idx = self.rope.char_to_line(head);
        let target_col = match self.sticky_col {
            Some(c) => c,
            None => {
                let col = self.cursor_line_col().1.saturating_sub(1);
                self.sticky_col = Some(col);
                col
            }
        };

        let line_count = self.rope.len_lines().max(1);
        let target_line = (line_idx as isize + delta).clamp(0, line_count as isize - 1) as usize;
        let line_start = self.rope.line_to_char(target_line);
        let line_text = line_without_newline(&self.rope, target_line);

        let mut acc_width = 0usize;
        let mut char_offset = 0usize;
        for g in line_text.graphemes(true) {
            let gw = UnicodeWidthStr::width(g);
            if acc_width + gw > target_col {
                break;
            }
            acc_width += gw;
            char_offset += g.chars().count();
        }
        self.move_head(line_start + char_offset, mode);
    }

    pub fn move_line_start(&mut self, mode: Mode) {
        let line_idx = self
            .rope
            .char_to_line(self.selection.head.min(self.len_chars()));
        self.move_head(self.rope.line_to_char(line_idx), mode);
        self.sticky_col = None;
    }

    pub fn move_line_end(&mut self, mode: Mode) {
        let line_idx = self
            .rope
            .char_to_line(self.selection.head.min(self.len_chars()));
        let line_start = self.rope.line_to_char(line_idx);
        let line_len = line_without_newline(&self.rope, line_idx).chars().count();
        self.move_head(line_start + line_len, mode);
        self.sticky_col = None;
    }

    pub fn move_doc_start(&mut self, mode: Mode) {
        self.move_head(0, mode);
        self.sticky_col = None;
    }

    pub fn move_doc_end(&mut self, mode: Mode) {
        self.move_head(self.len_chars(), mode);
        self.sticky_col = None;
    }

    /// Helix `w`: selects from current position to the start of the next word.
    pub fn move_word_forward(&mut self, mode: Mode) {
        let len = self.len_chars();
        let mut idx = self.selection.head.min(len);
        let start = idx;

        if idx < len {
            let kind = char_class(self.rope.char(idx));
            while idx < len && char_class(self.rope.char(idx)) == kind {
                idx += 1;
            }
        }
        while idx < len && self.rope.char(idx).is_whitespace() {
            idx += 1;
        }
        self.move_select(start, idx, mode);
        self.sticky_col = None;
    }

    /// Helix `e`: selects to the end of the current/next word.
    pub fn move_word_end(&mut self, mode: Mode) {
        let len = self.len_chars();
        let mut idx = self.selection.head.min(len);
        let start = idx;

        while idx < len && self.rope.char(idx).is_whitespace() {
            idx += 1;
        }
        if idx < len {
            let kind = char_class(self.rope.char(idx));
            while idx < len && char_class(self.rope.char(idx)) == kind {
                idx += 1;
            }
        }
        self.move_select(start, idx, mode);
        self.sticky_col = None;
    }

    /// Helix `b`: selects backwards to the start of the previous word.
    pub fn move_word_backward(&mut self, mode: Mode) {
        let len = self.len_chars();
        let mut idx = self.selection.head.min(len);
        let start = idx;

        while idx > 0 && self.rope.char(idx - 1).is_whitespace() {
            idx -= 1;
        }
        if idx > 0 {
            let kind = char_class(self.rope.char(idx - 1));
            while idx > 0 && char_class(self.rope.char(idx - 1)) == kind {
                idx -= 1;
            }
        }
        self.move_select(start, idx, mode);
        self.sticky_col = None;
    }

    /// Helix `x`: selects the current line (or extends by one full line).
    pub fn select_line_extend(&mut self) {
        let len = self.len_chars();
        let head = self.selection.head.min(len);
        let cur_line = self.rope.char_to_line(head);
        let line_start = self.rope.line_to_char(cur_line);
        let line_end = if cur_line + 1 < self.rope.len_lines() {
            self.rope.line_to_char(cur_line + 1)
        } else {
            len
        };

        if self.selection.anchor <= line_start && self.selection.head == line_end && line_end < len
        {
            let next_line = self.rope.char_to_line(line_end);
            let next_end = if next_line + 1 < self.rope.len_lines() {
                self.rope.line_to_char(next_line + 1)
            } else {
                len
            };
            self.selection = Selection::new(self.selection.anchor, next_end);
        } else if self.selection.is_empty() {
            self.selection = Selection::new(line_start, line_end);
        } else {
            self.selection = Selection::new(self.selection.min().min(line_start), line_end);
        }
        self.sticky_col = None;
    }

    pub fn begin_insert_group(&mut self) {
        if self.active_group.is_none() {
            self.active_group = Some(Transaction { ops: Vec::new() });
        }
    }

    pub fn end_insert_group(&mut self) {
        if let Some(group) = self.active_group.take()
            && !group.ops.is_empty()
        {
            self.undo_stack.push(group);
            self.redo_stack.clear();
        }
    }

    fn apply_edit(&mut self, start: usize, end: usize, insert: &str, after: Selection) {
        let len = self.len_chars();
        let start = start.min(len);
        let end = end.clamp(start, len);
        let before = self.selection;
        let deleted = self.rope.slice(start..end).to_string();

        if deleted.is_empty() && insert.is_empty() {
            self.selection = after.clamped(self.len_chars());
            return;
        }

        if start < end {
            self.rope.remove(start..end);
        }
        if !insert.is_empty() {
            self.rope.insert(start, insert);
        }

        let after = after.clamped(self.len_chars());
        self.selection = after;
        self.dirty = true;
        self.sticky_col = None;

        let op = EditOp {
            pos: start,
            deleted,
            inserted: insert.to_string(),
            before,
            after,
        };

        if let Some(group) = self.active_group.as_mut() {
            group.ops.push(op);
        } else {
            self.undo_stack.push(Transaction { ops: vec![op] });
            self.redo_stack.clear();
        }
    }

    pub fn insert_char(&mut self, ch: char) {
        let mut buf = [0u8; 4];
        let s = ch.encode_utf8(&mut buf);
        self.insert_str(s);
    }

    pub fn insert_str(&mut self, text: &str) {
        let (start, end) = self.selection.clamped(self.len_chars()).range();
        let after = Selection::point(start + text.chars().count());
        self.apply_edit(start, end, text, after);
    }

    pub fn insert_newline(&mut self) {
        self.insert_str("\n");
    }

    pub fn backspace(&mut self) {
        let sel = self.selection.clamped(self.len_chars());
        if !sel.is_empty() {
            let (start, end) = sel.range();
            self.apply_edit(start, end, "", Selection::point(start));
            return;
        }
        if sel.head == 0 {
            return;
        }
        let start = prev_grapheme_boundary(&self.rope, sel.head);
        self.apply_edit(start, sel.head, "", Selection::point(start));
    }

    pub fn delete_forward(&mut self) {
        let sel = self.selection.clamped(self.len_chars());
        if !sel.is_empty() {
            let (start, end) = sel.range();
            self.apply_edit(start, end, "", Selection::point(start));
            return;
        }
        if sel.head >= self.len_chars() {
            return;
        }
        let end = next_grapheme_boundary(&self.rope, sel.head);
        self.apply_edit(sel.head, end, "", Selection::point(sel.head));
    }

    /// Helix `d`: deletes active selection (or single grapheme at cursor if empty), saving to register.
    pub fn delete_selection(&mut self) -> String {
        let sel = self.selection.clamped(self.len_chars());
        let (start, end) = if sel.is_empty() {
            let end = next_grapheme_boundary(&self.rope, sel.head);
            (sel.head, end)
        } else {
            sel.range()
        };
        let deleted = self.rope.slice(start..end).to_string();
        if !deleted.is_empty() {
            self.register = deleted.clone();
            self.apply_edit(start, end, "", Selection::point(start));
        }
        deleted
    }

    pub fn yank_selection(&mut self) -> String {
        let sel = self.selection.clamped(self.len_chars());
        let (start, end) = if sel.is_empty() {
            let end = next_grapheme_boundary(&self.rope, sel.head);
            (sel.head, end)
        } else {
            sel.range()
        };
        let yanked = self.rope.slice(start..end).to_string();
        self.register = yanked.clone();
        yanked
    }

    pub fn paste_after(&mut self) {
        if self.register.is_empty() {
            return;
        }
        let text = self.register.clone();
        let len = self.len_chars();
        let pos = next_grapheme_boundary(&self.rope, self.selection.max().min(len));
        let end_pos = pos + text.chars().count();
        self.apply_edit(pos, pos, &text, Selection::new(pos, end_pos));
    }

    pub fn paste_before(&mut self) {
        if self.register.is_empty() {
            return;
        }
        let text = self.register.clone();
        let pos = self.selection.min().min(self.len_chars());
        let end_pos = pos + text.chars().count();
        self.apply_edit(pos, pos, &text, Selection::new(pos, end_pos));
    }

    pub fn open_line_below(&mut self) {
        self.move_line_end(Mode::Normal);
        self.begin_insert_group();
        self.insert_newline();
    }

    pub fn open_line_above(&mut self) {
        self.move_line_start(Mode::Normal);
        self.begin_insert_group();
        let pos = self.selection.head;
        self.apply_edit(pos, pos, "\n", Selection::point(pos));
    }

    pub fn undo(&mut self) -> bool {
        self.end_insert_group();
        let Some(tx) = self.undo_stack.pop() else {
            return false;
        };
        for op in tx.ops.iter().rev() {
            let ins_len = op.inserted.chars().count();
            if ins_len > 0 {
                self.rope.remove(op.pos..op.pos + ins_len);
            }
            if !op.deleted.is_empty() {
                self.rope.insert(op.pos, &op.deleted);
            }
            self.selection = op.before.clamped(self.len_chars());
        }
        self.dirty = true;
        self.sticky_col = None;
        self.redo_stack.push(tx);
        true
    }

    pub fn redo(&mut self) -> bool {
        self.end_insert_group();
        let Some(tx) = self.redo_stack.pop() else {
            return false;
        };
        for op in &tx.ops {
            let del_len = op.deleted.chars().count();
            if del_len > 0 {
                self.rope.remove(op.pos..op.pos + del_len);
            }
            if !op.inserted.is_empty() {
                self.rope.insert(op.pos, &op.inserted);
            }
            self.selection = op.after.clamped(self.len_chars());
        }
        self.dirty = true;
        self.sticky_col = None;
        self.undo_stack.push(tx);
        true
    }

    /// Searches forward (wrapping around) for `query` and selects the match.
    pub fn find_next(&mut self, query: &str) -> bool {
        if query.is_empty() {
            return false;
        }
        let haystack = self.rope.to_string();
        let lower_hay = haystack.to_ascii_lowercase();
        let lower_q = query.to_ascii_lowercase();
        let start_char = self.selection.max().min(self.len_chars());
        let start_byte = self.rope.char_to_byte(start_char);

        let found_byte = lower_hay[start_byte..]
            .find(&lower_q)
            .map(|off| start_byte + off)
            .or_else(|| lower_hay[..start_byte].find(&lower_q));

        let Some(byte_idx) = found_byte else {
            return false;
        };
        let char_start = haystack[..byte_idx].chars().count();
        let char_end = char_start + query.chars().count();
        self.selection = Selection::new(char_start, char_end);
        self.sticky_col = None;
        true
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CharClass {
    Word,
    Whitespace,
    Punctuation,
}

fn char_class(ch: char) -> CharClass {
    if ch.is_whitespace() {
        CharClass::Whitespace
    } else if ch.is_alphanumeric() || ch == '_' {
        CharClass::Word
    } else {
        CharClass::Punctuation
    }
}

fn line_without_newline(rope: &Rope, line_idx: usize) -> String {
    let s = rope.line(line_idx).to_string();
    s.trim_end_matches(['\n', '\r']).to_string()
}

/// Splits a logical line into half-open char-offset ranges matching character-width wrapping.
pub fn visual_wrap_segments(line: &str, width: usize) -> Vec<(usize, usize)> {
    let max_w = width.max(1);
    let mut segments = Vec::new();
    let mut seg_start = 0usize;
    let mut cur_char = 0usize;
    let mut acc_w = 0usize;

    for g in line.graphemes(true) {
        let g_chars = g.chars().count();
        let gw = UnicodeWidthStr::width(g);
        if acc_w > 0 && acc_w + gw > max_w {
            segments.push((seg_start, cur_char));
            seg_start = cur_char;
            acc_w = 0;
        }
        cur_char += g_chars;
        acc_w += gw;
    }
    segments.push((seg_start, cur_char));
    segments
}

fn segment_and_col(line: &str, segments: &[(usize, usize)], local_char: usize) -> (usize, usize) {
    let seg_idx = segments
        .iter()
        .position(|&(s, e)| local_char >= s && local_char < e)
        .unwrap_or_else(|| segments.len().saturating_sub(1));
    let (s_start, _) = segments[seg_idx];
    let chars: Vec<char> = line.chars().collect();
    let slice: String = chars[s_start..local_char.min(chars.len())].iter().collect();
    (seg_idx, UnicodeWidthStr::width(slice.as_str()))
}

fn col_to_char_in_range(
    line: &str,
    start_char: usize,
    end_char: usize,
    target_col: usize,
) -> usize {
    let chars: Vec<char> = line.chars().collect();
    let end = end_char.min(chars.len());
    let start = start_char.min(end);
    let slice: String = chars[start..end].iter().collect();
    let mut acc_w = 0usize;
    let mut offset = 0usize;
    for g in slice.graphemes(true) {
        let gw = UnicodeWidthStr::width(g);
        if acc_w + gw > target_col {
            break;
        }
        acc_w += gw;
        offset += g.chars().count();
    }
    start + offset
}

fn prev_grapheme_boundary(rope: &Rope, char_idx: usize) -> usize {
    if char_idx == 0 {
        return 0;
    }
    let line_idx = rope.char_to_line(char_idx);
    let line_start = rope.line_to_char(line_idx);
    if char_idx == line_start {
        return char_idx - 1;
    }
    let prefix = rope.slice(line_start..char_idx).to_string();
    let prev_len = prefix
        .graphemes(true)
        .next_back()
        .map(|g| g.chars().count())
        .unwrap_or(1);
    char_idx.saturating_sub(prev_len)
}

fn next_grapheme_boundary(rope: &Rope, char_idx: usize) -> usize {
    let len = rope.len_chars();
    if char_idx >= len {
        return len;
    }
    let line_idx = rope.char_to_line(char_idx);
    let line_end = if line_idx + 1 < rope.len_lines() {
        rope.line_to_char(line_idx + 1)
    } else {
        len
    };
    let rest = rope.slice(char_idx..line_end).to_string();
    let step = rest
        .graphemes(true)
        .next()
        .map(|g| g.chars().count())
        .unwrap_or(1);
    (char_idx + step).min(len)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{NoteId, NoteState, now_timestamp};

    fn sample_buffer(body: &str) -> Buffer {
        let meta = NoteMetadata::new(
            NoteId("20261221T000000".into()),
            "Sample",
            now_timestamp(),
            NoteState::Sandtrout,
        );
        Buffer::new(None, NoteFormat::Markdown, meta, body)
    }

    #[test]
    fn helix_word_motion_and_delete() {
        let mut buf = sample_buffer("hello world again");
        buf.move_word_forward(Mode::Normal);
        assert_eq!(buf.selected_text(), "hello ");
        let deleted = buf.delete_selection();
        assert_eq!(deleted, "hello ");
        assert_eq!(buf.text(), "world again");
        assert!(buf.undo());
        assert_eq!(buf.text(), "hello world again");
        assert!(buf.redo());
        assert_eq!(buf.text(), "world again");
    }

    #[test]
    fn select_mode_extends_and_yanks() {
        let mut buf = sample_buffer("sandtrout sandworm maker");
        buf.move_word_end(Mode::Select);
        assert_eq!(buf.selected_text(), "sandtrout");
        buf.move_right(Mode::Select);
        buf.move_word_end(Mode::Select);
        assert_eq!(buf.selected_text(), "sandtrout sandworm");
        assert_eq!(buf.yank_selection(), "sandtrout sandworm");
    }

    #[test]
    fn grapheme_motion_handles_unicode() {
        let mut buf = sample_buffer("a👩‍💻b");
        assert_eq!(buf.selection.head, 0);
        buf.move_right(Mode::Normal);
        assert_eq!(buf.selection.head, 1);
        // Should jump over the whole ZWJ emoji sequence in one move.
        buf.move_right(Mode::Normal);
        let remaining = buf.rope.slice(buf.selection.head..).to_string();
        assert_eq!(remaining, "b");
        buf.move_left(Mode::Normal);
        assert_eq!(buf.selection.head, 1);
    }

    #[test]
    fn insert_group_undo_is_atomic() {
        let mut buf = sample_buffer("hi ");
        buf.move_doc_end(Mode::Normal);
        buf.begin_insert_group();
        buf.insert_char('I');
        buf.insert_char('x');
        buf.insert_char('!');
        buf.end_insert_group();
        assert_eq!(buf.text(), "hi Ix!");
        assert!(buf.undo());
        assert_eq!(buf.text(), "hi ");
    }

    #[test]
    fn find_next_wraps_around() {
        let mut buf = sample_buffer("dune arrakis dune");
        assert!(buf.find_next("dune"));
        assert_eq!(buf.selection.range(), (0, 4));
        assert!(buf.find_next("dune"));
        assert_eq!(buf.selection.range(), (13, 17));
        assert!(buf.find_next("dune"));
        assert_eq!(buf.selection.range(), (0, 4));
    }

    #[test]
    fn wrapped_vertical_motion_moves_across_visual_rows() {
        let mut buf = sample_buffer("abcdefghijkl\nxyz");
        buf.selection = Selection::point(1); // 'b' on row 0 (width 5 -> "abcde", "fghij", "kl")
        buf.move_down_wrapped(Mode::Normal, 5);
        assert_eq!(buf.selection.head, 6); // 'g'
        buf.move_down_wrapped(Mode::Normal, 5);
        assert_eq!(buf.selection.head, 11); // 'l'
        buf.move_down_wrapped(Mode::Normal, 5);
        assert_eq!(buf.rope.char(buf.selection.head), 'y');
        buf.move_up_wrapped(Mode::Normal, 5);
        assert_eq!(buf.selection.head, 11); // 'l'
    }
}

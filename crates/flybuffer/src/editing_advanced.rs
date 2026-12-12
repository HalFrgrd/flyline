use crate::{SubString, TextBuffer, WordDelim};

impl TextBuffer {
    fn less_strict_class(c: char) -> u8 {
        if c.is_whitespace() {
            0
        } else if c.is_ascii_punctuation() {
            1
        } else {
            2
        }
    }

    fn less_strict_class_slash_only(c: char) -> u8 {
        if c.is_whitespace() {
            0
        } else if c == '/' || c == '\\' {
            1
        } else {
            2
        }
    }

    fn has_slash_in_word(buf: &str, cursor_byte: usize) -> bool {
        let left = buf[..cursor_byte]
            .chars()
            .rev()
            .take_while(|c| !c.is_whitespace())
            .any(|c| c == '/' || c == '\\');
        let right = buf[cursor_byte..]
            .chars()
            .take_while(|c| !c.is_whitespace())
            .any(|c| c == '/' || c == '\\');
        left || right
    }

    pub fn delete_left(&mut self) {
        // delete one grapheme to the left
        self.push_snapshot(true);
        let old_cursor_col = self.cursor_byte;
        self.move_left();
        assert!(self.cursor_byte <= old_cursor_col);
        self.buf.drain(self.cursor_byte..old_cursor_col);
    }

    pub fn delete_right(&mut self) {
        // delete one grapheme to the right
        self.push_snapshot(true);
        let cursor_pos_right = self.right_move_pos();
        assert!(self.cursor_byte <= cursor_pos_right);
        self.buf.drain(self.cursor_byte..cursor_pos_right);
    }

    /// Computes the target cursor byte position when moving/deleting one
    /// fine-grained word to the left (stopping at punctuation or path-segment
    /// boundaries, with slash-only mode when the word under the cursor
    /// contains `/` or `\`).
    pub(crate) fn fine_grained_word_left_pos_from(&self, cursor_byte: usize) -> usize {
        let class_fn: fn(char) -> u8 = if Self::has_slash_in_word(&self.buf, cursor_byte) {
            Self::less_strict_class_slash_only
        } else {
            Self::less_strict_class
        };
        let mut iter = self
            .buf
            .char_indices()
            .rev()
            .skip_while(|(i, _)| *i >= cursor_byte);
        match iter.next() {
            Some((first_i, first_c)) => {
                let class = class_fn(first_c);
                iter.scan((first_i, first_c), |prev, (i, c)| {
                    let (prev_i, prev_c) = *prev;
                    let boundary = if class_fn(prev_c) == class && class_fn(c) != class {
                        Some(prev_i)
                    } else {
                        None
                    };
                    *prev = (i, c);
                    Some(boundary)
                })
                .find_map(|x| x)
                .unwrap_or(0)
            }
            None => 0,
        }
    }

    pub(crate) fn fine_grained_word_left_pos(&self) -> usize {
        self.fine_grained_word_left_pos_from(self.cursor_byte)
    }

    /// Computes the target cursor byte position when moving/deleting one
    /// fine-grained word to the right (stopping at punctuation or path-segment
    /// boundaries, with slash-only mode when the word under the cursor
    /// contains `/` or `\`).
    pub(crate) fn fine_grained_word_right_pos_from(&self, cursor_byte: usize) -> usize {
        let end = self.buf.len();
        let class_fn: fn(char) -> u8 = if Self::has_slash_in_word(&self.buf, cursor_byte) {
            Self::less_strict_class_slash_only
        } else {
            Self::less_strict_class
        };
        let mut iter = self
            .buf
            .char_indices()
            .skip_while(|(i, _)| *i < cursor_byte);
        match iter.next() {
            Some((_, first_c)) => {
                let class = class_fn(first_c);
                iter.find_map(|(i, c)| if class_fn(c) != class { Some(i) } else { None })
                    .unwrap_or(end)
            }
            None => end,
        }
    }

    pub(crate) fn fine_grained_word_right_pos(&self) -> usize {
        self.fine_grained_word_right_pos_from(self.cursor_byte)
    }

    pub fn delete_one_word_left(&mut self, delim: WordDelim) {
        self.push_snapshot(true);
        let old_cursor_col = self.cursor_byte;

        // First, find the position reached by skipping back over any contiguous
        // run of whitespace immediately before the cursor.
        let after_ws_skip = self.buf[..old_cursor_col]
            .char_indices()
            .rev()
            .find(|(_, c)| !c.is_whitespace())
            .map_or(0, |(i, c)| i + c.len_utf8());
        let ws_chars = self.buf[after_ws_skip..old_cursor_col].chars().count();

        // If there are 2+ contiguous whitespace chars before the cursor, just
        // delete the whitespace and stop. Otherwise (0 or 1 ws chars), also
        // consume the previous word using the per-delim word-boundary logic.
        let new_cursor = if ws_chars >= 2 {
            after_ws_skip
        } else if delim == WordDelim::WhiteSpace {
            self.move_one_word_left_pos(WordDelim::WhiteSpace)
        } else {
            self.fine_grained_word_left_pos_from(after_ws_skip)
        };

        assert!(new_cursor <= old_cursor_col);
        self.cursor_byte = new_cursor;
        self.buf.drain(new_cursor..old_cursor_col);
    }

    pub fn delete_right_one_word(&mut self, delim: WordDelim) {
        self.push_snapshot(true);
        let start_cursor = self.cursor_byte;
        let end = self.buf.len();

        // First, find the position reached by skipping forward over any
        // contiguous run of whitespace immediately after the cursor.
        let after_ws_skip = self.buf[start_cursor..]
            .char_indices()
            .find(|(_, c)| !c.is_whitespace())
            .map_or(end, |(i, _)| start_cursor + i);
        let ws_chars = self.buf[start_cursor..after_ws_skip].chars().count();

        // If there are 2+ contiguous whitespace chars after the cursor, just
        // delete the whitespace and stop. Otherwise (0 or 1 ws chars), also
        // consume the next word using the per-delim word-boundary logic.
        let end_cursor = if ws_chars >= 2 {
            after_ws_skip
        } else if delim == WordDelim::WhiteSpace {
            self.buf
                .char_indices()
                .skip_while(|(i, _)| *i <= self.cursor_byte)
                .skip_while(|(_, c)| delim.is_word_boundary(*c))
                .find(|(_, c)| delim.is_word_boundary(*c))
                .map_or(end, |(i, _)| i)
        } else {
            self.fine_grained_word_right_pos_from(after_ws_skip)
        };

        assert!(end_cursor >= self.cursor_byte);
        self.buf.drain(self.cursor_byte..end_cursor);
    }

    pub fn replace_word_under_cursor(
        &mut self,
        new_word: &str,
        sub_string: &SubString,
    ) -> anyhow::Result<SubString> {
        let end = sub_string.start + sub_string.s.len();

        match self.buf.get(sub_string.start..end) {
            Some(s) if s == sub_string.s => {
                // Delete the word and position cursor at the start
                self.push_snapshot(false);
                self.buf.drain(sub_string.start..end);
                self.cursor_byte = sub_string.start;
                self.insert_str_no_snapshot(new_word);
                Ok(SubString {
                    s: new_word.to_string(),
                    start: sub_string.start,
                })
            }
            Some(s) => Err(anyhow::anyhow!(
                "Expected word '{}' at position {}, but found '{}'",
                sub_string.s,
                sub_string.start,
                s
            )),
            _ => Err(anyhow::anyhow!(
                "Expected word '{}' at position {}, but the range was out of bounds",
                sub_string.s,
                sub_string.start,
            )),
        }
    }

    pub fn is_cursor_on_s(&self, s: &str) -> Option<SubString> {
        if s.is_empty() {
            return None;
        }
        let cursor = self.cursor_byte;
        let mut start = 0;
        while let Some(pos) = self.buf[start..].find(s) {
            let actual_start = start + pos;
            let actual_end = actual_start + s.len();
            if actual_start <= cursor && cursor <= actual_end {
                return Some(SubString {
                    s: s.to_string(),
                    start: actual_start,
                });
            }
            start = actual_start + 1;
        }
        None
    }

    pub fn replace_buffer(&mut self, new_buffer: &str) {
        self.push_snapshot(false);
        self.buf = new_buffer.to_string();
        self.cursor_byte = new_buffer.len();
    }

    pub fn delete_until_start_of_line(&mut self) {
        self.push_snapshot(true);
        let old_cursor = self.cursor_byte;
        self.move_start_of_line();
        self.buf.drain(self.cursor_byte..old_cursor);
    }

    pub fn delete_until_end_of_line(&mut self) {
        self.push_snapshot(true);
        let old_cursor = self.cursor_byte;
        self.move_end_of_line();
        self.buf.drain(old_cursor..self.cursor_byte);
        self.cursor_byte = old_cursor;
    }

    pub fn toggle_case_at_cursor(&mut self) {
        if self.cursor_byte >= self.buf.len() {
            return;
        }
        let Some(c) = self.buf[self.cursor_byte..].chars().next() else {
            return;
        };
        self.push_snapshot(true);
        let char_len = c.len_utf8();
        let toggled: String = if c.is_uppercase() {
            c.to_lowercase().collect()
        } else if c.is_lowercase() {
            c.to_uppercase().collect()
        } else {
            c.to_string()
        };
        self.buf
            .drain(self.cursor_byte..self.cursor_byte + char_len);
        self.buf.insert_str(self.cursor_byte, &toggled);
        self.cursor_byte += toggled.len();
        if self.cursor_byte > self.buf.len() {
            self.cursor_byte = self.buf.len();
        }
    }

    pub fn replace_char_at_cursor(&mut self, c: char) {
        if self.cursor_byte >= self.buf.len() {
            return;
        }
        let Some(old_c) = self.buf[self.cursor_byte..].chars().next() else {
            return;
        };
        self.push_snapshot(true);
        let old_len = old_c.len_utf8();
        self.buf.drain(self.cursor_byte..self.cursor_byte + old_len);
        self.buf.insert(self.cursor_byte, c);
    }

    pub fn delete_char_at_cursor(&mut self) -> Option<char> {
        if self.cursor_byte >= self.buf.len() {
            return None;
        }
        let c = self.buf[self.cursor_byte..].chars().next()?;
        if c == '\n' {
            return None;
        }
        self.push_snapshot(true);
        let len = c.len_utf8();
        self.buf.drain(self.cursor_byte..self.cursor_byte + len);
        Some(c)
    }

    pub fn delete_char_before_cursor(&mut self) -> Option<char> {
        let line_start = self.line_start_pos();
        if self.cursor_byte <= line_start {
            return None;
        }
        self.push_snapshot(true);
        let prev_pos = self.left_move_pos();
        let c = self.buf[prev_pos..self.cursor_byte].chars().next()?;
        self.buf.drain(prev_pos..self.cursor_byte);
        self.cursor_byte = prev_pos;
        Some(c)
    }

    /// Delete up to `count` characters starting at the cursor (within the current line)
    /// in a single undo step and return the deleted text in forward order.
    pub fn delete_chars_at_cursor(&mut self, count: usize) -> String {
        if count == 0 || self.cursor_byte >= self.buf.len() {
            return String::new();
        }
        let line_end = self.line_end_pos();
        let mut end = self.cursor_byte;
        for (idx, (i, c)) in self.buf[self.cursor_byte..line_end]
            .char_indices()
            .enumerate()
        {
            if idx >= count {
                break;
            }
            end = self.cursor_byte + i + c.len_utf8();
        }
        self.delete_range(self.cursor_byte..end)
    }

    /// Delete up to `count` characters immediately before the cursor (within the current line)
    /// in a single undo step and return the deleted text in forward order.
    pub fn delete_chars_before_cursor(&mut self, count: usize) -> String {
        let line_start = self.line_start_pos();
        if count == 0 || self.cursor_byte <= line_start {
            return String::new();
        }
        let mut start = self.cursor_byte;
        for (idx, (i, _)) in self.buf[line_start..self.cursor_byte]
            .char_indices()
            .rev()
            .enumerate()
        {
            if idx >= count {
                break;
            }
            start = line_start + i;
        }
        self.delete_range(start..self.cursor_byte)
    }

    /// Clamp the cursor back by one character if it sits at the end of a non-empty line
    /// (standard Vim Normal mode cursor invariant).
    pub fn clamp_cursor_to_normal_line_end(&mut self) {
        let line_start = self.line_start_pos();
        let line_end = self.line_end_pos();
        if self.cursor_byte >= line_end && line_end > line_start {
            self.cursor_byte = line_end;
            self.move_left();
        }
    }

    pub fn delete_range(&mut self, range: std::ops::Range<usize>) -> String {
        let start = range.start.min(self.buf.len());
        let end = range.end.min(self.buf.len());
        self.clear_selection();
        if start >= end {
            return String::new();
        }
        self.push_snapshot(true);
        let deleted = self.buf[start..end].to_string();
        self.buf.drain(start..end);
        self.cursor_byte = start;
        deleted
    }

    pub fn yank_range(&self, range: std::ops::Range<usize>) -> String {
        let start = range.start.min(self.buf.len());
        let end = range.end.min(self.buf.len());
        if start >= end {
            return String::new();
        }
        self.buf[start..end].to_string()
    }

    pub fn delete_current_line(&mut self) -> String {
        let start = self.line_start_pos();
        let end = self.line_end_pos();
        let line_text = self.buf[start..end].to_string();
        if end < self.buf.len() && self.buf.as_bytes().get(end) == Some(&b'\n') {
            self.delete_range(start..(end + 1))
        } else if start > 0 && self.buf.as_bytes().get(start - 1) == Some(&b'\n') {
            self.delete_range((start - 1)..end);
            self.cursor_byte = self.line_start_pos();
            format!("{line_text}\n")
        } else {
            self.delete_range(start..end)
        }
    }

    /// Clear the content of the current line without deleting its surrounding newline
    /// (Vim `cc` / `S` behavior).
    pub fn clear_current_line(&mut self) -> String {
        let start = self.line_start_pos();
        let end = self.line_end_pos();
        let deleted = self.delete_range(start..end);
        self.cursor_byte = start;
        format!("{deleted}\n")
    }

    /// Replace up to `count` consecutive characters starting at the cursor with `c`
    /// in a single undo step, leaving the cursor on the last replaced character.
    pub fn replace_chars_at_cursor(&mut self, c: char, count: usize) {
        if count == 0 || self.cursor_byte >= self.buf.len() {
            return;
        }
        let line_end = self.line_end_pos();
        let slice = &self.buf[self.cursor_byte..line_end];
        let mut chars_to_replace = 0;
        let mut replace_end = self.cursor_byte;
        for (i, ch) in slice.char_indices() {
            if chars_to_replace >= count {
                break;
            }
            replace_end = self.cursor_byte + i + ch.len_utf8();
            chars_to_replace += 1;
        }
        if chars_to_replace == 0 {
            return;
        }
        self.push_snapshot(true);
        let replacement: String = std::iter::repeat_n(c, chars_to_replace).collect();
        let last_char_offset = replacement.len() - c.len_utf8();
        self.buf.drain(self.cursor_byte..replace_end);
        self.buf.insert_str(self.cursor_byte, &replacement);
        self.cursor_byte += last_char_offset;
    }

    pub fn yank_current_line(&self) -> String {
        let start = self.line_start_pos();
        let mut end = self.line_end_pos();
        if end < self.buf.len() && self.buf.as_bytes().get(end) == Some(&b'\n') {
            end += 1;
        }
        self.yank_range(start..end)
    }

    pub fn paste_str(&mut self, s: &str, after: bool, is_linewise: bool) {
        if s.is_empty() {
            return;
        }
        self.push_snapshot(true);
        if is_linewise {
            let clean = s.strip_suffix('\n').unwrap_or(s);
            if self.buf.is_empty() {
                self.buf.push_str(clean);
                self.cursor_byte = 0;
            } else if after {
                let line_end = self.line_end_pos();
                if line_end >= self.buf.len() {
                    let insert_text = format!("\n{}", clean);
                    self.buf.push_str(&insert_text);
                    self.cursor_byte = line_end + 1;
                } else {
                    let insert_text = format!("{}\n", clean);
                    self.buf.insert_str(line_end + 1, &insert_text);
                    self.cursor_byte = line_end + 1;
                }
            } else {
                let line_start = self.line_start_pos();
                let insert_text = format!("{}\n", clean);
                self.buf.insert_str(line_start, &insert_text);
                self.cursor_byte = line_start;
            }
        } else {
            let last_char_offset = s.char_indices().next_back().map_or(0, |(i, _)| i);
            if after {
                if self.cursor_byte < self.buf.len()
                    && self.buf.as_bytes().get(self.cursor_byte) != Some(&b'\n')
                {
                    let next_pos = self.right_move_pos();
                    self.buf.insert_str(next_pos, s);
                    self.cursor_byte = next_pos + last_char_offset;
                } else {
                    self.buf.insert_str(self.cursor_byte, s);
                    self.cursor_byte += last_char_offset;
                }
            } else {
                self.buf.insert_str(self.cursor_byte, s);
                self.cursor_byte += last_char_offset;
            }
        }
    }

    pub fn change_case_selection(&mut self, uppercase: bool) {
        let Some(range) = self.selection_range() else {
            return;
        };
        self.push_snapshot(true);
        let transformed: String = if uppercase {
            self.buf[range.clone()].to_uppercase()
        } else {
            self.buf[range.clone()].to_lowercase()
        };
        self.buf.drain(range.clone());
        self.buf.insert_str(range.start, &transformed);
        self.cursor_byte = range.start;
        self.clear_selection();
    }

    pub fn toggle_case_selection(&mut self) {
        let Some(range) = self.selection_range() else {
            return;
        };
        self.push_snapshot(true);
        let transformed: String = self.buf[range.clone()]
            .chars()
            .map(|c| {
                if c.is_uppercase() {
                    c.to_lowercase().to_string()
                } else if c.is_lowercase() {
                    c.to_uppercase().to_string()
                } else {
                    c.to_string()
                }
            })
            .collect();
        self.buf.drain(range.clone());
        self.buf.insert_str(range.start, &transformed);
        self.cursor_byte = range.start;
        self.clear_selection();
    }
}

#[cfg(test)]
mod test_editing_advanced {
    use super::*;

    #[test]
    fn delete_back() {
        let mut tb = TextBuffer::new("Hello, World!");
        tb.delete_left();
        assert_eq!(tb.buffer(), "Hello, World");
        tb.delete_left();
        assert_eq!(tb.buffer(), "Hello, Worl");
        tb.delete_left();
        assert_eq!(tb.buffer(), "Hello, Wor");
    }

    fn create_substring(buffer: &str, word: &str) -> SubString {
        let start = buffer.find(word).unwrap();
        SubString {
            s: word.to_string(),
            start,
        }
    }

    #[test]
    fn replace_word_under_cursor_at_start_of_line() {
        // Cursor at position 0 (start of line) with non-ASCII word
        let mut tb = TextBuffer::new("café option 日本語 🎯");
        tb.move_to_start(); // Cursor at position 0, at start of "café"
        tb.replace_word_under_cursor("coffee", &create_substring(tb.buffer(), "café"))
            .unwrap();
        assert_eq!(tb.buffer(), "coffee option 日本語 🎯");
        assert_eq!(tb.cursor_byte, "coffee".len());
    }

    #[test]
    fn replace_word_under_cursor_in_middle_of_word() {
        // Cursor in the middle of a word with Cyrillic characters
        let mut tb = TextBuffer::new("git файл --message 'привет' 🚀");
        tb.move_to_start();
        for _ in 0..6 {
            tb.move_right();
        } // Position at "git фа|йл" (middle of "файл")
        tb.replace_word_under_cursor("file", &create_substring(tb.buffer(), "файл"))
            .unwrap();
        assert_eq!(tb.buffer(), "git file --message 'привет' 🚀");
        assert_eq!(tb.cursor_byte, "git file".len());
    }

    #[test]
    fn replace_word_under_cursor_at_end_of_line() {
        // Cursor at the end of line on an emoji word
        let mut tb = TextBuffer::new("hello world 🎉🎊🎈");
        // Cursor is already at the end, on the emoji sequence
        tb.replace_word_under_cursor("celebration", &create_substring(tb.buffer(), "🎉🎊🎈"))
            .unwrap();
        assert_eq!(tb.buffer(), "hello world celebration");
        assert_eq!(tb.cursor_byte, "hello world celebration".len());
    }

    #[test]
    fn replace_word_under_cursor_accented_at_word_end() {
        // Cursor at the end of a word with heavy accents
        let mut tb = TextBuffer::new("find naïve résumé café 📄");
        tb.move_to_start();
        for _ in 0..10 {
            tb.move_right();
        } // Position at "find naïve| résumé" (end of "naïve")
        tb.replace_word_under_cursor("simple", &create_substring(tb.buffer(), "naïve"))
            .unwrap();
        assert_eq!(tb.buffer(), "find simple résumé café 📄");
        assert_eq!(tb.cursor_byte, "find simple".len());
    }

    #[test]
    #[should_panic(expected = "range was out of bounds")]
    fn replace_word_under_cursor_out_of_bounds() {
        // Cursor at the end of a word with heavy accents
        let mut tb = TextBuffer::new("find naïve résumé café 📄");
        tb.move_to_start();
        tb.replace_word_under_cursor(
            "test",
            &SubString {
                s: "nonexistent".to_string(),
                start: 100,
            },
        )
        .unwrap();
    }

    #[test]
    #[should_panic(expected = "Expected word 'wrong_word' at position 0, but found 'hello worl'")]
    fn replace_word_under_cursor_wrong_word() {
        // Cursor at the end of a word with heavy accents
        let mut tb = TextBuffer::new("hello world");
        tb.move_to_start();
        tb.replace_word_under_cursor(
            "test",
            &SubString {
                s: "wrong_word".to_string(),
                start: 0,
            },
        )
        .unwrap();
    }

    #[test]
    fn delete_one_word_left() {
        let mut tb = TextBuffer::new("cargo test abc::def::ghi   /etc/asd");
        tb.move_end_of_line();
        tb.delete_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "cargo test abc::def::ghi   ");
        // Two or more contiguous trailing whitespace chars are deleted alone,
        // without consuming the previous word.
        tb.delete_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "cargo test abc::def::ghi");
        tb.delete_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "cargo test ");
        tb.delete_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "cargo ");
    }

    #[test]
    fn delete_one_word_left_trailing_whitespace_cases() {
        // Single trailing whitespace: delete the whitespace AND the previous word.
        let mut tb = TextBuffer::new("foo ");
        tb.move_end_of_line();
        tb.delete_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "");

        // Two trailing whitespace chars: delete just the whitespace.
        let mut tb = TextBuffer::new("foo  ");
        tb.move_end_of_line();
        tb.delete_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "foo");

        // Many trailing whitespace chars: delete just the whitespace.
        let mut tb = TextBuffer::new("foo           ");
        tb.move_end_of_line();
        tb.delete_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "foo");

        // No trailing whitespace: delete the word.
        let mut tb = TextBuffer::new("foo");
        tb.move_end_of_line();
        tb.delete_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "");
    }

    #[test]
    fn delete_one_word_left_less_strict() {
        let mut tb = TextBuffer::new("cargo test abc::def::ghi   /etc/asd");
        tb.move_end_of_line();
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc::def::ghi   /etc/");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc::def::ghi   /etc");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc::def::ghi   /");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc::def::ghi   ");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc::def::ghi");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc::def::");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc::def");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc::");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "cargo test abc");
    }

    #[test]
    fn delete_one_word_left_less_strict_single_space_also_deletes_word_part() {
        let mut tb = TextBuffer::new("foo bar");
        tb.move_end_of_line();
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "foo ");

        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "");
    }

    #[test]
    fn delete_one_word_right() {
        let mut tb = TextBuffer::new("cargo test abc::def::ghi   /etc/asd");
        tb.move_start_of_line();
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), " test abc::def::ghi   /etc/asd");
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), " abc::def::ghi   /etc/asd");
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "   /etc/asd");
        // Three or more contiguous leading whitespace chars are deleted alone,
        // without consuming the next word.
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "/etc/asd");
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "");
    }

    #[test]
    fn delete_one_word_right_leading_whitespace_cases() {
        // Single leading whitespace: delete the whitespace AND the next word.
        let mut tb = TextBuffer::new(" foo");
        tb.move_start_of_line();
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "");

        // Two leading whitespace chars: delete just the whitespace.
        let mut tb = TextBuffer::new("  foo");
        tb.move_start_of_line();
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "foo");

        // Many leading whitespace chars: delete just the whitespace.
        let mut tb = TextBuffer::new("                foo");
        tb.move_start_of_line();
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "foo");

        // No leading whitespace: delete the word.
        let mut tb = TextBuffer::new("foo");
        tb.move_start_of_line();
        tb.delete_right_one_word(WordDelim::WhiteSpace);
        assert_eq!(tb.buffer(), "");
    }

    #[test]
    fn delete_one_word_right_less_strict() {
        let mut tb = TextBuffer::new("cargo test abc::def::ghi   /etc/asd");
        tb.move_start_of_line();
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), " test abc::def::ghi   /etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), " abc::def::ghi   /etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "::def::ghi   /etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "def::ghi   /etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "::ghi   /etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "ghi   /etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "   /etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "/etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "etc/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "/asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "asd");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "");
    }

    #[test]
    fn delete_one_word_right_less_strict_single_space_also_deletes_word_part() {
        let mut tb = TextBuffer::new("foo bar");
        tb.cursor_byte = "foo".len();
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "foo");
    }

    #[test]
    fn delete_one_word_left_less_strict_path() {
        // When the word to the left contains slashes, only / and \ are treated as
        // punctuation boundaries, so filename components with dots are not split.
        let mut tb = TextBuffer::new("echo ./foo_bar/baz.jeb");
        tb.move_end_of_line();
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "echo ./foo_bar/");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "echo ./foo_bar");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "echo ./");
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "echo .");
        // No more slashes in the remaining word; full punctuation mode resumes.
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "echo ");
    }

    #[test]
    fn delete_one_word_right_less_strict_path() {
        // Symmetric: forward deletion is also slash-aware.
        let mut tb = TextBuffer::new("echo ./foo_bar/baz.jeb");
        tb.move_start_of_line();
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), " ./foo_bar/baz.jeb");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "/foo_bar/baz.jeb");
        // After consuming the single leading space and '.', the remaining word
        // starts with '/' so slash-only mode applies.
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "foo_bar/baz.jeb");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "/baz.jeb");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "baz.jeb");
        // No more slashes; full punctuation mode.
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), ".jeb");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "jeb");
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "");
    }

    #[test]
    fn delete_one_word_left_slash_aware_from_right() {
        // When cursor is after a dotted path prefix but the slash is only to the
        // right of the cursor, slash-only mode should still apply so the whole
        // filename component is deleted as one unit.
        let mut tb = TextBuffer::new("echo baz.jeb/foo_bar");
        tb.cursor_byte = "echo baz.jeb".len();
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "echo /foo_bar");
    }

    #[test]
    fn delete_one_word_right_slash_aware_from_left() {
        // When cursor is right after the last slash in a path, the slash to the
        // left of the cursor should trigger slash-only mode so the dotted filename
        // component is deleted as one unit rather than being split at the dot.
        let mut tb = TextBuffer::new("echo /foo_bar/baz.jeb");
        tb.cursor_byte = "echo /foo_bar/".len();
        tb.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "echo /foo_bar/");
    }

    #[test]
    fn delete_word_backslash_path_bidirectional() {
        // Same behaviour with backslash path separators.
        let mut tb = TextBuffer::new("echo baz.txt\\foo\\bar");
        tb.cursor_byte = "echo baz.txt".len();
        tb.delete_one_word_left(WordDelim::FineGrained);
        assert_eq!(tb.buffer(), "echo \\foo\\bar");

        let mut tb2 = TextBuffer::new("echo \\foo\\baz.txt");
        tb2.cursor_byte = "echo \\foo\\".len();
        tb2.delete_right_one_word(WordDelim::FineGrained);
        assert_eq!(tb2.buffer(), "echo \\foo\\");
    }

    #[test]
    fn delete_until_end_of_line_multiline() {
        let mut tb = TextBuffer::new("hello\nworld\nfoo");
        tb.cursor_byte = 2; // Cursor after 'he|llo\nworld\nfoo'
        tb.delete_until_end_of_line();
        assert_eq!(tb.buffer(), "he\nworld\nfoo");
        // Move to next line and test again
        tb.cursor_byte = 3; // At start of 'world'
        tb.delete_until_end_of_line();
        assert_eq!(tb.buffer(), "he\n\nfoo");
    }

    #[test]
    fn delete_until_start_of_line_multiline() {
        let mut tb = TextBuffer::new("abc\ndef\nghi");
        tb.cursor_byte = 5;
        tb.delete_until_start_of_line();
        assert_eq!(tb.buffer(), "abc\nef\nghi");
        // Move to next line and test again
        tb.move_to_end();
        tb.delete_until_start_of_line();
        assert_eq!(tb.buffer(), "abc\nef\n");
    }

    #[test]
    fn test_is_cursor_on_s() {
        // Cursor at the end: "hello world|" (index 11)
        let tb = TextBuffer::new_with_cursor("hello world█");
        let sub = tb.is_cursor_on_s("world").unwrap();
        assert_eq!(sub.s, "world");
        assert_eq!(sub.start, 6);

        // Cursor inside: "hello wo|rld" (index 8)
        let tb = TextBuffer::new_with_cursor("hello wo█rld");
        let sub = tb.is_cursor_on_s("world").unwrap();
        assert_eq!(sub.s, "world");
        assert_eq!(sub.start, 6);

        // Cursor at start of word: "hello |world" (index 6)
        let tb = TextBuffer::new_with_cursor("hello █world");
        let sub = tb.is_cursor_on_s("world").unwrap();
        assert_eq!(sub.s, "world");
        assert_eq!(sub.start, 6);

        // Cursor not touching/on it: "|hello world" (index 0)
        let tb = TextBuffer::new_with_cursor("█hello world");
        assert!(tb.is_cursor_on_s("world").is_none());

        // Empty word
        let tb = TextBuffer::new_with_cursor("hello █world");
        assert!(tb.is_cursor_on_s("").is_none());
    }

    #[test]
    fn test_toggle_case_at_cursor() {
        let mut tb = TextBuffer::new("Hello World");
        tb.move_to_start();
        tb.toggle_case_at_cursor();
        assert_eq!(tb.buffer(), "hello World");
        assert_eq!(tb.cursor_byte, 1);
        tb.toggle_case_at_cursor();
        assert_eq!(tb.buffer(), "hEllo World");
    }

    #[test]
    fn test_replace_and_delete_char() {
        let mut tb = TextBuffer::new("abcde");
        tb.move_to_start();
        tb.replace_char_at_cursor('X');
        assert_eq!(tb.buffer(), "Xbcde");

        tb.cursor_byte = 2; // on 'c'
        let del = tb.delete_char_at_cursor();
        assert_eq!(del, Some('c'));
        assert_eq!(tb.buffer(), "Xbde");

        let del_prev = tb.delete_char_before_cursor();
        assert_eq!(del_prev, Some('b'));
        assert_eq!(tb.buffer(), "Xde");
    }

    #[test]
    fn test_delete_and_yank_line() {
        let mut tb = TextBuffer::new("line 1\nline 2\nline 3");
        tb.cursor_byte = 7; // on "line 2"
        let yk = tb.yank_current_line();
        assert_eq!(yk, "line 2\n");

        let del = tb.delete_current_line();
        assert_eq!(del, "line 2\n");
        assert_eq!(tb.buffer(), "line 1\nline 3");
    }

    #[test]
    fn test_paste_str() {
        let mut tb = TextBuffer::new("foo bar");
        tb.cursor_byte = 2; // on second 'o' of foo
        tb.paste_str("XYZ", true, false);
        assert_eq!(tb.buffer(), "fooXYZ bar");

        let mut tb2 = TextBuffer::new("line 1\nline 2");
        tb2.move_to_start();
        tb2.paste_str("new line\n", true, true);
        assert_eq!(tb2.buffer(), "line 1\nnew line\nline 2");
    }

    #[test]
    fn test_paste_str_utf8_and_empty_linewise() {
        // Multi-byte UTF-8 charwise paste must land on a valid char boundary.
        let mut tb = TextBuffer::new("ab");
        tb.cursor_byte = 0;
        tb.paste_str("café", true, false);
        assert_eq!(tb.buffer(), "acaféb");
        assert!(tb.buffer().is_char_boundary(tb.cursor_byte));
        assert_eq!(&tb.buffer()[tb.cursor_byte..], "éb");

        // Linewise paste into empty buffer should not add a leading newline.
        let mut empty = TextBuffer::new("");
        empty.paste_str("hello\n", true, true);
        assert_eq!(empty.buffer(), "hello");
        assert_eq!(empty.cursor_byte, 0);
    }

    #[test]
    fn test_delete_last_line_and_clear_line() {
        let mut tb = TextBuffer::new("line 1\nline 2");
        tb.cursor_byte = 7; // on "line 2"
        let del = tb.delete_current_line();
        assert_eq!(del, "line 2\n");
        assert_eq!(tb.buffer(), "line 1");
        tb.paste_str(&del, true, true);
        assert_eq!(tb.buffer(), "line 1\nline 2");

        // `clear_current_line` (`cc` / `S`) preserves surrounding newlines.
        let mut tb2 = TextBuffer::new("line 1\nline 2\nline 3");
        tb2.cursor_byte = 7;
        let cleared = tb2.clear_current_line();
        assert_eq!(cleared, "line 2\n");
        assert_eq!(tb2.buffer(), "line 1\n\nline 3");
        assert_eq!(tb2.cursor_byte, 7);
    }

    #[test]
    fn test_replace_and_delete_chars_with_count() {
        let mut tb = TextBuffer::new("abcdef");
        tb.cursor_byte = 1;
        tb.replace_chars_at_cursor('Z', 3);
        assert_eq!(tb.buffer(), "aZZZef");
        assert_eq!(tb.cursor_byte, 3); // on last replaced char

        let mut tb2 = TextBuffer::new("abcdef");
        tb2.cursor_byte = 4; // on 'e'
        let del_before = tb2.delete_chars_before_cursor(3);
        assert_eq!(del_before, "bcd"); // forward order, not reversed
        assert_eq!(tb2.buffer(), "aef");
        assert_eq!(tb2.cursor_byte, 1);

        // `delete_chars_at_cursor` stops at newline.
        let mut tb3 = TextBuffer::new("ab\ncd");
        tb3.cursor_byte = 1;
        let del_at = tb3.delete_chars_at_cursor(5);
        assert_eq!(del_at, "b");
        assert_eq!(tb3.buffer(), "a\ncd");
    }

    #[test]
    fn test_delete_range_clears_selection() {
        let mut tb = TextBuffer::new("hello world");
        tb.set_selection_range(0..5, false);
        assert!(tb.selection_range().is_some());
        tb.delete_range(0..5);
        assert!(tb.selection_range().is_none());
        assert_eq!(tb.buffer(), " world");
    }
}

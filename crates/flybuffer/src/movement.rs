use crate::{TextBuffer, WordDelim};
use itertools::Itertools;
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

impl TextBuffer {
    pub fn move_left(&mut self) {
        if let Some(selection_range) = self.selection_range() {
            // When moving left with an active selection, move to the start of the selection and clear it.
            self.cursor_byte = selection_range.start;
            self.clear_selection();
            return;
        }
        self.clear_selection();

        self.cursor_byte = self.left_move_pos();
    }

    pub fn left_move_pos(&self) -> usize {
        // the previous grapheme boundary before the cursor
        self.buf
            .grapheme_indices(true)
            .take_while(|(i, _)| *i < self.cursor_byte)
            .last()
            .map_or(0, |(i, _)| i)
    }

    pub fn move_left_selection(&mut self) {
        self.start_selection_if_none();
        self.cursor_byte = self.left_move_pos();
    }

    pub fn move_right(&mut self) {
        if let Some(selection_range) = self.selection_range() {
            self.cursor_byte = selection_range.end;
            self.clear_selection();
            return;
        }
        self.clear_selection();
        self.cursor_byte = self.right_move_pos();
    }

    pub fn right_move_pos(&self) -> usize {
        // the next grapheme boundary after the cursor
        self.buf
            .grapheme_indices(true)
            .find(|(i, _)| *i > self.cursor_byte)
            .map_or(self.buf.len(), |(i, _)| i)
    }

    pub fn move_right_selection(&mut self) {
        self.start_selection_if_none();
        self.cursor_byte = self.right_move_pos();
    }

    pub(crate) fn move_one_word_left_pos(&self, delim: WordDelim) -> usize {
        if let Some("\n\n") = self
            .buf
            .get(self.cursor_byte.saturating_sub(2)..self.cursor_byte)
        {
            return self.cursor_byte - 1;
        }
        self.buf
            .char_indices()
            .rev()
            .skip_while(|(i, _)| *i >= self.cursor_byte)
            .skip_while(|(_, c)| delim.is_word_boundary(*c))
            .tuple_windows()
            .find_map(|((i, c), (_, next_c))| {
                if !delim.is_word_boundary(c) && delim.is_word_boundary(next_c) {
                    Some(i)
                } else {
                    None
                }
            })
            .unwrap_or(0)
    }

    pub fn move_one_word_left(&mut self, delim: WordDelim) {
        self.cursor_byte = self.move_one_word_left_pos(delim);
    }

    pub(crate) fn move_one_word_right_pos(&self, delim: WordDelim) -> usize {
        if let Some("\n\n") = self.buf.get(self.cursor_byte..self.cursor_byte + 2) {
            return self.cursor_byte + 1;
        }

        self.buf
            .char_indices()
            .skip_while(|(i, _)| *i < self.cursor_byte)
            .skip_while(|(_, c)| delim.is_word_boundary(*c))
            .find(|(_, c)| delim.is_word_boundary(*c))
            .map_or(self.buf.len(), |(i, _)| i)
    }

    pub fn move_one_word_right(&mut self, delim: WordDelim) {
        self.cursor_byte = self.move_one_word_right_pos(delim);
    }

    /// Extend the selection one whitespace-delimited word to the right with
    /// "smart" anchor adjustment: when the selection anchor sits in the middle
    /// of a word (i.e. the characters immediately on either side of the anchor
    /// are both non-whitespace) and the cursor is to the right of the anchor,
    /// move the anchor leftward to the start of that word instead of moving
    /// the cursor further right. This makes a sequence of Ctrl+Shift+Right
    /// presses from the middle of a word naturally select first the right
    /// half of the word, then the entire word, then continue extending word
    /// by word — without maintaining any extra state.
    pub fn move_right_one_word_whitespace_extend_selection(&mut self) {
        if let Some(anchor) = self.selection_byte
            && self.cursor_byte > anchor
            && Self::is_inside_word(&self.buf, anchor)
        {
            // Extend the anchor leftward to the start of the word it sits in.
            let mut new_anchor = anchor;
            for (i, c) in self.buf[..anchor].char_indices().rev() {
                if c.is_whitespace() {
                    break;
                }
                new_anchor = i;
            }
            self.selection_byte = Some(new_anchor);
        } else {
            self.start_selection_if_none();
            self.move_one_word_right(WordDelim::WhiteSpace);
        }
    }

    /// Extend the selection one whitespace-delimited word to the left with
    /// "smart" anchor adjustment: when the selection anchor sits in the middle
    /// of a word (i.e. the characters immediately on either side of the anchor
    /// are both non-whitespace) and the cursor is to the left of the anchor,
    /// move the anchor rightward to the end of that word instead of moving
    /// the cursor further left. This makes a sequence of Ctrl+Shift+Left
    /// presses from the middle of a word naturally select first the left
    /// half of the word, then the entire word, then continue extending word
    /// by word — without maintaining any extra state.
    pub fn move_left_one_word_whitespace_extend_selection(&mut self) {
        if let Some(anchor) = self.selection_byte
            && self.cursor_byte < anchor
            && Self::is_inside_word(&self.buf, anchor)
        {
            // Extend the anchor rightward to the end of the word it sits in.
            let new_anchor = self.buf[anchor..]
                .char_indices()
                .find(|(_, c)| c.is_whitespace())
                .map_or(self.buf.len(), |(i, _)| anchor + i);
            self.selection_byte = Some(new_anchor);
        } else {
            self.start_selection_if_none();
            self.move_one_word_left(WordDelim::WhiteSpace);
        }
    }

    /// Returns `true` when `pos` is strictly inside a word — that is, both the
    /// character immediately before `pos` and the character at `pos` exist and
    /// are non-whitespace.
    fn is_inside_word(buf: &str, pos: usize) -> bool {
        let prev_is_word = buf[..pos]
            .chars()
            .next_back()
            .is_some_and(|c| !c.is_whitespace());
        let next_is_word = buf[pos..]
            .chars()
            .next()
            .is_some_and(|c| !c.is_whitespace());
        prev_is_word && next_is_word
    }

    pub fn move_one_word_left_fine_grained(&mut self) {
        self.cursor_byte = self.fine_grained_word_left_pos();
    }

    pub fn move_one_word_right_fine_grained(&mut self) {
        self.cursor_byte = self.fine_grained_word_right_pos();
    }

    pub fn move_to_start(&mut self) {
        self.cursor_byte = 0;
    }

    #[allow(dead_code)]
    pub fn move_to_end(&mut self) {
        self.cursor_byte = self.buf.len();
    }

    pub fn move_end_of_line(&mut self) {
        self.cursor_byte = self
            .buf
            .char_indices()
            .skip_while(|(i, _)| *i < self.cursor_byte)
            .find_map(|(i, c)| if c == '\n' { Some(i) } else { None })
            .unwrap_or(self.buf.len());
    }

    pub fn move_start_of_line(&mut self) {
        self.cursor_byte = self
            .buf
            .char_indices()
            .rev()
            .skip_while(|(i, _)| *i >= self.cursor_byte)
            .find_map(|(i, c)| if c == '\n' { Some(i + 1) } else { None })
            .unwrap_or(0);
    }

    pub fn move_line_up(&mut self) {
        let (row, col) = self.cursor_2d_position();
        let target_row = row.max(1) - 1;

        self.move_to_cursor_pos(target_row, col);
    }

    pub fn move_line_down(&mut self) {
        let (row, col) = self.cursor_2d_position();
        let target_row = row + 1;

        self.move_to_cursor_pos(target_row, col);
    }

    fn move_to_cursor_pos(&mut self, target_row: usize, target_col: usize) {
        // Not a great implementation, but it works well for small buffers
        // tries to first go to target_row
        // then tries to get close to target_col
        let mut cur_row = 0;
        let mut cur_col = 0;
        // self.debug_buffer();
        for (i, grapheme) in self.buf.grapheme_indices(true) {
            self.cursor_byte = i;
            if cur_row == target_row && cur_col >= target_col {
                return;
            }
            if grapheme.contains('\n') {
                if cur_row == target_row {
                    return;
                }
                cur_row += 1;
                cur_col = 0;
            } else {
                cur_col += grapheme.width();
            }
        }
        self.cursor_byte = self.buf.len();
    }

    pub fn try_move_cursor_to_byte_pos(&mut self, byte_pos: usize, move_past_final_cell: bool) {
        if byte_pos >= self.buf.len().saturating_sub(1) && move_past_final_cell {
            self.cursor_byte = self.buf.len();
            return;
        }

        let mut pos = byte_pos.min(self.buf.len());
        while pos > 0 && !self.buf.is_char_boundary(pos) {
            pos -= 1;
        }
        self.cursor_byte = pos;
    }

    pub fn line_start_pos(&self) -> usize {
        self.buf
            .char_indices()
            .rev()
            .skip_while(|(i, _)| *i >= self.cursor_byte)
            .find_map(|(i, c)| if c == '\n' { Some(i + 1) } else { None })
            .unwrap_or(0)
    }

    pub fn line_end_pos(&self) -> usize {
        self.buf
            .char_indices()
            .skip_while(|(i, _)| *i < self.cursor_byte)
            .find_map(|(i, c)| if c == '\n' { Some(i) } else { None })
            .unwrap_or(self.buf.len())
    }

    pub fn first_non_whitespace_pos(&self) -> usize {
        let start = self.line_start_pos();
        let end = self.line_end_pos();
        self.buf[start..end]
            .char_indices()
            .find(|(_, c)| !c.is_whitespace())
            .map_or(start, |(i, _)| start + i)
    }

    pub fn move_first_non_whitespace(&mut self) {
        self.cursor_byte = self.first_non_whitespace_pos();
    }

    fn last_char_byte_pos(&self) -> usize {
        self.buf.char_indices().next_back().map_or(0, |(i, _)| i)
    }

    pub fn word_end_pos(&self, delim: WordDelim) -> usize {
        self.word_end_pos_from(self.cursor_byte, delim)
    }

    pub fn move_word_end(&mut self, delim: WordDelim) {
        self.cursor_byte = self.word_end_pos(delim);
    }

    fn word_end_pos_from(&self, from: usize, delim: WordDelim) -> usize {
        if from >= self.buf.len() {
            return self.buf.len();
        }
        let cur_char = self.buf[from..].chars().next().unwrap_or(' ');
        let cur_class = char_class_vim(cur_char, delim);

        let mut iter = self
            .buf
            .char_indices()
            .skip_while(|(i, _)| *i <= from)
            .peekable();

        let mut target_class = 0;
        let mut in_target_word = false;
        let mut prev_pos = from;

        if cur_class != 0
            && iter
                .peek()
                .is_some_and(|&(_, next_c)| char_class_vim(next_c, delim) == cur_class)
        {
            in_target_word = true;
            target_class = cur_class;
        }

        while let Some(&(i, c)) = iter.peek() {
            let cls = char_class_vim(c, delim);
            if !in_target_word {
                if cls != 0 {
                    in_target_word = true;
                    target_class = cls;
                    prev_pos = i;
                }
                iter.next();
            } else if cls == target_class {
                prev_pos = i;
                iter.next();
            } else {
                return prev_pos;
            }
        }
        if in_target_word {
            prev_pos
        } else {
            self.last_char_byte_pos()
        }
    }

    /// Compute the byte range for Vim `cw` / `cW` (including counts like `2cw`).
    ///
    /// Unlike `dw`, `cw` stops at the end of the current word without consuming
    /// trailing whitespace, and on a single-character word (or the last character
    /// of a word) it changes only that character instead of jumping to the next word.
    pub fn change_word_range(
        &self,
        delim: WordDelim,
        count: usize,
    ) -> Option<std::ops::Range<usize>> {
        if count == 0 || self.cursor_byte >= self.buf.len() {
            return None;
        }
        let start = self.cursor_byte;
        let first_char = self.buf[start..].chars().next()?;
        let first_class = char_class_vim(first_char, delim);

        if first_class == 0 {
            let mut ws_end = start;
            for (i, c) in self.buf[start..].char_indices() {
                if char_class_vim(c, delim) == 0 {
                    ws_end = start + i + c.len_utf8();
                } else {
                    break;
                }
            }
            if count == 1 || ws_end >= self.buf.len() {
                return Some(start..ws_end);
            }
            // Remaining count - 1 words starting at `ws_end`.
            let next_char = self.buf[ws_end..].chars().next()?;
            let next_class = char_class_vim(next_char, delim);
            let mut last_pos = ws_end;
            for (i, c) in self.buf[ws_end..].char_indices() {
                if char_class_vim(c, delim) == next_class {
                    last_pos = ws_end + i;
                } else {
                    break;
                }
            }
            for _ in 2..count {
                last_pos = self.word_end_pos_from(last_pos, delim);
            }
            let end = self.buf[last_pos..]
                .chars()
                .next()
                .map_or(self.buf.len(), |c| last_pos + c.len_utf8());
            return Some(start..end);
        }

        let mut last_pos = start;
        for (i, c) in self.buf[start..].char_indices() {
            if char_class_vim(c, delim) == first_class {
                last_pos = start + i;
            } else {
                break;
            }
        }
        for _ in 1..count {
            last_pos = self.word_end_pos_from(last_pos, delim);
        }
        let end = self.buf[last_pos..]
            .chars()
            .next()
            .map_or(self.buf.len(), |c| last_pos + c.len_utf8());
        Some(start..end)
    }

    pub fn prev_word_end_pos(&self, delim: WordDelim) -> usize {
        if self.cursor_byte == 0 || self.buf.is_empty() {
            return 0;
        }
        let clamped = if self.cursor_byte >= self.buf.len() {
            self.last_char_byte_pos()
        } else {
            self.cursor_byte
        };
        let cur_char = self.buf[clamped..].chars().next().unwrap_or(' ');
        let cur_class = char_class_vim(cur_char, delim);

        let mut iter = self
            .buf
            .char_indices()
            .rev()
            .skip_while(|(i, _)| *i >= self.cursor_byte)
            .peekable();

        if cur_class != 0 {
            while let Some(&(_, c)) = iter.peek() {
                if char_class_vim(c, delim) == cur_class {
                    iter.next();
                } else {
                    break;
                }
            }
        }

        while let Some(&(_, c)) = iter.peek() {
            if char_class_vim(c, delim) == 0 {
                iter.next();
            } else {
                break;
            }
        }

        iter.next().map(|(i, _)| i).unwrap_or(0)
    }

    pub fn move_prev_word_end(&mut self, delim: WordDelim) {
        self.cursor_byte = self.prev_word_end_pos(delim);
    }

    pub fn next_word_start_pos(&self, delim: WordDelim) -> usize {
        if self.cursor_byte >= self.buf.len() {
            return self.buf.len();
        }
        let cur_char = self.buf[self.cursor_byte..].chars().next().unwrap_or(' ');
        let cur_class = char_class_vim(cur_char, delim);
        let iter = self
            .buf
            .char_indices()
            .skip_while(|(i, _)| *i <= self.cursor_byte);

        let mut passed_cur_word = cur_class == 0;
        for (i, c) in iter {
            let cls = char_class_vim(c, delim);
            if !passed_cur_word {
                if cls != cur_class {
                    passed_cur_word = true;
                    if cls != 0 {
                        return i;
                    }
                }
            } else if cls != 0 {
                return i;
            }
        }
        self.buf.len()
    }

    pub fn move_next_word_start(&mut self, delim: WordDelim) {
        self.cursor_byte = self.next_word_start_pos(delim);
    }

    pub fn prev_word_start_pos(&self, delim: WordDelim) -> usize {
        if self.cursor_byte == 0 {
            return 0;
        }
        let iter = self
            .buf
            .char_indices()
            .rev()
            .skip_while(|(i, _)| *i >= self.cursor_byte);
        let mut first_word_char = None;
        let mut word_class = 0;
        let mut last_i = 0;
        for (i, c) in iter {
            let cls = char_class_vim(c, delim);
            if first_word_char.is_none() {
                if cls != 0 {
                    first_word_char = Some(i);
                    word_class = cls;
                    last_i = i;
                }
            } else if cls == word_class {
                last_i = i;
            } else {
                return last_i;
            }
        }
        if first_word_char.is_some() { last_i } else { 0 }
    }

    pub fn move_prev_word_start(&mut self, delim: WordDelim) {
        self.cursor_byte = self.prev_word_start_pos(delim);
    }

    pub fn find_char_forward_pos(&self, target: char) -> Option<usize> {
        let line_end = self.line_end_pos();
        if self.cursor_byte >= line_end {
            return None;
        }
        self.buf[self.cursor_byte..line_end]
            .char_indices()
            .skip(1)
            .find(|(_, c)| *c == target)
            .map(|(i, _)| self.cursor_byte + i)
    }

    pub fn find_char_forward(&mut self, target: char) -> bool {
        if let Some(pos) = self.find_char_forward_pos(target) {
            self.cursor_byte = pos;
            true
        } else {
            false
        }
    }

    pub fn find_char_backward_pos(&self, target: char) -> Option<usize> {
        let line_start = self.line_start_pos();
        if self.cursor_byte <= line_start {
            return None;
        }
        self.buf[line_start..self.cursor_byte]
            .char_indices()
            .rev()
            .find(|(_, c)| *c == target)
            .map(|(i, _)| line_start + i)
    }

    pub fn find_char_backward(&mut self, target: char) -> bool {
        if let Some(pos) = self.find_char_backward_pos(target) {
            self.cursor_byte = pos;
            true
        } else {
            false
        }
    }

    pub fn till_char_forward_pos(&self, target: char) -> Option<usize> {
        let line_end = self.line_end_pos();
        if self.cursor_byte >= line_end {
            return None;
        }
        let mut search_from = self.cursor_byte;
        loop {
            let found = self.buf[search_from..line_end]
                .char_indices()
                .skip(1)
                .find(|(_, c)| *c == target)
                .map(|(i, _)| search_from + i)?;
            let prev = self.buf[..found]
                .grapheme_indices(true)
                .next_back()
                .map(|(i, _)| i)?;
            if prev > self.cursor_byte {
                return Some(prev);
            }
            search_from = found;
        }
    }

    pub fn till_char_forward(&mut self, target: char) -> bool {
        if let Some(pos) = self.till_char_forward_pos(target) {
            self.cursor_byte = pos;
            true
        } else {
            false
        }
    }

    pub fn till_char_backward_pos(&self, target: char) -> Option<usize> {
        let line_start = self.line_start_pos();
        if self.cursor_byte <= line_start {
            return None;
        }
        let mut search_end = self.cursor_byte;
        loop {
            let found = self.buf[line_start..search_end]
                .char_indices()
                .rev()
                .find(|(_, c)| *c == target)
                .map(|(i, _)| line_start + i)?;
            let next = self.buf[found..]
                .grapheme_indices(true)
                .nth(1)
                .map(|(i, _)| found + i)?;
            if next < self.cursor_byte {
                return Some(next);
            }
            search_end = found;
        }
    }

    pub fn till_char_backward(&mut self, target: char) -> bool {
        if let Some(pos) = self.till_char_backward_pos(target) {
            self.cursor_byte = pos;
            true
        } else {
            false
        }
    }

    pub fn matching_pair_pos(&self) -> Option<usize> {
        let pairs = [('(', ')'), ('[', ']'), ('{', '}'), ('<', '>')];
        let find_pair = |c: char| -> Option<(char, char, bool)> {
            for &(open, close) in &pairs {
                if c == open {
                    return Some((open, close, true));
                } else if c == close {
                    return Some((open, close, false));
                }
            }
            None
        };

        let c = self.buf[self.cursor_byte..].chars().next()?;
        let start_pos = if find_pair(c).is_some() {
            self.cursor_byte
        } else {
            let line_end = self.line_end_pos();
            self.buf[self.cursor_byte..line_end]
                .char_indices()
                .find_map(|(i, c)| find_pair(c).map(|_| self.cursor_byte + i))?
        };

        let c = self.buf[start_pos..].chars().next()?;
        let (open, close, is_forward) = find_pair(c)?;

        if is_forward {
            let mut depth = 0;
            for (i, ch) in self.buf[start_pos..].char_indices() {
                if ch == open {
                    depth += 1;
                } else if ch == close {
                    depth -= 1;
                    if depth == 0 {
                        return Some(start_pos + i);
                    }
                }
            }
        } else {
            let mut depth = 0;
            let end_incl = start_pos + c.len_utf8();
            for (i, ch) in self.buf[..end_incl].char_indices().rev() {
                if ch == close {
                    depth += 1;
                } else if ch == open {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
            }
        }
        None
    }

    pub fn move_matching_pair(&mut self) -> bool {
        if let Some(pos) = self.matching_pair_pos() {
            self.cursor_byte = pos;
            true
        } else {
            false
        }
    }

    pub fn text_object_word_range(
        &self,
        inner: bool,
        delim: WordDelim,
    ) -> Option<std::ops::Range<usize>> {
        if self.buf.is_empty() {
            return None;
        }
        let cur = if self.cursor_byte >= self.buf.len() {
            self.last_char_byte_pos()
        } else {
            self.cursor_byte
        };
        let cur_char = self.buf[cur..].chars().next()?;
        let cls = char_class_vim(cur_char, delim);

        let mut start = cur;
        let cur_end = cur + cur_char.len_utf8();
        for (i, c) in self.buf[..cur_end].char_indices().rev() {
            if char_class_vim(c, delim) == cls {
                start = i;
            } else {
                break;
            }
        }

        let mut end = cur;
        for (i, c) in self.buf[cur..].char_indices() {
            if char_class_vim(c, delim) == cls {
                end = cur + i + c.len_utf8();
            } else {
                break;
            }
        }

        if !inner {
            if cls == 0 {
                // On whitespace: `aw` includes the following word.
                let ws_end = end;
                if let Some(next_c) = self.buf[ws_end..].chars().next() {
                    let next_cls = char_class_vim(next_c, delim);
                    for (i, c) in self.buf[ws_end..].char_indices() {
                        if char_class_vim(c, delim) == next_cls {
                            end = ws_end + i + c.len_utf8();
                        } else {
                            break;
                        }
                    }
                }
            } else {
                let word_end = end;
                let mut trailing_end = word_end;
                for (i, c) in self.buf[word_end..].char_indices() {
                    if c.is_whitespace() && c != '\n' {
                        trailing_end = word_end + i + c.len_utf8();
                    } else {
                        break;
                    }
                }
                if trailing_end > word_end {
                    end = trailing_end;
                } else {
                    // No trailing whitespace: include leading whitespace on the same line.
                    for (i, c) in self.buf[..start].char_indices().rev() {
                        if c.is_whitespace() && c != '\n' {
                            start = i;
                        } else {
                            break;
                        }
                    }
                }
            }
        }

        Some(start..end)
    }

    pub fn text_object_quotes_range(
        &self,
        quote: char,
        inner: bool,
    ) -> Option<std::ops::Range<usize>> {
        let line_start = self.line_start_pos();
        let line_end = self.line_end_pos();
        let line = &self.buf[line_start..line_end];
        let rel_cursor = self.cursor_byte.saturating_sub(line_start);

        let quote_positions: Vec<usize> = line
            .char_indices()
            .filter(|(_, c)| *c == quote)
            .map(|(i, _)| i)
            .collect();

        if quote_positions.len() < 2 {
            return None;
        }

        for window in quote_positions.chunks_exact(2) {
            let q1 = window[0];
            let q2 = window[1];
            if rel_cursor <= q2 {
                let start = if inner {
                    line_start + q1 + quote.len_utf8()
                } else {
                    line_start + q1
                };
                let end = if inner {
                    line_start + q2
                } else {
                    line_start + q2 + quote.len_utf8()
                };
                return Some(start..end);
            }
        }
        None
    }

    pub fn text_object_brackets_range(
        &self,
        open: char,
        close: char,
        inner: bool,
    ) -> Option<std::ops::Range<usize>> {
        if self.buf.is_empty() {
            return None;
        }
        let cur = if self.cursor_byte >= self.buf.len() {
            self.last_char_byte_pos()
        } else {
            self.cursor_byte
        };
        let cur_end = self.buf[cur..]
            .chars()
            .next()
            .map_or(cur, |c| cur + c.len_utf8());

        let mut depth = 0;
        let mut open_idx = None;
        for (i, c) in self.buf[..cur_end].char_indices().rev() {
            if c == close && i != cur {
                depth -= 1;
            } else if c == open {
                if depth == 0 {
                    open_idx = Some(i);
                    break;
                }
                depth += 1;
            }
        }
        // If not inside brackets, look forward on the current line (standard Vim behavior).
        let open_pos = match open_idx {
            Some(pos) => pos,
            None => {
                let line_end = self.line_end_pos();
                self.buf[cur..line_end]
                    .char_indices()
                    .find(|(_, c)| *c == open)
                    .map(|(i, _)| cur + i)?
            }
        };
        let mut depth = 0;
        let mut close_idx = None;
        for (i, c) in self.buf[open_pos..].char_indices() {
            if c == open {
                depth += 1;
            } else if c == close {
                depth -= 1;
                if depth == 0 {
                    close_idx = Some(open_pos + i);
                    break;
                }
            }
        }
        let close_pos = close_idx?;
        let start = if inner {
            open_pos + open.len_utf8()
        } else {
            open_pos
        };
        let end = if inner {
            close_pos
        } else {
            close_pos + close.len_utf8()
        };
        Some(start..end)
    }
}

fn char_class_vim(c: char, delim: WordDelim) -> u8 {
    match delim {
        WordDelim::WhiteSpace => {
            if c.is_whitespace() {
                0
            } else {
                1
            }
        }
        WordDelim::FineGrained => {
            if c.is_whitespace() {
                0
            } else if c.is_ascii_punctuation() || !c.is_alphanumeric() && c != '_' {
                1
            } else {
                2
            }
        }
    }
}

#[cfg(test)]
mod test_movement {
    use super::*;

    #[test]
    fn move_cursor_left() {
        let mut tb = TextBuffer::new("test 👩‍💻");
        assert_eq!(tb.cursor_byte, 16);
        tb.move_left();
        assert_eq!(tb.cursor_byte, 5);
        tb.move_left();
        tb.move_left();
        tb.move_left();
        tb.move_left();
        assert_eq!(tb.cursor_byte, 1);
        tb.move_left();
        assert_eq!(tb.cursor_byte, 0);
        tb.move_left();
        assert_eq!(tb.cursor_byte, 0);
    }

    #[test]
    fn move_cursor_right() {
        let mut tb = TextBuffer::new("test 👩‍💻");
        tb.move_left();
        tb.move_left();
        tb.move_left();
        assert_eq!(tb.cursor_byte, 3);
        tb.move_right();
        assert_eq!(tb.cursor_byte, 4);
        tb.move_right();
        assert_eq!(tb.cursor_byte, 5);
        tb.move_right();
        assert_eq!(tb.cursor_byte, 16);
        tb.move_right();
        assert_eq!(tb.cursor_byte, 16);
    }

    #[test]
    fn move_one_word_left() {
        let mut tb = TextBuffer::new("abc    def   asdfasdf");
        tb.move_end_of_line();
        tb.move_left();
        tb.move_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.cursor_byte, "abc    def   ".len());
        tb.move_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.cursor_byte, "abc    ".len());
        tb.move_one_word_left(WordDelim::WhiteSpace);
        assert_eq!(tb.cursor_byte, "".len());
    }

    #[test]
    fn move_one_word_right() {
        let mut tb = TextBuffer::new("  abc def");
        tb.move_to_start();
        tb.move_one_word_right(WordDelim::WhiteSpace);
        assert_eq!(tb.cursor_byte, "  abc".len());
        tb.move_one_word_right(WordDelim::WhiteSpace);
        assert_eq!(tb.cursor_byte, "  abc def".len());
    }

    #[test]
    fn move_right_one_word_extend_selection_smart_from_middle_of_word() {
        // Cursor in the middle of "abc": first press selects "bc", second press
        // grows the selection backward to include the whole word "abc",
        // subsequent presses continue extending word by word to the right.
        let mut tb = TextBuffer::new("abc def ghi");
        tb.cursor_byte = 1; // between 'a' and 'b'

        tb.move_right_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some(1));
        assert_eq!(tb.cursor_byte, 3);
        assert_eq!(tb.selected_text().as_deref(), Some("bc"));

        tb.move_right_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some(0));
        assert_eq!(tb.cursor_byte, 3);
        assert_eq!(tb.selected_text().as_deref(), Some("abc"));

        tb.move_right_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some(0));
        assert_eq!(tb.cursor_byte, "abc def".len());
        assert_eq!(tb.selected_text().as_deref(), Some("abc def"));

        tb.move_right_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some(0));
        assert_eq!(tb.cursor_byte, "abc def ghi".len());
        assert_eq!(tb.selected_text().as_deref(), Some("abc def ghi"));
    }

    #[test]
    fn move_right_one_word_extend_selection_from_start_of_word() {
        // Cursor at the start of "abc" (anchor would not be inside a word) —
        // behaves as a plain word-extending selection.
        let mut tb = TextBuffer::new("abc def");
        tb.move_to_start();
        tb.move_right_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some(0));
        assert_eq!(tb.cursor_byte, 3);
        tb.move_right_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some(0));
        assert_eq!(tb.cursor_byte, "abc def".len());
    }

    #[test]
    fn move_right_one_word_extend_selection_anchor_at_end_of_word() {
        // Anchor immediately after a word ('c' before, ' ' after) is not
        // "inside a word", so the cursor advances normally.
        let mut tb = TextBuffer::new("abc def");
        tb.cursor_byte = 3; // right after 'c'
        tb.move_right_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some(3));
        assert_eq!(tb.cursor_byte, "abc def".len());
        tb.move_right_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some(3));
        assert_eq!(tb.cursor_byte, "abc def".len());
    }

    #[test]
    fn move_left_one_word_extend_selection_smart_from_middle_of_word() {
        // Cursor in the middle of "ghi": first press selects "gh", second press
        // grows the selection forward to include the whole word "ghi",
        // subsequent presses continue extending word by word to the left.
        let mut tb = TextBuffer::new("abc def ghi");
        tb.cursor_byte = "abc def gh".len(); // between 'h' and 'i'

        tb.move_left_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some("abc def gh".len()));
        assert_eq!(tb.cursor_byte, "abc def ".len());
        assert_eq!(tb.selected_text().as_deref(), Some("gh"));

        tb.move_left_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some("abc def ghi".len()));
        assert_eq!(tb.cursor_byte, "abc def ".len());
        assert_eq!(tb.selected_text().as_deref(), Some("ghi"));

        tb.move_left_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some("abc def ghi".len()));
        assert_eq!(tb.cursor_byte, "abc ".len());
        assert_eq!(tb.selected_text().as_deref(), Some("def ghi"));

        tb.move_left_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some("abc def ghi".len()));
        assert_eq!(tb.cursor_byte, 0);
        assert_eq!(tb.selected_text().as_deref(), Some("abc def ghi"));
    }

    #[test]
    fn move_left_one_word_extend_selection_from_end_of_word() {
        // Cursor at the end of "ghi" (anchor would not be inside a word) —
        // behaves as a plain word-extending selection.
        let mut tb = TextBuffer::new("abc def");
        tb.move_end_of_line();
        tb.move_left_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some("abc def".len()));
        assert_eq!(tb.cursor_byte, "abc ".len());
        tb.move_left_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some("abc def".len()));
        assert_eq!(tb.cursor_byte, 0);
    }

    #[test]
    fn move_left_one_word_extend_selection_anchor_at_start_of_word() {
        // Anchor immediately before a word (' ' before, 'd' after) is not
        // "inside a word", so the cursor moves normally.
        let mut tb = TextBuffer::new("abc def");
        tb.cursor_byte = "abc ".len(); // right before 'd'
        tb.move_left_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some("abc ".len()));
        assert_eq!(tb.cursor_byte, 0);
        tb.move_left_one_word_whitespace_extend_selection();
        assert_eq!(tb.selection_byte(), Some("abc ".len()));
        assert_eq!(tb.cursor_byte, 0);
    }

    #[test]
    fn move_one_word_left_fine_grained_basic() {
        // Stops at punctuation boundaries (no slashes → full punctuation mode).
        let mut tb = TextBuffer::new("abc::def::ghi");
        tb.move_end_of_line();
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "abc::def::".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "abc::def".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "abc::".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "abc".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, 0);
    }

    #[test]
    fn move_one_word_right_fine_grained_basic() {
        // Stops at punctuation boundaries (no slashes → full punctuation mode).
        let mut tb = TextBuffer::new("abc::def::ghi");
        tb.move_to_start();
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "abc".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "abc::".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "abc::def".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "abc::def::".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "abc::def::ghi".len());
    }

    #[test]
    fn move_one_word_left_fine_grained_path() {
        // When the word contains slashes, only '/' and '\' are boundaries.
        let mut tb = TextBuffer::new("echo ./foo_bar/baz.jeb");
        tb.move_end_of_line();
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ./foo_bar/".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ./foo_bar".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ./".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "echo .".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ".len());
        // "echo" now has a slash to the right, so slash-only mode keeps it whole.
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, "echo".len());
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, 0);
    }

    #[test]
    fn move_one_word_right_fine_grained_path() {
        // When the word contains slashes, only '/' and '\' are boundaries.
        let mut tb = TextBuffer::new("echo ./foo_bar/baz.jeb");
        tb.move_to_start();
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "echo".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ".len());
        // "./" contains a slash → slash-only mode; '.' and 'f' have different classes
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "echo .".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ./".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ./foo_bar".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ./foo_bar/".len());
        // Slash still present to the left → slash-only mode; whole "baz.jeb" as one segment.
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "echo ./foo_bar/baz.jeb".len());
    }

    #[test]
    fn move_one_word_fine_grained_edge_cases() {
        // Empty buffer: both directions stay at 0.
        let mut tb = TextBuffer::new("");
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, 0);
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, 0);

        // Whitespace-only: left from end stops at start; right from start goes to end.
        let mut tb = TextBuffer::new("   ");
        tb.move_end_of_line();
        tb.move_one_word_left_fine_grained();
        assert_eq!(tb.cursor_byte, 0);
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "   ".len());

        // Starts/ends with punctuation.
        let mut tb = TextBuffer::new("::abc::");
        tb.move_to_start();
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "::".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "::abc".len());
        tb.move_one_word_right_fine_grained();
        assert_eq!(tb.cursor_byte, "::abc::".len());

        let mut tb2 = TextBuffer::new("::abc::");
        tb2.move_end_of_line();
        tb2.move_one_word_left_fine_grained();
        assert_eq!(tb2.cursor_byte, "::abc".len());
        tb2.move_one_word_left_fine_grained();
        assert_eq!(tb2.cursor_byte, "::".len());
        tb2.move_one_word_left_fine_grained();
        assert_eq!(tb2.cursor_byte, 0);
    }

    #[test]
    fn move_line_up() {
        let mut tb = TextBuffer::new("Line 1\nLine 2\nLine 3");
        tb.move_end_of_line();
        tb.move_line_up();
        assert_eq!(tb.cursor_byte, "Line 1\nLine 2".len());
        tb.move_line_up();
        assert_eq!(tb.cursor_byte, "Line 1".len());
    }

    #[test]
    fn move_line_down() {
        let mut tb = TextBuffer::new("Line 1\nLine 2\nLine 3");
        tb.move_to_start();
        tb.move_line_down();
        assert_eq!(tb.cursor_2d_position(), (1, 0));
        tb.move_right();
        tb.move_right();
        tb.move_right();
        tb.move_right();
        assert_eq!(tb.cursor_byte, "Line 1\nLine".len());
        tb.move_line_down();
        assert_eq!(tb.cursor_byte, "Line 1\nLine 2\nLine".len());
    }

    #[test]
    fn move_line_to_down_onto_empty_final_line() {
        let mut tb = TextBuffer::new("Line 1\nLine 2\n");
        tb.move_to_start();
        tb.move_line_down();
        assert_eq!(tb.cursor_2d_position(), (1, 0));
        tb.move_line_down();
        assert_eq!(tb.cursor_2d_position(), (2, 0));
        assert_eq!(tb.cursor_byte, "Line 1\nLine 2\n".len());
    }

    #[test]
    fn test_first_non_whitespace() {
        let mut tb = TextBuffer::new("   hello world");
        tb.move_end_of_line();
        tb.move_first_non_whitespace();
        assert_eq!(tb.cursor_byte, 3);

        let mut tb2 = TextBuffer::new("line 1\n    line 2");
        tb2.move_to_start();
        tb2.move_first_non_whitespace();
        assert_eq!(tb2.cursor_byte, 0);
        tb2.move_line_down();
        tb2.move_first_non_whitespace();
        assert_eq!(tb2.cursor_byte, 11);
    }

    #[test]
    fn test_vim_word_end_and_prev_end() {
        let mut tb = TextBuffer::new("abc def,ghi jkl");
        tb.move_to_start();
        tb.move_word_end(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 2); // 'c'
        tb.move_word_end(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 6); // 'f'
        tb.move_word_end(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 7); // ','
        tb.move_word_end(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 10); // 'i'
        tb.move_prev_word_end(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 7); // ','
        tb.move_prev_word_end(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 6); // 'f'
    }

    #[test]
    fn test_vim_next_word_and_prev_word_start() {
        let mut tb = TextBuffer::new("hello, world! 123");
        tb.move_to_start();
        tb.move_next_word_start(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 5); // ','
        tb.move_next_word_start(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 7); // 'w'
        tb.move_prev_word_start(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 5); // ','
        tb.move_prev_word_start(WordDelim::FineGrained);
        assert_eq!(tb.cursor_byte, 0); // 'h'
    }

    #[test]
    fn test_find_and_till_char() {
        let mut tb = TextBuffer::new("foo bar baz qux");
        tb.move_to_start();
        assert!(tb.find_char_forward('b'));
        assert_eq!(tb.cursor_byte, 4); // first 'b'
        assert!(tb.find_char_forward('b'));
        assert_eq!(tb.cursor_byte, 8); // second 'b'
        assert!(tb.find_char_backward('o'));
        assert_eq!(tb.cursor_byte, 2); // second 'o'
        assert!(tb.till_char_forward('a'));
        assert_eq!(tb.cursor_byte, 4); // before 'a' in 'bar'
    }

    #[test]
    fn test_matching_pair() {
        let mut tb = TextBuffer::new("fn(x, [y, {z}])");
        tb.move_to_start();
        assert!(tb.move_matching_pair());
        assert_eq!(tb.cursor_byte, 14); // matching ')'
        assert!(tb.move_matching_pair());
        assert_eq!(tb.cursor_byte, 2); // back to '('

        tb.try_move_cursor_to_byte_pos(6, false); // on '['
        assert!(tb.move_matching_pair());
        assert_eq!(tb.cursor_byte, 13); // matching ']'
    }

    #[test]
    fn test_text_objects() {
        let tb = TextBuffer::new("hello \"foo bar\" world");
        let tb_inside_quotes = TextBuffer {
            buf: tb.buf.clone(),
            cursor_byte: 8, // inside "foo bar"
            selection_byte: None,
            undo_redo: tb.undo_redo,
        };
        let inner_q = tb_inside_quotes
            .text_object_quotes_range('"', true)
            .unwrap();
        assert_eq!(&tb_inside_quotes.buf[inner_q], "foo bar");
        let around_q = tb_inside_quotes
            .text_object_quotes_range('"', false)
            .unwrap();
        assert_eq!(&tb_inside_quotes.buf[around_q], "\"foo bar\"");

        let tb_brack = TextBuffer::new("call(arg1, arg2)");
        let tb_inside_paren = TextBuffer {
            buf: tb_brack.buf.clone(),
            cursor_byte: 6, // on 'a' of arg1
            selection_byte: None,
            undo_redo: tb_brack.undo_redo,
        };
        let inner_p = tb_inside_paren
            .text_object_brackets_range('(', ')', true)
            .unwrap();
        assert_eq!(&tb_inside_paren.buf[inner_p], "arg1, arg2");
    }

    #[test]
    fn test_vim_utf8_and_empty_buffer_safety() {
        // Empty buffer must not panic on text objects or word motions.
        let mut empty = TextBuffer::new("");
        assert_eq!(empty.text_object_brackets_range('(', ')', true), None);
        assert_eq!(
            empty.text_object_word_range(true, WordDelim::FineGrained),
            None
        );
        assert_eq!(empty.word_end_pos(WordDelim::FineGrained), 0);
        assert_eq!(empty.prev_word_end_pos(WordDelim::FineGrained), 0);
        empty.move_word_end(WordDelim::FineGrained);
        assert_eq!(empty.cursor_byte, 0);

        // Multi-byte UTF-8 at end of buffer must stay on char boundaries.
        let tb = TextBuffer::new("echo café 🚀");
        assert!(
            tb.buf
                .is_char_boundary(tb.word_end_pos(WordDelim::FineGrained))
        );
        assert!(
            tb.buf
                .is_char_boundary(tb.prev_word_end_pos(WordDelim::FineGrained))
        );
        let r = tb
            .text_object_word_range(true, WordDelim::FineGrained)
            .unwrap();
        assert_eq!(&tb.buf[r], "🚀");

        let tb_parens = TextBuffer::new("(café)");
        let tb_on_e = TextBuffer {
            buf: tb_parens.buf.clone(),
            cursor_byte: "(".len() + "caf".len(), // on 'é' (2-byte UTF-8)
            selection_byte: None,
            undo_redo: tb_parens.undo_redo,
        };
        let inner = tb_on_e.text_object_brackets_range('(', ')', true).unwrap();
        assert_eq!(&tb_on_e.buf[inner], "café");
        let word = tb_on_e
            .text_object_word_range(true, WordDelim::FineGrained)
            .unwrap();
        assert_eq!(&tb_on_e.buf[word], "café");
    }

    #[test]
    fn test_text_object_around_word_multiple_spaces_and_trailing_word() {
        let mut tb = TextBuffer::new("foo   bar");
        tb.cursor_byte = 0;
        let aw_first = tb
            .text_object_word_range(false, WordDelim::FineGrained)
            .unwrap();
        assert_eq!(&tb.buf[aw_first], "foo   ");

        // On last word (no trailing spaces), `aw` includes leading spaces.
        tb.cursor_byte = 6;
        let aw_last = tb
            .text_object_word_range(false, WordDelim::FineGrained)
            .unwrap();
        assert_eq!(&tb.buf[aw_last], "   bar");

        // `iW` / `aW` treat punctuation as part of the WORD.
        let mut tb2 = TextBuffer::new("echo foo-bar.baz  next");
        tb2.cursor_byte = 6;
        let big_iw = tb2
            .text_object_word_range(true, WordDelim::WhiteSpace)
            .unwrap();
        assert_eq!(&tb2.buf[big_iw], "foo-bar.baz");
        let big_aw = tb2
            .text_object_word_range(false, WordDelim::WhiteSpace)
            .unwrap();
        assert_eq!(&tb2.buf[big_aw], "foo-bar.baz  ");
    }

    #[test]
    fn test_text_object_brackets_seeks_forward_on_line() {
        let mut tb = TextBuffer::new("echo (hello world)");
        tb.cursor_byte = 0;
        let inner = tb.text_object_brackets_range('(', ')', true).unwrap();
        assert_eq!(&tb.buf[inner], "hello world");
    }

    #[test]
    fn test_till_char_advances_on_repeat() {
        let mut tb = TextBuffer::new("ababa");
        tb.cursor_byte = 0;
        assert!(tb.till_char_forward('a'));
        assert_eq!(tb.cursor_byte, 1);
        // Repeating `ta` must advance to the next 'a', not stay stuck at 1.
        assert!(tb.till_char_forward('a'));
        assert_eq!(tb.cursor_byte, 3);
        assert!(!tb.till_char_forward('a'));
    }

    #[test]
    fn test_change_word_range() {
        // Single-char word: `cw` must only change 'a', not "a b".
        let mut tb = TextBuffer::new("a b c");
        tb.cursor_byte = 0;
        let r = tb.change_word_range(WordDelim::FineGrained, 1).unwrap();
        assert_eq!(&tb.buf[r], "a");

        // Count `2cw` changes two words without trailing space.
        let r2 = tb.change_word_range(WordDelim::FineGrained, 2).unwrap();
        assert_eq!(&tb.buf[r2], "a b");

        // End of a multi-char word: `cw` changes only the last char.
        let mut tb2 = TextBuffer::new("foo bar");
        tb2.cursor_byte = 2; // on second 'o'
        let r_last = tb2.change_word_range(WordDelim::FineGrained, 1).unwrap();
        assert_eq!(&tb2.buf[r_last], "o");

        // On whitespace: `cw` changes the whitespace run.
        tb2.cursor_byte = 3;
        let r_ws = tb2.change_word_range(WordDelim::FineGrained, 1).unwrap();
        assert_eq!(&tb2.buf[r_ws], " ");

        // `cW` spans punctuation.
        let mut tb3 = TextBuffer::new("foo,bar baz");
        tb3.cursor_byte = 0;
        let r_big = tb3.change_word_range(WordDelim::WhiteSpace, 1).unwrap();
        assert_eq!(&tb3.buf[r_big], "foo,bar");
    }
}

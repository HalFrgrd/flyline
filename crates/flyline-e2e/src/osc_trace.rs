//! Minimal VT cursor/scroll simulator for tracing OSC 133 / OSC 633 shell
//! integration marks directly in a captured `pty.raw` byte stream.

/// A single OSC 133 or OSC 633 mark observed in a raw PTY stream along with
/// the cursor position and screen line text at the instant it was emitted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OscMark {
    /// Byte offset in the raw PTY stream where the OSC sequence began.
    pub byte_offset: usize,
    /// Raw OSC payload between `ESC ]` and `ST`/`BEL` (e.g. `"133;B"`).
    pub payload: String,
    /// OSC number (`133` or `633`).
    pub protocol: u16,
    /// Semantic prompt mark kind (`'A'`, `'B'`, `'C'`, `'D'`, `'E'`, `'P'`, ...).
    pub kind: char,
    /// 0-based screen row when the OSC mark was emitted.
    pub screen_row: usize,
    /// 0-based absolute row (`scrollback_len + screen_row`) when emitted.
    pub abs_row: usize,
    /// 0-based column when the OSC mark was emitted.
    pub col: usize,
    /// Trimmed text on `screen_row` at the instant the OSC mark was emitted.
    pub row_text: String,
}

/// Result of replaying a raw PTY stream through the lightweight VT tracker.
#[derive(Debug, Clone)]
pub struct OscTrace {
    pub marks: Vec<OscMark>,
    /// All lines accumulated in scrollback followed by the final screen rows.
    pub all_lines: Vec<String>,
}

impl OscTrace {
    /// Replay `raw_bytes` in a `cols x rows` virtual screen and capture every
    /// OSC 133 / OSC 633 sequence along with its coordinates.
    pub fn parse(raw_bytes: &[u8], cols: u16, rows: u16) -> Self {
        let mut vt = VtTracker::new(usize::from(cols).max(1), usize::from(rows).max(1));
        vt.feed(raw_bytes);
        vt.finish()
    }

    /// Return the final text of `abs_row` (across scrollback + final screen).
    pub fn final_line(&self, abs_row: usize) -> &str {
        self.all_lines.get(abs_row).map_or("", String::as_str)
    }

    /// Filter recorded marks by `(protocol, kind)`.
    pub fn marks_of(&self, protocol: u16, kind: char) -> Vec<&OscMark> {
        self.marks
            .iter()
            .filter(|m| m.protocol == protocol && m.kind == kind)
            .collect()
    }

    /// Human-readable diagnostic dump of all captured OSC marks.
    pub fn dump(&self) -> String {
        let mut out = String::new();
        for (idx, m) in self.marks.iter().enumerate() {
            out.push_str(&format!(
                "  #{idx:02} @{:<6} OSC {:<40} screen=({},{}) abs_row={} row={:?} final={:?}\n",
                m.byte_offset,
                m.payload,
                m.screen_row,
                m.col,
                m.abs_row,
                m.row_text,
                self.final_line(m.abs_row),
            ));
        }
        out
    }
}

struct VtTracker {
    cols: usize,
    rows: usize,
    grid: Vec<Vec<char>>,
    scrollback: Vec<String>,
    row: usize,
    col: usize,
    saved: (usize, usize),
    pending_wrap: bool,
    marks: Vec<OscMark>,
}

impl VtTracker {
    fn new(cols: usize, rows: usize) -> Self {
        Self {
            cols,
            rows,
            grid: vec![vec![' '; cols]; rows],
            scrollback: Vec::new(),
            row: 0,
            col: 0,
            saved: (0, 0),
            pending_wrap: false,
            marks: Vec::new(),
        }
    }

    fn row_string(cells: &[char]) -> String {
        cells
            .iter()
            .collect::<String>()
            .trim_end_matches(' ')
            .to_string()
    }

    fn newline(&mut self) {
        self.pending_wrap = false;
        if self.row + 1 < self.rows {
            self.row += 1;
        } else {
            let evicted = self.grid.remove(0);
            self.scrollback.push(Self::row_string(&evicted));
            self.grid.push(vec![' '; self.cols]);
        }
    }

    fn put_char(&mut self, ch: char) {
        if self.pending_wrap {
            self.col = 0;
            self.newline();
        }
        if self.row < self.rows && self.col < self.cols {
            self.grid[self.row][self.col] = ch;
        }
        if self.col + 1 >= self.cols {
            self.pending_wrap = true;
        } else {
            self.col += 1;
        }
    }

    fn record_osc(&mut self, byte_offset: usize, payload: &str) {
        let (protocol, rest) = if let Some(rest) = payload.strip_prefix("133;") {
            (133u16, rest)
        } else if let Some(rest) = payload.strip_prefix("633;") {
            (633u16, rest)
        } else {
            return;
        };
        let Some(kind) = rest.chars().next() else {
            return;
        };
        self.marks.push(OscMark {
            byte_offset,
            payload: payload.to_string(),
            protocol,
            kind,
            screen_row: self.row,
            abs_row: self.scrollback.len() + self.row,
            col: self.col,
            row_text: Self::row_string(&self.grid[self.row]),
        });
    }

    fn handle_csi(&mut self, params: &str, final_byte: u8) {
        // Ignore private/intermediate-prefixed CSI sequences (e.g. `?2026h`, `>c`, `=5u`).
        if params.starts_with(['?', '>', '=', '<']) {
            return;
        }
        let parsed: Vec<usize> = if params.is_empty() {
            Vec::new()
        } else {
            params
                .split(';')
                .map(|part| part.parse::<usize>().unwrap_or(0))
                .collect()
        };
        let p0 = |default: usize| -> usize {
            parsed
                .first()
                .copied()
                .filter(|&v| v > 0)
                .unwrap_or(default)
        };
        let p1 = |default: usize| -> usize {
            parsed.get(1).copied().filter(|&v| v > 0).unwrap_or(default)
        };

        match final_byte {
            b'A' => {
                self.pending_wrap = false;
                self.row = self.row.saturating_sub(p0(1));
            }
            b'B' => {
                self.pending_wrap = false;
                self.row = (self.row + p0(1)).min(self.rows - 1);
            }
            b'C' => {
                self.pending_wrap = false;
                self.col = (self.col + p0(1)).min(self.cols - 1);
            }
            b'D' => {
                self.pending_wrap = false;
                self.col = self.col.saturating_sub(p0(1));
            }
            b'E' => {
                self.pending_wrap = false;
                self.row = (self.row + p0(1)).min(self.rows - 1);
                self.col = 0;
            }
            b'F' => {
                self.pending_wrap = false;
                self.row = self.row.saturating_sub(p0(1));
                self.col = 0;
            }
            b'G' | b'`' => {
                self.pending_wrap = false;
                self.col = p0(1).saturating_sub(1).min(self.cols - 1);
            }
            b'd' => {
                self.pending_wrap = false;
                self.row = p0(1).saturating_sub(1).min(self.rows - 1);
            }
            b'H' | b'f' => {
                self.pending_wrap = false;
                self.row = p0(1).saturating_sub(1).min(self.rows - 1);
                self.col = p1(1).saturating_sub(1).min(self.cols - 1);
            }
            b'J' => {
                let mode = parsed.first().copied().unwrap_or(0);
                match mode {
                    0 => {
                        for cell in &mut self.grid[self.row][self.col..] {
                            *cell = ' ';
                        }
                        for r in (self.row + 1)..self.rows {
                            self.grid[r].fill(' ');
                        }
                    }
                    1 => {
                        for r in 0..self.row {
                            self.grid[r].fill(' ');
                        }
                        let end = (self.col + 1).min(self.cols);
                        for cell in &mut self.grid[self.row][..end] {
                            *cell = ' ';
                        }
                    }
                    2 | 3 => {
                        for r in 0..self.rows {
                            self.grid[r].fill(' ');
                        }
                    }
                    _ => {}
                }
            }
            b'K' => {
                let mode = parsed.first().copied().unwrap_or(0);
                match mode {
                    0 => {
                        for cell in &mut self.grid[self.row][self.col..] {
                            *cell = ' ';
                        }
                    }
                    1 => {
                        let end = (self.col + 1).min(self.cols);
                        for cell in &mut self.grid[self.row][..end] {
                            *cell = ' ';
                        }
                    }
                    2 => self.grid[self.row].fill(' '),
                    _ => {}
                }
            }
            b'X' => {
                let n = p0(1);
                let end = (self.col + n).min(self.cols);
                for cell in &mut self.grid[self.row][self.col..end] {
                    *cell = ' ';
                }
            }
            b'L' => {
                let n = p0(1).min(self.rows - self.row);
                for _ in 0..n {
                    self.grid.pop();
                    self.grid.insert(self.row, vec![' '; self.cols]);
                }
            }
            b'M' => {
                let n = p0(1).min(self.rows - self.row);
                for _ in 0..n {
                    self.grid.remove(self.row);
                    self.grid.push(vec![' '; self.cols]);
                }
            }
            b'S' => {
                let n = p0(1);
                for _ in 0..n {
                    let evicted = self.grid.remove(0);
                    self.scrollback.push(Self::row_string(&evicted));
                    self.grid.push(vec![' '; self.cols]);
                }
            }
            b's' => {
                self.saved = (self.row, self.col);
            }
            b'u' => {
                self.pending_wrap = false;
                self.row = self.saved.0.min(self.rows - 1);
                self.col = self.saved.1.min(self.cols - 1);
            }
            _ => {}
        }
    }

    fn feed(&mut self, data: &[u8]) {
        let mut i = 0;
        let len = data.len();

        while i < len {
            let b = data[i];
            if b == 0x1b {
                let esc_start = i;
                if i + 1 >= len {
                    break;
                }
                match data[i + 1] {
                    b'[' => {
                        i += 2;
                        let param_start = i;
                        while i < len && !(0x40..=0x7e).contains(&data[i]) {
                            i += 1;
                        }
                        if i < len {
                            let params = String::from_utf8_lossy(&data[param_start..i]);
                            let final_byte = data[i];
                            i += 1;
                            self.handle_csi(&params, final_byte);
                        }
                    }
                    b']' => {
                        i += 2;
                        let payload_start = i;
                        let mut payload_end = len;
                        while i < len {
                            if data[i] == 0x07 {
                                payload_end = i;
                                i += 1;
                                break;
                            }
                            if data[i] == 0x1b && i + 1 < len && data[i + 1] == b'\\' {
                                payload_end = i;
                                i += 2;
                                break;
                            }
                            i += 1;
                        }
                        let payload = String::from_utf8_lossy(&data[payload_start..payload_end]);
                        self.record_osc(esc_start, &payload);
                    }
                    b'P' | b'_' | b'^' | b'X' => {
                        i += 2;
                        while i < len {
                            if data[i] == 0x1b && i + 1 < len && data[i + 1] == b'\\' {
                                i += 2;
                                break;
                            }
                            i += 1;
                        }
                    }
                    b'7' => {
                        self.saved = (self.row, self.col);
                        i += 2;
                    }
                    b'8' => {
                        self.pending_wrap = false;
                        self.row = self.saved.0.min(self.rows - 1);
                        self.col = self.saved.1.min(self.cols - 1);
                        i += 2;
                    }
                    b'M' => {
                        self.pending_wrap = false;
                        self.row = self.row.saturating_sub(1);
                        i += 2;
                    }
                    b'(' | b')' | b'*' | b'+' => {
                        i = (i + 3).min(len);
                    }
                    _ => {
                        i += 2;
                    }
                }
            } else if b == b'\r' {
                self.pending_wrap = false;
                self.col = 0;
                i += 1;
            } else if b == b'\n' || b == 0x0b || b == 0x0c {
                self.newline();
                i += 1;
            } else if b == 0x08 {
                self.pending_wrap = false;
                self.col = self.col.saturating_sub(1);
                i += 1;
            } else if b == b'\t' {
                self.pending_wrap = false;
                self.col = ((self.col / 8 + 1) * 8).min(self.cols - 1);
                i += 1;
            } else if b < 0x20 || b == 0x7f {
                i += 1;
            } else {
                // Decode a single UTF-8 scalar value from the next 1..=4 bytes so
                // scanning stays O(N) and an invalid byte later in the stream never
                // swallows preceding control/ESC sequences.
                let chunk = &data[i..(i + 4).min(len)];
                let valid_len = match std::str::from_utf8(chunk) {
                    Ok(_) => chunk.len(),
                    Err(err) => err.valid_up_to(),
                };
                if valid_len > 0 {
                    let ch = std::str::from_utf8(&chunk[..valid_len])
                        .unwrap()
                        .chars()
                        .next()
                        .unwrap();
                    self.put_char(ch);
                    i += ch.len_utf8();
                } else {
                    i += 1;
                }
            }
        }
    }

    fn finish(mut self) -> OscTrace {
        for r in &self.grid {
            self.scrollback.push(Self::row_string(r));
        }
        OscTrace {
            marks: self.marks,
            all_lines: self.scrollback,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_decsc_decrc_and_prompt_coordinates() {
        let raw = concat!(
            "PROMPT> echo hi",
            "\x1b7\x1b[1G\x1b]133;A;aid=1\x1b\\\x1b8",
            "\x1b7\x1b[9G\x1b]133;B\x1b\\\x1b8",
            "\r\n\x1b]133;C\x1b\\",
            "hi\r\n",
            "\x1b]133;D;0;aid=1\x1b\\",
        );
        let trace = OscTrace::parse(raw.as_bytes(), 40, 8);
        assert_eq!(trace.marks.len(), 4);
        assert_eq!(trace.marks[0].kind, 'A');
        assert_eq!((trace.marks[0].abs_row, trace.marks[0].col), (0, 0));
        assert_eq!(trace.marks[0].row_text, "PROMPT> echo hi");

        assert_eq!(trace.marks[1].kind, 'B');
        assert_eq!((trace.marks[1].abs_row, trace.marks[1].col), (0, 8));

        assert_eq!(trace.marks[2].kind, 'C');
        assert_eq!((trace.marks[2].abs_row, trace.marks[2].col), (1, 0));

        assert_eq!(trace.marks[3].kind, 'D');
        assert_eq!((trace.marks[3].abs_row, trace.marks[3].col), (2, 0));
    }

    #[test]
    fn pending_wrap_handles_missing_newline_marker_trick() {
        // Width 20: printing 20 chars at col 0 sets pending_wrap without scrolling;
        // CR + EL(0) clears row 0. When starting at col 5 ("NO_NL"), 20 chars wraps
        // onto row 1 and CR + EL(0) clears row 1, leaving row 0 intact.
        let marker = "[nl]";
        let spaces = " ".repeat(20 - marker.len());
        let raw = format!(
            "NO_NL\x1b]133;D;0\x1b\\{marker}{spaces}\r\x1b[KPROMPT> \x1b7\x1b[1G\x1b]133;A\x1b\\\x1b8"
        );
        let trace = OscTrace::parse(raw.as_bytes(), 20, 6);
        assert_eq!(trace.marks.len(), 2);
        assert_eq!(
            (
                trace.marks[0].kind,
                trace.marks[0].abs_row,
                trace.marks[0].col
            ),
            ('D', 0, 5)
        );
        assert_eq!(
            (
                trace.marks[1].kind,
                trace.marks[1].abs_row,
                trace.marks[1].col
            ),
            ('A', 1, 0)
        );
        assert_eq!(trace.final_line(0), "NO_NL[nl]");
        assert_eq!(trace.final_line(1), "PROMPT>");
    }

    #[test]
    fn invalid_utf8_later_in_stream_does_not_swallow_osc_marks() {
        let mut raw = Vec::new();
        raw.extend_from_slice(b"PROMPT> \x1b7\x1b[1G\x1b]133;A\x1b\\\x1b8\r\n");
        raw.extend_from_slice(&[0xff, 0xfe]);
        raw.extend_from_slice(b"\x1b]133;C\x1b\\");
        let trace = OscTrace::parse(&raw, 40, 6);
        assert_eq!(trace.marks.len(), 2);
        assert_eq!(
            (
                trace.marks[0].kind,
                trace.marks[0].abs_row,
                trace.marks[0].col
            ),
            ('A', 0, 0)
        );
        assert_eq!(
            (
                trace.marks[1].kind,
                trace.marks[1].abs_row,
                trace.marks[1].col
            ),
            ('C', 1, 0)
        );
    }
}

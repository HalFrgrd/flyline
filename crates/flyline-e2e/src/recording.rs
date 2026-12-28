//! Deserialization and frame reconstruction for `evp` `.json` recordings
//! and `.stats` outputs.

use anyhow::{Context, Result, bail};
use serde::Deserialize;

/// Bit positions for [`CellSnap::flags`], matching `evp::recording::style_flags`.
#[allow(dead_code)]
pub mod style_flags {
    pub const BOLD: u8 = 1 << 0;
    pub const ITALIC: u8 = 1 << 1;
    pub const UNDERLINE: u8 = 1 << 2;
    pub const INVERSE: u8 = 1 << 3;
    pub const STRIKETHROUGH: u8 = 1 << 4;
    pub const DIM: u8 = 1 << 5;
}

/// A single rendered terminal cell captured by `evp` (`libghostty-vt`).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CellSnap {
    pub text: String,
    pub fg: [u8; 3],
    pub bg: [u8; 3],
    pub flags: u8,
}

#[allow(dead_code)]
impl CellSnap {
    pub fn is_bold(&self) -> bool {
        self.flags & style_flags::BOLD != 0
    }

    pub fn is_italic(&self) -> bool {
        self.flags & style_flags::ITALIC != 0
    }

    pub fn is_underline(&self) -> bool {
        self.flags & style_flags::UNDERLINE != 0
    }

    pub fn is_inverse(&self) -> bool {
        self.flags & style_flags::INVERSE != 0
    }

    pub fn is_strikethrough(&self) -> bool {
        self.flags & style_flags::STRIKETHROUGH != 0
    }

    pub fn is_dim(&self) -> bool {
        self.flags & style_flags::DIM != 0
    }
}

/// Observed termination status of the spawned PTY child shell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ChildExitStatus {
    Exited { code: i32 },
    Signaled { signal: i32 },
    KilledByEvp,
}

/// A single cell diff entry in a diff frame.
#[derive(Debug, Clone, Deserialize)]
pub struct CellChange {
    pub idx: u32,
    pub cell: CellSnap,
}

/// Either a full keyframe or a cell diff against the preceding frame.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Frame {
    Key {
        t_ms: u32,
        #[serde(default)]
        cols: Option<u16>,
        #[serde(default)]
        rows: Option<u16>,
        cursor: Option<(u16, u16)>,
        default_fg: [u8; 3],
        default_bg: [u8; 3],
        cells: Vec<CellSnap>,
    },
    Diff {
        t_ms: u32,
        cursor: Option<(u16, u16)>,
        default_fg: [u8; 3],
        default_bg: [u8; 3],
        changes: Vec<CellChange>,
    },
}

/// Subset of `evp`'s JSON recording schema needed by E2E assertions.
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct Recording {
    pub cols: u16,
    pub rows: u16,
    pub framerate: u32,
    #[serde(default)]
    pub child_exit_status: Option<ChildExitStatus>,
    #[serde(default)]
    pub wait_timeouts: u64,
    pub frames: Vec<Frame>,
}

/// Subset of `evp`'s `.stats` JSON output.
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)]
pub struct RunStats {
    #[serde(default)]
    pub expected_frames: u64,
    #[serde(default)]
    pub captured_frames: u64,
    #[serde(default)]
    pub wait_timeouts: u64,
    #[serde(default)]
    pub child_exit_status: Option<ChildExitStatus>,
    #[serde(default)]
    pub wall_ms: u128,
}

/// Dense reconstructed terminal frame at a single point in time.
#[derive(Debug, Clone)]
#[allow(dead_code)]
pub struct ScreenFrame {
    pub t_ms: u32,
    pub cols: u16,
    pub rows: u16,
    pub cursor: Option<(u16, u16)>,
    pub default_fg: [u8; 3],
    pub default_bg: [u8; 3],
    pub cells: Vec<CellSnap>,
}

impl Recording {
    /// Parse a JSON recording produced by `evp`.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self> {
        serde_json::from_slice(bytes).context("failed to parse evp JSON recording")
    }

    /// Reconstruct every frame in order, tracking mid-stream resizes.
    pub fn reconstruct_all(&self) -> Result<Vec<ScreenFrame>> {
        let mut out = Vec::with_capacity(self.frames.len());
        let mut cur_cols = self.cols;
        let mut cur_rows = self.rows;
        let mut cur_cells: Option<Vec<CellSnap>> = None;

        for (i, frame) in self.frames.iter().enumerate() {
            match frame {
                Frame::Key {
                    t_ms,
                    cols,
                    rows,
                    cursor,
                    default_fg,
                    default_bg,
                    cells,
                } => {
                    cur_cols = cols.unwrap_or(self.cols);
                    cur_rows = rows.unwrap_or(self.rows);
                    let expected = usize::from(cur_cols) * usize::from(cur_rows);
                    if cells.len() != expected {
                        bail!(
                            "frame {i}: keyframe has {} cells, expected {expected} ({cur_cols}x{cur_rows})",
                            cells.len()
                        );
                    }
                    cur_cells = Some(cells.clone());
                    out.push(ScreenFrame {
                        t_ms: *t_ms,
                        cols: cur_cols,
                        rows: cur_rows,
                        cursor: *cursor,
                        default_fg: *default_fg,
                        default_bg: *default_bg,
                        cells: cells.clone(),
                    });
                }
                Frame::Diff {
                    t_ms,
                    cursor,
                    default_fg,
                    default_bg,
                    changes,
                } => {
                    let Some(cells) = cur_cells.as_mut() else {
                        bail!("frame {i}: diff frame appeared before any keyframe");
                    };
                    for ch in changes {
                        let idx = ch.idx as usize;
                        if let Some(slot) = cells.get_mut(idx) {
                            *slot = ch.cell.clone();
                        }
                    }
                    out.push(ScreenFrame {
                        t_ms: *t_ms,
                        cols: cur_cols,
                        rows: cur_rows,
                        cursor: *cursor,
                        default_fg: *default_fg,
                        default_bg: *default_bg,
                        cells: cells.clone(),
                    });
                }
            }
        }

        Ok(out)
    }
}

#[allow(dead_code)]
impl ScreenFrame {
    /// Get the cell at 0-based `(col, row)`.
    pub fn cell(&self, col: u16, row: u16) -> Option<&CellSnap> {
        if col >= self.cols || row >= self.rows {
            return None;
        }
        let idx = usize::from(row) * usize::from(self.cols) + usize::from(col);
        self.cells.get(idx)
    }

    /// Return the slice of cells for 0-based `row`.
    pub fn row_cells(&self, row: u16) -> Option<&[CellSnap]> {
        if row >= self.rows {
            return None;
        }
        let start = usize::from(row) * usize::from(self.cols);
        let end = start + usize::from(self.cols);
        self.cells.get(start..end)
    }

    /// Extract visible text for 0-based `row`, trimming trailing whitespace.
    pub fn row_text(&self, row: u16) -> String {
        let Some(cells) = self.row_cells(row) else {
            return String::new();
        };
        let mut s = String::with_capacity(usize::from(self.cols));
        for cell in cells {
            if cell.text.is_empty() {
                s.push(' ');
            } else {
                s.push_str(&cell.text);
            }
        }
        s.trim_end().to_string()
    }

    /// Extract all rows as strings (1 entry per terminal row).
    pub fn rows_text(&self) -> Vec<String> {
        (0..self.rows).map(|r| self.row_text(r)).collect()
    }

    /// Full screen text joined by `\n`, omitting trailing empty rows.
    pub fn screen_text(&self) -> String {
        let mut rows = self.rows_text();
        while rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        rows.join("\n")
    }

    /// Check whether either the hardware cursor or Flyline's software block
    /// cursor highlight sits at 0-based `(col, row)`.
    pub fn has_cursor_at(&self, col: u16, row: u16) -> bool {
        if self.cursor == Some((col, row)) {
            return true;
        }
        let Some(cur) = self.cell(col, row) else {
            return false;
        };
        if cur.bg == self.default_bg {
            return false;
        }
        let left_plain = col == 0
            || self
                .cell(col - 1, row)
                .is_some_and(|c| c.bg == self.default_bg);
        let right_plain = col + 1 >= self.cols
            || self
                .cell(col + 1, row)
                .is_some_and(|c| c.bg == self.default_bg);
        left_plain && right_plain
    }

    /// Find the first `(col, row)` where `needle` appears on a single row,
    /// returning the corresponding cell slice for ASCII/single-cell matches.
    pub fn find_ascii_cells(&self, needle: &str) -> Option<(u16, u16, &[CellSnap])> {
        let needle_chars: Vec<char> = needle.chars().collect();
        if needle_chars.is_empty() {
            return None;
        }
        let len = needle_chars.len();
        for row in 0..self.rows {
            let cells = self.row_cells(row)?;
            if cells.len() < len {
                continue;
            }
            for col in 0..=cells.len() - len {
                let matched = needle_chars.iter().enumerate().all(|(offset, &want)| {
                    let cell_text = cells[col + offset].text.as_str();
                    if want == ' ' {
                        cell_text.is_empty() || cell_text == " "
                    } else {
                        let mut buf = [0u8; 4];
                        cell_text == want.encode_utf8(&mut buf)
                    }
                });
                if matched {
                    return Some((col as u16, row, &cells[col..col + len]));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reconstructs_key_diff_and_midstream_resize_frames() {
        let raw_json = r#"{
            "cols": 4,
            "rows": 2,
            "framerate": 20,
            "child_exit_status": { "kind": "exited", "code": 0 },
            "wait_timeouts": 0,
            "frames": [
                {
                    "kind": "key",
                    "t_ms": 0,
                    "cursor": [2, 0],
                    "default_fg": [255, 255, 255],
                    "default_bg": [0, 0, 0],
                    "cells": [
                        {"text": "$", "fg": [255,255,255], "bg": [0,0,0], "flags": 0},
                        {"text": "",  "fg": [255,255,255], "bg": [0,0,0], "flags": 0},
                        {"text": "",  "fg": [255,255,255], "bg": [0,0,0], "flags": 0},
                        {"text": "",  "fg": [255,255,255], "bg": [0,0,0], "flags": 0},
                        {"text": "",  "fg": [255,255,255], "bg": [0,0,0], "flags": 0},
                        {"text": "",  "fg": [255,255,255], "bg": [0,0,0], "flags": 0},
                        {"text": "",  "fg": [255,255,255], "bg": [0,0,0], "flags": 0},
                        {"text": "",  "fg": [255,255,255], "bg": [0,0,0], "flags": 0}
                    ]
                },
                {
                    "kind": "diff",
                    "t_ms": 50,
                    "cursor": [3, 0],
                    "default_fg": [255, 255, 255],
                    "default_bg": [0, 0, 0],
                    "changes": [
                        {"idx": 2, "cell": {"text": "f", "fg": [10,20,30], "bg": [0,0,0], "flags": 2}},
                        {"idx": 3, "cell": {"text": "o", "fg": [10,20,30], "bg": [0,0,0], "flags": 2}}
                    ]
                },
                {
                    "kind": "key",
                    "t_ms": 100,
                    "cols": 2,
                    "rows": 1,
                    "cursor": [1, 0],
                    "default_fg": [255, 255, 255],
                    "default_bg": [0, 0, 0],
                    "cells": [
                        {"text": "$", "fg": [255,255,255], "bg": [0,0,0], "flags": 0},
                        {"text": "",  "fg": [255,255,255], "bg": [0,0,0], "flags": 0}
                    ]
                }
            ]
        }"#;

        let rec = Recording::from_json_bytes(raw_json.as_bytes()).unwrap();
        assert_eq!(
            rec.child_exit_status,
            Some(ChildExitStatus::Exited { code: 0 })
        );
        let frames = rec.reconstruct_all().unwrap();
        assert_eq!(frames.len(), 3);
        assert_eq!(frames[0].row_text(0), "$");
        assert_eq!(frames[1].row_text(0), "$ fo");
        let (col, row, cells) = frames[1].find_ascii_cells("fo").unwrap();
        assert_eq!((col, row), (2, 0));
        assert!(cells.iter().all(CellSnap::is_italic));
        assert_eq!(cells[0].fg, [10, 20, 30]);
        assert_eq!((frames[2].cols, frames[2].rows), (2, 1));
        assert_eq!(frames[2].row_text(0), "$");
    }
}

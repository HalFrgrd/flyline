use crate::content::{Coord, RelativePosition};
use crate::shell;
use crate::term_info;

/// https://code.visualstudio.com/docs/terminal/shell-integration#_supported-escape-sequences
/// https://sw.kovidgoyal.net/kitty/shell-integration/
/// https://ghostty.org/docs/features/shell-integration#troubleshooting
/// Ghostty right click -> Terminal inspector -> Terminal IO -> Filter for osc
/// And you click on the event to see more details.

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EscapeCodes {
    // OSC 7
    CurrentDirectory {
        host: String,
        path: String,
    },
    KittyCurrentDirectory {
        host: String,
        path: String,
    },

    // OSC 133 (FinalTerm)
    PromptStart {
        rel_pos: RelativePosition,
    },
    PromptEnd {
        rel_pos: RelativePosition,
    },
    PreExecution {
        commandline: Option<String>,
    },
    ExecutionFinished {
        exit_code: Option<i32>,
    },

    // OSC 633 (VS Code)
    VscProperties {
        cwd: String,
        has_rich_command_detection: bool,
    },
    VscPromptStart {
        rel_pos: RelativePosition,
    },
    VscPromptEnd {
        rel_pos: RelativePosition,
    },
    VscPreExecution, // Vs Code has another escape code for sending the command
    VscExecutionFinished {
        exit_code: Option<i32>,
    },
    VscCommandLine {
        commandline: String,
        nonce: Option<String>,
    },
}

impl EscapeCodes {
    fn osc_133_encode_string(s: &str) -> String {
        // encoded by %q means the encoding produced by the %q format to printf in bash and similar shells
        if s.is_empty() {
            return "''".to_string();
        }

        let needs_quoting = s.chars().any(|c| {
            !matches!(c, 'a'..='z' | 'A'..='Z' | '0'..='9' | '@' | '%' | '+' | ',' | '.' | '/' | '-' | '_' | ':')
        });

        if !needs_quoting {
            return s.to_string();
        }

        let mut result = String::from("$'");
        for c in s.chars() {
            match c {
                '\x07' => result.push_str("\\a"),
                '\x08' => result.push_str("\\b"),
                '\t' => result.push_str("\\t"),
                '\n' => result.push_str("\\n"),
                '\x0B' => result.push_str("\\v"),
                '\x0C' => result.push_str("\\f"),
                '\r' => result.push_str("\\r"),
                '\x1B' => result.push_str("\\E"),
                '\'' => result.push_str("\\'"),
                '\\' => result.push_str("\\\\"),
                c if (c as u32) < 0x20 || c as u32 == 0x7F => {
                    result.push_str(&format!("\\x{:02x}", c as u32));
                }
                c => result.push(c),
            }
        }
        result.push('\'');
        result
    }

    fn vsc_encode_string(s: &str) -> String {
        // The command line can escape ASCII characters using the \xAB format, where AB are the hexadecimal representation of the character code (case insensitive), and escape the \ character using \\. It's required to escape semi-colon (0x3b) and characters 0x20 and below and this is particularly important for new line and semi-colon.
        s.chars()
            .map(|c| {
                if c == '\\' {
                    "\\\\".to_string()
                } else if c as u32 <= 0x20 || c == ';' {
                    format!("\\x{:02x}", c as u32)
                } else {
                    c.to_string()
                }
            })
            .collect()
    }
}

impl std::fmt::Display for EscapeCodes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let shell_pgrp = shell::backend().shell_pgrp();

        match self {
            // OSC 7
            EscapeCodes::CurrentDirectory { host, path } => {
                write!(f, "\x1b]7;file://{}{}\x1b\\", host, path)
            }
            EscapeCodes::KittyCurrentDirectory { host, path } => {
                write!(f, "\x1b]7;kitty-shell-cwd://{}{}\x1b\\", host, path)
            }
            // OSC 133
            // We want to enable click_events=1 so that we get a mouse event instead
            // of the terminal sending keystrokes to try and move the cursor.
            EscapeCodes::PromptStart { .. } => {
                write!(
                    f,
                    "\x1b]133;A;click_events=1;redraw=1;aid={}\x1b\\",
                    shell_pgrp
                )
            }
            EscapeCodes::PromptEnd { .. } => f.write_str("\x1b]133;B\x1b\\"),
            EscapeCodes::PreExecution { commandline } => match commandline {
                Some(cmd) => write!(
                    f,
                    "\x1b]133;C;cmdline={}\x1b\\",
                    EscapeCodes::osc_133_encode_string(cmd)
                ),
                None => f.write_str("\x1b]133;C\x1b\\"),
            },
            EscapeCodes::ExecutionFinished { exit_code, .. } => match exit_code {
                Some(code) => write!(f, "\x1b]133;D;{};aid={}\x1b\\", code, shell_pgrp),
                None => write!(f, "\x1b]133;D;aid={}\x1b\\", shell_pgrp),
            },

            // OSC 633
            EscapeCodes::VscProperties {
                cwd,
                has_rich_command_detection,
            } => write!(
                f,
                "\x1b]633;P;Cwd={};HasRichCommandDetection={}\x1b\\",
                EscapeCodes::vsc_encode_string(cwd),
                if *has_rich_command_detection {
                    "True"
                } else {
                    "False"
                }
            ),
            EscapeCodes::VscPromptStart { .. } => f.write_str("\x1b]633;A\x1b\\"),
            EscapeCodes::VscPromptEnd { .. } => f.write_str("\x1b]633;B\x1b\\"),
            EscapeCodes::VscPreExecution => f.write_str("\x1b]633;C\x1b\\"),
            EscapeCodes::VscExecutionFinished { exit_code, .. } => match exit_code {
                Some(code) => write!(f, "\x1b]633;D;{}\x1b\\", code),
                None => f.write_str("\x1b]633;D\x1b\\"),
            },
            EscapeCodes::VscCommandLine {
                commandline, nonce, ..
            } => match nonce {
                Some(n) => write!(
                    f,
                    "\x1b]633;E;{};{}\x1b\\",
                    EscapeCodes::vsc_encode_string(commandline),
                    n
                ),
                None => write!(
                    f,
                    "\x1b]633;E;{}\x1b\\",
                    EscapeCodes::vsc_encode_string(commandline)
                ),
            },
        }
    }
}

/// Tracks which buffer-local prompt mark coordinates have already been emitted
/// for the current viewport draw so we avoid re-emitting duplicate OSC 133/633
/// `A`/`B` marks on vertical cursor moves or command submission.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct EmittedPromptMarks {
    pub prompt_start: Option<Coord>,
    pub prompt_end: Option<Coord>,
}

impl EmittedPromptMarks {
    pub fn reset(&mut self) {
        self.prompt_start = None;
        self.prompt_end = None;
    }
}

fn use_vscode_codes_for(
    emulator: &term_info::TerminalEmulator,
    multiplexer: Option<&term_info::Multiplexer>,
) -> bool {
    matches!(emulator, term_info::TerminalEmulator::VSCode) && multiplexer.is_none()
}

/// Returns `true` when flyline should emit VS Code's OSC 633 protocol instead
/// of standard OSC 133.
///
/// Uses non-blocking environment detection (plus any already-cached DA2
/// multiplexer result) so emitting startup or prompt marks never stalls on a
/// synchronous DA2 round-trip. When running inside a terminal multiplexer
/// (such as Zellij or tmux inside VS Code), falls back to standard OSC 133
/// because the multiplexer is the direct consumer of shell integration codes.
fn should_use_vscode_codes() -> bool {
    let env_info = term_info::TermInfo::from_env();
    let multiplexer = env_info
        .multiplexer
        .or_else(|| term_info::cached().and_then(|cached| cached.multiplexer));
    use_vscode_codes_for(&env_info.emulator, multiplexer.as_ref())
}

pub fn write_startup_codes(exit_code: i32, hostname: &str, cwd: &str) -> std::io::Result<()> {
    let codes: Vec<EscapeCodes> = if should_use_vscode_codes() {
        vec![
            EscapeCodes::VscExecutionFinished {
                exit_code: Some(exit_code),
            },
            EscapeCodes::VscProperties {
                cwd: cwd.to_string(),
                has_rich_command_detection: true,
            },
        ]
    } else {
        vec![
            EscapeCodes::ExecutionFinished {
                exit_code: Some(exit_code),
            },
            EscapeCodes::CurrentDirectory {
                host: hostname.to_string(),
                path: cwd.to_string(),
            },
            EscapeCodes::KittyCurrentDirectory {
                host: hostname.to_string(),
                path: cwd.to_string(),
            },
        ]
    };
    write_escape_codes(&codes)
}

pub fn write_after_rendering_codes(
    writer: &mut impl std::io::Write,
    emitted: &mut EmittedPromptMarks,
    new_prompt_start: Option<(Coord, RelativePosition)>,
    new_prompt_end: Option<(Coord, RelativePosition)>,
) -> std::io::Result<()> {
    write_after_rendering_codes_with_protocol(
        writer,
        emitted,
        new_prompt_start,
        new_prompt_end,
        should_use_vscode_codes(),
    )
}

fn write_after_rendering_codes_with_protocol(
    writer: &mut impl std::io::Write,
    emitted: &mut EmittedPromptMarks,
    new_prompt_start: Option<(Coord, RelativePosition)>,
    new_prompt_end: Option<(Coord, RelativePosition)>,
    use_vscode: bool,
) -> std::io::Result<()> {
    let mut codes: Vec<EscapeCodes> = vec![];

    let effective_start =
        new_prompt_start.filter(|(coord, _)| emitted.prompt_start != Some(*coord));
    let effective_end = new_prompt_end.filter(|(coord, _)| emitted.prompt_end != Some(*coord));

    if use_vscode {
        if let Some((_, rel_pos)) = effective_start {
            codes.push(EscapeCodes::VscPromptStart { rel_pos });
        }
        if let Some((_, rel_pos)) = effective_end {
            codes.push(EscapeCodes::VscPromptEnd { rel_pos });
        }
    } else {
        if let Some((_, rel_pos)) = effective_start {
            codes.push(EscapeCodes::PromptStart { rel_pos });
        }
        if let Some((_, rel_pos)) = effective_end {
            codes.push(EscapeCodes::PromptEnd { rel_pos });
        }
    }

    write_escape_codes_to(writer, &codes)?;

    if let Some((coord, _)) = effective_start {
        emitted.prompt_start = Some(coord);
    }
    if let Some((coord, _)) = effective_end {
        emitted.prompt_end = Some(coord);
    }

    Ok(())
}

/// Re-emit OSC 133 `A`/`B` marks for a prefix row being published into native
/// terminal scrollback by `publish_submitted_prefix` after `terminal.clear()`.
///
/// Terminals such as Zellij and Ghostty clear per-row semantic prompt state on
/// `ED(0)`, so re-stamping `133;A`/`133;B` on the redrawn prefix row before it
/// scrolls off-screen preserves prompt navigation and command selection.
/// Skipped for VS Code (`OSC 633`), whose xterm.js `IMarker`s survive `ED(0)`
/// and where a duplicate `633;A` would split command detection.
pub fn write_submitted_prefix_row_marks(
    writer: &mut impl std::io::Write,
    emitted: &mut EmittedPromptMarks,
    row_index: u16,
    prompt_start: Option<Coord>,
    prompt_end: Option<Coord>,
) -> std::io::Result<()> {
    write_submitted_prefix_row_marks_with_protocol(
        writer,
        emitted,
        row_index,
        prompt_start,
        prompt_end,
        should_use_vscode_codes(),
    )
}

fn write_submitted_prefix_row_marks_with_protocol(
    writer: &mut impl std::io::Write,
    emitted: &mut EmittedPromptMarks,
    row_index: u16,
    prompt_start: Option<Coord>,
    prompt_end: Option<Coord>,
    use_vscode: bool,
) -> std::io::Result<()> {
    if use_vscode {
        return Ok(());
    }

    let mut codes: Vec<EscapeCodes> = Vec::new();
    let start_on_row = prompt_start.filter(|coord| coord.row == row_index);
    let end_on_row = prompt_end.filter(|coord| coord.row == row_index);

    if let Some(coord) = start_on_row {
        codes.push(EscapeCodes::PromptStart {
            rel_pos: RelativePosition {
                col: coord.col,
                dy: 0,
            },
        });
    }
    if let Some(coord) = end_on_row {
        codes.push(EscapeCodes::PromptEnd {
            rel_pos: RelativePosition {
                col: coord.col,
                dy: 0,
            },
        });
    }

    write_escape_codes_to(writer, &codes)?;

    if let Some(coord) = start_on_row {
        emitted.prompt_start = Some(coord);
    }
    if let Some(coord) = end_on_row {
        emitted.prompt_end = Some(coord);
    }

    Ok(())
}

pub fn write_on_exit_codes(commandline: Option<&str>) -> std::io::Result<()> {
    let codes: Vec<EscapeCodes> = if should_use_vscode_codes() {
        let nonce = shell::backend().env_var("VSCODE_NONCE");
        log::trace!("vscode_nonce: {:?}", nonce);
        match commandline {
            Some(cmd) => vec![
                EscapeCodes::VscCommandLine {
                    commandline: cmd.to_string(),
                    nonce,
                },
                EscapeCodes::VscPreExecution,
            ],
            None => vec![EscapeCodes::VscPreExecution],
        }
    } else {
        vec![EscapeCodes::PreExecution {
            commandline: commandline.map(|s| s.to_string()),
        }]
    };
    write_escape_codes(&codes)
}

pub fn write_escape_codes(codes: &[EscapeCodes]) -> std::io::Result<()> {
    write_escape_codes_to(&mut std::io::stdout(), codes)
}

pub fn write_escape_codes_to(
    queue: &mut impl std::io::Write,
    codes: &[EscapeCodes],
) -> std::io::Result<()> {
    use termina::OneBased;
    use termina::escape::csi::{Csi, Cursor};

    if codes.is_empty() {
        return Ok(());
    }

    for code in codes {
        let rel_pos = match code {
            EscapeCodes::PromptStart { rel_pos }
            | EscapeCodes::PromptEnd { rel_pos }
            | EscapeCodes::VscPromptStart { rel_pos }
            | EscapeCodes::VscPromptEnd { rel_pos } => Some(*rel_pos),
            _ => None,
        };
        if let Some(rel_pos) = rel_pos {
            log::trace!(
                "Moving cursor relative (col={}, dy={}) for escape code: {:?}",
                rel_pos.col,
                rel_pos.dy,
                code
            );
            // DECSC/DECRC (ESC 7 / ESC 8) instead of CSI s / CSI u: the latter
            // is not implemented by every terminal (e.g. mosh) and is ambiguous
            // with DECSLRM when left/right margin mode is on.
            queue.write_all(b"\x1b7")?;
            if rel_pos.dy < 0 {
                write!(queue, "{}", Csi::Cursor(Cursor::Up((-rel_pos.dy) as u32)))?;
            } else if rel_pos.dy > 0 {
                write!(queue, "{}", Csi::Cursor(Cursor::Down(rel_pos.dy as u32)))?;
            }
            write!(
                queue,
                "{}",
                Csi::Cursor(Cursor::CharacterAbsolute(OneBased::from_zero_based(
                    rel_pos.col
                )))
            )?;
            log::trace!("Writing escape code: {:?}", code);
            write!(queue, "{}", code)?;
            queue.write_all(b"\x1b8")?;
        } else {
            log::trace!("Writing escape code: {:?}", code);
            write!(queue, "{}", code)?;
        }
    }
    queue.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::RelativePosition;

    fn render(code: EscapeCodes) -> String {
        let mut out = Vec::new();
        write_escape_codes_to(&mut out, &[code]).unwrap();
        String::from_utf8(out).unwrap()
    }

    #[test]
    fn prompt_position_marks_use_decsc_decrc() {
        let out = render(EscapeCodes::PromptStart {
            rel_pos: RelativePosition { col: 0, dy: -2 },
        });
        assert!(out.starts_with("\x1b7"));
        assert!(out.ends_with("\x1b8"));
        assert!(out.contains("\x1b[2A"));
        assert!(!out.contains("\x1b[s"));
        assert!(!out.contains("\x1b[u"));
    }

    #[test]
    fn vsc_prompt_position_marks_use_decsc_decrc() {
        let out = render(EscapeCodes::VscPromptEnd {
            rel_pos: RelativePosition { col: 3, dy: 1 },
        });
        assert!(out.starts_with("\x1b7"));
        assert!(out.ends_with("\x1b8"));
        assert!(out.contains("\x1b[1B"));
        assert!(!out.contains("\x1b[s"));
        assert!(!out.contains("\x1b[u"));
    }

    #[test]
    fn after_rendering_deduplicates_by_buffer_coord_across_cursor_moves() {
        let mut emitted = EmittedPromptMarks::default();
        let start_coord = Coord::new(0, 0);
        let end_coord = Coord::new(0, 4);

        // Initial draw emits both A and B.
        let mut out = Vec::new();
        write_after_rendering_codes_with_protocol(
            &mut out,
            &mut emitted,
            Some((start_coord, RelativePosition { col: 0, dy: 0 })),
            Some((end_coord, RelativePosition { col: 4, dy: 0 })),
            false,
        )
        .unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("\x1b]133;A;"));
        assert!(s.contains("\x1b]133;B\x1b\\"));

        // Moving the cursor vertically changes dy, but not the buffer Coord -> no re-emit.
        let mut out = Vec::new();
        write_after_rendering_codes_with_protocol(
            &mut out,
            &mut emitted,
            Some((start_coord, RelativePosition { col: 0, dy: -3 })),
            Some((end_coord, RelativePosition { col: 4, dy: -3 })),
            false,
        )
        .unwrap();
        assert!(out.is_empty());

        // Scrolling prompt off-screen passes None -> emits nothing and retains emitted state.
        let mut out = Vec::new();
        write_after_rendering_codes_with_protocol(&mut out, &mut emitted, None, None, false)
            .unwrap();
        assert!(out.is_empty());
        assert_eq!(emitted.prompt_start, Some(start_coord));
        assert_eq!(emitted.prompt_end, Some(end_coord));

        // Transient prompt shortening prompt_end updates only B (not A).
        let shorter_end = Coord::new(0, 2);
        let mut out = Vec::new();
        write_after_rendering_codes_with_protocol(
            &mut out,
            &mut emitted,
            Some((start_coord, RelativePosition { col: 0, dy: -1 })),
            Some((shorter_end, RelativePosition { col: 2, dy: -1 })),
            true,
        )
        .unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(!s.contains("\x1b]633;A"));
        assert!(s.contains("\x1b]633;B\x1b\\"));

        // Resetting (e.g. Ctrl+L / full redraw) re-emits both once visible again.
        emitted.reset();
        let mut out = Vec::new();
        write_after_rendering_codes_with_protocol(
            &mut out,
            &mut emitted,
            Some((start_coord, RelativePosition { col: 0, dy: 0 })),
            Some((end_coord, RelativePosition { col: 4, dy: 0 })),
            true,
        )
        .unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("\x1b]633;A\x1b\\"));
        assert!(s.contains("\x1b]633;B\x1b\\"));
    }

    #[test]
    fn vscode_protocol_disabled_inside_multiplexer() {
        use term_info::{Multiplexer, TerminalEmulator};

        assert!(use_vscode_codes_for(&TerminalEmulator::VSCode, None));
        assert!(!use_vscode_codes_for(
            &TerminalEmulator::VSCode,
            Some(&Multiplexer::Zellij)
        ));
        assert!(!use_vscode_codes_for(
            &TerminalEmulator::VSCode,
            Some(&Multiplexer::Tmux)
        ));
        assert!(!use_vscode_codes_for(&TerminalEmulator::Ghostty, None));
    }

    #[test]
    fn submitted_prefix_row_marks_restores_osc133_only_on_matching_row() {
        let mut emitted = EmittedPromptMarks::default();
        let start = Some(Coord::new(0, 0));
        let end = Some(Coord::new(0, 8));

        // Row 0 gets both 133;A and 133;B with dy=0.
        let mut out = Vec::new();
        write_submitted_prefix_row_marks_with_protocol(
            &mut out,
            &mut emitted,
            0,
            start,
            end,
            false,
        )
        .unwrap();
        let s = String::from_utf8(out).unwrap();
        assert!(s.contains("\x1b]133;A;"));
        assert!(s.contains("\x1b]133;B\x1b\\"));
        assert!(!s.contains("A\x1b")); // no CUU/CUD since dy == 0
        assert_eq!(emitted.prompt_start, start);
        assert_eq!(emitted.prompt_end, end);

        // Body row 1 emits nothing.
        let mut out = Vec::new();
        write_submitted_prefix_row_marks_with_protocol(
            &mut out,
            &mut emitted,
            1,
            start,
            end,
            false,
        )
        .unwrap();
        assert!(out.is_empty());

        // VS Code (OSC 633) skips prefix re-emission.
        let mut out = Vec::new();
        write_submitted_prefix_row_marks_with_protocol(&mut out, &mut emitted, 0, start, end, true)
            .unwrap();
        assert!(out.is_empty());
    }
}

//! End-to-end test cases exercising `flyline` in real Bash PTYs via `evp`.

use anyhow::{Result, bail};
use regex_lite::Regex;

use crate::harness::{SessionBuilder, TestContext};

/// Descriptor for a single E2E test case.
pub struct TestCase {
    pub name: &'static str,
    pub min_bash: Option<(u32, u32)>,
    pub run: fn(&mut TestContext<'_>) -> Result<()>,
}

/// All registered E2E tests in execution order.
pub fn all_tests() -> &'static [TestCase] {
    &[
        TestCase {
            name: "smoke_version_and_prompt",
            min_bash: None,
            run: test_smoke_version_and_prompt,
        },
        TestCase {
            name: "unload_in_rcfile",
            min_bash: Some((4, 4)),
            run: test_unload_in_rcfile,
        },
        TestCase {
            name: "unload_in_nested_source",
            min_bash: Some((4, 4)),
            run: test_unload_in_nested_source,
        },
        TestCase {
            name: "unload_in_prompt_command",
            min_bash: Some((4, 4)),
            run: test_unload_in_prompt_command,
        },
        TestCase {
            name: "unload_and_reload_at_prompt",
            min_bash: Some((4, 4)),
            run: test_unload_and_reload_at_prompt,
        },
        TestCase {
            name: "resize_direct_no_delete_line",
            min_bash: None,
            run: test_resize_direct_no_delete_line,
        },
        TestCase {
            name: "resize_zellij_uses_delete_line",
            min_bash: None,
            run: test_resize_zellij_uses_delete_line,
        },
        TestCase {
            name: "focus_events_do_not_leak",
            min_bash: None,
            run: test_focus_events_do_not_leak,
        },
        TestCase {
            name: "tab_completion_cycle_preview_and_accept",
            min_bash: None,
            run: test_tab_completion_cycle_preview_and_accept,
        },
        TestCase {
            name: "tab_completion_escape_restores_input",
            min_bash: None,
            run: test_tab_completion_escape_restores_input,
        },
        TestCase {
            name: "syntax_highlighting_valid_vs_invalid_command",
            min_bash: None,
            run: test_syntax_highlighting_valid_vs_invalid_command,
        },
    ]
}

fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(0);
    }
    haystack.windows(needle.len()).position(|w| w == needle)
}

fn find_last_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() {
        return Some(haystack.len());
    }
    haystack.windows(needle.len()).rposition(|w| w == needle)
}

fn test_smoke_version_and_prompt(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("smoke")
            .with_default_flyline_rc(ctx.cfg)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "flyline --version | head -n 1 && echo 'FLYLINE_''SMOKE_OK'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /FLYLINE_SMOKE_OK/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let screen = session.last_frame()?.screen_text();
    if !screen.contains("FLYLINE_SMOKE_OK") {
        bail!("missing FLYLINE_SMOKE_OK marker\n{}", session.screen_dump());
    }
    let saw_version = session.frames.iter().any(|f| {
        let s = f.screen_text();
        s.contains("flyline") || s.contains("Flyline")
    });
    if !saw_version {
        bail!("missing flyline version output\n{}", session.screen_dump());
    }
    Ok(())
}

fn test_unload_in_rcfile(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("unload_rc")
            .env("NO_COLOR", "1")
            .rc_line("PS1='READY> '")
            .rc_line("HISTFILE=/dev/null")
            .rc_line("enable -f {LIB} flyline")
            .rc_line("enable -d flyline")
            .rc_line("echo RC_DONE")
            .tape("Wait+Screen@5s /READY>/")
            .tape(r#"Type "echo 'AFTER_RC_''UNLOAD'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /AFTER_RC_UNLOAD/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let screen = session.last_frame()?.screen_text();
    for marker in ["RC_DONE", "AFTER_RC_UNLOAD"] {
        if !screen.contains(marker) {
            bail!("missing {marker}\n{}", session.screen_dump());
        }
    }
    Ok(())
}

fn test_unload_in_nested_source(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("unload_nested")
            .env("NO_COLOR", "1")
            .extra_file("disable.sh", "enable -d flyline\necho INNER_OK\n")
            .rc_line("PS1='READY> '")
            .rc_line("HISTFILE=/dev/null")
            .rc_line("enable -f {LIB} flyline")
            .rc_line("source '{TMP}/disable.sh'")
            .rc_line("echo OUTER_RC_OK")
            .tape("Wait+Screen@5s /OUTER_RC_OK/")
            .tape("Wait+Screen@5s /READY>/")
            .tape(r#"Type "echo 'AFTER_NESTED_''UNLOAD'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /AFTER_NESTED_UNLOAD/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let screen = session.last_frame()?.screen_text();
    for marker in ["INNER_OK", "OUTER_RC_OK", "AFTER_NESTED_UNLOAD"] {
        if !screen.contains(marker) {
            bail!("missing {marker}\n{}", session.screen_dump());
        }
    }
    Ok(())
}

fn test_unload_in_prompt_command(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("unload_pc")
            .env("NO_COLOR", "1")
            .rc_line("PS1='READY> '")
            .rc_line("HISTFILE=/dev/null")
            .rc_line("enable -f {LIB} flyline")
            .rc_line("PROMPT_COMMAND='enable -d flyline; unset PROMPT_COMMAND; echo PC_OK'")
            .tape("Wait+Screen@5s /PC_OK/")
            .tape("Wait+Screen@5s /READY>/")
            .tape(r#"Type "echo 'AFTER_PC_''UNLOAD'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /AFTER_PC_UNLOAD/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let screen = session.last_frame()?.screen_text();
    for marker in ["PC_OK", "AFTER_PC_UNLOAD"] {
        if !screen.contains(marker) {
            bail!("missing {marker}\n{}", session.screen_dump());
        }
    }
    Ok(())
}

fn test_unload_and_reload_at_prompt(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("unload_reload")
            .env("NO_COLOR", "1")
            .rc_line("PS1='READY> '")
            .rc_line("HISTFILE=/dev/null")
            .tape("Wait+Screen@5s /READY>/")
            .tape(r#"Type "enable -f {LIB} flyline""#)
            .tape("Enter")
            .tape("Sleep 300ms")
            .tape(r#"Type "eval 'enable -d flyline'""#)
            .tape("Enter")
            .tape("Sleep 300ms")
            .tape(r#"Type "echo 'AFTER_EVAL_''UNLOAD'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /AFTER_EVAL_UNLOAD/")
            .tape("Sleep 100ms")
            .tape(r#"Type "enable -f {LIB} flyline""#)
            .tape("Enter")
            .tape("Sleep 300ms")
            .tape(r#"Type "enable -d flyline""#)
            .tape("Enter")
            .tape("Sleep 300ms")
            .tape(r#"Type "echo 'AFTER_RELOAD_''UNLOAD'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /AFTER_RELOAD_UNLOAD/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let screen = session.last_frame()?.screen_text();
    for marker in ["AFTER_EVAL_UNLOAD", "AFTER_RELOAD_UNLOAD"] {
        if !screen.contains(marker) {
            bail!("missing {marker}\n{}", session.screen_dump());
        }
    }
    Ok(())
}

fn run_resize_case(ctx: &mut TestContext<'_>, zellij: bool) -> Result<(bool, usize)> {
    let name = if zellij {
        "resize_zellij"
    } else {
        "resize_direct"
    };
    let mut builder = SessionBuilder::new(name)
        .size(80, 24)
        .term("foot")
        .env("NO_COLOR", "1")
        .with_default_flyline_rc(ctx.cfg)
        .rc_line("PS1='RSZ_PROMPT$ '");
    if zellij {
        builder = builder.env("ZELLIJ", "test");
    }

    let session = ctx.run(
        builder
            .tape("Wait+Screen@5s /RSZ_PROMPT\\$/")
            .tape("Sleep 300ms")
            .tape(r#"Type "echo 'BEFORE_RESIZE_''MARK'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /BEFORE_RESIZE_MARK/")
            .tape("Sleep 300ms")
            .tape("Resize 40 24")
            .tape("Sleep 200ms")
            .tape("Resize 80 24")
            .tape("Sleep 200ms")
            .tape("Resize 40 24")
            .tape("Sleep 200ms")
            .tape("Resize 80 24")
            .tape("Sleep 200ms")
            .tape(r#"Type "echo 'AFTER_RESIZE_''MARK'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /AFTER_RESIZE_MARK/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    // Extract the raw PTY output strictly between the two markers so we measure
    // only what Flyline emitted during the resize cycles.
    let start = find_last_subslice(&session.raw_bytes, b"BEFORE_RESIZE_MARK")
        .map(|i| i + b"BEFORE_RESIZE_MARK".len())
        .ok_or_else(|| anyhow::anyhow!("BEFORE_RESIZE_MARK missing from raw PTY stream"))?;
    let end = find_subslice(&session.raw_bytes[start..], b"AFTER_RESIZE_MARK")
        .map(|off| start + off)
        .ok_or_else(|| anyhow::anyhow!("AFTER_RESIZE_MARK missing from raw PTY stream"))?;
    let window = &session.raw_bytes[start..end];

    // Confirm Flyline actually processed resize redraws (CPR query `\x1b[6n`).
    if find_subslice(window, b"\x1b[6n").is_none() {
        bail!("Flyline did not issue CPR queries during resize cycles");
    }

    let delete_line_re = Regex::new(r"\x1b\[[0-9]*M").unwrap();
    let window_latin1: String = window.iter().map(|&b| char::from(b)).collect();
    let saw_delete_line = delete_line_re.is_match(&window_latin1);

    // Check rendered frames right before AFTER_RESIZE_MARK is typed: count how
    // many visible rows contain the prompt marker so prompt stacking is caught.
    let mut max_prompt_rows_during_resize = 0usize;
    for frame in &session.frames {
        let text = frame.screen_text();
        if text.contains("BEFORE_RESIZE_MARK") && !text.contains("AFTER_RESIZE_MARK") {
            let prompt_rows = frame
                .rows_text()
                .iter()
                .filter(|r| r.contains("RSZ_PROMPT$"))
                .count();
            max_prompt_rows_during_resize = max_prompt_rows_during_resize.max(prompt_rows);
        }
    }

    Ok((saw_delete_line, max_prompt_rows_during_resize))
}

fn test_resize_direct_no_delete_line(ctx: &mut TestContext<'_>) -> Result<()> {
    let (saw_delete_line, max_prompt_rows) = run_resize_case(ctx, false)?;
    if saw_delete_line {
        bail!("resizing a direct terminal emitted CSI M (DeleteLine)");
    }
    // At most 2 rows with RSZ_PROMPT$: the previous command line (`RSZ_PROMPT$ echo BEFORE_RESIZE_MARK`)
    // plus the single active prompt row. Stacking across 4 resizes would produce 3..6 rows.
    if max_prompt_rows > 2 {
        bail!("prompt stacked across direct-terminal resizes (saw {max_prompt_rows} prompt rows)");
    }
    Ok(())
}

fn test_resize_zellij_uses_delete_line(ctx: &mut TestContext<'_>) -> Result<()> {
    let (saw_delete_line, _) = run_resize_case(ctx, true)?;
    if !saw_delete_line {
        bail!("Zellij session did not emit CSI M (DeleteLine) during resize");
    }
    Ok(())
}

fn test_focus_events_do_not_leak(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("focus_events")
            .term("xterm-ghostty")
            .env("NO_COLOR", "1")
            .with_default_flyline_rc(ctx.cfg)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 300ms")
            // Focus events while active at prompt.
            .tape("FocusOut")
            .tape("FocusIn")
            .tape("Sleep 150ms")
            // Submit an empty command and fire FocusIn across the handoff window.
            .tape("Enter")
            .tape("FocusIn")
            .tape("Sleep 300ms")
            .tape("FocusOut")
            .tape("FocusIn")
            .tape("Sleep 150ms")
            .tape(r#"Type "echo 'FOCUS_CLEAN_''OK'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /FOCUS_CLEAN_OK/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    if find_subslice(&session.raw_bytes, b"\x1b[?1004h").is_none() {
        bail!("Flyline did not enable DEC focus tracking (?1004h)");
    }
    if find_subslice(&session.raw_bytes, b"\x1b[?1004l").is_none() {
        bail!("Flyline did not disable DEC focus tracking (?1004l)");
    }

    for frame in &session.frames {
        let screen = frame.screen_text();
        for bad in ["^[[I", "^[[O", "[flyline inserted newline]"] {
            if screen.contains(bad) {
                bail!(
                    "focus report leaked `{bad}` at t={}ms\n{screen}",
                    frame.t_ms
                );
            }
        }
    }
    Ok(())
}

fn tab_cycle_builder(name: &str, cfg: &crate::harness::E2eConfig) -> SessionBuilder {
    SessionBuilder::new(name)
        .size(100, 30)
        .with_default_flyline_rc(cfg)
        .rc_line(r#"__cycle() { printf '\nCYCLE_RESULT:<%s>\n' "$*"; }"#)
        .rc_line("__complete_cycle() {")
        .rc_line("  COMPREPLY=()")
        .rc_line("  local value")
        .rc_line("  for value in far foo; do")
        .rc_line(r#"    [[ $value == "${COMP_WORDS[COMP_CWORD]}"* ]] && COMPREPLY+=("$value")"#)
        .rc_line("  done")
        .rc_line("  return 0")
        .rc_line("}")
        .rc_line("complete -o nospace -F __complete_cycle __cycle")
        .rc_line("flyline mouse --mode disabled")
        .rc_line(
            "flyline suggestions --sort-order alphabetical --auto-suggest false --auto-suggest-inline false",
        )
        .rc_line("flyline key bind Ctrl+g 'always=submitOrNewline'")
}

fn test_tab_completion_cycle_preview_and_accept(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_cycle_accept", ctx.cfg)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 300ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Sleep 100ms")
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Sleep 200ms")
            .tape("Tab")
            .tape("Sleep 200ms")
            // First Enter accepts `foo` without executing it.
            .tape("Enter")
            .tape("Sleep 250ms")
            // Second Enter executes `__cycle foo`.
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    // 1. During Tab cycling, verify BOTH `far` (first Tab) and `foo` (second Tab)
    //    render an italic+dim inline preview suffix while the cursor stays at
    //    column 11 (0-based right after `$ __cycle f`). Flyline hides the
    //    hardware cursor and paints a software cursor highlight on col 11.
    let has_preview_frame = |candidate: &str| {
        session.frames.iter().any(|frame| {
            if !frame.screen_text().contains("CommandComp") {
                return false;
            }
            let Some((start_col, row, cells)) = frame.find_ascii_cells(candidate) else {
                return false;
            };
            let cursor_col = start_col + 11;
            let cursor_at_11 = frame.cursor == Some((cursor_col, row))
                || (cells[11].bg != frame.default_bg
                    && cells[10].bg == frame.default_bg
                    && cells[12].bg == frame.default_bg);
            let suffix = &cells[11..13];
            cursor_at_11 && suffix.iter().all(|c| c.is_italic() && c.is_dim())
        })
    };
    if !has_preview_frame("$ __cycle far") {
        bail!(
            "did not observe italic+dim preview `$ __cycle far` with cursor at col 11\n{}",
            session.screen_dump()
        );
    }
    if !has_preview_frame("$ __cycle foo") {
        bail!(
            "did not observe italic+dim preview `$ __cycle foo` with cursor at col 11\n{}",
            session.screen_dump()
        );
    }

    // 2. After first Enter, verify a frame exists where `CommandComp` closed and
    //    `$ __cycle foo` is accepted non-italic WITHOUT having executed yet.
    let saw_accepted_not_executed = session.frames.iter().any(|frame| {
        let screen = frame.screen_text();
        if screen.contains("CommandComp") || screen.contains("CYCLE_RESULT:") {
            return false;
        }
        frame
            .find_ascii_cells("$ __cycle foo")
            .is_some_and(|(_, _, cells)| cells[11..13].iter().all(|c| !c.is_italic()))
    });
    if !saw_accepted_not_executed {
        bail!(
            "first Enter did not accept `$ __cycle foo` without executing\n{}",
            session.screen_dump()
        );
    }

    // 3. Final frame executed `foo` (and never `far`).
    let final_screen = session.last_frame()?.screen_text();
    if !final_screen.contains("CYCLE_RESULT:<foo>") || final_screen.contains("CYCLE_RESULT:<far>") {
        bail!(
            "unexpected final completion result\n{}",
            session.screen_dump()
        );
    }

    Ok(())
}

fn test_tab_completion_escape_restores_input(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_cycle_escape", ctx.cfg)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 300ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Tab")
            .tape("Sleep 150ms")
            .tape("Escape")
            .tape("Sleep 150ms")
            .tape("Ctrl+g")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<f>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let final_screen = session.last_frame()?.screen_text();
    if !final_screen.contains("CYCLE_RESULT:<f>") {
        bail!(
            "Escape did not preserve original input `f`\n{}",
            session.screen_dump()
        );
    }
    Ok(())
}

fn test_syntax_highlighting_valid_vs_invalid_command(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("syntax_highlight")
            .with_default_flyline_rc(ctx.cfg)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 300ms")
            .tape(r#"Type "echo hi""#)
            .tape("Sleep 250ms")
            .tape("Ctrl+u")
            .tape("Sleep 150ms")
            .tape(r#"Type "__not_a_real_cmd_xyz""#)
            .tape("Sleep 250ms")
            .tape("Ctrl+u")
            .tape("Sleep 100ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let valid_fg = session.frames.iter().find_map(|frame| {
        let (_, _, cells) = frame.find_ascii_cells("$ echo hi")?;
        // Cells 2..6 are `echo`.
        let fg = cells[2].fg;
        if cells[2..6].iter().all(|c| c.fg == fg) {
            Some(fg)
        } else {
            None
        }
    });

    let invalid_fg = session.frames.iter().find_map(|frame| {
        let (_, _, cells) = frame.find_ascii_cells("$ __not_a_real_cmd_xyz")?;
        // Cells 2..22 are `__not_a_real_cmd_xyz`.
        let fg = cells[2].fg;
        if cells[2..22].iter().all(|c| c.fg == fg) {
            Some(fg)
        } else {
            None
        }
    });

    let Some(valid_fg) = valid_fg else {
        bail!(
            "did not capture rendered frame for `$ echo hi`\n{}",
            session.screen_dump()
        );
    };
    let Some(invalid_fg) = invalid_fg else {
        bail!(
            "did not capture rendered frame for `$ __not_a_real_cmd_xyz`\n{}",
            session.screen_dump()
        );
    };
    if valid_fg == invalid_fg {
        bail!(
            "valid command `echo` and invalid command `__not_a_real_cmd_xyz` rendered with identical fg RGB {valid_fg:?}"
        );
    }

    Ok(())
}

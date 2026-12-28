//! End-to-end test cases exercising `flyline` in real Bash PTYs via `evp`.

use anyhow::{Result, bail};
use regex_lite::Regex;

use crate::harness::{E2eConfig, SessionBuilder, SessionRun, TestContext};
use crate::osc_trace::OscTrace;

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
            name: "unload_after_rcfile_load_at_prompt",
            min_bash: Some((4, 4)),
            run: test_unload_after_rcfile_load_at_prompt,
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
            name: "tab_completion_typing_refines_original_input",
            min_bash: None,
            run: test_tab_completion_typing_refines_original_input,
        },
        TestCase {
            name: "tab_completion_accept_all_uses_original_span",
            min_bash: None,
            run: test_tab_completion_accept_all_uses_original_span,
        },
        TestCase {
            name: "tab_completion_down_arrow_accept_and_execute",
            min_bash: None,
            run: test_tab_completion_down_arrow_accept_and_execute,
        },
        TestCase {
            name: "tab_completion_shift_tab_wraps_backwards",
            min_bash: None,
            run: test_tab_completion_shift_tab_wraps_backwards,
        },
        TestCase {
            name: "tab_completion_inline_background_becomes_selected_on_tab",
            min_bash: None,
            run: test_tab_completion_inline_background_becomes_selected_on_tab,
        },
        TestCase {
            name: "tab_completion_automatic_menu_cancellation",
            min_bash: None,
            run: test_tab_completion_automatic_menu_cancellation,
        },
        TestCase {
            name: "tab_completion_escape_cancels_pending_completion",
            min_bash: None,
            run: test_tab_completion_escape_cancels_pending_completion,
        },
        TestCase {
            name: "tab_completion_typing_cancels_pending_preview",
            min_bash: None,
            run: test_tab_completion_typing_cancels_pending_preview,
        },
        TestCase {
            name: "tab_completion_disabled_preview_accepts_on_first_enter",
            min_bash: None,
            run: test_tab_completion_disabled_preview_accepts_on_first_enter,
        },
        TestCase {
            name: "tab_completion_explicit_preview_enabled",
            min_bash: None,
            run: test_tab_completion_explicit_preview_enabled,
        },
        TestCase {
            name: "tab_completion_ctrl_j_accepts_before_executing",
            min_bash: None,
            run: test_tab_completion_ctrl_j_accepts_before_executing,
        },
        TestCase {
            name: "tab_completion_preview_preserves_trailing_args",
            min_bash: None,
            run: test_tab_completion_preview_preserves_trailing_args,
        },
        TestCase {
            name: "tab_completion_unselected_auto_suggestion_not_accepted_by_enter",
            min_bash: None,
            run: test_tab_completion_unselected_auto_suggestion_not_accepted_by_enter,
        },
        TestCase {
            name: "tab_completion_selected_auto_suggestion_accept_and_execute",
            min_bash: None,
            run: test_tab_completion_selected_auto_suggestion_accept_and_execute,
        },
        TestCase {
            name: "tab_completion_selected_preview_accepted_by_right_and_end",
            min_bash: None,
            run: test_tab_completion_selected_preview_accepted_by_right_and_end,
        },
        TestCase {
            name: "tab_completion_hidden_inline_not_accepted_word_by_word",
            min_bash: None,
            run: test_tab_completion_hidden_inline_not_accepted_word_by_word,
        },
        TestCase {
            name: "tab_completion_disabled_preview_preserves_inline_acceptance",
            min_bash: None,
            run: test_tab_completion_disabled_preview_preserves_inline_acceptance,
        },
        TestCase {
            name: "tab_completion_mouse_click_retains_typed_position",
            min_bash: None,
            run: test_tab_completion_mouse_click_retains_typed_position,
        },
        TestCase {
            name: "tab_completion_case_expanding_unicode_prefix",
            min_bash: None,
            run: test_tab_completion_case_expanding_unicode_prefix,
        },
        TestCase {
            name: "tab_completion_escaped_filename_space",
            min_bash: None,
            run: test_tab_completion_escaped_filename_space,
        },
        TestCase {
            name: "tab_completion_incomplete_command_multiline_continuation",
            min_bash: None,
            run: test_tab_completion_incomplete_command_multiline_continuation,
        },
        TestCase {
            name: "tab_completion_enter_accept_is_single_undo_step",
            min_bash: None,
            run: test_tab_completion_enter_accept_is_single_undo_step,
        },
        TestCase {
            name: "syntax_highlighting_valid_vs_invalid_command",
            min_bash: None,
            run: test_syntax_highlighting_valid_vs_invalid_command,
        },
        TestCase {
            name: "shell_integration_multiline_no_duplicate_prompt_marks",
            min_bash: None,
            run: test_shell_integration_multiline_no_duplicate_prompt_marks,
        },
        TestCase {
            name: "shell_integration_tall_command_does_not_clamp_prompt_marks",
            min_bash: None,
            run: test_shell_integration_tall_command_does_not_clamp_prompt_marks,
        },
        TestCase {
            name: "shell_integration_prompt_ruler_and_d_ordering",
            min_bash: None,
            run: test_shell_integration_prompt_ruler_and_d_ordering,
        },
        TestCase {
            name: "shell_integration_vscode_lifecycle_and_multiplexer_override",
            min_bash: None,
            run: test_shell_integration_vscode_lifecycle_and_multiplexer_override,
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

// ---------------------------------------------------------------------------
// Smoke & lifecycle / unload tests (#1101)
// ---------------------------------------------------------------------------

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

fn test_unload_after_rcfile_load_at_prompt(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("unload_rc_prompt")
            .env("NO_COLOR", "1")
            .rc_line("PS1='READY> '")
            .rc_line("HISTFILE=/dev/null")
            .rc_line("enable -f {LIB} flyline")
            .tape("Wait+Screen@5s /READY>/")
            .tape("Sleep 200ms")
            .tape(r#"Type "enable -d flyline""#)
            .tape("Enter")
            .tape("Sleep 250ms")
            .tape(r#"Type "echo 'AFTER_PROMPT_''UNLOAD'""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /AFTER_PROMPT_UNLOAD/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let screen = session.last_frame()?.screen_text();
    if !screen.contains("AFTER_PROMPT_UNLOAD") {
        bail!("missing AFTER_PROMPT_UNLOAD\n{}", session.screen_dump());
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

// ---------------------------------------------------------------------------
// Resize & focus protocol tests
// ---------------------------------------------------------------------------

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
    // At most 2 rows with RSZ_PROMPT$: the previous command line (`RSZ_PROMPT$ echo ...`)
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
            .tape("Sleep 250ms")
            // Focus events while active at prompt.
            .tape("FocusOut")
            .tape("FocusIn")
            .tape("Sleep 100ms")
            // Submit empty commands and fire FocusIn across the handoff boundary.
            .tape("Enter")
            .tape("FocusIn")
            .tape("Sleep 250ms")
            .tape("Enter")
            .tape("Sleep 5ms")
            .tape("FocusIn")
            .tape("Sleep 250ms")
            .tape("FocusOut")
            .tape("FocusIn")
            .tape("Sleep 100ms")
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

// ---------------------------------------------------------------------------
// Tab completion & inline preview tests
// ---------------------------------------------------------------------------

#[derive(Default)]
struct TabCycleOpts<'a> {
    automatic: bool,
    inline: bool,
    preview: Option<bool>,
    delay: Option<&'a str>,
    mouse: bool,
    files: &'a [&'a str],
    extra_rc: &'a [&'a str],
}

fn tab_cycle_builder(name: &str, cfg: &E2eConfig, opts: &TabCycleOpts<'_>) -> SessionBuilder {
    let mut builder = SessionBuilder::new(name)
        .size(100, 30)
        .with_default_flyline_rc(cfg)
        .rc_line(r#"__cycle() { printf '\nCYCLE_RESULT:<%s>\n' "$*"; }"#)
        .rc_line("__complete_cycle() {");
    if let Some(delay) = opts.delay {
        builder = builder.rc_line(format!("  sleep {delay}"));
    }
    builder = builder
        .rc_line("  COMPREPLY=()")
        .rc_line("  local value")
        .rc_line("  for value in far foo; do")
        .rc_line(r#"    [[ $value == "${COMP_WORDS[COMP_CWORD]}"* ]] && COMPREPLY+=("$value")"#)
        .rc_line("  done")
        .rc_line("  return 0")
        .rc_line("}");

    if opts.files.is_empty() {
        builder = builder.rc_line("complete -o nospace -F __complete_cycle __cycle");
    } else {
        for file in opts.files {
            builder = builder.extra_file(*file, "");
        }
    }

    builder = builder
        .rc_line(format!(
            "flyline mouse --mode {}",
            if opts.mouse { "simple" } else { "disabled" }
        ))
        .rc_line(format!(
            "flyline suggestions --sort-order alphabetical --auto-suggest {} --auto-suggest-inline {}",
            opts.automatic, opts.inline
        ));
    if let Some(preview) = opts.preview {
        builder = builder.rc_line(format!("flyline suggestions --inline-preview {preview}"));
    }
    builder = builder
        .rc_line("flyline key bind Ctrl+g 'always=submitOrNewline'")
        .rc_line("flyline key bind Ctrl+y 'tabCompletionAvailable=tabCompletionAcceptAll'")
        .rc_line("flyline key bind Ctrl+t 'tabCompletionEntrySelected=tabCompletionAcceptEntry'");
    for line in opts.extra_rc {
        builder = builder.rc_line(*line);
    }
    builder
}

fn assert_cycle_result_only(session: &SessionRun, expected: &str) -> Result<()> {
    let want = format!("CYCLE_RESULT:<{expected}>");
    let screen = session.last_frame()?.screen_text();
    let results: Vec<&str> = screen
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("CYCLE_RESULT:<") && l.ends_with('>'))
        .collect();
    if results != vec![want.as_str()] {
        bail!(
            "expected only `{want}`, got {results:?}\n{}",
            session.screen_dump()
        );
    }
    Ok(())
}

fn assert_accepted_before_executing(
    session: &SessionRun,
    accepted_line: &str,
    menu_marker: &str,
) -> Result<()> {
    let saw_accepted_only = session.frames.iter().any(|frame| {
        let screen = frame.screen_text();
        if screen.contains(menu_marker) || screen.contains("CYCLE_RESULT:") {
            return false;
        }
        frame.find_ascii_cells(accepted_line).is_some()
    });
    if !saw_accepted_only {
        bail!(
            "did not observe `{accepted_line}` accepted without executing before second Enter\n{}",
            session.screen_dump()
        );
    }
    Ok(())
}

fn test_tab_completion_cycle_preview_and_accept(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_cycle_accept", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Sleep 100ms")
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Sleep 150ms")
            .tape("Tab")
            .tape("Sleep 150ms")
            // First Enter accepts `foo` without executing it.
            .tape("Enter")
            .tape("Sleep 200ms")
            // Second Enter executes `__cycle foo`.
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    // Verify BOTH `far` (first Tab) and `foo` (second Tab) render an italic+dim
    // inline preview suffix while the cursor stays at column 11 (`$ __cycle f`).
    let has_preview_frame = |candidate: &str| {
        session.frames.iter().any(|frame| {
            if !frame.screen_text().contains("CommandComp") {
                return false;
            }
            let Some((start_col, row, cells)) = frame.find_ascii_cells(candidate) else {
                return false;
            };
            let suffix = &cells[11..13];
            frame.has_cursor_at(start_col + 11, row)
                && suffix.iter().all(|c| c.is_italic() && c.is_dim())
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

    assert_accepted_before_executing(session, "$ __cycle foo", "CommandComp")?;
    assert_cycle_result_only(session, "foo")
}

fn test_tab_completion_escape_restores_input(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_cycle_escape", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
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
    assert_cycle_result_only(session, "f")
}

fn test_tab_completion_typing_refines_original_input(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_refine", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Sleep 150ms")
            .tape(r#"Type "o""#)
            .tape("Sleep 150ms")
            .tape("Escape")
            .tape("Sleep 150ms")
            .tape("Ctrl+g")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<fo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    // Cursor should be at col 11 after Tab (`$ __cycle f`) and col 12 after typing `o` (`$ __cycle fo`).
    let saw_col_11 = session.frames.iter().any(|f| {
        f.screen_text().contains("CommandComp")
            && f.find_ascii_cells("$ __cycle f")
                .is_some_and(|(c, r, _)| f.has_cursor_at(c + 11, r))
    });
    let saw_col_12 = session.frames.iter().any(|f| {
        f.find_ascii_cells("$ __cycle fo")
            .is_some_and(|(c, r, _)| f.has_cursor_at(c + 12, r))
    });
    if !saw_col_11 || !saw_col_12 {
        bail!(
            "cursor did not track refinement from col 11 ({saw_col_11}) to col 12 ({saw_col_12})\n{}",
            session.screen_dump()
        );
    }

    assert_cycle_result_only(session, "fo")
}

fn test_tab_completion_accept_all_uses_original_span(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_accept_all", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Sleep 100ms")
            .tape("Ctrl+y")
            .tape("Sleep 150ms")
            .tape("Ctrl+g")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<far foo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_cycle_result_only(session, "far foo")
}

fn test_tab_completion_down_arrow_accept_and_execute(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_down_arrow", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Down")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 200ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_accepted_before_executing(session, "$ __cycle foo", "CommandComp")?;
    assert_cycle_result_only(session, "foo")
}

fn test_tab_completion_shift_tab_wraps_backwards(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_shift_tab", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Shift+Tab")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 200ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_accepted_before_executing(session, "$ __cycle foo", "CommandComp")?;
    assert_cycle_result_only(session, "foo")
}

fn test_tab_completion_inline_background_becomes_selected_on_tab(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    let opts = TabCycleOpts {
        inline: true,
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_inline_bg", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Copy "__cycle f""#)
            .tape("Paste")
            .tape("Sleep 100ms")
            .tape("Right")
            .tape("Sleep 350ms")
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Tab")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 200ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_accepted_before_executing(session, "$ __cycle foo", "CommandComp")?;
    assert_cycle_result_only(session, "foo")
}

fn test_tab_completion_automatic_menu_cancellation(ctx: &mut TestContext<'_>) -> Result<()> {
    let opts = TabCycleOpts {
        automatic: true,
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_auto_cancel", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Copy "__cycle f""#)
            .tape("Paste")
            .tape("Sleep 100ms")
            .tape("Right")
            .tape("Wait+Screen@5s /│far/")
            .tape("Down")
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
    assert_cycle_result_only(session, "f")
}

fn test_tab_completion_escape_cancels_pending_completion(ctx: &mut TestContext<'_>) -> Result<()> {
    let opts = TabCycleOpts {
        delay: Some("0.35"),
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_esc_pending", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Sleep 80ms")
            .tape("Escape")
            .tape("Sleep 450ms")
            .tape("Ctrl+g")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<f>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_cycle_result_only(session, "f")
}

fn test_tab_completion_typing_cancels_pending_preview(ctx: &mut TestContext<'_>) -> Result<()> {
    let opts = TabCycleOpts {
        delay: Some("0.35"),
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_type_pending", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Sleep 80ms")
            .tape(r#"Type "b""#)
            .tape("Sleep 450ms")
            .tape("Ctrl+g")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<fb>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_cycle_result_only(session, "fb")
}

fn test_tab_completion_disabled_preview_accepts_on_first_enter(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    let opts = TabCycleOpts {
        preview: Some(false),
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_no_preview", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Sleep 150ms")
            .tape("Tab")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 200ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    // With `--inline-preview false`, the prompt must NOT render an italic preview suffix.
    let saw_italic_preview = session.frames.iter().any(|frame| {
        if !frame.screen_text().contains("CommandComp") {
            return false;
        }
        ["$ __cycle far", "$ __cycle foo"].iter().any(|cand| {
            frame
                .find_ascii_cells(cand)
                .is_some_and(|(_, _, cells)| cells[11..13].iter().any(|c| c.is_italic()))
        })
    });
    if saw_italic_preview {
        bail!(
            "inline preview was still rendered in italics despite `--inline-preview false`\n{}",
            session.screen_dump()
        );
    }

    assert_accepted_before_executing(session, "$ __cycle foo", "CommandComp")?;
    assert_cycle_result_only(session, "foo")
}

fn test_tab_completion_explicit_preview_enabled(ctx: &mut TestContext<'_>) -> Result<()> {
    let opts = TabCycleOpts {
        preview: Some(true),
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_preview_on", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Tab")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 200ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_accepted_before_executing(session, "$ __cycle foo", "CommandComp")?;
    assert_cycle_result_only(session, "foo")
}

fn test_tab_completion_ctrl_j_accepts_before_executing(ctx: &mut TestContext<'_>) -> Result<()> {
    for preview in [None, Some(false)] {
        let opts = TabCycleOpts {
            preview,
            ..Default::default()
        };
        let session = ctx.run(
            tab_cycle_builder("tab_ctrl_j", ctx.cfg, &opts)
                .tape(r#"Wait+Screen@5s /\$/"#)
                .tape("Sleep 250ms")
                .tape(r#"Type "__cycle f""#)
                .tape("Tab")
                .tape("Wait+Screen@5s /CommandComp/")
                .tape("Tab")
                .tape("Sleep 150ms")
                .tape("Ctrl+j")
                .tape("Sleep 200ms")
                .tape("Ctrl+j")
                .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
                .tape("Sleep 150ms")
                .tape(r#"Type "exit 0""#)
                .tape("Enter")
                .tape("Sleep 200ms"),
        )?;
        session.assert_clean_exit()?;
        assert_accepted_before_executing(session, "$ __cycle foo", "CommandComp")?;
        assert_cycle_result_only(session, "foo")?;
    }
    Ok(())
}

fn test_tab_completion_preview_preserves_trailing_args(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_trailing_args", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f tail""#)
            .tape("Left 5")
            .tape("Sleep 100ms")
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Tab")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 200ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo tail>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_accepted_before_executing(session, "$ __cycle foo tail", "CommandComp")?;
    assert_cycle_result_only(session, "foo tail")
}

fn test_tab_completion_unselected_auto_suggestion_not_accepted_by_enter(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    let opts = TabCycleOpts {
        automatic: true,
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_unselected_auto", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Copy "__cycle f""#)
            .tape("Paste")
            .tape("Sleep 100ms")
            .tape("Right")
            .tape("Wait+Screen@5s /│far/")
            .tape("Sleep 100ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<f>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_cycle_result_only(session, "f")
}

fn test_tab_completion_selected_auto_suggestion_accept_and_execute(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    let opts = TabCycleOpts {
        automatic: true,
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_selected_auto", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Copy "__cycle f""#)
            .tape("Paste")
            .tape("Sleep 100ms")
            .tape("Right")
            .tape("Wait+Screen@5s /│far/")
            .tape("Down")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 200ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<far>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_accepted_before_executing(session, "$ __cycle far", "│foo")?;
    assert_cycle_result_only(session, "far")
}

fn test_tab_completion_selected_preview_accepted_by_right_and_end(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    let opts = TabCycleOpts {
        automatic: true,
        inline: true,
        ..Default::default()
    };
    for accept_key in ["Right", "End"] {
        let session = ctx.run(
            tab_cycle_builder(&format!("tab_accept_{accept_key}"), ctx.cfg, &opts)
                .tape(r#"Wait+Screen@5s /\$/"#)
                .tape("Sleep 250ms")
                .tape(r#"Copy "__cycle f""#)
                .tape("Paste")
                .tape("Sleep 100ms")
                .tape("Right")
                .tape("Wait+Screen@5s /│far/")
                .tape("Down")
                .tape("Sleep 150ms")
                .tape("Down")
                .tape("Sleep 150ms")
                .tape(accept_key)
                .tape("Sleep 150ms")
                .tape("Escape")
                .tape("Sleep 100ms")
                .tape("Ctrl+g")
                .tape("Wait+Screen@5s /CYCLE_RESULT:<foo>/")
                .tape("Sleep 150ms")
                .tape(r#"Type "exit 0""#)
                .tape("Enter")
                .tape("Sleep 200ms"),
        )?;
        session.assert_clean_exit()?;
        assert_cycle_result_only(session, "foo")?;
    }
    Ok(())
}

fn test_tab_completion_hidden_inline_not_accepted_word_by_word(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    let opts = TabCycleOpts {
        automatic: true,
        inline: true,
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_hidden_inline_word", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Copy "__cycle f""#)
            .tape("Paste")
            .tape("Sleep 100ms")
            .tape("Right")
            .tape("Wait+Screen@5s /│far/")
            .tape("Down")
            .tape("Sleep 150ms")
            .tape("Down")
            .tape("Sleep 150ms")
            .tape("Ctrl+Right")
            .tape("Sleep 150ms")
            .tape("Escape")
            .tape("Sleep 100ms")
            .tape("Ctrl+g")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<f>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_cycle_result_only(session, "f")
}

fn test_tab_completion_disabled_preview_preserves_inline_acceptance(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    let opts = TabCycleOpts {
        automatic: true,
        inline: true,
        preview: Some(false),
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_no_preview_inline", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Copy "__cycle f""#)
            .tape("Paste")
            .tape("Sleep 100ms")
            .tape("Right")
            .tape("Wait+Screen@5s /│far/")
            .tape("Down")
            .tape("Sleep 150ms")
            .tape("Down")
            .tape("Sleep 150ms")
            .tape("Right")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<far>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_cycle_result_only(session, "far")
}

fn test_tab_completion_mouse_click_retains_typed_position(ctx: &mut TestContext<'_>) -> Result<()> {
    for preview in [true, false] {
        let opts = TabCycleOpts {
            mouse: true,
            preview: Some(preview),
            ..Default::default()
        };
        let session = ctx.run(
            tab_cycle_builder(&format!("tab_mouse_p{preview}"), ctx.cfg, &opts)
                .tape(r#"Wait+Screen@5s /\$/"#)
                .tape("Sleep 250ms")
                .tape(r#"Type "__cycle f""#)
                .tape("Tab")
                .tape("Wait+Screen@5s /CommandComp/")
                .tape("Sleep 150ms")
                // 0-based col 10, row 0 is the typed 'f' in `$ __cycle f`.
                .tape("Click 10 0")
                .tape("Sleep 150ms")
                .tape(r#"Type "X""#)
                .tape("Sleep 150ms")
                .tape("Escape")
                .tape("Sleep 100ms")
                .tape("Ctrl+g")
                .tape("Wait+Screen@5s /CYCLE_RESULT:<Xf>/")
                .tape("Sleep 150ms")
                .tape(r#"Type "exit 0""#)
                .tape("Enter")
                .tape("Sleep 200ms"),
        )?;
        session.assert_clean_exit()?;
        assert_cycle_result_only(session, "Xf")?;
    }
    Ok(())
}

fn test_tab_completion_case_expanding_unicode_prefix(ctx: &mut TestContext<'_>) -> Result<()> {
    let opts = TabCycleOpts {
        extra_rc: &[
            "flyline suggestions set-fuzzy-mode none",
            "__complete_cycle() { COMPREPLY=('İabc' 'i\u{0307}xyz'); }",
        ],
        ..Default::default()
    };

    for (label, typed, extra_tab, expected) in [
        ("combining_dot", "i\u{0307}", true, "İabc"),
        ("capital_dotted_i", "İ", false, "i\u{0307}xyz"),
    ] {
        let mut builder = tab_cycle_builder(&format!("tab_unicode_{label}"), ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(format!(r#"Type "__cycle {typed}""#))
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Sleep 150ms");
        if extra_tab {
            builder = builder.tape("Tab").tape("Sleep 150ms");
        }
        let session = ctx.run(
            builder
                .tape("Enter")
                .tape("Sleep 200ms")
                .tape("Enter")
                .tape(format!("Wait+Screen@5s /CYCLE_RESULT:<{expected}>/"))
                .tape("Sleep 150ms")
                .tape(r#"Type "exit 0""#)
                .tape("Enter")
                .tape("Sleep 200ms"),
        )?;
        session.assert_clean_exit()?;

        // While the menu is open, cursor must stay at col 11 (`$ __cycle ` = 10 cols + 1 grapheme).
        let saw_col_11 = session.frames.iter().any(|f| {
            f.screen_text().contains("CommandComp")
                && f.find_ascii_cells("$ __cycle ")
                    .is_some_and(|(c, r, _)| f.has_cursor_at(c + 11, r))
        });
        if !saw_col_11 {
            bail!(
                "case-expanding Unicode prefix ({label}) did not keep cursor at col 11\n{}",
                session.screen_dump()
            );
        }

        // Verify first Enter accepted without executing immediately.
        let saw_closed_before_exec = session.frames.iter().any(|f| {
            let screen = f.screen_text();
            !screen.contains("CommandComp")
                && !screen.contains("CYCLE_RESULT:")
                && screen.contains(expected)
        });
        if !saw_closed_before_exec {
            bail!(
                "case-expanding Unicode prefix ({label}) executed before second Enter\n{}",
                session.screen_dump()
            );
        }

        assert_cycle_result_only(session, expected)?;
    }
    Ok(())
}

fn test_tab_completion_escaped_filename_space(ctx: &mut TestContext<'_>) -> Result<()> {
    let opts = TabCycleOpts {
        files: &["foo one", "foo two"],
        ..Default::default()
    };
    let session = ctx.run(
        tab_cycle_builder("tab_escaped_space", ctx.cfg, &opts)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Copy "__cycle foo\\ ""#)
            .tape("Paste")
            .tape("Sleep 200ms")
            .tape("Tab")
            .tape("Wait+Screen@5s /FilenameExpansion/")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 200ms")
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<foo one>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    // `$ __cycle foo\ ` is 15 cells, so cursor stays at 0-based col 15 during preview.
    let saw_col_15 = session.frames.iter().any(|f| {
        f.screen_text().contains("FilenameExpansion")
            && f.find_ascii_cells(r#"$ __cycle foo\ "#)
                .is_some_and(|(c, r, _)| f.has_cursor_at(c + 15, r))
    });
    if !saw_col_15 {
        bail!(
            "escaped filename space did not keep cursor at col 15 during preview\n{}",
            session.screen_dump()
        );
    }

    assert_accepted_before_executing(session, r#"$ __cycle foo\ one"#, "FilenameExpansion")?;
    assert_cycle_result_only(session, "foo one")
}

fn test_tab_completion_incomplete_command_multiline_continuation(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_multiline", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "if __cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 150ms")
            .tape(r#"Type "then :; fi""#)
            .tape("Enter")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<far>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_cycle_result_only(session, "far")
}

fn test_tab_completion_enter_accept_is_single_undo_step(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        tab_cycle_builder("tab_undo_accept", ctx.cfg, &TabCycleOpts::default())
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "__cycle f""#)
            .tape("Tab")
            .tape("Wait+Screen@5s /CommandComp/")
            .tape("Tab")
            .tape("Sleep 150ms")
            .tape("Enter")
            .tape("Sleep 150ms")
            .tape("Ctrl+z")
            .tape("Sleep 150ms")
            .tape("Ctrl+g")
            .tape("Wait+Screen@5s /CYCLE_RESULT:<f>/")
            .tape("Sleep 150ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;
    assert_cycle_result_only(session, "f")
}

// ---------------------------------------------------------------------------
// Syntax highlighting tests
// ---------------------------------------------------------------------------

fn test_syntax_highlighting_valid_vs_invalid_command(ctx: &mut TestContext<'_>) -> Result<()> {
    let session = ctx.run(
        SessionBuilder::new("syntax_highlight")
            .with_default_flyline_rc(ctx.cfg)
            .tape(r#"Wait+Screen@5s /\$/"#)
            .tape("Sleep 250ms")
            .tape(r#"Type "echo hi""#)
            .tape("Sleep 200ms")
            .tape("Ctrl+u")
            .tape("Sleep 150ms")
            .tape(r#"Type "__not_a_real_cmd_xyz""#)
            .tape("Sleep 200ms")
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

// ---------------------------------------------------------------------------
// Shell integration (OSC 133 / OSC 633) protocol & coordinate tests
// ---------------------------------------------------------------------------

fn test_shell_integration_multiline_no_duplicate_prompt_marks(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    // Uses default send_shell_integration_codes (must default to Full).
    let session = ctx.run(
        SessionBuilder::new("osc133_multiline_dedup")
            .size(80, 16)
            .with_default_flyline_rc(ctx.cfg)
            .rc_line("PS1='PROMPT> '")
            .tape(r#"Wait+Screen@5s /PROMPT>/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "echo \\""#)
            .tape("Enter")
            .tape("Sleep 120ms")
            .tape(r#"Type "line2 \\""#)
            .tape("Enter")
            .tape("Sleep 120ms")
            .tape(r#"Type "line3""#)
            .tape("Sleep 120ms")
            // Move vertically across lines: must NOT re-emit 133;A or 133;B.
            .tape("Up")
            .tape("Sleep 120ms")
            .tape("Up")
            .tape("Sleep 120ms")
            .tape("Down")
            .tape("Sleep 120ms")
            .tape("Down")
            .tape("Sleep 120ms")
            .tape("Enter")
            .tape(r#"Wait+Screen@5s /line2 line3/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let trace = OscTrace::parse(&session.raw_bytes, 80, 16);

    // Default ShellIntegrationLevel::Full must emit full D -> A -> B -> C -> D lifecycle
    // for the two prompts (echo command + exit 0).
    let marks_a = trace.marks_of(133, 'A');
    let marks_b = trace.marks_of(133, 'B');
    let marks_c = trace.marks_of(133, 'C');
    let marks_d = trace.marks_of(133, 'D');

    if marks_a.len() != 2 || marks_b.len() != 2 || marks_c.len() != 2 || marks_d.len() != 2 {
        bail!(
            "expected exactly 2 each of 133 A/B/C/D for 2 prompts (no duplicates on multiline Up/Down or submit), got A={} B={} C={} D={}\n{}",
            marks_a.len(),
            marks_b.len(),
            marks_c.len(),
            marks_d.len(),
            trace.dump(),
        );
    }

    // Prompt 1: A at col 0 on `PROMPT>`, B at col 8 right after `PROMPT> `,
    // C on the row immediately below the 3-line command (`abs_row == A.abs_row + 3`).
    let a1 = marks_a[0];
    let b1 = marks_b[0];
    let c1 = marks_c[0];
    if a1.col != 0 || !a1.row_text.starts_with("PROMPT>") {
        bail!(
            "prompt 1 133;A landed at wrong position: {a1:?}\n{}",
            trace.dump()
        );
    }
    if b1.abs_row != a1.abs_row || b1.col != 8 {
        bail!(
            "prompt 1 133;B expected at ({}, 8), got ({}, {})\n{}",
            a1.abs_row,
            b1.abs_row,
            b1.col,
            trace.dump()
        );
    }
    if c1.abs_row != a1.abs_row + 3 || c1.col != 0 {
        bail!(
            "prompt 1 133;C expected at ({}, 0) below 3-line command, got ({}, {})\n{}",
            a1.abs_row + 3,
            c1.abs_row,
            c1.col,
            trace.dump()
        );
    }

    // Ordering for prompt 1: D0 < A1 < B1 < C1 < D1 < A2 < B2 < C2.
    let seq: Vec<char> = trace
        .marks
        .iter()
        .filter(|m| m.protocol == 133)
        .map(|m| m.kind)
        .collect();
    if seq != ['D', 'A', 'B', 'C', 'D', 'A', 'B', 'C'] {
        bail!(
            "unexpected OSC 133 lifecycle sequence: {seq:?}\n{}",
            trace.dump()
        );
    }

    Ok(())
}

fn test_shell_integration_tall_command_does_not_clamp_prompt_marks(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    // 8-row terminal with a 10-line command exercises both editing-time scrolling
    // and publish_submitted_prefix on submit. Prompt marks must NEVER clamp onto
    // viewport row 0 (e.g. `L3 \`) when row 0 of Contents has scrolled off-screen.
    let mut builder = SessionBuilder::new("osc133_tall_command")
        .size(60, 8)
        .with_default_flyline_rc(ctx.cfg)
        .rc_line("PS1='PROMPT> '")
        .tape(r#"Wait+Screen@5s /PROMPT>/"#)
        .tape("Sleep 200ms")
        .tape(r#"Type "echo \\""#)
        .tape("Enter")
        .tape("Sleep 80ms");

    for n in 1..=8 {
        builder = builder
            .tape(format!(r#"Type "L{n} \\""#))
            .tape("Enter")
            .tape("Sleep 80ms");
    }

    let session = ctx.run(
        builder
            .tape(r#"Type "L9""#)
            .tape("Sleep 120ms")
            .tape("Enter")
            .tape(r#"Wait+Screen@5s /L1 L2 L3 L4 L5 L6 L7 L8 L9/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let trace = OscTrace::parse(&session.raw_bytes, 60, 8);
    let marks_a = trace.marks_of(133, 'A');
    let marks_b = trace.marks_of(133, 'B');
    let marks_c = trace.marks_of(133, 'C');

    // Prompt 1 emits A/B once on initial draw, then publish_submitted_prefix
    // clears the viewport with ED(0) and restores A/B on `PROMPT> echo \` before
    // scrolling it into scrollback; prompt 2 (`exit 0`) emits A/B once.
    if marks_a.len() != 3 || marks_b.len() != 3 || marks_c.len() != 2 {
        bail!(
            "expected 3 A, 3 B (initial + prefix restore + prompt 2) and 2 C marks, got A={} B={} C={}\n{}",
            marks_a.len(),
            marks_b.len(),
            marks_c.len(),
            trace.dump(),
        );
    }

    for a in &marks_a {
        if a.col != 0 || !a.row_text.starts_with("PROMPT>") {
            bail!(
                "133;A landed off the prompt line (clamped onto scrolled body?): {a:?}\n{}",
                trace.dump()
            );
        }
    }
    for (a, b) in marks_a.iter().zip(marks_b.iter()) {
        if b.abs_row != a.abs_row || b.col != 8 || !b.row_text.starts_with("PROMPT>") {
            bail!(
                "133;B did not match prompt row/col 8 (a={a:?}, b={b:?})\n{}",
                trace.dump()
            );
        }
    }

    // Verify the prefix-restored mark landed specifically on `PROMPT> echo \` (not `L3 \`).
    if !marks_a[1].row_text.contains("PROMPT> echo") {
        bail!(
            "expected publish_submitted_prefix to restore 133;A on `PROMPT> echo \\`, got {:?}\n{}",
            marks_a[1],
            trace.dump()
        );
    }

    Ok(())
}

fn test_shell_integration_prompt_ruler_and_d_ordering(ctx: &mut TestContext<'_>) -> Result<()> {
    // Configure a visible ASCII prompt ruler (applies from prompt 2 onward) and
    // run a command with no trailing newline so prompt 2 triggers both the
    // missing-newline marker and the prompt ruler.
    let session = ctx.run(
        SessionBuilder::new("osc133_ruler_and_d_order")
            .size(60, 14)
            .with_default_flyline_rc(ctx.cfg)
            .rc_line("PS1='PROMPT> '")
            .rc_line("PROMPT_RULER='-'")
            .tape(r#"Wait+Screen@5s /PROMPT>/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "printf 'NO_NL'""#)
            .tape("Enter")
            .tape(r#"Wait+Screen@5s /NO_NL/"#)
            .tape(r#"Wait+Screen@5s /----/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    session.assert_clean_exit()?;

    let trace = OscTrace::parse(&session.raw_bytes, 60, 14);
    let marks_d = trace.marks_of(133, 'D');
    let marks_a = trace.marks_of(133, 'A');
    let marks_b = trace.marks_of(133, 'B');

    if marks_d.len() != 2 || marks_a.len() != 2 || marks_b.len() != 2 {
        bail!(
            "expected 2 D/A/B marks, got D={} A={} B={}\n{}",
            marks_d.len(),
            marks_a.len(),
            marks_b.len(),
            trace.dump(),
        );
    }

    // 1) Prompt 2's 133;D must appear BEFORE `[flyline inserted newline]` in pty.raw,
    //    and right at the end of `NO_NL` (col 5).
    let d2 = marks_d[1];
    let Some(no_nl_pos) = find_subslice(&session.raw_bytes, b"NO_NL") else {
        bail!("NO_NL missing from raw PTY output");
    };
    let after_no_nl = &session.raw_bytes[no_nl_pos..];
    let Some(marker_rel) = find_subslice(after_no_nl, b"[flyline inserted newline]") else {
        bail!(
            "[flyline inserted newline] missing after NO_NL in raw PTY output\n{}",
            trace.dump()
        );
    };
    let marker_abs = no_nl_pos + marker_rel;
    if !(d2.byte_offset > no_nl_pos && d2.byte_offset < marker_abs) {
        bail!(
            "133;D (offset {}) must be emitted after NO_NL ({}) and before [flyline inserted newline] ({})\n{}",
            d2.byte_offset,
            no_nl_pos,
            marker_abs,
            trace.dump()
        );
    }
    if d2.col != 5 || d2.row_text != "NO_NL" {
        bail!(
            "133;D should close command output right after `NO_NL` at col 5, got col={} row_text={:?}\n{}",
            d2.col,
            d2.row_text,
            trace.dump()
        );
    }

    // 2) Prompt 2's 133;A must sit on the `PROMPT>` row, NOT on the `----` ruler row above it.
    let a2 = marks_a[1];
    let b2 = marks_b[1];
    if a2.col != 0 || !a2.row_text.starts_with("PROMPT>") {
        bail!(
            "prompt 2 133;A landed on ruler or wrong row instead of PROMPT>: {a2:?}\n{}",
            trace.dump()
        );
    }
    if a2.abs_row == 0 || !trace.final_line(a2.abs_row - 1).starts_with("----") {
        bail!(
            "expected prompt ruler line immediately above prompt 2 133;A row {}, got {:?}\n{}",
            a2.abs_row,
            a2.abs_row.checked_sub(1).map(|r| trace.final_line(r)),
            trace.dump()
        );
    }
    if b2.abs_row != a2.abs_row || b2.col != 8 {
        bail!(
            "prompt 2 133;B expected at ({}, 8), got ({}, {})\n{}",
            a2.abs_row,
            b2.abs_row,
            b2.col,
            trace.dump()
        );
    }

    Ok(())
}

fn test_shell_integration_vscode_lifecycle_and_multiplexer_override(
    ctx: &mut TestContext<'_>,
) -> Result<()> {
    // Sub-case 1: Direct VS Code integrated terminal emits OSC 633 cleanly without
    // duplicate 633;A/B on vertical cursor moves or submit.
    let vsc_session = ctx.run(
        SessionBuilder::new("osc633_vscode_direct")
            .size(80, 14)
            .env("TERM_PROGRAM", "vscode")
            .env("VSCODE_NONCE", "testnonce")
            .with_default_flyline_rc(ctx.cfg)
            .rc_line("PS1='VSC> '")
            .tape(r#"Wait+Screen@5s /VSC>/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "echo \\""#)
            .tape("Enter")
            .tape("Sleep 120ms")
            .tape(r#"Type "VSC_OK""#)
            .tape("Sleep 120ms")
            .tape("Up")
            .tape("Sleep 120ms")
            .tape("Down")
            .tape("Sleep 120ms")
            .tape("Enter")
            .tape(r#"Wait+Screen@5s /VSC_OK/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    vsc_session.assert_clean_exit()?;

    let vsc_trace = OscTrace::parse(&vsc_session.raw_bytes, 80, 14);
    let osc133_in_vsc: Vec<_> = vsc_trace
        .marks
        .iter()
        .filter(|m| m.protocol == 133)
        .collect();
    if !osc133_in_vsc.is_empty() {
        bail!(
            "direct VS Code session unexpectedly emitted OSC 133 marks:\n{}",
            vsc_trace.dump()
        );
    }

    let vsc_seq: Vec<char> = vsc_trace
        .marks
        .iter()
        .filter(|m| m.protocol == 633)
        .map(|m| m.kind)
        .collect();
    // Prompt 1: D, P, A, B, E, C; Prompt 2: D, P, A, B, E, C.
    if vsc_seq != ['D', 'P', 'A', 'B', 'E', 'C', 'D', 'P', 'A', 'B', 'E', 'C'] {
        bail!(
            "unexpected OSC 633 lifecycle sequence: {vsc_seq:?}\n{}",
            vsc_trace.dump()
        );
    }
    let e_marks = vsc_trace.marks_of(633, 'E');
    if !e_marks[0].payload.ends_with(";testnonce") {
        bail!(
            "expected 633;E to include VSCODE_NONCE, got {:?}\n{}",
            e_marks[0].payload,
            vsc_trace.dump()
        );
    }
    let a_marks = vsc_trace.marks_of(633, 'A');
    let b_marks = vsc_trace.marks_of(633, 'B');
    if a_marks[0].col != 0 || !a_marks[0].row_text.starts_with("VSC>") || b_marks[0].col != 5 {
        bail!(
            "unexpected 633;A/B coordinates (a={:?}, b={:?})\n{}",
            a_marks[0],
            b_marks[0],
            vsc_trace.dump()
        );
    }

    // Sub-case 2: Multiplexer (Zellij) inside VS Code must emit standard OSC 133,
    // NOT VS Code's OSC 633.
    let mux_session = ctx.run(
        SessionBuilder::new("osc133_vscode_inside_zellij")
            .size(80, 14)
            .env("TERM_PROGRAM", "vscode")
            .env("ZELLIJ", "0")
            .with_default_flyline_rc(ctx.cfg)
            .rc_line("PS1='MUX> '")
            .tape(r#"Wait+Screen@5s /MUX>/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "echo MUX_OK""#)
            .tape("Enter")
            .tape(r#"Wait+Screen@5s /MUX_OK/"#)
            .tape("Sleep 200ms")
            .tape(r#"Type "exit 0""#)
            .tape("Enter")
            .tape("Sleep 200ms"),
    )?;
    mux_session.assert_clean_exit()?;

    let mux_trace = OscTrace::parse(&mux_session.raw_bytes, 80, 14);
    let osc633_in_mux: Vec<_> = mux_trace
        .marks
        .iter()
        .filter(|m| m.protocol == 633)
        .collect();
    if !osc633_in_mux.is_empty() {
        bail!(
            "Zellij inside VS Code unexpectedly emitted OSC 633 instead of OSC 133:\n{}",
            mux_trace.dump()
        );
    }
    let mux_seq: Vec<char> = mux_trace
        .marks
        .iter()
        .filter(|m| m.protocol == 133)
        .map(|m| m.kind)
        .collect();
    if mux_seq != ['D', 'A', 'B', 'C', 'D', 'A', 'B', 'C'] {
        bail!(
            "expected full OSC 133 lifecycle when Zellij runs inside VS Code, got {mux_seq:?}\n{}",
            mux_trace.dump()
        );
    }

    Ok(())
}

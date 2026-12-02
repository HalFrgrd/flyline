use crate::{app::App, dparser};
use flybuffer::TextBuffer;

/// Returns the corresponding closing character for surrounding a selection,
/// or `None` if `c` is not a recognised pairing character.
pub(crate) fn surround_closing_char(c: char) -> Option<char> {
    match c {
        '(' => Some(')'),
        '[' => Some(']'),
        '{' => Some('}'),
        '"' => Some('"'),
        '\'' => Some('\''),
        '`' => Some('`'),
        _ => None,
    }
}

pub(crate) fn handle_char_insertion(
    buffer: &mut TextBuffer,
    dparser_tokens_cache: &mut Vec<dparser::AnnotatedToken>,
    c: char,
) {
    if dparser::DParser::consume_overwritten_auto_inserted_closing(
        dparser_tokens_cache,
        c,
        buffer.cursor_byte_pos(),
    ) {
        log::info!(
            "Not inserting char '{}' to avoid overwriting auto-inserted closing token",
            c
        );
        buffer.move_right();
    } else {
        let inserted_pos = buffer.cursor_byte_pos();
        buffer.insert_char(c);

        let tokens_after_insertion = dparser::DParser::parse_and_transfer_auto_inserted_flags(
            buffer.buffer(),
            dparser_tokens_cache,
        );

        if let Some(closing) = dparser::DParser::closing_char_to_insert_after_insertion(
            &tokens_after_insertion,
            dparser_tokens_cache,
            c,
            inserted_pos,
        ) {
            buffer.insert_char(closing);
            buffer.move_left();
            let closing_pos = buffer.cursor_byte_pos();
            let mut final_tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(
                buffer.buffer(),
                dparser_tokens_cache,
            );

            if dparser::DParser::mark_auto_inserted_closing(&mut final_tokens, closing, closing_pos)
            {
                log::info!(
                    "Inserted auto-closing char '{}' at byte position {}",
                    closing,
                    closing_pos
                );
            } else {
                log::warn!(
                    "Inserted auto-closing char '{}' at byte position {}, but failed to mark it in dparser cache",
                    closing,
                    closing_pos
                );
            }

            *dparser_tokens_cache = final_tokens;
        } else {
            *dparser_tokens_cache = tokens_after_insertion;
        }
    }
}

/// If the token immediately to the right of the cursor is an auto-inserted closing token
/// that is paired with the token the cursor is right after, delete it.
/// This is called before a simple Backspace so that deleting an auto-paired opener also
/// removes the auto-inserted closer.
pub(crate) fn delete_auto_inserted_closing_if_present(
    buffer: &mut TextBuffer,
    dparser_tokens_cache: &[dparser::AnnotatedToken],
) {
    let cursor_pos = buffer.cursor_byte_pos();

    if dparser::DParser::should_delete_auto_inserted_closing(dparser_tokens_cache, cursor_pos) {
        buffer.delete_right();
        return;
    }

    // Fallback for parser edge cases (notably consecutive `(` that can be tokenized
    // as arithmetic-command boundaries): if the cursor is directly between `(` and `)`,
    // delete the right paren first so Backspace removes the innermost pair.
    if cursor_pos > 0 {
        let left_char = buffer.buffer()[..cursor_pos].chars().next_back();
        let right_char = buffer.buffer()[cursor_pos..].chars().next();
        if left_char == Some('(') && right_char == Some(')') {
            buffer.delete_right();
        }
    }
}

impl App<'_> {
    pub(crate) fn handle_char_insertion(&mut self, c: char) {
        handle_char_insertion(&mut self.buffer, &mut self.dparser_tokens_cache, c);
    }

    pub(crate) fn delete_auto_inserted_closing_if_present(&mut self) {
        delete_auto_inserted_closing_if_present(&mut self.buffer, &self.dparser_tokens_cache);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flybuffer::TextBuffer;

    fn parsed(input: &str) -> Vec<dparser::AnnotatedToken> {
        dparser::DParser::parse_and_annotate(input)
    }

    #[test]
    fn parser_driven_quote_autoclose_uses_post_insertion_buffer() {
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '"');

        assert_eq!(buffer.buffer(), "echo \"\"");
        assert_eq!(buffer.cursor_byte_pos(), 6);
    }

    #[test]
    fn parser_driven_quote_does_not_autoclose_when_it_closed_an_existing_pair() {
        let mut buffer = TextBuffer::new("echo \"hello");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '"');

        assert_eq!(buffer.buffer(), "echo \"hello\"");
        assert_eq!(buffer.cursor_byte_pos(), 12);
    }

    #[test]
    fn parser_driven_dollar_expansion_inside_double_quotes_still_autocloses() {
        let mut buffer = TextBuffer::new("\"$\"");
        let mut tokens = parsed(buffer.buffer());
        buffer.move_left();

        handle_char_insertion(&mut buffer, &mut tokens, '(');

        assert_eq!(buffer.buffer(), "\"$()\"");
        assert_eq!(buffer.cursor_byte_pos(), 3);
    }

    #[test]
    fn consume_overwritten_auto_inserted_closing_clears_flag_without_reparsing() {
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '"');
        assert_eq!(buffer.buffer(), "echo \"\"");
        assert_eq!(buffer.cursor_byte_pos(), 6);

        handle_char_insertion(&mut buffer, &mut tokens, '"');
        assert_eq!(buffer.buffer(), "echo \"\"");
        assert_eq!(buffer.cursor_byte_pos(), 7);
    }

    #[test]
    fn delete_helper_detects_matching_auto_inserted_closing() {
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '"');
        assert_eq!(buffer.buffer(), "echo \"\"");
        assert_eq!(buffer.cursor_byte_pos(), 6);

        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        assert_eq!(buffer.buffer(), "echo \"");
        assert_eq!(buffer.cursor_byte_pos(), 6);

        let mut no_pair_buffer = TextBuffer::new("echo \"");
        let no_pair_tokens = parsed(no_pair_buffer.buffer());
        delete_auto_inserted_closing_if_present(&mut no_pair_buffer, &no_pair_tokens);
        assert_eq!(no_pair_buffer.buffer(), "echo \"");
    }

    #[test]
    fn inserting_opening_quote_inserts_closing_and_positions_cursor_inside() {
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '"');

        assert_eq!(buffer.buffer(), "echo \"\"");
        assert_eq!(buffer.cursor_byte_pos(), 6);
    }

    #[test]
    fn inserting_closing_quote_over_auto_inserted_one_moves_cursor_without_duplicating() {
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '"');
        assert_eq!(buffer.buffer(), "echo \"\"");
        assert_eq!(buffer.cursor_byte_pos(), 6);

        handle_char_insertion(&mut buffer, &mut tokens, '"');
        assert_eq!(buffer.buffer(), "echo \"\"");
        assert_eq!(buffer.cursor_byte_pos(), 7);
    }

    #[test]
    fn backspace_on_opener_also_removes_auto_inserted_closer() {
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '"');
        assert_eq!(buffer.buffer(), "echo \"\"");

        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        let tokens =
            dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);

        assert_eq!(buffer.buffer(), "echo ");
        assert_eq!(buffer.cursor_byte_pos(), 5);
        let _ = tokens;
    }

    #[test]
    fn single_quote_inside_cmdsubst_inside_double_quote_autocloses() {
        let mut buffer = TextBuffer::new("echo \"$(echo foo  )\"");
        buffer.move_left();
        buffer.move_left();
        buffer.move_left();
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '\'');

        assert_eq!(buffer.buffer(), "echo \"$(echo foo '' )\"");
        assert_eq!(buffer.cursor_byte_pos(), 18);
    }

    #[test]
    fn single_quote_inside_nested_cmdsubst_inside_double_quote_autocloses() {
        let mut buffer = TextBuffer::new("echo \"$($(echo foo  ))\"");
        let insertion_pos = buffer
            .buffer()
            .find("  ))\"")
            .expect("fixture should contain the nested cmdsubst tail")
            + 1;
        buffer.move_to_start();
        while buffer.cursor_byte_pos() < insertion_pos {
            buffer.move_right();
        }
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '\'');

        assert_eq!(buffer.buffer(), "echo \"$($(echo foo '' ))\"");
        assert_eq!(buffer.cursor_byte_pos(), insertion_pos + 1);
    }

    #[test]
    fn repeated_backspace_on_nested_auto_inserted_parens_removes_inner_pair_each_time() {
        let mut buffer = TextBuffer::new("");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '(');
        handle_char_insertion(&mut buffer, &mut tokens, '(');
        handle_char_insertion(&mut buffer, &mut tokens, '(');
        assert_eq!(buffer.buffer(), "((()))");
        assert_eq!(buffer.cursor_byte_pos(), 3);

        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        assert_eq!(buffer.buffer(), "(())");
        assert_eq!(buffer.cursor_byte_pos(), 2);

        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        assert_eq!(buffer.buffer(), "()");
        assert_eq!(buffer.cursor_byte_pos(), 1);

        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        assert_eq!(buffer.buffer(), "");
        assert_eq!(buffer.cursor_byte_pos(), 0);

        let _ = tokens;
    }

    // ---- square-bracket auto-close tests (after flash upgrade) ----

    #[test]
    fn inserting_open_square_bracket_after_command_inserts_closing_and_positions_cursor_inside() {
        // `[` after a command word is a regular argument and should auto-close.
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');

        assert_eq!(buffer.buffer(), "echo []");
        assert_eq!(buffer.cursor_byte_pos(), 6);
    }

    #[test]
    fn inserting_close_square_bracket_over_auto_inserted_one_moves_cursor_without_duplicating() {
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');
        assert_eq!(buffer.buffer(), "echo []");
        assert_eq!(buffer.cursor_byte_pos(), 6);

        handle_char_insertion(&mut buffer, &mut tokens, ']');
        assert_eq!(buffer.buffer(), "echo []");
        assert_eq!(buffer.cursor_byte_pos(), 7);
    }

    #[test]
    fn backspace_on_open_square_bracket_also_removes_auto_inserted_close() {
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');
        assert_eq!(buffer.buffer(), "echo []");

        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        let tokens =
            dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);

        assert_eq!(buffer.buffer(), "echo ");
        assert_eq!(buffer.cursor_byte_pos(), 5);
        let _ = tokens;
    }

    #[test]
    fn open_square_bracket_at_start_of_command_is_not_autoclosed() {
        // At any command position (here: empty buffer; see the pipe/semicolon
        // tests below for the other cases) `[` is the POSIX `[` test command —
        // the user types `[ ... ]` themselves so we must not auto-insert `]`.
        let mut buffer = TextBuffer::new("");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');

        assert_eq!(buffer.buffer(), "[");
        assert_eq!(buffer.cursor_byte_pos(), 1);
    }

    #[test]
    fn open_square_bracket_after_pipe_is_in_command_position_and_not_autoclosed() {
        // After a pipe, the next word is a fresh command — so `[` is again at
        // command position and must not be auto-closed.
        let mut buffer = TextBuffer::new("echo hi | ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');

        assert_eq!(buffer.buffer(), "echo hi | [");
        assert_eq!(buffer.cursor_byte_pos(), 11);
    }

    #[test]
    fn open_square_bracket_after_semicolon_is_in_command_position_and_not_autoclosed() {
        let mut buffer = TextBuffer::new("echo hi; ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');

        assert_eq!(buffer.buffer(), "echo hi; [");
        assert_eq!(buffer.cursor_byte_pos(), 10);
    }

    #[test]
    fn open_square_bracket_in_middle_of_argument_list_is_autoclosed() {
        // `[` after an existing argument is not in command position and should
        // be auto-closed like any other `[` opener.
        let mut buffer = TextBuffer::new("ls -l ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');

        assert_eq!(buffer.buffer(), "ls -l []");
        assert_eq!(buffer.cursor_byte_pos(), 7);
    }

    #[test]
    fn square_bracket_overwrites_auto_inserted_closing_with_content_inside() {
        // Issue #815: echo [x] followed by typing `]` should overwrite `]` instead of duplicating it
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');
        assert_eq!(buffer.buffer(), "echo []");
        assert_eq!(buffer.cursor_byte_pos(), 6);

        handle_char_insertion(&mut buffer, &mut tokens, 'x');
        assert_eq!(buffer.buffer(), "echo [x]");
        assert_eq!(buffer.cursor_byte_pos(), 7);

        handle_char_insertion(&mut buffer, &mut tokens, ']');
        assert_eq!(buffer.buffer(), "echo [x]");
        assert_eq!(buffer.cursor_byte_pos(), 8);
    }

    #[test]
    fn square_bracket_double_backspace_removes_auto_inserted_closing() {
        // Issue #815: echo [x followed by 2x backspace should remove auto-inserted `]`
        let mut buffer = TextBuffer::new("echo ");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '[');
        assert_eq!(buffer.buffer(), "echo []");
        assert_eq!(buffer.cursor_byte_pos(), 6);

        handle_char_insertion(&mut buffer, &mut tokens, 'x');
        assert_eq!(buffer.buffer(), "echo [x]");
        assert_eq!(buffer.cursor_byte_pos(), 7);

        // First backspace: deletes 'x'
        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        assert_eq!(buffer.buffer(), "echo []");
        assert_eq!(buffer.cursor_byte_pos(), 6);

        // Second backspace: deletes '[' and also removes auto-inserted ']'
        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        assert_eq!(buffer.buffer(), "echo ");
        assert_eq!(buffer.cursor_byte_pos(), 5);
        let _ = tokens;
    }

    #[test]
    fn brace_autoclose_in_word_prefix() {
        let mut buffer = TextBuffer::new("echo ./foo/");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '{');

        assert_eq!(buffer.buffer(), "echo ./foo/{}");
        assert_eq!(buffer.cursor_byte_pos(), 12);

        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);

        assert_eq!(buffer.buffer(), "echo ./foo/");
        assert_eq!(buffer.cursor_byte_pos(), 11);
        let _ = tokens;
    }

    #[test]
    fn brace_with_content_double_backspace_removes_auto_inserted_closing() {
        let mut buffer = TextBuffer::new("echo ./foo/");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '{');
        assert_eq!(buffer.buffer(), "echo ./foo/{}");
        assert_eq!(buffer.cursor_byte_pos(), 12);

        handle_char_insertion(&mut buffer, &mut tokens, 'a');
        assert_eq!(buffer.buffer(), "echo ./foo/{a}");
        assert_eq!(buffer.cursor_byte_pos(), 13);

        // First backspace: deletes 'a'
        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        assert_eq!(buffer.buffer(), "echo ./foo/{}");
        assert_eq!(buffer.cursor_byte_pos(), 12);

        // Second backspace: deletes '{' and also removes auto-inserted '}'
        delete_auto_inserted_closing_if_present(&mut buffer, &tokens);
        buffer.delete_left();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        assert_eq!(buffer.buffer(), "echo ./foo/");
        assert_eq!(buffer.cursor_byte_pos(), 11);
        let _ = tokens;
    }

    #[test]
    fn brace_overwrite_auto_inserted_closing() {
        let mut buffer = TextBuffer::new("echo ./foo/");
        let mut tokens = parsed(buffer.buffer());

        handle_char_insertion(&mut buffer, &mut tokens, '{');
        assert_eq!(buffer.buffer(), "echo ./foo/{}");
        assert_eq!(buffer.cursor_byte_pos(), 12);

        handle_char_insertion(&mut buffer, &mut tokens, '}');
        assert_eq!(buffer.buffer(), "echo ./foo/{}");
        assert_eq!(buffer.cursor_byte_pos(), 13);
    }

    /// Simulates typing `typed` one character at a time from an empty buffer, including the
    /// end-of-frame `parse_and_transfer_auto_inserted_flags` refresh performed by `App`.
    fn type_chars_from_empty(typed: &str) -> (TextBuffer, Vec<dparser::AnnotatedToken>) {
        let mut buffer = TextBuffer::new("");
        let mut tokens = parsed(buffer.buffer());

        for c in typed.chars() {
            handle_char_insertion(&mut buffer, &mut tokens, c);
            tokens =
                dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        }

        (buffer, tokens)
    }

    fn backspace_once(buffer: &mut TextBuffer, tokens: &mut Vec<dparser::AnnotatedToken>) {
        delete_auto_inserted_closing_if_present(buffer, tokens);
        buffer.delete_left();
        *tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), tokens);
    }

    // ---- Issue #1079: quotes inside auto-closed constructs ----

    #[test]
    fn issue_1079_typing_quoted_strings_inside_auto_closed_constructs_overwrites_outer_closers() {
        let cases = [
            "echo $(echo '1')",
            "echo \"$(echo '1')\"",
            "echo \"$(echo \"1\")\"",
            "echo \"${x:-'1'}\"",
            "echo \"${x:-\"1\"}\"",
            "echo \"`echo '1'`\"",
            "echo \"('1')\"",
            "echo \"a=$(echo 1) b=$(echo 2)\"",
            "echo \"a=$(echo '1') b=$(echo 2)\"",
            "echo \"$($(echo '1'))\"",
            "echo \"$($(echo \"1\"))\"",
            "echo ('1')",
            "echo ['1']",
            "echo {'1'}",
            "echo ${x:-'1'}",
            "echo `echo '1'`",
        ];

        for typed in cases {
            let (buffer, tokens) = type_chars_from_empty(typed);
            assert_eq!(buffer.buffer(), typed);
            assert_eq!(buffer.cursor_byte_pos(), typed.len());
            assert!(tokens.iter().all(|t| {
                !t.annotations
                    .closing
                    .as_ref()
                    .is_some_and(|c| c.is_auto_inserted)
            }));
        }
    }

    #[test]
    fn literal_closer_inside_quotes_does_not_consume_outer_closer_until_quote_closes() {
        // Typing `)` inside `'...'` must insert a literal `)` without consuming the outer `$(`
        // auto-inserted `)`, and typing the outer `)` after closing the single quote must still
        // skip the auto-inserted `)`.
        let mut buffer = TextBuffer::new("");
        let mut tokens = parsed(buffer.buffer());

        for c in "echo $(echo ".chars() {
            handle_char_insertion(&mut buffer, &mut tokens, c);
        }
        assert_eq!(buffer.buffer(), "echo $(echo )");
        assert_eq!(buffer.cursor_byte_pos(), 12);

        // Opening single quote auto-closes immediately before the outer `)`.
        handle_char_insertion(&mut buffer, &mut tokens, '\'');
        assert_eq!(buffer.buffer(), "echo $(echo '')");
        assert_eq!(buffer.cursor_byte_pos(), 13);

        // Typing `)` inside the single quotes inserts a literal `)` and keeps both trailing `'`
        // and `)` as auto-inserted closers.
        handle_char_insertion(&mut buffer, &mut tokens, ')');
        assert_eq!(buffer.buffer(), "echo $(echo ')')");
        assert_eq!(buffer.cursor_byte_pos(), 14);

        // Closing the single quote skips the auto-inserted `'`.
        handle_char_insertion(&mut buffer, &mut tokens, '\'');
        assert_eq!(buffer.buffer(), "echo $(echo ')')");
        assert_eq!(buffer.cursor_byte_pos(), 15);

        // Typing the outer `)` now skips the auto-inserted `)` of `$(...)`.
        handle_char_insertion(&mut buffer, &mut tokens, ')');
        assert_eq!(buffer.buffer(), "echo $(echo ')')");
        assert_eq!(buffer.cursor_byte_pos(), 16);
    }

    #[test]
    fn literal_closers_inside_nested_quotes_preserve_all_outer_closers() {
        let cases = [
            "echo $(echo ')')",
            "echo \"$(echo ')')\"",
            "echo \"$(echo \")\")\"",
            "echo \"$(echo ')\"')\"",
            "echo \"${x:-'}'}\"",
            "echo \"`echo ')'`\"",
            "echo ['a]b']",
            "echo {'a}b'}",
        ];

        for typed in cases {
            let (buffer, _) = type_chars_from_empty(typed);
            assert_eq!(buffer.buffer(), typed);
            assert_eq!(buffer.cursor_byte_pos(), typed.len());
        }
    }

    #[test]
    fn unclosed_quote_does_not_let_typed_closer_eat_shadowed_outer_closer_and_recovers_on_close() {
        let mut buffer = TextBuffer::new("");
        let mut tokens = parsed(buffer.buffer());

        for c in "echo $(echo '".chars() {
            handle_char_insertion(&mut buffer, &mut tokens, c);
        }
        assert_eq!(buffer.buffer(), "echo $(echo '')");
        assert_eq!(buffer.cursor_byte_pos(), 13);

        // Delete the auto-inserted closing single quote so the quote is genuinely unclosed.
        buffer.delete_right();
        tokens = dparser::DParser::parse_and_transfer_auto_inserted_flags(buffer.buffer(), &tokens);
        assert_eq!(buffer.buffer(), "echo $(echo ')");
        assert_eq!(buffer.cursor_byte_pos(), 13);

        // While the quote is unclosed, typing `)` at the cursor is literal string content and must
        // NOT overwrite the shadowed outer `)`.
        handle_char_insertion(&mut buffer, &mut tokens, ')');
        assert_eq!(buffer.buffer(), "echo $(echo '))");
        assert_eq!(buffer.cursor_byte_pos(), 14);

        // Once the user closes the single quote manually, the outer `)` becomes structural again
        // and recovers its auto-inserted flag.
        handle_char_insertion(&mut buffer, &mut tokens, '\'');
        assert_eq!(buffer.buffer(), "echo $(echo ')')");
        assert_eq!(buffer.cursor_byte_pos(), 15);

        // Typing the outer `)` now overwrites the recovered auto-inserted closer.
        handle_char_insertion(&mut buffer, &mut tokens, ')');
        assert_eq!(buffer.buffer(), "echo $(echo ')')");
        assert_eq!(buffer.cursor_byte_pos(), 16);
    }

    #[test]
    fn manually_wrapping_existing_word_in_quotes_inside_cmdsubst_preserves_outer_closer_flag() {
        let mut buffer = TextBuffer::new("");
        let mut tokens = parsed(buffer.buffer());

        for c in "echo $(echo 1".chars() {
            handle_char_insertion(&mut buffer, &mut tokens, c);
        }
        assert_eq!(buffer.buffer(), "echo $(echo 1)");
        assert_eq!(buffer.cursor_byte_pos(), 13);

        // Move before `1` and type `'`: before an existing word it does not auto-close, creating a
        // temporary unclosed quote across edits.
        buffer.move_left();
        handle_char_insertion(&mut buffer, &mut tokens, '\'');
        assert_eq!(buffer.buffer(), "echo $(echo '1)");
        assert_eq!(buffer.cursor_byte_pos(), 13);

        // Move past `1`, close the quote manually, then type `)` to close `$(...)`.
        buffer.move_right();
        handle_char_insertion(&mut buffer, &mut tokens, '\'');
        assert_eq!(buffer.buffer(), "echo $(echo '1')");
        assert_eq!(buffer.cursor_byte_pos(), 15);

        handle_char_insertion(&mut buffer, &mut tokens, ')');
        assert_eq!(buffer.buffer(), "echo $(echo '1')");
        assert_eq!(buffer.cursor_byte_pos(), 16);
    }

    #[test]
    fn escaped_quotes_inside_auto_closed_strings_and_expansions_preserve_outer_closers() {
        let cases = [
            "echo \"\\\"1\\\"\"",
            "echo \"\\n\"",
            "echo \"\\\\\"",
            "echo \"$(echo \"\\\"1\\\"\")\"",
            "echo \"$(echo \"it's\")\"",
            "echo $(echo $'\\'')",
            "echo \\\"hello\\\"",
            "echo \\(1\\)",
        ];

        for typed in cases {
            let (buffer, _) = type_chars_from_empty(typed);
            assert_eq!(buffer.buffer(), typed);
            assert_eq!(buffer.cursor_byte_pos(), typed.len());
        }
    }

    #[test]
    fn backspacing_inner_quote_pair_inside_nested_expansion_keeps_outer_closers_auto_inserted() {
        let mut buffer = TextBuffer::new("");
        let mut tokens = parsed(buffer.buffer());

        for c in "echo \"$(echo '".chars() {
            handle_char_insertion(&mut buffer, &mut tokens, c);
        }
        assert_eq!(buffer.buffer(), "echo \"$(echo '')\"");
        assert_eq!(buffer.cursor_byte_pos(), 14);

        // Backspace removes the inner `''` pair while keeping `)` and `"` auto-inserted.
        backspace_once(&mut buffer, &mut tokens);
        assert_eq!(buffer.buffer(), "echo \"$(echo )\"");
        assert_eq!(buffer.cursor_byte_pos(), 13);

        handle_char_insertion(&mut buffer, &mut tokens, '1');
        handle_char_insertion(&mut buffer, &mut tokens, ')');
        handle_char_insertion(&mut buffer, &mut tokens, '"');
        assert_eq!(buffer.buffer(), "echo \"$(echo 1)\"");
        assert_eq!(buffer.cursor_byte_pos(), 16);
    }
}

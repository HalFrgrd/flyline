use std::vec;

use crate::app::path_highlight;
use crate::content::{SnakeAnimation, Tag};
use crate::grammar::{AnnotatedToken, ClosingAnnotation, ToInclusiveRange, TokenKind};
use crate::palette::Palette;
use crate::shell;
use itertools::{EitherOrBoth, Itertools};
use ratatui::prelude::*;
use std::sync::{Arc, Mutex, OnceLock};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

// Store it globally so that the animation looks smooth between calls
static SNAKE_ANIMATION: OnceLock<Mutex<SnakeAnimation>> = OnceLock::new();

#[derive(Debug)]
pub struct FormattedBuffer {
    pub parts: Vec<FormattedBufferPart>,
    pub draw_cursor_at_end: bool, // if true, it means the cursor is after all the tokens, so we should draw a cursor at the end of the line
}

impl FormattedBuffer {
    pub fn get_part_from_byte_pos(&self, byte_pos: usize) -> Option<&FormattedBufferPart> {
        self.parts
            .iter()
            .find(|part| part.token.token.byte_range().contains(&byte_pos))
    }

    /// Restyle words that name existing paths. `tokens` must be the slice this
    /// buffer was formatted from. Only literal words are matched, so this never
    /// overrides command, variable or bracket styling.
    pub fn highlight_paths(&mut self, tokens: &[AnnotatedToken], palette: &Palette) {
        let styles = path_highlight::path_styles(tokens, palette);
        self.apply_path_styles(styles);
    }

    /// Apply the styles of each token: a list of `(byte offset, style)` runs in
    /// increasing offset order. A run lasts until the next one (or the end of
    /// the token), and a `None` style keeps the token's own styling. The part
    /// is split wherever a run starts inside it (a directory in `/usr/bin/ls`,
    /// or the value in `--opt=path`).
    pub(crate) fn apply_path_styles(&mut self, styles: Vec<Vec<(usize, Option<Style>)>>) {
        let parts = std::mem::take(&mut self.parts);
        let mut styles = styles.into_iter();
        for mut part in parts {
            let runs = styles.next().unwrap_or_default();
            let original_style = part.span.style;
            let mut consumed = 0;
            for (offset, style) in runs {
                let local = offset.saturating_sub(consumed);
                if local >= part.token.token.value.len() && local > 0 {
                    break;
                }
                if local > 0 {
                    let tail = part.split_off(local);
                    self.parts.push(std::mem::replace(&mut part, tail));
                    consumed = offset;
                }
                // A missing path component keeps the token's pre-highlight
                // styling, not the style of the preceding path component.
                part.span.style = style.unwrap_or(original_style);
            }
            self.parts.push(part);
        }
    }

    /// Create a `FormattedBuffer` from a raw string and cursor position. Only intended for use in tests.
    #[cfg(test)]
    pub fn from(input: &str, cursor_pos: usize, selection_byte: Option<usize>) -> Self {
        let mut parser = crate::dparser::DParser::from(input);
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();
        format_buffer(
            &tokens,
            cursor_pos,
            selection_byte,
            input.len(),
            false,
            &Palette::dark(),
            true,
        )
    }
}

impl Default for FormattedBuffer {
    fn default() -> Self {
        FormattedBuffer {
            parts: vec![],
            draw_cursor_at_end: true,
        }
    }
}

#[derive(Clone)]
pub struct FormattedBufferPart {
    pub token: AnnotatedToken,
    span: Span<'static>,
    /// We can replace the span with an animated version.
    /// The animated span should have the same grapheme widths as span,
    /// but can have different content and style. If present, it will be used
    /// instead of span for display, but span will still be used for cursor
    /// positioning and other logic.
    animated_span_fn: Option<Arc<dyn Fn(std::time::Instant) -> Span<'static> + Send + Sync>>,
    /// Where to draw the cursor if it is on this token. This is a grapheme index, not a byte index.
    pub cursor_grapheme_idx: Option<usize>,
    /// Where the selection anchor falls within this token, as a grapheme
    /// index. `Some` only when the selection_byte position lies inside this
    /// token's byte range.
    pub selection_byte_grapheme_idx: Option<usize>,
    pub tooltip: Option<String>,
}

impl std::fmt::Debug for FormattedBufferPart {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FormattedBufferPart")
            .field("token", &self.token)
            .field("span", &self.span)
            .field(
                "animated_span_fn",
                &self.animated_span_fn.as_ref().map(|_| "<fn>"),
            )
            .field("cursor_grapheme_idx", &self.cursor_grapheme_idx)
            .field(
                "selection_byte_grapheme_idx",
                &self.selection_byte_grapheme_idx,
            )
            .field("tooltip", &self.tooltip)
            .finish()
    }
}

fn is_bash_reserved_token_kind(kind: &TokenKind) -> bool {
    matches!(
        kind,
        // Control flow keywords
        TokenKind::If
            | TokenKind::Then
            | TokenKind::Elif
            | TokenKind::Else
            | TokenKind::Fi
            | TokenKind::Case
            | TokenKind::Esac
            | TokenKind::For
            | TokenKind::While
            | TokenKind::Until
            | TokenKind::Do
            | TokenKind::Done
            | TokenKind::In
            | TokenKind::Select
            | TokenKind::Function
            // Other keywords
            | TokenKind::Break
            | TokenKind::Continue
            | TokenKind::Return
            | TokenKind::Export
            // Operators and separators
            | TokenKind::And        // &&
            | TokenKind::Or         // ||
            | TokenKind::Pipe       // |
            | TokenKind::Semicolon  // ;
            | TokenKind::DoubleSemicolon // ;;
            | TokenKind::Assignment // =
            | TokenKind::Background // &
            | TokenKind::Less       // <
            | TokenKind::Great      // >
            | TokenKind::DGreat     // >>
            | TokenKind::InputDup   // <&
            | TokenKind::OutputDup  // >&
            | TokenKind::ReadWrite  // <>
            | TokenKind::Clobber    // >|
            // History expansion token and complete builtin (explicitly requested)
            | TokenKind::History    // ! - history expansion
            | TokenKind::Complete // complete - tab completion builtin
    )
}

fn token_to_style(
    token: &AnnotatedToken,
    recognised_command: Option<bool>,
    recognised_env_var: Option<bool>,
    cursor_on_this_or_closing_token: bool,
    palette: &Palette,
) -> Style {
    if cursor_on_this_or_closing_token {
        return palette.opening_and_closing_pair();
    }

    // Env var coloring has the highest priority among base colors: a token can have both
    // `is_env_var` and `is_inside_double_quotes` (e.g. `$HOME` in `"$HOME"`), and the env var
    // color should win over the double-quoted color. It also wins over the rainbow colour of
    // the `${` and `}` of `${HOME}`, which are part of the variable.
    if token.annotations.is_env_var {
        if recognised_env_var == Some(false) {
            return palette.unrecognised_env_var();
        }
        return palette.env_var();
    }

    // Rainbow-colour all opening and closing delimiter tokens by nesting depth.
    if let Some(depth) = token.annotations.bracket_depth {
        return palette.rainbow_bracket(depth);
    }

    if token.annotations.command_word.is_some() {
        if recognised_command == Some(true) {
            return palette.recognised_command();
        }
        return palette.unrecognised_command();
    }

    if token.annotations.is_inside_single_quotes || token.token.kind == TokenKind::SingleQuote {
        return palette.single_quoted_text();
    }

    if token.annotations.is_inside_double_quotes || token.token.kind == TokenKind::Quote {
        return palette.double_quoted_text();
    }

    if token.annotations.is_comment {
        return palette.comment();
    }

    if is_bash_reserved_token_kind(&token.token.kind) {
        return palette.bash_reserved();
    }

    palette.normal_text()
}

#[derive(Debug)]
struct WordInfo {
    pub tooltip: Option<String>,
    pub is_recognised_command: bool,
}

fn get_word_info(token: &AnnotatedToken) -> Option<WordInfo> {
    if token.annotations.is_env_var && token.token.kind.is_word() {
        let env_var_name = &token.token.value;

        let tooltip = shell::backend().format_var(env_var_name);

        return Some(WordInfo {
            tooltip: Some(tooltip),
            is_recognised_command: false,
        });
    } else if let Some(value) = &token.annotations.command_word {
        let command_info = shell::backend().command_info(value);
        return Some(WordInfo {
            tooltip: Some(command_info.to_description()),
            is_recognised_command: command_info.is_known(),
        });
    }
    None
}

impl FormattedBufferPart {
    pub fn new(
        token: &AnnotatedToken,
        cursor_on_this_or_closing_token: bool,
        cursor_byte_pos_in_token: Option<usize>,
        selection_byte_pos_in_token: Option<usize>,
        palette: &Palette,
        recognised_env_var: Option<bool>,
        enable_easter_eggs: bool,
    ) -> Self {
        let word_info = get_word_info(token);
        let tooltip = word_info.as_ref().and_then(|info| info.tooltip.clone());
        let recognised_command = word_info.as_ref().map(|info| info.is_recognised_command);

        let style = token_to_style(
            token,
            recognised_command,
            recognised_env_var,
            cursor_on_this_or_closing_token,
            palette,
        );
        let span = Span::styled(token.token.value.clone(), style);

        let byte_pos_to_grapheme_idx = |byte_pos: usize| {
            let mut graph_idx = 0;
            let mut byte_count = 0;
            for g in token.token.value.graphemes(true) {
                let g_byte_len = g.len();
                if byte_count + g_byte_len > byte_pos {
                    break;
                }
                byte_count += g_byte_len;
                graph_idx += 1;
            }
            graph_idx
        };

        let cursor_grapheme_idx = cursor_byte_pos_in_token.map(byte_pos_to_grapheme_idx);
        let selection_byte_grapheme_idx = selection_byte_pos_in_token.map(byte_pos_to_grapheme_idx);

        let animated_span_fn: Option<
            Arc<dyn Fn(std::time::Instant) -> Span<'static> + Send + Sync>,
        > = if enable_easter_eggs
            && token.annotations.command_word.is_some()
            && token.token.value.starts_with("python")
        {
            let normal_string = token.token.value.clone();
            let recognised_style = palette.recognised_command();

            Some(Arc::new(move |now| {
                let mut anim = SNAKE_ANIMATION
                    .get_or_init(|| Mutex::new(SnakeAnimation::new()))
                    .lock()
                    .unwrap();
                anim.update_anim(now);
                let snake_str = anim.apply_to_string(&normal_string);
                Span::styled(snake_str, recognised_style)
            }))
        } else {
            None
        };

        Self {
            token: token.clone(),
            span,
            animated_span_fn,
            cursor_grapheme_idx,
            selection_byte_grapheme_idx,
            tooltip,
        }
    }

    /// Split at a byte offset on a character boundary, returning the tail.
    fn split_off(&mut self, offset: usize) -> Self {
        let mut tail = self.clone();
        let head_len = self.token.token.value[..offset].graphemes(true).count();
        tail.token.token.value = self.token.token.value.split_off(offset);
        tail.token.token.position.byte += offset;
        tail.token.token.position.column += head_len;
        self.span.content = self.token.token.value.clone().into();
        tail.span.content = tail.token.token.value.clone().into();
        for (head, rest) in [
            (&mut self.cursor_grapheme_idx, &mut tail.cursor_grapheme_idx),
            (
                &mut self.selection_byte_grapheme_idx,
                &mut tail.selection_byte_grapheme_idx,
            ),
        ] {
            *rest = head.and_then(|i| i.checked_sub(head_len));
            *head = head.filter(|&i| i < head_len);
        }
        tail
    }

    pub fn normal_span(&self) -> &Span<'static> {
        &self.span
    }

    pub fn get_possible_animated_span(&self, now: std::time::Instant) -> Span<'static> {
        if let Some(anim_fn) = &self.animated_span_fn {
            let anim_span = anim_fn(now);
            if let Err(e) =
                Self::check_anim_span_matches_graph_boundaries(&self.span, anim_span.clone())
            {
                log::error!(
                    "Animation span for token '{}' does not match grapheme boundaries of normal span. Error: {}. Falling back to normal span.",
                    self.token.token.value,
                    e
                );
            } else {
                return anim_span;
            }
        }
        self.span.clone()
    }

    /// Yield drawable sub-spans for this part along with metadata.
    ///
    /// Each yielded item is `(span, graph_idx_to_tag, is_cursor,
    /// is_selection_byte, is_in_selection)`.
    ///
    /// - When this part contains neither the cursor nor the selection
    ///   anchor, a single tuple covering the whole part is returned. Its
    ///   `is_in_selection` is computed from `selection_range` (i.e. whether
    ///   the part lies wholly inside the selection range).
    /// - When this part contains the cursor or the selection anchor (or
    ///   both), it is split into one tuple per grapheme so that each
    ///   single-cell flag can be independently set.
    pub fn get_spans(
        &self,
        animation_time: Option<std::time::Instant>,
        selection_range: Option<std::ops::Range<usize>>,
    ) -> Vec<(Span<'static>, Vec<Tag>, bool, bool, bool)> {
        let display_span = if self.token.token.kind == TokenKind::Newline {
            // For newlines, draw a space instead so that we can have a place to put the cursor
            Span::from(" ")
        } else if let Some(now) = animation_time {
            self.get_possible_animated_span(now)
        } else {
            self.normal_span().clone()
        };

        let token_byte_start = self.token.token.byte_range().start;

        let has_cursor = self.cursor_grapheme_idx.is_some();
        let has_sel_byte = self.selection_byte_grapheme_idx.is_some();

        // Compute "in selection" for a grapheme starting at the given
        // absolute buffer byte offset. The selection range is half-open.
        let in_selection_at =
            |byte: usize| -> bool { selection_range.as_ref().is_some_and(|r| r.contains(&byte)) };

        if !has_cursor && !has_sel_byte {
            // Single tuple covering the whole part.
            let tags: Vec<Tag> = self
                .span
                .content
                .graphemes(true)
                .scan(token_byte_start, |acc, graph| {
                    let tag = Tag::Command(*acc);
                    *acc += graph.len();
                    Some(tag)
                })
                .collect();
            let is_in_sel = in_selection_at(token_byte_start) && !tags.is_empty();
            return vec![(display_span, tags, false, false, is_in_sel)];
        }

        // Split into per-grapheme tuples.
        let normal_graphemes: Vec<&str> = self.span.content.graphemes(true).collect();
        let display_graphemes: Vec<&str> = display_span.content.graphemes(true).collect();
        let display_style = display_span.style;

        let mut out = Vec::with_capacity(normal_graphemes.len());
        let mut byte = token_byte_start;
        for (g_idx, normal_g) in normal_graphemes.iter().enumerate() {
            let display_g = display_graphemes.get(g_idx).copied().unwrap_or(normal_g);
            let single_span = Span::styled(display_g.to_string(), display_style);
            let tags = vec![Tag::Command(byte)];
            let is_cursor = Some(g_idx) == self.cursor_grapheme_idx;
            let is_sel_byte = Some(g_idx) == self.selection_byte_grapheme_idx;
            let is_in_sel = in_selection_at(byte);
            out.push((single_span, tags, is_cursor, is_sel_byte, is_in_sel));
            byte += normal_g.len();
        }
        out
    }

    fn check_anim_span_matches_graph_boundaries<'a>(
        normal_span: &Span<'a>,
        new_alt: Span<'a>,
    ) -> Result<(), String> {
        new_alt.content.graphemes(true).zip_longest(normal_span.content.graphemes(true))
            .try_for_each(|g| match g {
                EitherOrBoth::Both(new_g, old_g) => {
                    if new_g.width() != old_g.width() {
                        Err(format!("New alternative span has different grapheme widths than the original span. Original grapheme: '{}' (width: {}), new grapheme: '{}' (width: {})", old_g, old_g.width(), new_g, new_g.width()))
                    } else {
                        Ok(())
                    }
                },
                _ => Err("New alternative span has different number of graphemes than the original span".to_string()),
            })?;

        Ok(())
    }
}

pub fn format_buffer(
    annotated_tokens: &[AnnotatedToken],
    cursor_byte_pos: usize,
    selection_byte_pos: Option<usize>,
    buffer_byte_length: usize,
    app_is_running: bool,
    palette: &Palette,
    enable_easter_eggs: bool,
) -> FormattedBuffer {
    let check_highlight = |inclusive: bool| {
        annotated_tokens
            .iter()
            .map(|tok| {
                let range_check = |t: &AnnotatedToken| {
                    let range = t.token.byte_range();
                    if inclusive {
                        range.to_inclusive().contains(&cursor_byte_pos)
                    } else {
                        range.contains(&cursor_byte_pos)
                    }
                };

                if let Some(crate::dparser::OpeningState::Matched(corresponding_idx)) =
                    tok.annotations.opening
                {
                    range_check(tok)
                        || annotated_tokens
                            .get(corresponding_idx)
                            .is_some_and(range_check)
                } else if let Some(ClosingAnnotation {
                    opening_idx: corresponding_idx,
                    ..
                }) = tok.annotations.closing
                {
                    range_check(tok)
                        || annotated_tokens
                            .get(corresponding_idx)
                            .is_some_and(range_check)
                } else {
                    false
                }
            })
            .collect::<Vec<bool>>()
    };

    let strict_highlight = check_highlight(false);
    let inclusive_highlight = check_highlight(true);

    let use_inclusive = !strict_highlight.iter().any(|&b| b);

    let mut env_var_recognised = vec![false; annotated_tokens.len()];
    for idx in 0..annotated_tokens.len() {
        let tok = &annotated_tokens[idx];
        if tok.annotations.is_env_var && tok.token.kind.is_word() {
            let name = &tok.token.value;
            if shell::backend().env_var(name).is_some() {
                env_var_recognised[idx] = true;
                if idx > 0 && annotated_tokens[idx - 1].token.kind == TokenKind::Dollar {
                    env_var_recognised[idx - 1] = true;
                }
                // The `${` and `}` of `${NAME}`, when they are part of the variable.
                for delimiter_idx in [idx.wrapping_sub(1), idx + 1] {
                    if annotated_tokens
                        .get(delimiter_idx)
                        .is_some_and(|delimiter| {
                            delimiter.annotations.is_env_var
                                && matches!(
                                    delimiter.token.kind,
                                    TokenKind::ParamExpansion | TokenKind::RBrace
                                )
                        })
                    {
                        env_var_recognised[delimiter_idx] = true;
                    }
                }
            }
        }
    }

    let spans: Vec<FormattedBufferPart> = annotated_tokens
        .iter()
        .enumerate()
        .map(|(idx, tok)| {
            let highlight = app_is_running
                && (strict_highlight[idx] || (use_inclusive && inclusive_highlight[idx]));
            let cursor_pos_in_token = if tok.token.byte_range().contains(&cursor_byte_pos) {
                Some(cursor_byte_pos - tok.token.byte_range().start)
            } else {
                None
            };
            let selection_pos_in_token = selection_byte_pos.and_then(|s| {
                if tok.token.byte_range().contains(&s) {
                    Some(s - tok.token.byte_range().start)
                } else {
                    None
                }
            });
            let recognised_env_var = if tok.annotations.is_env_var {
                Some(env_var_recognised[idx])
            } else {
                None
            };
            FormattedBufferPart::new(
                tok,
                highlight,
                cursor_pos_in_token,
                selection_pos_in_token,
                palette,
                recognised_env_var,
                enable_easter_eggs,
            )
        })
        .collect();

    // if log::log_enabled!(log::Level::Trace) {
    //     for part in &spans {
    //         log::trace!(
    //             "Token: '{:?}', byte range: {:?}, cursor_grapheme_idx: {:?}, selection_byte_grapheme_idx: {:?}",
    //             part.token.token,
    //             part.token.token.byte_range(),
    //             part.cursor_grapheme_idx,
    //             part.selection_byte_grapheme_idx
    //         );
    //     }
    // }

    FormattedBuffer {
        parts: spans,
        draw_cursor_at_end: cursor_byte_pos >= buffer_byte_length,
    }
}

pub fn format_agent_buffer(
    annotated_tokens: &[AnnotatedToken],
    cursor_byte_pos: usize,
    selection_byte_pos: Option<usize>,
    buffer_byte_length: usize,
    palette: &Palette,
    enable_easter_eggs: bool,
) -> FormattedBuffer {
    let mut found_first_word = false;
    let spans: Vec<FormattedBufferPart> = annotated_tokens
        .iter()
        .map(|tok| {
            let cursor_pos_in_token = if tok.token.byte_range().contains(&cursor_byte_pos) {
                Some(cursor_byte_pos - tok.token.byte_range().start)
            } else {
                None
            };
            let selection_pos_in_token = selection_byte_pos.and_then(|s| {
                if tok.token.byte_range().contains(&s) {
                    Some(s - tok.token.byte_range().start)
                } else {
                    None
                }
            });
            let mut part = FormattedBufferPart::new(
                tok,
                false,
                cursor_pos_in_token,
                selection_pos_in_token,
                palette,
                None,
                enable_easter_eggs,
            );

            if tok.token.kind.is_word() && !found_first_word {
                part.span.style = palette.recognised_command();
                found_first_word = true;
            } else {
                part.span.style = palette.normal_text();
            }
            part
        })
        .collect();

    FormattedBuffer {
        parts: spans,
        draw_cursor_at_end: cursor_byte_pos >= buffer_byte_length,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Helper: find all parts whose token value equals `val`.
    fn parts_with_value<'a>(fb: &'a FormattedBuffer, val: &str) -> Vec<&'a FormattedBufferPart> {
        fb.parts
            .iter()
            .filter(|p| p.token.token.value == val)
            .collect()
    }

    // ── FormattedBuffer::from ────────────────────────────────────────────────

    #[test]
    fn from_empty_string() {
        let fb = FormattedBuffer::from("", 0, None);
        assert!(fb.parts.is_empty());
        assert!(fb.draw_cursor_at_end);
    }

    #[test]
    fn from_annotates_opening_double_quote() {
        // `echo "` – the double quote is an unmatched opener.
        let input = r#"echo ""#;
        let cursor = input.len();
        let fb = FormattedBuffer::from(input, cursor, None);
        let quotes = parts_with_value(&fb, "\"");
        assert_eq!(quotes.len(), 1);
        assert!(
            quotes[0].token.annotations.opening.is_some(),
            "expected opening annotation, got {:?}",
            quotes[0].token.annotations
        );
    }

    #[test]
    fn from_annotates_closing_double_quote() {
        // `echo "hello"` – the second double quote is a closer.
        let input = r#"echo "hello""#;
        let cursor = input.len();
        let fb = FormattedBuffer::from(input, cursor, None);
        let quotes = parts_with_value(&fb, "\"");
        assert_eq!(quotes.len(), 2);
        assert!(quotes[0].token.annotations.opening.is_some());
        assert!(quotes[1].token.annotations.closing.is_some());
    }

    #[test]
    fn from_annotates_opening_single_quote() {
        let input = "echo '";
        let fb = FormattedBuffer::from(input, input.len(), None);
        let sq = parts_with_value(&fb, "'");
        assert_eq!(sq.len(), 1);
        assert!(sq[0].token.annotations.opening.is_some());
    }

    #[test]
    fn from_annotates_opening_brace() {
        let input = "echo {";
        let fb = FormattedBuffer::from(input, input.len(), None);
        let braces = parts_with_value(&fb, "{");
        assert_eq!(braces.len(), 1);
        assert!(braces[0].token.annotations.opening.is_some());
    }

    // ── FormattedBufferPart::split_at ────────────────────────────────────

    fn first_word_part(input: &str, value: &str) -> FormattedBufferPart {
        let fb = FormattedBuffer::from(input, input.len(), None);
        fb.parts
            .into_iter()
            .find(|p| p.token.token.value == value)
            .expect("expected to find the requested token in the formatted buffer")
    }

    // ── FormattedBufferPart::get_spans ────────────────────────────────────

    /// Convenience: collect just the rendered text and per-grapheme flags.
    fn get_spans_simple(
        part: &FormattedBufferPart,
        selection_range: Option<std::ops::Range<usize>>,
    ) -> Vec<(String, bool, bool, bool)> {
        part.get_spans(None, selection_range)
            .into_iter()
            .map(|(s, _tags, c, sb, sel)| (s.content.into_owned(), c, sb, sel))
            .collect()
    }

    #[test]
    fn get_spans_no_cursor_no_selection_byte_returns_single_tuple() {
        let part = first_word_part("hello", "hello");
        // No cursor, no selection_byte, no selection range.
        let spans = get_spans_simple(&part, None);
        assert_eq!(spans, vec![("hello".to_string(), false, false, false)]);
    }

    #[test]
    fn get_spans_part_fully_inside_selection_marks_single_tuple_selected() {
        // "hello" is fully inside selection range [0..5).
        let part = first_word_part("hello world", "hello");
        let spans = get_spans_simple(&part, Some(0..5));
        assert_eq!(spans, vec![("hello".to_string(), false, false, true)]);
    }

    #[test]
    fn get_spans_part_outside_selection_marks_single_tuple_not_selected() {
        let part = first_word_part("hello world", "world");
        let spans = get_spans_simple(&part, Some(0..5));
        assert_eq!(spans, vec![("world".to_string(), false, false, false)]);
    }

    #[test]
    fn get_spans_with_cursor_yields_per_grapheme() {
        // Cursor at byte 2 inside "hello".
        let fb = FormattedBuffer::from("hello", 2, None);
        let part = fb
            .parts
            .into_iter()
            .find(|p| p.token.token.value == "hello")
            .unwrap();
        let spans = get_spans_simple(&part, None);
        assert_eq!(
            spans,
            vec![
                ("h".to_string(), false, false, false),
                ("e".to_string(), false, false, false),
                ("l".to_string(), true, false, false),
                ("l".to_string(), false, false, false),
                ("o".to_string(), false, false, false),
            ]
        );
    }

    #[test]
    fn get_spans_with_selection_byte_yields_per_grapheme() {
        // Selection from byte 1 to byte 4 inside "hello", cursor at 4.
        // Tokens: "hello" (0..5).
        let fb = FormattedBuffer::from("hello", 4, Some(1));
        let part = fb
            .parts
            .into_iter()
            .find(|p| p.token.token.value == "hello")
            .unwrap();
        // selection range is 1..4 — so graphemes at byte 1, 2, 3 are selected.
        let spans = get_spans_simple(&part, Some(1..4));
        assert_eq!(
            spans,
            vec![
                ("h".to_string(), false, false, false),
                ("e".to_string(), false, true, true),
                ("l".to_string(), false, false, true),
                ("l".to_string(), false, false, true),
                ("o".to_string(), true, false, false),
            ]
        );
    }

    #[test]
    fn get_spans_tags_track_byte_offset_in_buffer() {
        // The "world" token starts at byte 6 in "hello world". When we ask
        // for per-grapheme tuples (cursor inside the token), each tag must
        // reflect the absolute byte offset.
        let fb = FormattedBuffer::from("hello world", 7, None);
        let part = fb
            .parts
            .into_iter()
            .find(|p| p.token.token.value == "world")
            .unwrap();
        let tuples = part.get_spans(None, None);
        let tags: Vec<Tag> = tuples.into_iter().flat_map(|(_, t, _, _, _)| t).collect();
        assert_eq!(
            tags,
            vec![
                Tag::Command(6),
                Tag::Command(7),
                Tag::Command(8),
                Tag::Command(9),
                Tag::Command(10),
            ]
        );
    }

    #[test]
    fn get_spans_single_tuple_tags_track_byte_offset() {
        // No cursor, no selection_byte: a single tuple, but tags should
        // still hold the absolute per-grapheme byte offsets.
        let fb = FormattedBuffer::from("hello world", 11, None);
        let part = fb
            .parts
            .into_iter()
            .find(|p| p.token.token.value == "hello")
            .unwrap();
        let tuples = part.get_spans(None, None);
        assert_eq!(tuples.len(), 1);
        assert_eq!(
            tuples[0].1,
            vec![
                Tag::Command(0),
                Tag::Command(1),
                Tag::Command(2),
                Tag::Command(3),
                Tag::Command(4),
            ]
        );
    }

    // ── format_buffer selection bookkeeping ───────────────────────────────

    #[test]
    fn format_buffer_records_selection_byte_grapheme_idx() {
        // selection_byte at byte 8 lies inside "world" (6..11), so its
        // grapheme idx within that token is 8 - 6 = 2.
        let fb = FormattedBuffer::from("hello world", 0, Some(8));
        let world = fb
            .parts
            .iter()
            .find(|p| p.token.token.value == "world")
            .unwrap();
        assert_eq!(world.selection_byte_grapheme_idx, Some(2));
    }

    #[test]
    fn format_buffer_no_selection_means_no_selection_grapheme_idx() {
        let fb = FormattedBuffer::from("hello world", 0, None);
        assert!(
            fb.parts
                .iter()
                .all(|p| p.selection_byte_grapheme_idx.is_none())
        );
    }

    // ── rainbow bracket colouring ─────────────────────────────────────────

    /// Opening and closing bracket tokens are coloured with rainbow palette
    /// colours, cycling by nesting depth.
    #[test]
    fn rainbow_brackets_use_depth_based_style() {
        // `echo $(echo $(true))` — outer $( depth 0, inner $( depth 1.
        let input = "echo $(echo $(true))";
        let cursor = input.len();
        let fb = FormattedBuffer::from(input, cursor, None);

        let palette = Palette::dark();

        // Collect all parts that have a bracket_depth annotation.
        let bracket_parts: Vec<&FormattedBufferPart> = fb
            .parts
            .iter()
            .filter(|p| p.token.annotations.bracket_depth.is_some())
            .collect();

        assert!(!bracket_parts.is_empty(), "expected bracket parts");

        for part in bracket_parts {
            let depth = part.token.annotations.bracket_depth.unwrap();
            let expected = palette.rainbow_bracket(depth);
            assert_eq!(
                part.normal_span().style,
                expected,
                "expected rainbow style at depth {} for token '{}'",
                depth,
                part.token.token.value
            );
        }
    }

    /// Depth cycles modulo 4: depth 4 is styled the same as depth 0.
    #[test]
    fn rainbow_bracket_style_cycles_modulo_4() {
        let palette = Palette::dark();
        assert_eq!(palette.rainbow_bracket(0), palette.rainbow_bracket(4));
        assert_eq!(palette.rainbow_bracket(1), palette.rainbow_bracket(5));
        assert_eq!(palette.rainbow_bracket(2), palette.rainbow_bracket(6));
        assert_eq!(palette.rainbow_bracket(3), palette.rainbow_bracket(7));
    }

    #[test]
    fn test_recognised_vs_unrecognised_env_var_styling() {
        let palette = Palette::dark();
        let input = "echo $HOME $UNRECOGNISED_VAR_XYZ";
        let fb = FormattedBuffer::from(input, input.len(), None);

        let dollar_signs = parts_with_value(&fb, "$");
        assert_eq!(dollar_signs.len(), 2);

        let home_parts = parts_with_value(&fb, "HOME");
        assert_eq!(home_parts.len(), 1);

        let unrec_parts = parts_with_value(&fb, "UNRECOGNISED_VAR_XYZ");
        assert_eq!(unrec_parts.len(), 1);

        assert_eq!(home_parts[0].normal_span().style, palette.env_var());
        assert_eq!(dollar_signs[0].normal_span().style, palette.env_var());

        assert_eq!(
            unrec_parts[0].normal_span().style,
            palette.unrecognised_env_var()
        );
        assert_eq!(
            dollar_signs[1].normal_span().style,
            palette.unrecognised_env_var()
        );
    }

    #[test]
    fn test_brace_delimited_env_var_styling() {
        let palette = Palette::dark();
        let input = "echo ${HOME} ${UNRECOGNISED_VAR_XYZ}";
        let fb = FormattedBuffer::from(input, input.len(), None);

        let home_parts = parts_with_value(&fb, "HOME");
        assert_eq!(home_parts.len(), 1);
        assert_eq!(home_parts[0].normal_span().style, palette.env_var());

        let unrec_parts = parts_with_value(&fb, "UNRECOGNISED_VAR_XYZ");
        assert_eq!(unrec_parts.len(), 1);
        assert_eq!(
            unrec_parts[0].normal_span().style,
            palette.unrecognised_env_var()
        );

        // The `${` and `}` take the colour of the variable they delimit.
        let delimiter_styles: Vec<_> = fb
            .parts
            .iter()
            .filter(|p| {
                matches!(
                    p.token.token.kind,
                    TokenKind::ParamExpansion | TokenKind::RBrace
                )
            })
            .map(|p| p.normal_span().style)
            .collect();
        assert_eq!(
            delimiter_styles,
            vec![
                palette.env_var(),
                palette.env_var(),
                palette.unrecognised_env_var(),
                palette.unrecognised_env_var(),
            ]
        );
    }

    #[test]
    fn test_brace_delimiters_around_more_than_a_name_stay_brackets() {
        let palette = Palette::dark();
        let input = "echo ${HOME:-/tmp}";
        let fb = FormattedBuffer::from(input, input.len(), None);

        for part in fb.parts.iter().filter(|p| {
            matches!(
                p.token.token.kind,
                TokenKind::ParamExpansion | TokenKind::RBrace
            )
        }) {
            assert_eq!(part.normal_span().style, palette.rainbow_bracket(0));
        }
    }

    #[test]
    fn test_enable_easter_eggs_toggle() {
        let input = "python3";
        let mut parser = crate::dparser::DParser::from(input);
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();

        let fb_enabled = format_buffer(
            &tokens,
            input.len(),
            None,
            input.len(),
            false,
            &Palette::dark(),
            true,
        );
        assert!(
            fb_enabled
                .parts
                .iter()
                .any(|p| p.animated_span_fn.is_some())
        );

        let fb_disabled = format_buffer(
            &tokens,
            input.len(),
            None,
            input.len(),
            false,
            &Palette::dark(),
            false,
        );
        assert!(
            fb_disabled
                .parts
                .iter()
                .all(|p| p.animated_span_fn.is_none())
        );
    }

    #[test]
    fn test_autocd_directory_recognised_as_command() {
        let temp_dir = std::env::temp_dir();
        let dir_path = temp_dir.to_str().unwrap();

        let input = dir_path;
        let mut parser = crate::dparser::DParser::from(input);
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();

        // When autocd is disabled (default in tests), dir path is unrecognised command
        shell::set_test_autocd(false);
        let info = get_word_info(&tokens[0]).unwrap();
        assert!(!info.is_recognised_command);

        // When autocd is enabled, dir path is recognised as command
        shell::set_test_autocd(true);
        let info = get_word_info(&tokens[0]).unwrap();
        assert!(info.is_recognised_command);
        assert_eq!(info.tooltip, Some(dir_path.to_string()));

        shell::set_test_autocd(false);
    }
}

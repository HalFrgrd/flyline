use super::*;
use crate::content::{
    Coord, RelativePosition, gaussian_wave_animated, split_line_to_terminal_rows, vec_spans_width,
};
use crate::settings::Settings;
use crate::tutorial;
use ratatui::prelude::*;

const LOADING_TEXT: &str = "Loading completions…";

pub(crate) struct DrawnContent {
    pub(crate) contents: Contents,
    /// The terminal row (absolute) where the content starts. Used for translating mouse coordinates.
    /// Because the viewport uses relative coords and we get cursor position only after 100ms,
    /// we might not be able to translate viewport to absolute coordinates, so this is an Option.
    pub(crate) viewport_start: Option<u16>,
    pub(crate) content_visible_row_range: std::ops::Range<u16>,
}
impl DrawnContent {
    pub(crate) fn content_row_to_term_em_row(&self, content_row: u16) -> Option<u16> {
        self.viewport_start.map(|viewport_start| {
            content_row.saturating_sub(self.content_visible_row_range.start) + viewport_start
        })
    }

    pub(crate) fn term_em_row_to_content_row(&self, term_em_row: u16) -> Option<isize> {
        self.viewport_start.map(|viewport_start| {
            term_em_row as isize - viewport_start as isize
                + self.content_visible_row_range.start as isize
        })
    }

    pub fn frame_cursor_pos(&self) -> Option<Position> {
        self.contents.term_cursor_pos.map(|cursor_pos| Position {
            x: cursor_pos.col,
            y: cursor_pos
                .row
                .saturating_sub(self.content_visible_row_range.start),
        })
    }

    fn relative_to_frame_cursor(&self, pos: Coord) -> Option<RelativePosition> {
        let cursor = self.contents.term_cursor_pos?;
        if !self.content_visible_row_range.contains(&pos.row)
            || !self.content_visible_row_range.contains(&cursor.row)
        {
            return None;
        }
        let pos_y = pos.row - self.content_visible_row_range.start;
        let cursor_y = cursor.row - self.content_visible_row_range.start;
        Some(RelativePosition {
            col: pos.col,
            dy: pos_y as i32 - cursor_y as i32,
        })
    }

    pub fn prompt_start_coord(&self) -> Option<Coord> {
        self.contents.prompt_start
    }

    pub fn prompt_end_coord(&self) -> Option<Coord> {
        self.contents.prompt_end
    }

    pub fn prompt_start_relative(&self) -> Option<RelativePosition> {
        self.relative_to_frame_cursor(self.contents.prompt_start?)
    }

    pub fn prompt_end_relative(&self) -> Option<RelativePosition> {
        self.relative_to_frame_cursor(self.contents.prompt_end?)
    }

    pub fn get_tagged_cell(&self, term_em_x: u16, term_em_y: u16) -> Option<(Tag, Tag)> {
        let content_row = self.term_em_row_to_content_row(term_em_y)?;
        if content_row < 0
            || (content_row as u16) < self.content_visible_row_range.start
            || (content_row as u16) >= self.content_visible_row_range.end
        {
            return None;
        }

        let content_buf_row = self.contents.buf.get(content_row as usize)?;

        let direct_contact = content_buf_row.get(term_em_x as usize);
        let direct_tag = direct_contact.map(|cell| cell.tag).unwrap_or(Tag::Blank);

        if !matches!(
            direct_tag,
            Tag::Blank
                | Tag::Normal
                | Tag::Prompt
                | Tag::PromptDynamicTime
                | Tag::PromptAnimation
                | Tag::TabSuggestion
                | Tag::HistorySuggestion
                | Tag::FuzzySearch
                | Tag::Tooltip
                | Tag::Tutorial
                | Tag::MultiWidthContinuation
        ) {
            return Some((direct_tag, direct_tag));
        }

        if let Some(hit) = content_buf_row
            .iter()
            .enumerate()
            .rev()
            .find(|(col_idx, tagged_cell)| {
                *col_idx <= term_em_x as usize && matches!(tagged_cell.tag, Tag::Command(_))
            })
            .map(|(_, cell)| cell.tag)
        {
            return Some((direct_tag, hit));
        }

        // Mirror of the leftward search above: when the click is below the
        // command buffer, walk upward row-by-row and return the closest
        // `Tag::Command` cell. Within each row we pick the rightmost command
        // cell so that for a multi-line buffer we land on the end of the
        // last preceding line.
        for row_idx in (0..content_row as usize).rev() {
            let row = match self.contents.buf.get(row_idx) {
                Some(row) => row,
                None => continue,
            };
            if let Some(cell) = row
                .iter()
                .rev()
                .find(|tagged_cell| matches!(tagged_cell.tag, Tag::Command(_)))
            {
                return Some((direct_tag, cell.tag));
            }
        }

        None
    }
}

impl App<'_> {
    #[expect(clippy::too_many_arguments)]
    fn render_history_entry(
        content: &mut Contents,
        formatted_entry: &HistoryEntryFormatted,
        entries: &[HistoryEntry],
        entry_idx: usize,
        fuzzy_search_index: Option<usize>,
        num_digits_for_index: usize,
        num_digits_for_score: usize,
        header_prefix_width: usize,
        available_cols: u16,
        palette: &Palette,
        current_session_id: Option<&str>,
        dim_non_current_session: bool,
    ) {
        let is_selected = fuzzy_search_index == Some(entry_idx);
        let tag = Tag::HistoryResult(entry_idx);

        let entry = &entries[formatted_entry.entry_index];
        let is_current_session =
            current_session_id.is_some() && entry.session() == current_session_id;
        let is_dimmed = dim_non_current_session && !is_current_session;

        let timeago_str = entry
            .timestamp
            .map(|ts| ts.format_timeago_5chars())
            .unwrap_or_else(|| "     ".to_string());

        let indicator_span = || {
            if is_selected {
                Span::styled(
                    "▐",
                    palette
                        .matching_char()
                        .remove_modifier(Modifier::UNDERLINED),
                )
            } else {
                Span::styled(" ", palette.secondary_text())
            }
        };

        let formatted_text = formatted_entry.command_spans(entries, palette);
        let max_display_rows = if is_selected { 4 } else { 1 };

        let ellipsis_style = if is_selected {
            Palette::convert_to_highlighted(palette.secondary_text())
        } else {
            palette.secondary_text()
        };

        let start_row = content.cursor_position().row as usize;
        let mut current_display_row = 0;
        let mut truncated = false;
        let mut last_content_end_col = header_prefix_width;

        for (logical_idx, line) in formatted_text.iter().enumerate() {
            if current_display_row >= max_display_rows {
                truncated = true;
                break;
            }

            content.newline();
            let row_y = content.cursor_position().row as usize;

            content.set_cursor_col(header_prefix_width as u16);

            let remaining_rows = max_display_rows - current_display_row;
            let rect = Rect {
                x: header_prefix_width as u16,
                y: row_y as u16,
                width: available_cols,
                height: remaining_rows as u16,
            };

            for span in &line.spans {
                let mut styled_span = span.clone();
                if is_dimmed {
                    styled_span.style = if is_selected {
                        Palette::convert_to_highlighted(palette.secondary_text())
                    } else {
                        palette.secondary_text()
                    };
                } else if is_selected {
                    styled_span.style = Palette::convert_to_highlighted(styled_span.style);
                }
                let tagged_span = TaggedSpan::new(styled_span, tag);
                if !content.write_tagged_span_area(&tagged_span, rect) {
                    truncated = true;
                    break;
                }
            }

            last_content_end_col = content.cursor_position().col as usize;

            // Fill the rest of the logical line's final row with empty space
            content.fill_line(tag);

            let end_row = content.cursor_position().row as usize;
            let logical_line_rows = end_row - row_y + 1;
            current_display_row += logical_line_rows;

            // Write prefixes for this logical line's rows (row_y..=end_row)
            for r in row_y..=end_row {
                let is_first_row_of_logical = r == row_y;

                content.move_cursor_to(r as u16, 0);

                let metadata_style = if is_dimmed {
                    palette.secondary_text()
                } else if is_selected {
                    palette.normal_text()
                } else {
                    palette.secondary_text()
                };

                if r == start_row + 1 {
                    let prefix_spans = vec![
                        Span::styled(
                            format!("{:>num_digits_for_index$} ", entry.index + 1),
                            metadata_style,
                        ),
                        Span::styled(
                            format!("{:>num_digits_for_score$} ", formatted_entry.score),
                            metadata_style,
                        ),
                        Span::styled(timeago_str.clone(), metadata_style),
                        indicator_span(),
                    ];
                    for prefix_span in prefix_spans {
                        content.write_tagged_span(&TaggedSpan::new(prefix_span, tag));
                    }
                } else {
                    let indent_prefix = if is_first_row_of_logical {
                        let line_num_str = format!("{}/{}", logical_idx + 1, formatted_text.len());
                        format!("{:>width$}", line_num_str, width = header_prefix_width - 1)
                    } else {
                        " ".repeat(header_prefix_width - 1)
                    };

                    content.write_tagged_span(&TaggedSpan::new(
                        Span::styled(indent_prefix, metadata_style),
                        tag,
                    ));
                    content.write_tagged_span(&TaggedSpan::new(indicator_span(), tag));
                }
            }

            // Restore cursor to the end of the written content to allow newline() to proceed correctly
            content.move_cursor_to(end_row as u16, content.width);

            if truncated {
                break;
            }
        }

        let end_row = content.cursor_position().row as usize;

        // Retroactive Ellipsis Pass
        if truncated {
            let last_col = last_content_end_col.min((content.width as usize).saturating_sub(1));
            content.overwrite_with_char(end_row, last_col, "…", ellipsis_style, tag);
        }

        // Restore cursor position to the end of the written area
        content.move_cursor_to(end_row as u16, content.width);
    }
    pub(crate) fn create_content(
        &mut self,
        width: u16,
        viewport_top: u16,
        terminal_height: u16,
    ) -> Contents {
        let _timer = crate::perf::PerfTimer::start("create_content");
        // Basically build the entire frame in a Content first
        // Then figure out how to fit that into the actual frame area
        let mut content = Contents::new(width);

        let now = std::time::Instant::now();

        // When terminal log streaming is enabled, show the logs in a fixed-height bordered box of exactly 15 lines.
        if crate::logging::is_terminal_streaming() {
            let box_height: u16 = 15;
            let log_lines = crate::logging::last_n_logs(50);

            let inner_width = if width > 2 { width - 2 } else { width };
            let mut wrapped_lines: Vec<String> = Vec::new();
            for line_text in log_lines {
                let r_span = Span::raw(line_text);
                let r_line = Line::from(r_span);
                let split_rows = split_line_to_terminal_rows(&r_line, inner_width);
                for row in split_rows {
                    let content_str: String =
                        row.spans.iter().map(|s| s.content.as_ref()).collect();
                    wrapped_lines.push(content_str);
                }
            }

            let inner_height = box_height.saturating_sub(2) as usize;
            let len = wrapped_lines.len();
            let start_idx = len.saturating_sub(inner_height);
            let display_lines = &wrapped_lines[start_idx..];

            let box_area = Rect {
                x: 0,
                y: 0,
                width,
                height: box_height,
            };

            let status_line = TaggedLine::from(vec![TaggedSpan::new(
                Span::styled(
                    " Streamed Logs ",
                    Style::default().add_modifier(Modifier::BOLD),
                ),
                Tag::Normal,
            )]);

            content.render_border(
                box_area,
                Tag::Normal,
                Style::default().fg(Color::DarkGray),
                false,
                None,
                Some(status_line),
            );

            let start_col = if width > 2 { 1 } else { 0 };
            let padding_lines = inner_height.saturating_sub(display_lines.len());
            for i in 0..inner_height {
                let row = 1 + i as u16;
                content.move_cursor_to(row, start_col);
                content.write_tagged_span(&TaggedSpan::new(
                    Span::raw(" ".repeat(inner_width as usize)),
                    Tag::Normal,
                ));

                if i >= padding_lines {
                    let log_idx = i - padding_lines;
                    if log_idx < display_lines.len() {
                        content.move_cursor_to(row, start_col);
                        content.write_tagged_span(&TaggedSpan::new(
                            Span::raw(&display_lines[log_idx]),
                            Tag::Normal,
                        ));
                    }
                }
            }

            content.move_to_final_line();
            content.newline();
        }

        // Render tutorial text above the prompt when a tutorial step is active.
        if self.mode.is_running() {
            if crate::settings().tutorial_step == tutorial::TutorialStep::Welcome {
                // Welcome step: draw the large block-art logo, then overlay the
                // animated action prompt in the lower-right of the logo.
                let logo_lines = crate::tutorial::generate_welcome_logo_lines(width);
                for line in logo_lines {
                    content.write_tagged_line(&TaggedLine::from_line(line, Tag::Tutorial), true);
                }

                let second_to_last = content.height().saturating_sub(3);
                let (offset, action_line) =
                    crate::tutorial::generate_welcome_action_line(now, width);
                content.move_cursor_to(second_to_last, offset);
                content
                    .write_tagged_line(&TaggedLine::from_line(action_line, Tag::Tutorial), false);

                content.move_to_final_line();
                content.newline();
            } else if let Some(tutorial_tagged_lines) = crate::tutorial::generate_tutorial_text(
                crate::settings(),
                crate::settings().tutorial_step,
                &crate::settings().colour_palette,
            ) {
                const BUTTON_HEIGHT: u16 = 30;

                let layout = Layout::horizontal([
                    Constraint::Max(10),
                    Constraint::Min(10),
                    Constraint::Max(10),
                ]);

                let start_y = content.cursor_position().row;
                let tutorial_start_row = start_y + 1;
                content.newline();

                let [mut prev_block, text_block, mut next_block] = Rect {
                    x: 0,
                    y: start_y,
                    width,
                    height: BUTTON_HEIGHT,
                }
                .layout(&layout);

                // Draw prev and next buttons first.
                let prev_state = self.button_state_for(Tag::TutorialPrev);
                let next_state = self.button_state_for(Tag::TutorialNext);
                let draw_prev_block = |block, content: &mut Contents| {
                    content.render_block(block, "prev", Tag::TutorialPrev, prev_state);
                    content.tag_rect(
                        block.outer(Margin {
                            horizontal: 1,
                            vertical: 0,
                        }),
                        Tag::TutorialPrev,
                    );
                };

                draw_prev_block(prev_block, &mut content);

                let draw_next_block = |block, content: &mut Contents| {
                    content.render_block(block, "next", Tag::TutorialNext, next_state);
                    content.tag_rect(
                        block.outer(Margin {
                            horizontal: 1,
                            vertical: 0,
                        }),
                        Tag::TutorialNext,
                    );
                };
                draw_next_block(next_block, &mut content);

                // Move cursor to the start of the text area and write tutorial
                // lines using overwrite=false so the text sits between the buttons.
                content.move_cursor_to(tutorial_start_row, text_block.x);

                let mut text_end_row = tutorial_start_row;
                for tagged_line in &tutorial_tagged_lines {
                    for tagged_span in &tagged_line.spans {
                        // If the mouse is hovering over a clipboard-tagged span,
                        // apply the appropriate button styling (highlight while
                        // hovered, plus bold while the left button is held).
                        let span_state = if let SpanTag::Constant(tag) = &tagged_span.tag {
                            self.button_state_for(*tag)
                        } else {
                            ButtonState::Normal
                        };
                        if matches!(span_state, ButtonState::Normal) {
                            content.write_tagged_span_dont_overwrite(tagged_span);
                        } else {
                            content.write_tagged_span_dont_overwrite(
                                &tagged_span.clone().with_button_state(span_state),
                            );
                        }
                    }
                    text_end_row = content.cursor_position().row;
                    content.newline();
                }

                if !mouse_state(|m| m.is_enabled())
                    && crate::settings().mouse_mode != crate::settings::MouseMode::Disabled
                {
                    let red = Style::default().fg(Color::Red).slow_blink();
                    let escape_hint = TaggedLine::from(vec![TaggedSpan::new(
                        Span::styled("Press Escape to re-enable mouse mode.", red),
                        Tag::Tutorial,
                    )]);
                    for tagged_span in &escape_hint.spans {
                        content.write_tagged_span_dont_overwrite(tagged_span);
                    }
                    text_end_row = content.cursor_position().row;
                    content.newline();
                }

                let drain_start = text_end_row + 2;
                content.delete_rows(drain_start, tutorial_start_row + BUTTON_HEIGHT);

                let final_height = (content.height() - start_y).max(10);

                prev_block.height = final_height;
                next_block.height = final_height;

                draw_prev_block(prev_block, &mut content);
                draw_next_block(next_block, &mut content);

                content.move_to_final_line();
                content.newline();
            }
        }

        if crate::settings().key_debug
            && let Some(last_key) = &self.last_key
        {
            let actions_str = last_key
                .actions
                .iter()
                .map(|a| a.as_str())
                .collect::<Vec<_>>()
                .join("+");
            content.write_tagged_line(
                &TaggedLine::from_line(
                    Line::from(format!(
                        "key: {}  context: {}  action: {}",
                        last_key.display, last_key.context, actions_str
                    ))
                    .style(
                        crate::settings()
                            .colour_palette
                            .secondary_text()
                            .add_modifier(Modifier::BOLD),
                    ),
                    Tag::Normal,
                ),
                true,
            );
        }

        if self.mode.is_running()
            && crate::settings().mouse_debug
            && let Some(last_mouse) = &self.last_mouse
        {
            content.write_tagged_line(
                &TaggedLine::from_line(
                    Line::from(format!(
                        "mouse: kind: {:?}  column: {}  row: {}  modifiers: {:?}",
                        last_mouse.mouse.kind,
                        last_mouse.mouse.column,
                        last_mouse.mouse.row,
                        last_mouse.mouse.modifiers,
                    ))
                    .style(
                        crate::settings()
                            .colour_palette
                            .secondary_text()
                            .add_modifier(Modifier::BOLD),
                    ),
                    Tag::Normal,
                ),
                true,
            );

            let (ctx, act) = last_mouse
                .matches
                .first()
                .map(|(c, a)| (c.as_str(), a.as_str()))
                .unwrap_or(("none", "none"));

            content.write_tagged_line(
                &TaggedLine::from_line(
                    Line::from(format!("       context: {}  action: {}", ctx, act)).style(
                        crate::settings()
                            .colour_palette
                            .secondary_text()
                            .add_modifier(Modifier::BOLD),
                    ),
                    Tag::Normal,
                ),
                true,
            );
        }

        let leader_active = self
            .leader_key_active_at
            .is_some_and(|t| t.elapsed() < std::time::Duration::from_millis(1000));

        let (mut lprompt, rprompt, fill_span, prompt_ruler) = self.prompt_manager.get_ps1_lines(
            crate::settings().show_animations,
            mouse_state(|m| m.is_enabled()),
            leader_active,
            self.mode.is_running(),
        );

        let copy_buffer_state = self.button_state_for(Tag::PromptCopyBufferWidget);
        let copy_buffer_active = !matches!(copy_buffer_state, ButtonState::Normal);
        if copy_buffer_active {
            for line in &mut lprompt {
                for span in &mut line.spans {
                    if span.tag == SpanTag::Constant(Tag::PromptCopyBufferWidget) {
                        span.span.style =
                            Palette::apply_button_style(span.span.style, copy_buffer_state);
                    }
                }
            }
        }

        let mut rprompt = rprompt;
        if copy_buffer_active {
            for line in &mut rprompt {
                for span in &mut line.spans {
                    if span.tag == SpanTag::Constant(Tag::PromptCopyBufferWidget) {
                        span.span.style =
                            Palette::apply_button_style(span.span.style, copy_buffer_state);
                    }
                }
            }
        }

        let mut fill_span = fill_span;
        if copy_buffer_active {
            for span in &mut fill_span.spans {
                if span.tag == SpanTag::Constant(Tag::PromptCopyBufferWidget) {
                    span.span.style =
                        Palette::apply_button_style(span.span.style, copy_buffer_state);
                }
            }
        }

        let mut prompt_ruler = prompt_ruler;
        if copy_buffer_active
            && let Some(crate::prompt_manager::FormattedPromptRuler::Line(ruler_line)) =
                &mut prompt_ruler
        {
            for span in &mut ruler_line.spans {
                if span.tag == SpanTag::Constant(Tag::PromptCopyBufferWidget) {
                    span.span.style =
                        Palette::apply_button_style(span.span.style, copy_buffer_state);
                }
            }
        }

        // When in PromptCwdEdit mode, highlight the selected CWD path segment.
        if self.mode.is_running()
            && let ContentMode::PromptDirSelect(cwd_index) = self.content_mode
        {
            for line in &mut lprompt {
                for span in &mut line.spans {
                    if span.tag == SpanTag::Constant(Tag::PromptCwdWidget(cwd_index)) {
                        span.span.style = Palette::convert_to_highlighted(span.span.style);
                    }
                }
            }
        }

        // Apply hover/depress styling to whichever CWD segment the mouse is over.
        if self.mode.is_running()
            && let Some(Tag::PromptCwdWidget(hovered_idx)) =
                mouse_state(|m| m.last_mouse_over_cell_semantic)
        {
            let cwd_state = self.button_state_for(Tag::PromptCwdWidget(hovered_idx));
            if !matches!(cwd_state, ButtonState::Normal) {
                for line in &mut lprompt {
                    for span in &mut line.spans {
                        if span.tag == SpanTag::Constant(Tag::PromptCwdWidget(hovered_idx)) {
                            span.span.style =
                                Palette::apply_button_style(span.span.style, cwd_state);
                        }
                    }
                }
            }
        }

        let empty_tagged_line = TaggedLine::default();

        if let Some(ruler) = &prompt_ruler {
            match ruler {
                crate::prompt_manager::FormattedPromptRuler::EmptyLine => {
                    content.newline();
                }
                crate::prompt_manager::FormattedPromptRuler::Line(ruler_line) => {
                    content.write_tagged_line_lrjustified(
                        &empty_tagged_line,
                        ruler_line,
                        &empty_tagged_line,
                        false,
                    );
                    content.newline();
                }
            }
        }
        content.prompt_start = Some(content.cursor_position());
        for (_, is_last, either_or_both) in
            lprompt.iter().zip_longest(rprompt.iter()).flag_first_last()
        {
            let (tagged_l, tagged_r) = either_or_both.or(&empty_tagged_line, &empty_tagged_line);
            if is_last {
                content.write_tagged_line_lrjustified(
                    tagged_l,
                    &TaggedLine::from_line(Line::from(" "), Tag::Prompt),
                    tagged_r,
                    true,
                );
            } else {
                content.write_tagged_line_lrjustified(tagged_l, &fill_span, tagged_r, false);
            }
            if !is_last {
                content.newline();
            }
        }

        content.prompt_end = Some(content.cursor_position());

        let mut line_idx = 0;
        let mut cursor_pos_maybe = None;
        let selection_range = if self.mode.is_running() {
            self.buffer.selection_range()
        } else {
            None
        };

        let preview = self.completion_preview();
        let animation_time =
            (self.mode.is_running() && crate::settings().show_animations).then_some(now);
        let spans = self.formatted_buffer_cache.drawable_spans(
            animation_time,
            selection_range,
            preview.as_ref(),
            crate::settings().colour_palette.inline_suggestion(),
            crate::settings().colour_palette.normal_text(),
        );
        let total_lines = spans.iter().filter(|span| span.newline).count() + 1;
        let max_digits = total_lines.to_string().len();
        let is_cancelled = matches!(
            self.mode,
            AppRunningState::Exiting(ExitState::WithoutCommand)
        );

        for drawable in spans {
            let mut span = drawable.span;
            if is_cancelled {
                span.style = crate::settings().colour_palette.secondary_text();
            } else if drawable.is_in_selection {
                span.style = crate::settings()
                    .colour_palette
                    .convert_to_selected(span.style);
            }
            if drawable.is_cursor && cursor_pos_maybe.is_none() {
                let g = span
                    .styled_graphemes(span.style)
                    .next()
                    .unwrap_or_else(|| StyledGrapheme::new(" ", Style::default()));
                content.move_to_next_insertion_point(&g, false, None);
                cursor_pos_maybe = Some(content.cursor_position());
            }
            content
                .write_tagged_span_dont_overwrite(&TaggedSpan::per_grapheme(span, drawable.tags));
            if drawable.newline {
                line_idx += 1;
                content.newline();
                let ps2_spans = self.prompt_manager.get_ps2(
                    line_idx + 1,
                    max_digits,
                    crate::settings().show_animations,
                );
                for span in ps2_spans {
                    content.write_tagged_span(&span);
                }
            }
        }
        if self.formatted_buffer_cache.draw_cursor_at_end && preview.is_none() {
            let space = StyledGrapheme::new(" ", Style::default());
            content.move_to_next_insertion_point(&space, false, None);
            cursor_pos_maybe = Some(content.cursor_position());
        }

        if matches!(
            self.mode,
            AppRunningState::Exiting(ExitState::WithoutCommand)
        ) {
            content.write_tagged_span(&TaggedSpan::new(
                Span::styled(
                    "^C",
                    Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                ),
                Tag::Normal,
            ));
        }

        if self.mode.is_running()
            && let Some(cursor_pos) = cursor_pos_maybe
        {
            self.cursor.update_logical_pos(cursor_pos);
            let cursor_render_pos = if crate::settings().show_animations
                && crate::settings().cursor_config.backend() != CursorBackend::Terminal
            {
                self.cursor.get_render_pos(&crate::settings().cursor_config)
            } else {
                cursor_pos
            };
            let cursor_style = {
                if crate::settings().cursor_config.backend() == CursorBackend::Terminal {
                    None
                } else {
                    let focused = self.term_has_focus
                        && !matches!(
                            self.content_mode,
                            ContentMode::PromptDirSelect(_)
                                | ContentMode::TabCompletionAskForFlycomp { .. }
                        )
                        && self.last_activity_time.elapsed() < IDLE_TIMEOUT;
                    let selection_active = self.buffer.selection_range().is_some();
                    let selection_bg = if selection_active
                        && self
                            .buffer
                            .selection_byte()
                            .is_some_and(|anchor| self.buffer.cursor_byte_pos() < anchor)
                    {
                        crate::settings().colour_palette.selected_text().bg
                    } else {
                        None
                    };
                    if crate::settings().show_animations {
                        self.cursor.get_style(
                            focused,
                            &crate::settings().cursor_config,
                            selection_bg,
                            selection_active && mouse_state(|m| m.is_left_button_down()),
                            crate::settings().colour_theme,
                        )
                    } else if focused {
                        Some(crate::cursor::Cursor::static_style(
                            255,
                            &crate::settings().cursor_config.style,
                            crate::settings().colour_theme,
                        ))
                    } else {
                        Some(crate::cursor::Cursor::static_style(
                            crate::cursor::CURSOR_INTENSITY_UNFOCUSED,
                            &crate::settings().cursor_config.style,
                            crate::settings().colour_theme,
                        ))
                    }
                }
            };

            content.set_term_cursor_pos(cursor_render_pos, cursor_style);
        }

        if let Some((sug_opt, suf)) = &self.inline_history_suggestion
            && preview.is_none()
            && self.mode.is_running()
        {
            suf.lines()
                .collect::<Vec<_>>()
                .iter()
                .flag_first_last()
                .for_each(|(is_first, is_last, line)| {
                    if !is_first {
                        content.newline();
                    }

                    content.write_tagged_span_dont_overwrite(&TaggedSpan::new(
                        Span::from(line.to_owned())
                            .style(crate::settings().colour_palette.inline_suggestion()),
                        Tag::HistorySuggestion,
                    ));

                    if is_last {
                        if crate::settings().show_inline_history_metadata
                            && let Some(sug) = sug_opt
                        {
                            content.write_tagged_span_dont_overwrite(&TaggedSpan::new(
                                Span::from(if let Some(ts) = sug.timestamp {
                                    format!(
                                        " #idx={} {}",
                                        sug.index,
                                        ts.format_timeago_5chars().trim_start()
                                    )
                                } else {
                                    format!(" #idx={}", sug.index)
                                })
                                .style(crate::settings().colour_palette.inline_suggestion()),
                                Tag::HistorySuggestion,
                            ));
                        }

                        if crate::settings().run_tutorial {
                            content.write_tagged_span_dont_overwrite(&TaggedSpan::new(
                                Span::styled(
                                    " 💡 Press → or End to accept",
                                    crate::settings().colour_palette.tutorial_hint(),
                                ),
                                Tag::Tutorial,
                            ));
                        }
                    }
                });
        }

        let rows_before = content.cursor_position().row;
        let rows_left_before_end_of_screen: u16 = terminal_height.saturating_sub(rows_before + 1);

        // Pre-extract the fuzzy history source (owned) before the mutable match below,
        // so we can still access other fields (e.g. individual history managers) inside
        // the FuzzyHistorySearch arm without borrow-checker conflicts.
        let fuzzy_source_for_render: Option<FuzzyHistorySource> = match &self.content_mode {
            ContentMode::FuzzyHistorySearch(s) => Some(*s),
            _ => None,
        };

        let scrollbar_tag = mouse_state(|m| m.last_mouse_over_cell_semantic);
        let is_scrollbar_hovered =
            matches!(scrollbar_tag, Some(Tag::TabCompletionScrollBar { .. }));
        let scrollbar_style = if is_scrollbar_hovered {
            if mouse_state(|m| m.is_left_button_down()) {
                crate::settings()
                    .colour_palette
                    .scrollbar()
                    .fg(Color::Rgb(150, 150, 150))
            } else {
                crate::settings()
                    .colour_palette
                    .scrollbar()
                    .add_modifier(Modifier::DIM)
            }
        } else {
            crate::settings().colour_palette.scrollbar()
        };

        match &mut self.content_mode {
            ContentMode::TabCompletion(active_suggestions) if self.mode.is_running() => {
                if !active_suggestions.auto_started {
                    Self::render_user_suggestions(
                        crate::settings(),
                        active_suggestions,
                        &mut content,
                        width,
                        rows_left_before_end_of_screen,
                        cursor_pos_maybe,
                    );
                } else if crate::settings().auto_suggest {
                    Self::render_auto_suggestions(
                        crate::settings(),
                        active_suggestions,
                        &mut content,
                        width,
                        rows_left_before_end_of_screen,
                        cursor_pos_maybe,
                        self.buffer.buffer(),
                        self.buffer.cursor_byte_pos(),
                        scrollbar_style,
                        terminal_height,
                    );
                }
            }
            ContentMode::TabCompletionWaiting {
                start_time,
                auto_started,
                wuc_substring,
                last_active_suggestions,
                ..
            } if self.mode.is_running() => {
                if now.duration_since(*start_time) >= std::time::Duration::from_millis(100) {
                    if !*auto_started {
                        content.newline();
                        let line = gaussian_wave_animated(LOADING_TEXT, now, *start_time);
                        content.write_tagged_line(&TaggedLine::from_line(line, Tag::Normal), false);
                    } else if crate::settings().auto_suggest {
                        Self::render_auto_suggestions_loading(
                            crate::settings(),
                            &mut content,
                            width,
                            cursor_pos_maybe,
                            self.buffer.buffer(),
                            self.buffer.cursor_byte_pos(),
                            wuc_substring,
                            now,
                            *start_time,
                        );
                    }
                } else if let Some(active_suggestions) = last_active_suggestions {
                    if !*auto_started {
                        Self::render_user_suggestions(
                            crate::settings(),
                            active_suggestions,
                            &mut content,
                            width,
                            rows_left_before_end_of_screen,
                            cursor_pos_maybe,
                        );
                    } else if crate::settings().auto_suggest {
                        Self::render_auto_suggestions(
                            crate::settings(),
                            active_suggestions,
                            &mut content,
                            width,
                            rows_left_before_end_of_screen,
                            cursor_pos_maybe,
                            self.buffer.buffer(),
                            self.buffer.cursor_byte_pos(),
                            scrollbar_style,
                            terminal_height,
                        );
                    }
                }
            }
            ContentMode::TabCompletionAskForFlycomp {
                command_word,
                selection,
                dump_path,
                forced,
                ..
            } if self.mode.is_running() => {
                content.newline();
                let sandbox_status = crate::settings().flycomp.sandbox_status();
                let sandbox_word = sandbox_status.label();
                let sandbox_msg = sandbox_status.description();

                let hover = mouse_state(|m| m.last_mouse_over_cell_semantic)
                    == Some(Tag::FlycompSandboxInfo);
                let sandbox_word_style = if hover {
                    crate::settings()
                        .colour_palette
                        .key_sequence_style()
                        .add_modifier(Modifier::UNDERLINED)
                        .add_modifier(Modifier::BOLD)
                } else {
                    crate::settings()
                        .colour_palette
                        .key_sequence_style()
                        .add_modifier(Modifier::UNDERLINED)
                };

                let flycomp_hover =
                    mouse_state(|m| m.last_mouse_over_cell_semantic) == Some(Tag::FlycompInfo);
                let flycomp_style = if flycomp_hover {
                    crate::settings()
                        .colour_palette
                        .key_sequence_style()
                        .add_modifier(Modifier::UNDERLINED)
                        .add_modifier(Modifier::BOLD)
                } else {
                    crate::settings()
                        .colour_palette
                        .key_sequence_style()
                        .add_modifier(Modifier::UNDERLINED)
                };

                let prefix_msg = if *forced {
                    "Run ".to_string()
                } else {
                    format!("No completion script found for '{}'. Run ", command_word)
                };

                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(prefix_msg, crate::settings().colour_palette.normal_text()),
                    Tag::Normal,
                ));

                let flycomp_anchor_pos = content.cursor_position();

                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled("flycomp", flycomp_style),
                    Tag::FlycompInfo,
                ));

                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(" (", crate::settings().colour_palette.normal_text()),
                    Tag::Normal,
                ));

                let anchor_pos = content.cursor_position();

                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(sandbox_word, sandbox_word_style),
                    Tag::FlycompSandboxInfo,
                ));

                let suffix_msg = format!(") to synthesize completions for '{}'?", command_word);

                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(suffix_msg, crate::settings().colour_palette.normal_text()),
                    Tag::Normal,
                ));
                content.newline();
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(
                        "  Would create: ",
                        crate::settings().colour_palette.normal_text(),
                    ),
                    Tag::Normal,
                ));
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(
                        dump_path.to_string(),
                        crate::settings().colour_palette.key_sequence_style(),
                    ),
                    Tag::Normal,
                ));
                content.newline();
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(
                        ">",
                        crate::settings()
                            .colour_palette
                            .normal_text()
                            .add_modifier(Modifier::BOLD),
                    ),
                    Tag::Normal,
                ));
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(
                        "  Proceed? ",
                        crate::settings().colour_palette.normal_text(),
                    ),
                    Tag::Normal,
                ));

                // Yes button
                let yes_style = if *selection == FlycompPromptSelection::Yes {
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Green)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Green)
                };
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(" [Yes] ", yes_style),
                    Tag::FlycompYes,
                ));

                content.write_tagged_span(&TaggedSpan::new(Span::raw(" "), Tag::Normal));

                // No button
                let no_style = if *selection == FlycompPromptSelection::No {
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Red)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Red)
                };
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(" [No] ", no_style),
                    Tag::FlycompNo,
                ));

                content.write_tagged_span(&TaggedSpan::new(Span::raw(" "), Tag::Normal));

                // Don't Ask button
                let dont_ask_style = if *selection == FlycompPromptSelection::DontAsk {
                    Style::default()
                        .fg(Color::Black)
                        .bg(Color::Red)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(Color::Red)
                };
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(" [No, don't ask again] ", dont_ask_style),
                    Tag::FlycompDontAsk,
                ));
                content.newline();

                if hover {
                    let popup_style = crate::settings().colour_palette.normal_text();
                    content.draw_popup(
                        sandbox_msg,
                        anchor_pos.row + 1,
                        anchor_pos.col,
                        terminal_height,
                        popup_style,
                        Tag::Normal,
                    );
                }

                if flycomp_hover {
                    let popup_style = crate::settings().colour_palette.normal_text();
                    let flycomp_msg = "flycomp parses CLI `--help` outputs and man pages to dynamically synthesize shell completion scripts.\nGitHub: https://github.com/HalFrgrd/flycomp";
                    content.draw_popup(
                        flycomp_msg,
                        flycomp_anchor_pos.row + 1,
                        flycomp_anchor_pos.col,
                        terminal_height,
                        popup_style,
                        Tag::Normal,
                    );
                }
            }
            ContentMode::TabCompletionRunningFlycomp {
                command_word,
                start_time,
                ..
            } if self.mode.is_running() => {
                content.newline();
                let text = format!(
                    "Running flycomp to synthesize completions for '{}'...",
                    command_word
                );
                let line = gaussian_wave_animated(&text, now, *start_time);
                content.write_tagged_line(&TaggedLine::from_line(line, Tag::Normal), false);
            }
            ContentMode::TabCompletionFlycompResult {
                command_word,
                error_message,
            } if self.mode.is_running() => {
                content.newline();
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(
                        format!("flycomp was not successful for '{}':", command_word),
                        Style::default().fg(Color::Red).add_modifier(Modifier::BOLD),
                    ),
                    Tag::Normal,
                ));
                for line in error_message.lines() {
                    content.newline();
                    content.write_tagged_span(&TaggedSpan::new(
                        Span::styled(line.to_string(), Style::default().fg(Color::LightRed)),
                        Tag::Normal,
                    ));
                }
                content.newline();
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(
                        "Press any key to return to normal editing.",
                        crate::settings().colour_palette.secondary_text(),
                    ),
                    Tag::Normal,
                ));
                content.newline();
            }
            ContentMode::FuzzyHistorySearch(_) if self.mode.is_running() => {
                let source = fuzzy_source_for_render.as_ref().unwrap();
                let num_rows_footer = 1;
                let num_rows_for_results = rows_left_before_end_of_screen
                    .saturating_sub(num_rows_footer)
                    .clamp(2, 30);

                let history_buffer = self.buffer.buffer();
                let default_index = match source {
                    FuzzyHistorySource::PastCommands => Some(0),
                    FuzzyHistorySource::CancelledCommands => Some(0),
                    FuzzyHistorySource::AgentPrompts => None,
                };
                let colour_palette = crate::settings().colour_palette.clone();
                let current_session_id = self.long_lived.history_manager.session_id().to_string();
                let (entries, fuzzy_results, fuzzy_search_index, num_results, num_searched) =
                    match source {
                        FuzzyHistorySource::PastCommands => &mut self.long_lived.history_manager,
                        FuzzyHistorySource::CancelledCommands => {
                            &mut self.long_lived.cancelled_command_history_manager
                        }
                        FuzzyHistorySource::AgentPrompts => {
                            &mut self.long_lived.agent_prompt_history_manager
                        }
                    }
                    .get_fuzzy_search_results(
                        history_buffer,
                        num_rows_for_results as usize,
                        default_index,
                    );

                let starting_row = content.cursor_position().row;

                let num_digits_for_index = num_searched.to_string().len();
                let num_digits_for_score = 3.max(
                    fuzzy_results
                        .iter()
                        .map(|r| r.score.to_string().len())
                        .max()
                        .unwrap_or(0),
                );
                let timeago_width = 5; // ts_to_timeago_string_5chars always returns 5 chars
                let indicator_width = 1; // "▐" or " "
                // Width of the header prefix: "{index} {score} {timeago}{indicator}"
                let header_prefix_width = (num_digits_for_index + 1)
                    + (num_digits_for_score + 1)
                    + timeago_width
                    + indicator_width;
                let available_cols = content.width.saturating_sub(header_prefix_width as u16);
                'outer: for formatted_entry in fuzzy_results.iter() {
                    let entry_idx = formatted_entry.idx_in_cache.unwrap_or(0);
                    let is_selected = fuzzy_search_index == Some(entry_idx);
                    let entry_row = content.cursor_position().row;

                    if is_selected {
                        content.set_focus_row(entry_row + 1);
                    }

                    Self::render_history_entry(
                        &mut content,
                        formatted_entry,
                        entries,
                        entry_idx,
                        fuzzy_search_index,
                        num_digits_for_index,
                        num_digits_for_score,
                        header_prefix_width,
                        available_cols,
                        &colour_palette,
                        Some(&current_session_id),
                        self.fuzzy_history_session_filter_active,
                    );

                    if content.cursor_position().row.saturating_sub(starting_row)
                        >= num_rows_for_results
                    {
                        break 'outer;
                    }
                }
                content.newline();
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(
                        format!("# {}: {}/{}", source.label(), num_results, num_searched),
                        crate::settings().colour_palette.secondary_text(),
                    ),
                    Tag::FuzzySearch,
                ));
            }
            ContentMode::Normal if self.mode.is_running() => {
                if let Some(tooltip) = &self.tooltip {
                    content.newline();
                    let tooltip_line = Line::from(Span::styled(
                        tooltip.clone(),
                        crate::settings().colour_palette.secondary_text(),
                    ));

                    let max_tool_tip_rows: u16 = 3;

                    let rows = split_line_to_terminal_rows(&tooltip_line, content.width);
                    let truncated = rows.len() > max_tool_tip_rows as usize;
                    for (i, row) in rows
                        .into_iter()
                        .take(max_tool_tip_rows as usize)
                        .enumerate()
                    {
                        if i > 0 {
                            content.newline();
                        }
                        for span in &row.spans {
                            content.write_tagged_span(&TaggedSpan::new(span.clone(), Tag::Tooltip));
                        }
                    }
                    if truncated && max_tool_tip_rows > 0 {
                        let last_col = content.width.saturating_sub(1);
                        if content.cursor_position().col >= last_col {
                            content.set_cursor_col(last_col);
                        }
                        content.write_tagged_span(&TaggedSpan::new(
                            Span::styled("…", crate::settings().colour_palette.secondary_text()),
                            Tag::Tooltip,
                        ));
                    }
                }
            }
            ContentMode::AgentModeWaiting {
                command_display,
                start_time,
                ..
            } if self.mode.is_running() => {
                content.newline();
                let elapsed_secs = start_time.elapsed().as_secs();
                let text = format!("Running [{}s]: ", elapsed_secs);
                let line = gaussian_wave_animated(&text, now, *start_time);
                content.write_tagged_line(&TaggedLine::from_line(line, Tag::Normal), false);
                let command_display_span = TaggedSpan::new(
                    Span::styled(
                        command_display.clone(),
                        crate::settings().colour_palette.secondary_text(),
                    ),
                    Tag::Normal,
                );
                content.write_tagged_span(&command_display_span);
            }
            ContentMode::AgentOutputSelection(selection) if self.mode.is_running() => {
                content.newline();
                for line in &selection.header_text {
                    content
                        .write_tagged_line(&TaggedLine::from_line(line.clone(), Tag::Normal), true);
                }
                for (row_idx, suggestion) in selection.suggestions.iter().enumerate() {
                    let is_selected = selection.selected_idx == Some(row_idx);
                    if is_selected {
                        content.set_focus_row(content.cursor_position().row);
                    }
                    let indicator = if is_selected { "▐" } else { " " };
                    let indicator_style = if is_selected {
                        crate::settings()
                            .colour_palette
                            .matching_char()
                            .remove_modifier(Modifier::UNDERLINED)
                    } else {
                        crate::settings().colour_palette.secondary_text()
                    };
                    content.write_tagged_span(&TaggedSpan::new(
                        Span::styled(indicator, indicator_style),
                        Tag::AiResult(row_idx),
                    ));
                    // Description line
                    let desc_style = if is_selected {
                        Palette::convert_to_highlighted(
                            crate::settings().colour_palette.secondary_text(),
                        )
                    } else {
                        crate::settings().colour_palette.secondary_text()
                    };
                    content.write_tagged_span(&TaggedSpan::new(
                        Span::styled(suggestion.description.clone(), desc_style),
                        Tag::AiResult(row_idx),
                    ));
                    content.fill_line(Tag::AiResult(row_idx));
                    content.newline();
                    // Command line: gutter char + syntax-highlighted command via dparser
                    content.write_tagged_span(&TaggedSpan::new(
                        Span::styled(indicator, indicator_style),
                        Tag::AiResult(row_idx),
                    ));
                    let cmd = &suggestion.command;
                    let mut parser = dparser::DParser::from(cmd.as_str());
                    parser.walk_to_end();
                    let tokens = parser.tokens().to_vec();
                    // cursor_byte_pos=cmd.len() (past end), buffer_byte_length=cmd.len(),
                    // app_is_running=false (no cursor/pair highlighting).
                    let formatted_cmd = format_buffer(
                        &tokens,
                        cmd.len(),
                        None,
                        cmd.len(),
                        false,
                        &crate::settings().colour_palette,
                        crate::settings().enable_easter_eggs,
                    );
                    for part in &formatted_cmd.parts {
                        if matches!(part.token.token.kind, TokenKind::Newline) {
                            continue;
                        }
                        let span = part.normal_span();
                        let styled_span = if is_selected {
                            Span::styled(
                                span.content.clone(),
                                Palette::convert_to_highlighted(span.style),
                            )
                        } else {
                            span.clone()
                        };
                        content.write_tagged_span(&TaggedSpan::new(
                            styled_span,
                            Tag::AiResult(row_idx),
                        ));
                    }
                    content.fill_line(Tag::AiResult(row_idx));
                    content.newline();
                }
                for line in &selection.footer_text {
                    content
                        .write_tagged_line(&TaggedLine::from_line(line.clone(), Tag::Normal), true);
                }
            }
            ContentMode::AgentError {
                message,
                raw_output,
                suggested_setup_command,
            } if self.mode.is_running() => {
                content.newline();
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(message.clone(), Style::default().fg(Color::Red)),
                    Tag::Normal,
                ));

                if !raw_output.is_empty() {
                    for line in raw_output.lines().take(5) {
                        content.newline();
                        content.write_tagged_span(&TaggedSpan::new(
                            Span::styled(
                                line.to_string(),
                                crate::settings().colour_palette.secondary_text(),
                            ),
                            Tag::Normal,
                        ));
                    }
                }
                content.newline();
                let hint = if let Some(setup_cmd) = suggested_setup_command {
                    format!("Press Enter to run `{}`.", setup_cmd)
                } else {
                    "Press Enter to run `flyline set-agent-mode --help`.".to_string()
                };
                content.write_tagged_span(&TaggedSpan::new(
                    Span::styled(hint, crate::settings().colour_palette.secondary_text()),
                    Tag::Blank,
                ));
            }
            _ => {}
        }

        let show_matrix = self.mode.is_running()
            && match &crate::settings().matrix_animation {
                MatrixAnimation::Off => false,
                MatrixAnimation::On => true,
                MatrixAnimation::IdleSecs(secs) => {
                    self.last_activity_time.elapsed().as_secs() >= *secs
                }
            };
        if show_matrix {
            content.apply_matrix_anim(now, viewport_top, terminal_height);
        }

        if !self.mode.is_running() {
            content.move_to_final_line();
            content.newline();
            let cursor_pos = content.cursor_position();
            content.set_term_cursor_pos(cursor_pos, None);
            content.set_focus_row(cursor_pos.row);
        }

        if let Some(popup_pos) = self.right_click_popup_pos {
            let copy_label = if let Some(ref target) = self.right_click_copy_target {
                match target {
                    RightClickCopyTarget::Selection(_) => "⎘ Copy (selection)".to_string(),
                    RightClickCopyTarget::Buffer(_) => "⎘ Copy (buffer)".to_string(),
                    RightClickCopyTarget::HistoryEntry(_, _) => {
                        "⎘ Copy (history entry)".to_string()
                    }
                    RightClickCopyTarget::Cwd(_) => "⎘ Copy (cwd)".to_string(),
                    RightClickCopyTarget::Suggestion(_) => "⎘ Copy (suggestion)".to_string(),
                    RightClickCopyTarget::AiResult(_) => "⎘ Copy (AI result)".to_string(),
                    RightClickCopyTarget::Clipboard(_) => "⎘ Copy (clipboard)".to_string(),
                }
            } else {
                "⎘ Copy".to_string()
            };

            let cut_label = if self.buffer.selected_text().is_some() {
                "✂ Cut (selection)".to_string()
            } else {
                "✂ Cut (buffer)".to_string()
            };

            let entries = [
                (copy_label.as_str(), Tag::RightClickCopy),
                (cut_label.as_str(), Tag::RightClickCut),
                ("⎗ Paste", Tag::RightClickPaste),
                ("↶ Undo", Tag::RightClickUndo),
                ("↷ Redo", Tag::RightClickRedo),
            ];
            let selected_tag = mouse_state(|m| m.last_mouse_over_cell_semantic);
            let style = crate::settings().colour_palette.right_click_menu();
            let selected_style = Palette::convert_to_highlighted(style);

            let showing_history_details = matches!(
                self.right_click_copy_target,
                Some(RightClickCopyTarget::HistoryEntry(_, Some(_)))
            );

            let extra_entries: &[(&str, Tag)] = if showing_history_details {
                &[]
            } else {
                &[("Run Tutorial", Tag::RightClickRunTutorial)]
            };

            let mut info_lines_vec = Vec::new();
            if let Some(RightClickCopyTarget::HistoryEntry(_, Some(ref entry))) =
                self.right_click_copy_target
            {
                let current_session_id = self.long_lived.history_manager.session_id();
                let extra_info = entry.format_extra_info(Some(current_session_id));
                for line in extra_info.lines() {
                    if !line.trim().is_empty() {
                        info_lines_vec.push(line.to_string());
                    }
                }
            } else {
                info_lines_vec.push("Toggle mouse capture".to_string());
                info_lines_vec.push("with Escape.".to_string());
            }
            let info_lines_refs: Vec<&str> = info_lines_vec.iter().map(|s| s.as_str()).collect();

            let secondary_style = style.fg(ratatui::style::Color::DarkGray);
            let is_left_button_down = mouse_state(|m| m.is_left_button_down());

            let has_separator = !extra_entries.is_empty() || !info_lines_refs.is_empty();
            let popup_height = (entries.len()
                + extra_entries.len()
                + if has_separator { 1 } else { 0 }
                + info_lines_refs.len()) as u16;

            let y_start =
                if (viewport_top as u32) + (popup_pos.row as u32) + 1 + (popup_height as u32)
                    <= terminal_height as u32
                {
                    popup_pos.row + 1
                } else {
                    (terminal_height as i32 - viewport_top as i32 - popup_height as i32).max(0)
                        as u16
                };

            content.draw_menu(
                &entries,
                extra_entries,
                selected_tag,
                is_left_button_down,
                y_start,
                popup_pos.col,
                terminal_height,
                style,
                selected_style,
                &info_lines_refs,
                secondary_style,
            );
        }

        content
    }
    pub(crate) fn ui(
        frame: &mut Frame,
        content: Contents,
        needs_full_redraw: bool,
        show_terminal_cursor: bool,
        viewport_top_row: Option<u16>,
    ) -> DrawnContent {
        let frame_area = frame.area();
        frame.buffer_mut().reset();

        let content_visible_row_range = content.get_row_range_to_show(frame_area.height);

        for row_idx in 0..frame_area.height {
            match content
                .buf
                .get((content_visible_row_range.start + row_idx) as usize)
            {
                Some(row) => {
                    for (x, tagged_cell) in row.iter().enumerate() {
                        if x < frame_area.width as usize {
                            let mut cell = tagged_cell.cell.clone();
                            if needs_full_redraw {
                                cell.set_diff_option(ratatui::buffer::CellDiffOption::AlwaysUpdate);
                            }
                            frame.buffer_mut().content
                                [row_idx as usize * frame_area.width as usize + x] = cell;
                        }
                    }
                }
                None => break,
            };
        }

        let drawn_content = DrawnContent {
            contents: content,
            viewport_start: viewport_top_row,
            content_visible_row_range,
        };

        if let Some(frame_cursor) = drawn_content.frame_cursor_pos() {
            frame.set_cursor_position(frame_cursor);
            frame.set_cursor_visibility(show_terminal_cursor);
        }

        drawn_content
    }

    /// Preserve the hidden part of a submitted command in terminal scrollback.
    #[cfg(test)]
    pub(super) fn publish_submitted_prefix<B: ratatui::backend::Backend>(
        terminal: &mut ratatui::Terminal<B>,
        content: &Contents,
    ) -> std::result::Result<(), B::Error> {
        Self::publish_submitted_prefix_with_row_hook(terminal, content, |_, _| Ok(())).map(|_| ())
    }

    /// Preserve the hidden part of a submitted command in terminal scrollback,
    /// invoking `on_prefix_row` on each published row before it is scrolled up.
    ///
    /// Returns `Ok(true)` if the hidden prefix was published (clearing and
    /// resetting the inline viewport), or `Ok(false)` if no prefix needed
    /// publishing.
    pub(super) fn publish_submitted_prefix_with_row_hook<B, F>(
        terminal: &mut ratatui::Terminal<B>,
        content: &Contents,
        mut on_prefix_row: F,
    ) -> std::result::Result<bool, B::Error>
    where
        B: ratatui::backend::Backend,
        F: FnMut(&mut B, u16) -> std::result::Result<(), B::Error>,
    {
        let area = terminal.get_frame().area();
        let size = terminal.backend().size()?;
        let visible = content.get_row_range_to_show(area.height);
        // The final render focuses the last row. The caller must first expand the
        // inline viewport to fill the screen, so only the final tail remains visible.
        if area.height == 0
            || area.height != size.height
            || area.width != size.width
            || visible.start == 0
            || visible.end != content.height()
        {
            return Ok(false);
        }

        // Clear only the current viewport and invalidate Ratatui's previous frame.
        // Earlier shell output remains in history. Use the final Contents, including
        // transient prompts and edits, rather than a snapshot of the editing buffer.
        terminal.clear()?;
        let backend = terminal.backend_mut();
        for (index, row) in content.buf[..visible.start as usize].iter().enumerate() {
            let screen_row = index.min(area.height as usize - 1) as u16;
            let end = row
                .iter()
                .rposition(|c| {
                    !((c.cell.symbol() == " " || c.cell.symbol().is_empty())
                        && c.cell.style() == Style::default())
                })
                .map_or(0, |last| last + 1);
            backend.set_cursor_column(0)?;
            if end > 0 {
                backend.draw_relative_line(
                    row[..end]
                        .iter()
                        .enumerate()
                        .map(|(column, cell)| (column as u16, screen_row, &cell.cell)),
                )?;
            }
            on_prefix_row(backend, index as u16)?;
            backend.append_lines(1)?;
        }

        // Move the prefix into native history with LF, then leave a blank viewport
        // for the ordinary final draw to render the tail exactly once.
        backend.append_lines(area.height - 1)?;
        backend.set_cursor_position(Position::ORIGIN)?;
        backend.flush()?;
        terminal.reset_inline_cursor();
        terminal.set_viewport_top(0);
        Ok(true)
    }

    fn render_user_suggestions(
        settings: &Settings,
        active_suggestions: &mut ActiveSuggestions,
        content: &mut Contents,
        width: u16,
        rows_left_before_end_of_screen: u16,
        _cursor_pos_maybe: Option<Coord>,
    ) {
        content.newline();

        if active_suggestions.all_suggestions_len() > 0 {
            let grid_start_row = content.cursor_position().row;
            let max_rows = settings.num_suggestion_rows.max(2);
            let num_rows_for_suggestions = rows_left_before_end_of_screen.clamp(2, max_rows);

            let mut selected_grid_row: Option<u16> = None;
            let grid_width = width as usize;

            let grid = active_suggestions.into_grid(
                num_rows_for_suggestions as usize,
                grid_width,
                &settings.colour_palette,
                None,
            );

            let num_rows = grid.first().map_or(0, |col| col.items.len());

            for row_idx in 0..num_rows {
                for (col_idx, col) in grid.iter().enumerate() {
                    if let Some((formatted, is_selected)) = col.items.get(row_idx) {
                        if col_idx > 0 {
                            content.write_tagged_span(&TaggedSpan::new(
                                Span::raw(" ".repeat(COLUMN_PADDING)),
                                Tag::TabSuggestion,
                            ));
                        }

                        let formatted_suggestion = formatted.render(col.width, *is_selected);

                        let tag = Tag::Suggestion(formatted.filtered_idx);
                        for span in formatted_suggestion {
                            content.write_tagged_span(&TaggedSpan::new(span, tag));
                        }
                        if *is_selected && selected_grid_row.is_none() {
                            selected_grid_row = Some(row_idx as u16);
                        }
                    }
                }
                content.newline();
            }

            if let Some(sel_row) = selected_grid_row {
                content.set_focus_row(grid_start_row + sel_row);
            }
        }

        let pos_string = active_suggestions
            .current_1d_index()
            .map(|idx| idx.saturating_add(1).to_string())
            .unwrap_or_else(|| " ".to_string());

        content.write_tagged_span(&TaggedSpan::new(
            Span::styled(
                format!(
                    "# {}/{}; Total: {}; ",
                    pos_string,
                    active_suggestions.filtered_suggestions_len(),
                    active_suggestions.all_suggestions_len(),
                ),
                settings.colour_palette.secondary_text(),
            ),
            Tag::TabSuggestion,
        ));

        content.write_tagged_span(&TaggedSpan::new(
            Span::styled(
                format!(
                    "{} ({:.1}ms)",
                    active_suggestions.comp_type.display_name(),
                    active_suggestions.load_time.as_secs_f32() * 1000.0,
                ),
                settings.colour_palette.secondary_text(),
            ),
            Tag::TabSuggestion,
        ));
    }

    #[expect(clippy::too_many_arguments)]
    fn render_auto_suggestions(
        settings: &Settings,
        active_suggestions: &mut ActiveSuggestions,
        content: &mut Contents,
        width: u16,
        _rows_left_before_end_of_screen: u16,
        cursor_pos_maybe: Option<Coord>,
        buffer: &str,
        cursor_byte_pos: usize,
        scrollbar_style: Style,
        terminal_height: u16,
    ) {
        let original_buf_len = content.buf.len();
        content.newline();

        if active_suggestions.all_suggestions_len() == 0 {
            return;
        }

        let grid_start_row = content.cursor_position().row;

        let mut max_inner_height = settings.num_suggestion_rows as usize;
        max_inner_height = max_inner_height.max(1);
        let total_sugs = active_suggestions.filtered_suggestions_len();
        if total_sugs >= 3 {
            let has_any_description = active_suggestions
                .processed_suggestions
                .iter()
                .any(|sug| {
                    !matches!(
                        sug.description,
                        crate::active_suggestions::SuggestionDescription::Static(ref spans) if spans.is_empty()
                    )
                });
            if has_any_description && max_inner_height < 4 {
                max_inner_height = 4;
            }
        }

        let max_inner_height = max_inner_height.max(1);

        let num_rows_visible = max_inner_height.min(active_suggestions.filtered_suggestions_len());

        let items = active_suggestions.into_list(num_rows_visible, &settings.colour_palette);
        let num_rows_visible = items.len();
        if num_rows_visible == 0 {
            return;
        }

        let term_width = width as usize;

        // A zero-width terminal (reported transiently right after `exec`, during
        // a resize, or by some emulators) leaves no room for a popup and would
        // underflow the box-width math below (which panics under the release
        // profile's `overflow-checks`). Nothing useful can be drawn, so bail.
        if term_width == 0 {
            return;
        }

        let suggestion_prefix_width = active_suggestions
            .processed_suggestions
            .first()
            .map(|sug| unicode_width::UnicodeWidthStr::width(sug.prefix.as_str()))
            .unwrap_or(0);

        let pos_string = active_suggestions
            .current_1d_index()
            .map(|idx| idx.saturating_add(1).to_string())
            .unwrap_or_else(|| " ".to_string());

        let status_prefix = format!(
            "{}/{}; ",
            pos_string,
            active_suggestions.filtered_suggestions_len(),
        );

        let source_str = format!(
            "{:.1}ms",
            active_suggestions.load_time.as_secs_f32() * 1000.0,
        );

        let time_hover =
            mouse_state(|m| m.last_mouse_over_cell_semantic) == Some(Tag::AutoCompletionTimeInfo);
        let source_style = if time_hover {
            settings
                .colour_palette
                .secondary_text()
                .add_modifier(Modifier::UNDERLINED)
        } else {
            settings.colour_palette.secondary_text()
        };

        let min_box_width = (unicode_width::UnicodeWidthStr::width(status_prefix.as_str())
            + unicode_width::UnicodeWidthStr::width(source_str.as_str())
            + 4)
        .min(term_width);
        let max_box_width = (term_width * 40 / 100).max(70).min(term_width);

        // let max_item_width = active_suggestions.max_filtered_width();
        let max_item_width = active_suggestions.max_width();

        let box_width = (max_item_width + 2).clamp(min_box_width, max_box_width);
        let inner_width = box_width.saturating_sub(2).max(1);

        let popup_anchor_col = cursor_pos_maybe
            .map(|pos| {
                auto_suggestions_popup_anchor_col(
                    pos.col as usize,
                    &active_suggestions.word_under_cursor,
                    suggestion_prefix_width,
                    buffer,
                    cursor_byte_pos,
                )
            })
            .unwrap_or(0);
        let popup_anchor_col = popup_anchor_col.min(term_width.saturating_sub(1));
        let max_x = term_width.saturating_sub(box_width);
        let x = popup_anchor_col.min(max_x) as u16;
        let y = cursor_pos_maybe
            .map(|pos| pos.row + 1)
            .unwrap_or(grid_start_row);

        let mut total_item_rows = 0;
        let bottom_y = y + 1 + max_inner_height as u16;
        for item in &items {
            let remaining_rows =
                (bottom_y as usize).saturating_sub((y + 1) as usize + total_item_rows);
            if remaining_rows == 0 {
                break;
            }
            let is_selected = active_suggestions.current_1d_index() == Some(item.filtered_idx);
            if is_selected {
                let main_text_width = vec_spans_width(&item.spans);
                let has_description = !item.description_frame.is_empty();
                let desc_total_width = if has_description {
                    crate::active_suggestions::SuggestionFormatted::DESCRIPTION_SEPARATOR.len()
                        + item.description_frame_width
                } else {
                    0
                };
                let total_width = main_text_width + desc_total_width;
                if total_width <= inner_width {
                    total_item_rows += 1;
                } else {
                    let occupied = 2.min(remaining_rows);
                    total_item_rows += occupied;
                }
            } else {
                total_item_rows += 1;
            }
        }

        let full_inner_area = Rect {
            x: x + 1,
            y: y + 1,
            width: inner_width as u16,
            height: total_item_rows as u16,
        };

        content.fill_rect(full_inner_area, " ", Style::default(), Tag::TabSuggestion);

        let window_range = active_suggestions.row_window_to_show.get_window_range();
        let mut selected_item_row: Option<u16> = None;

        let mut current_y = y + 1;
        let bottom_y = y + 1 + max_inner_height as u16;

        for item in items.iter() {
            let remaining_rows = bottom_y.saturating_sub(current_y) as usize;
            if remaining_rows == 0 {
                break;
            }

            content.move_cursor_to(current_y, x + 1);

            let is_selected = active_suggestions.current_1d_index() == Some(item.filtered_idx);
            let tag = Tag::Suggestion(item.filtered_idx);

            if is_selected {
                selected_item_row = Some(current_y);

                let main_text_width = vec_spans_width(&item.spans);
                let has_description = !item.description_frame.is_empty();
                let desc_total_width = if has_description {
                    crate::active_suggestions::SuggestionFormatted::DESCRIPTION_SEPARATOR.len()
                        + item.description_frame_width
                } else {
                    0
                };
                let total_width = main_text_width + desc_total_width;

                if total_width <= inner_width {
                    // Fits on one line! Render with right-aligned description
                    let spans = item.render(inner_width, true);
                    let rect = Rect {
                        x: x + 1,
                        y: current_y,
                        width: inner_width as u16,
                        height: 1,
                    };
                    for span in spans {
                        content.write_tagged_span_area(&TaggedSpan::new(span, tag), rect);
                    }

                    // Retroactive style/fill pass for the single row
                    let suggestion_width = main_text_width;
                    for col_idx in (x as usize + 1)..(x as usize + 1 + inner_width) {
                        let cell = &mut content.buf[current_y as usize][col_idx];
                        if cell.cell.symbol().is_empty() {
                            cell.cell.set_symbol(" ");
                        }
                        cell.tag = tag;
                        let relative_col = col_idx - (x as usize + 1);
                        if relative_col < suggestion_width {
                            cell.cell
                                .set_style(Palette::convert_to_highlighted(cell.cell.style()));
                        } else {
                            cell.cell
                                .set_style(settings.colour_palette.secondary_text());
                        }
                    }

                    current_y += 1;
                } else {
                    // Does not fit! Wrap up to 2 lines
                    let selected_spans = item.render_untruncated(true);

                    let max_sug_height = 2.min(remaining_rows);
                    if max_sug_height == 0 {
                        break;
                    }

                    let rect = Rect {
                        x: x + 1,
                        y: current_y,
                        width: inner_width as u16,
                        height: max_sug_height as u16,
                    };

                    let item_start_row = current_y;
                    let mut truncated = false;

                    for span in &selected_spans {
                        let tagged_span = TaggedSpan::new(span.clone(), tag);
                        if !content.write_tagged_span_area(&tagged_span, rect) {
                            truncated = true;
                            break;
                        }
                    }

                    let item_end_row = content.cursor_position().row;

                    // Retroactive style/fill pass for the selected item rows to make sure they are highlighted properly
                    let mut in_description = false;
                    for row_idx in item_start_row..=item_end_row {
                        for col_idx in (x as usize + 1)..(x as usize + 1 + inner_width) {
                            let cell = &mut content.buf[row_idx as usize][col_idx];
                            if !cell.cell.symbol().is_empty()
                                && !cell.cell.style().add_modifier.contains(Modifier::REVERSED)
                            {
                                in_description = true;
                            }
                            if cell.cell.symbol().is_empty() {
                                cell.cell.set_symbol(" ");
                            }
                            cell.tag = tag;
                            if in_description {
                                cell.cell
                                    .set_style(settings.colour_palette.secondary_text());
                            } else {
                                cell.cell
                                    .set_style(Palette::convert_to_highlighted(cell.cell.style()));
                            }
                        }
                    }

                    // Retroactive Ellipsis Pass if truncated
                    if truncated {
                        let mut last_row =
                            if content.cursor_position().col as usize > (x as usize + 1) {
                                content.cursor_position().row as usize
                            } else {
                                (content.cursor_position().row as usize).saturating_sub(1)
                            };
                        last_row = last_row.max(item_start_row as usize);

                        let last_col = if content.cursor_position().col as usize > (x as usize + 1)
                        {
                            (content.cursor_position().col as usize).saturating_sub(1)
                        } else {
                            x as usize + inner_width
                        };

                        let ellipsis_style = if in_description {
                            settings.colour_palette.secondary_text()
                        } else {
                            Palette::convert_to_highlighted(Style::default())
                        };
                        content.overwrite_with_char(last_row, last_col, "…", ellipsis_style, tag);
                    }

                    let occupied = item_end_row - item_start_row + 1;
                    current_y += occupied;
                }
            } else {
                let spans = item.render(inner_width, false);
                let rect = Rect {
                    x: x + 1,
                    y: current_y,
                    width: inner_width as u16,
                    height: 1,
                };
                for span in spans {
                    content.write_tagged_span_area(&TaggedSpan::new(span, tag), rect);
                }
                current_y += 1;
            }
        }

        let total_item_rows = current_y.saturating_sub(y + 1) as usize;

        let box_area = Rect {
            x,
            y,
            width: box_width as u16,
            height: (total_item_rows + 2) as u16,
        };

        let status_line = TaggedLine::from(vec![
            TaggedSpan::new(
                Span::styled(
                    status_prefix.clone(),
                    settings.colour_palette.secondary_text(),
                ),
                Tag::TabSuggestion,
            ),
            TaggedSpan::new(
                Span::styled(source_str, source_style),
                Tag::AutoCompletionTimeInfo,
            ),
        ]);

        content.render_border(
            box_area,
            Tag::TabSuggestion,
            settings.colour_palette.secondary_text(),
            false,
            cursor_pos_maybe,
            Some(status_line),
        );

        content.draw_vertical_scrollbar(
            x + (box_width as u16).saturating_sub(1),
            y + 1,
            total_item_rows as u16,
            active_suggestions.filtered_suggestions_len(),
            num_rows_visible,
            window_range.start,
            scrollbar_style,
            |cell_height, max_cell_height, y_start| Tag::TabCompletionScrollBar {
                cell_height,
                max_cell_height,
                y_start,
            },
        );

        if let Some(sel_row) = selected_item_row {
            content.set_focus_row(sel_row);
        }

        content.move_cursor_to(y + total_item_rows as u16 + 2, 0);
        content.newline();

        let final_buf_len = ((y + total_item_rows as u16 + 3) as usize).max(original_buf_len);
        if content.buf.len() > final_buf_len {
            content.buf.truncate(final_buf_len);
        }

        if time_hover {
            let popup_style = settings.colour_palette.normal_text();
            let comptype_msg = active_suggestions.comp_type.display_name();
            let anchor_col =
                (x + 2) + unicode_width::UnicodeWidthStr::width(status_prefix.as_str()) as u16;
            let anchor_row = y + total_item_rows as u16 + 1;
            content.draw_popup(
                comptype_msg,
                anchor_row + 1,
                anchor_col,
                terminal_height,
                popup_style,
                Tag::Normal,
            );
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn render_auto_suggestions_loading(
        settings: &Settings,
        content: &mut Contents,
        width: u16,
        cursor_pos_maybe: Option<Coord>,
        buffer: &str,
        cursor_byte_pos: usize,
        wuc_substring: &flybuffer::SubString,
        now: std::time::Instant,
        start_time: std::time::Instant,
    ) {
        let original_buf_len = content.buf.len();
        content.newline();

        let grid_start_row = content.cursor_position().row;
        let term_width = width as usize;

        // See `render_auto_suggestions`: a zero-width terminal has no room for the
        // popup and would underflow the box math (panics under `overflow-checks`).
        if term_width == 0 {
            return;
        }

        let loading_text = LOADING_TEXT;
        let inner_width = unicode_width::UnicodeWidthStr::width(loading_text);

        let box_width = (inner_width + 2).min(term_width);
        let inner_width = box_width.saturating_sub(2).max(1);

        let popup_anchor_col = cursor_pos_maybe
            .map(|pos| {
                auto_suggestions_popup_anchor_col(
                    pos.col as usize,
                    wuc_substring,
                    0,
                    buffer,
                    cursor_byte_pos,
                )
            })
            .unwrap_or(0);
        let popup_anchor_col = popup_anchor_col.min(term_width.saturating_sub(1));
        let max_x = term_width.saturating_sub(box_width);
        let x = popup_anchor_col.min(max_x) as u16;
        let y = cursor_pos_maybe
            .map(|pos| pos.row + 1)
            .unwrap_or(grid_start_row);

        let box_area = Rect {
            x,
            y,
            width: box_width as u16,
            height: 3,
        };

        let full_inner_area = Rect {
            x: x + 1,
            y: y + 1,
            width: inner_width as u16,
            height: 1,
        };

        content.fill_rect(full_inner_area, " ", Style::default(), Tag::TabSuggestion);

        content.render_border(
            box_area,
            Tag::TabSuggestion,
            settings.colour_palette.secondary_text(),
            false,
            cursor_pos_maybe,
            None,
        );

        content.move_cursor_to(y + 1, x + 1);
        let line = gaussian_wave_animated(loading_text, now, start_time);
        content.write_tagged_line_area(
            &TaggedLine::from_line(line, Tag::TabSuggestion),
            full_inner_area,
        );

        content.move_cursor_to(y + 3, 0);
        content.newline();

        let final_buf_len = ((y + 4) as usize).max(original_buf_len);
        if content.buf.len() > final_buf_len {
            content.buf.truncate(final_buf_len);
        }
    }
}

fn auto_suggestions_popup_anchor_col(
    cursor_col: usize,
    word_under_cursor: &flybuffer::SubString,
    suggestion_prefix_width: usize,
    buffer: &str,
    cursor_byte_pos: usize,
) -> usize {
    let wuc_start = word_under_cursor.start;
    if wuc_start <= cursor_byte_pos {
        let left_part = &buffer[wuc_start..cursor_byte_pos];
        let cursor_line_part = left_part.split('\n').next_back().unwrap_or("");
        let w = unicode_width::UnicodeWidthStr::width(cursor_line_part);
        if cursor_col >= w {
            let anchor = cursor_col - w;
            anchor
                .saturating_add(suggestion_prefix_width)
                .saturating_sub(1)
        } else {
            0
        }
    } else {
        cursor_col
            .saturating_add(suggestion_prefix_width)
            .saturating_sub(1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content::Contents;
    use crate::history::{HistoryEntry, HistoryEntryFormatted};
    use crate::palette::Palette;
    use flybuffer::SubString;

    #[test]
    fn test_auto_suggestions_popup_anchor_col_uses_cursor_col_for_empty_wuc() {
        let anchor =
            auto_suggestions_popup_anchor_col(9, &SubString::from_parts("", 4), 0, "echo test", 4);

        assert_eq!(anchor, 8);
    }

    #[test]
    fn test_auto_suggestions_popup_anchor_col_multiline_wuc() {
        let anchor = auto_suggestions_popup_anchor_col(
            3,
            &SubString::from_parts("foo\nbar", 0),
            0,
            "foo\nbar",
            7,
        );
        assert_eq!(anchor, 0);
    }

    #[test]
    fn test_auto_suggestions_popup_anchor_col_with_prefix() {
        let anchor = auto_suggestions_popup_anchor_col(
            10,
            &SubString::from_parts("src/l", 5),
            4,
            "echo src/l",
            10,
        );
        assert_eq!(anchor, 8);

        let anchor = auto_suggestions_popup_anchor_col(
            12,
            &SubString::from_parts("", 19),
            0,
            "bind Ctrl+n always=",
            19,
        );
        assert_eq!(anchor, 11);
    }

    #[test]
    fn test_render_history_entry_wrapping_and_ellipsis() {
        let palette = Palette::default();
        let mut content = Contents::new(20);

        let entries = vec![HistoryEntry::new(
            None,
            0,
            "this is a very long command that will definitely wrap and need an ellipsis"
                .to_string(),
        )];

        let formatted_entry = HistoryEntryFormatted::new(0, 100, vec![]);

        // When unselected (max_display_rows = 1)
        App::render_history_entry(
            &mut content,
            &formatted_entry,
            &entries,
            0,       // entry_idx
            Some(1), // fuzzy_search_index (different from entry_idx -> unselected)
            1,       // num_digits_for_index
            3,       // num_digits_for_score
            12,      // header_prefix_width: (1+1) + (3+1) + 5 + 1 = 12
            8,       // available_cols: 20 - 12 = 8
            &palette,
            None,
            false,
        );

        // We expect it to write 1 line (plus a newline at the start)
        assert_eq!(content.height(), 2);

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                    ".to_string(),
                "1 100       this is…".to_string(),
            ]
        );
    }
    #[test]
    fn test_render_history_entry_multiline_selected() {
        let palette = Palette::default();
        let mut content = Contents::new(22);

        let entries = vec![HistoryEntry::new(None, 0, "short command".to_string())];

        let formatted_entry = HistoryEntryFormatted::new(0, 100, vec![]);

        // When selected (max_display_rows = 4) and command wraps
        App::render_history_entry(
            &mut content,
            &formatted_entry,
            &entries,
            0,       // entry_idx
            Some(0), // fuzzy_search_index (same as entry_idx -> selected)
            1,       // num_digits_for_index
            3,       // num_digits_for_score
            12,      // header_prefix_width: (1+1) + (3+1) + 5 + 1 = 12
            10,      // available_cols: 22 - 12 = 10
            &palette,
            None,
            false,
        );

        // Fits on two rows, so we expect exactly 2 rows (plus initial newline)
        assert_eq!(content.height(), 3);

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                      ".to_string(),
                "1 100      ▐short comm".to_string(),
                "           ▐and       ".to_string(),
            ]
        );
    }
    #[test]
    fn test_render_history_entry_multiline_unselected_ellipsis() {
        let palette = Palette::default();
        let mut content = Contents::new(25);

        let entries = vec![HistoryEntry::new(
            None,
            0,
            "echo \"\nabc\ndef\"".to_string(),
        )];

        let formatted_entry = HistoryEntryFormatted::new(0, 100, vec![]);

        // When unselected (max_display_rows = 1)
        App::render_history_entry(
            &mut content,
            &formatted_entry,
            &entries,
            0,       // entry_idx
            Some(1), // fuzzy_search_index (different -> unselected)
            1,       // num_digits_for_index
            3,       // num_digits_for_score
            12,      // header_prefix_width: (1+1) + (3+1) + 5 + 1 = 12
            13,      // available_cols: 25 - 12 = 13
            &palette,
            None,
            false,
        );

        // We expect it to write 1 line (plus a newline at the start)
        assert_eq!(content.height(), 2);

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                         ".to_string(),
                "1 100       echo \"…      ".to_string(),
            ]
        );
    }
    #[test]
    fn test_render_history_entry_multiline_selected_truncation() {
        let palette = Palette::default();
        let mut content = Contents::new(20);

        let entries = vec![HistoryEntry::new(
            None,
            0,
            "line1\nline2\nline3\nline4\nline5".to_string(),
        )];

        let formatted_entry = HistoryEntryFormatted::new(0, 100, vec![]);

        // Selected, so max_display_rows = 4
        App::render_history_entry(
            &mut content,
            &formatted_entry,
            &entries,
            0,       // entry_idx
            Some(0), // fuzzy_search_index (same -> selected)
            1,       // num_digits_for_index
            3,       // num_digits_for_score
            12,      // header_prefix_width
            8,       // available_cols
            &palette,
            None,
            false,
        );

        // Expect 4 rows (plus initial newline) => height = 5
        assert_eq!(content.height(), 5);

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                    ".to_string(),
                "1 100      ▐line1   ".to_string(),
                "        2/5▐line2   ".to_string(),
                "        3/5▐line3   ".to_string(),
                "        4/5▐line4…  ".to_string(),
            ]
        );
    }
    #[test]
    fn test_render_history_entry_multiwidth_character_truncation() {
        let palette = Palette::default();
        let mut content = Contents::new(19);

        // "abcde🚀\nnext" has an emoji (🚀 is 2-columns wide) right at the boundary.
        let entries = vec![HistoryEntry::new(None, 0, "abcde🚀\nnext".to_string())];

        let formatted_entry = HistoryEntryFormatted::new(0, 100, vec![]);

        // Unselected, so max_display_rows = 1.
        App::render_history_entry(
            &mut content,
            &formatted_entry,
            &entries,
            0,       // entry_idx
            Some(1), // fuzzy_search_index (different -> unselected)
            1,       // num_digits_for_index
            3,       // num_digits_for_score
            12,      // header_prefix_width
            7,       // available_cols: 19 - 12 = 7
            &palette,
            None,
            false,
        );

        // We expect it to write 1 line (plus initial newline) => height = 2
        assert_eq!(content.height(), 2);

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                   ".to_string(),
                "1 100       abcde… ".to_string(),
            ]
        );
    }

    #[test]
    fn test_render_history_entry_dim_non_current_session() {
        use flycontent::PaletteStyleKind;
        let mut palette = Palette::default();
        palette.set(
            PaletteStyleKind::SecondaryText,
            Style::default().fg(Color::DarkGray),
        );
        let mut content = Contents::new(20);

        let mut entry = HistoryEntry::new(None, 0, "echo test".to_string());
        entry.fill_missing_metadata(None, None, None, Some("other_session".to_string()));
        let entries = vec![entry];
        let formatted_entry = HistoryEntryFormatted::new(0, 100, vec![]);

        // Dim non current session entries
        App::render_history_entry(
            &mut content,
            &formatted_entry,
            &entries,
            0,
            Some(1),
            1,
            3,
            12,
            8,
            &palette,
            Some("my_session"),
            true, // dim_non_current_session
        );

        assert_eq!(content.height(), 2);
        let cell = content.get_tagged_cell(1, 12).unwrap();
        // The dimmed text should have the secondary text color (DarkGray)
        assert_eq!(cell.cell.fg, Color::DarkGray);
    }

    static TEST_MOUSE_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    #[test]
    fn test_render_auto_suggestions_selected_wrapping_and_ellipsis() {
        use crate::active_suggestions::{
            ActiveSuggestions, ActiveSuggestionsBuilder, ProcessedSuggestion, SuggestionDescription,
        };
        use crate::mouse_state::mouse_state;
        use crate::settings::Settings;

        let _guard = TEST_MOUSE_LOCK.lock().unwrap();
        mouse_state(|m| m.last_mouse_over_cell_semantic = None);

        let settings = Settings {
            num_suggestion_rows: 5,
            ..Settings::default()
        };
        let mut content = Contents::new(40);

        let mut sug1 = ProcessedSuggestion::new("sug1", "", "");
        // Selected suggestion value + description is long enough to wrap across multiple rows on width=40.
        sug1.description = SuggestionDescription::Static(vec![Span::raw(
            "this description is extremely long and will wrap multiple times to test the 4 line limit and ellipsis. We make it even longer to ensure it exceeds 4 lines at 38 columns, forcing truncation and an ellipsis.",
        )]);

        let builder = ActiveSuggestionsBuilder {
            processed: vec![
                sug1,
                ProcessedSuggestion::new("sug2", "", ""),
                ProcessedSuggestion::new("sug3", "", ""),
                ProcessedSuggestion::new("sug4", "", ""),
                ProcessedSuggestion::new("sug5", "", ""),
            ],
            unprocessed: std::collections::VecDeque::new(),
            common_prefix: None,
            auto_accept_if_solo: false,
            insert_common_prefix: false,
            comp_type: crate::tab_completion_context::CompType::FirstWord,
            nosort: false,
            compspec_was_useful: Some(true),
            should_run_flycomp: false,
        };

        let mut active = ActiveSuggestions::new(
            builder,
            flybuffer::SubString::new("", "").unwrap(),
            std::time::Duration::from_millis(0),
            true, // auto_started
            crate::settings::SuggestionSortOrder::default(),
            crate::settings::FuzzyMode::default(),
        );

        // Select the first suggestion (sug1)
        active.selected_coord = Some((0, 0));

        App::render_auto_suggestions(
            &settings,
            &mut active,
            &mut content,
            40,               // width
            20,               // rows_left_before_end_of_screen
            None,             // cursor_pos_maybe
            "",               // buffer
            0,                // cursor_byte_pos
            Style::default(), // scrollbar_style
            20,               // terminal_height
        );

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                                        ".to_string(),
                "╭──────────────────────────────────────╮".to_string(),
                "│sug1  this description is extremely lo│".to_string(),
                "│ng and will wrap multiple times to te…│".to_string(),
                "│sug2                                  │".to_string(),
                "│sug3                                  │".to_string(),
                "│sug4                                  │".to_string(),
                "╰─1/5; 0.0ms───────────────────────────╯".to_string(),
                "                                        ".to_string(),
            ]
        );

        // We expect the selected suggestion rows to have their cells tagged with Tag::Suggestion(0).
        let suggestion_0_rows = content
            .buf
            .iter()
            .filter(|row| row.iter().any(|c| matches!(c.tag, Tag::Suggestion(0))))
            .count();

        // Since it's limited to 2 lines, it should be exactly 2 rows!
        assert_eq!(suggestion_0_rows, 2);
    }

    #[test]
    fn test_render_auto_suggestions_unselected_ellipsis_and_selected_no_wrap() {
        use crate::active_suggestions::{
            ActiveSuggestions, ActiveSuggestionsBuilder, ProcessedSuggestion, SuggestionDescription,
        };
        use crate::mouse_state::mouse_state;
        use crate::settings::Settings;

        let _guard = TEST_MOUSE_LOCK.lock().unwrap();
        mouse_state(|m| m.last_mouse_over_cell_semantic = None);

        let settings = Settings::default();
        let mut content = Contents::new(40);

        let mut sug1 = ProcessedSuggestion::new("sug1", "", "");
        // Fits fully on 1 line: "sug1" (4) + separator (2) + "desc1" (5) = 11 <= 38.
        sug1.description = SuggestionDescription::Static(vec![Span::raw("desc1")]);

        let mut sug2 = ProcessedSuggestion::new("sug2", "", "");
        // Too long for unselected line, description will be cut short.
        sug2.description = SuggestionDescription::Static(vec![Span::raw(
            "this description is very long and will be truncated with an ellipsis at the end of the line",
        )]);

        let builder = ActiveSuggestionsBuilder {
            processed: vec![sug1, sug2],
            unprocessed: std::collections::VecDeque::new(),
            common_prefix: None,
            auto_accept_if_solo: false,
            insert_common_prefix: false,
            comp_type: crate::tab_completion_context::CompType::FirstWord,
            nosort: false,
            compspec_was_useful: Some(true),
            should_run_flycomp: false,
        };

        let mut active = ActiveSuggestions::new(
            builder,
            flybuffer::SubString::new("", "").unwrap(),
            std::time::Duration::from_millis(0),
            true, // auto_started
            crate::settings::SuggestionSortOrder::default(),
            crate::settings::FuzzyMode::default(),
        );

        // Select the first suggestion (sug1, which fits fully)
        active.selected_coord = Some((0, 0));

        App::render_auto_suggestions(
            &settings,
            &mut active,
            &mut content,
            40,               // width
            20,               // rows_left_before_end_of_screen
            None,             // cursor_pos_maybe
            "",               // buffer
            0,                // cursor_byte_pos
            Style::default(), // scrollbar_style
            20,               // terminal_height
        );

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                                        ".to_string(),
                "╭──────────────────────────────────────╮".to_string(),
                "│sug1                             desc1│".to_string(),
                "│sug2  this description is very long a…│".to_string(),
                "╰─1/2; 0.0ms───────────────────────────╯".to_string(),
                "                                        ".to_string(),
            ]
        );
    }

    #[test]
    fn test_render_auto_suggestions_selected_wrapping_two_possibilities() {
        use crate::active_suggestions::{
            ActiveSuggestions, ActiveSuggestionsBuilder, ProcessedSuggestion, SuggestionDescription,
        };
        use crate::mouse_state::mouse_state;
        use crate::settings::Settings;

        let _guard = TEST_MOUSE_LOCK.lock().unwrap();
        mouse_state(|m| m.last_mouse_over_cell_semantic = None);

        let settings = Settings::default();
        let mut content = Contents::new(40);

        let mut sug1 = ProcessedSuggestion::new("sug1", "", "");
        // Selected suggestion value + description wraps to exactly 2 rows on width=40.
        // inner width = 40 - 2 = 38.
        sug1.description = SuggestionDescription::Static(vec![Span::raw(
            "this description is medium-long and wraps to exactly two rows",
        )]);

        let mut sug2 = ProcessedSuggestion::new("sug2", "", "");
        sug2.description = SuggestionDescription::Static(vec![Span::raw("desc2")]);

        let builder = ActiveSuggestionsBuilder {
            processed: vec![sug1, sug2],
            unprocessed: std::collections::VecDeque::new(),
            common_prefix: None,
            auto_accept_if_solo: false,
            insert_common_prefix: false,
            comp_type: crate::tab_completion_context::CompType::FirstWord,
            nosort: false,
            compspec_was_useful: Some(true),
            should_run_flycomp: false,
        };

        let mut active = ActiveSuggestions::new(
            builder,
            flybuffer::SubString::new("", "").unwrap(),
            std::time::Duration::from_millis(0),
            true, // auto_started
            crate::settings::SuggestionSortOrder::default(),
            crate::settings::FuzzyMode::default(),
        );

        // Select the first suggestion (sug1)
        active.selected_coord = Some((0, 0));

        App::render_auto_suggestions(
            &settings,
            &mut active,
            &mut content,
            40,               // width
            20,               // rows_left_before_end_of_screen
            None,             // cursor_pos_maybe
            "",               // buffer
            0,                // cursor_byte_pos
            Style::default(), // scrollbar_style
            20,               // terminal_height
        );

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                                        ".to_string(),
                "╭──────────────────────────────────────╮".to_string(),
                "│sug1  this description is medium-long │".to_string(),
                "│and wraps to exactly two rows         │".to_string(),
                "│sug2                             desc2│".to_string(),
                "╰─1/2; 0.0ms───────────────────────────╯".to_string(),
                "                                        ".to_string(),
            ]
        );

        let suggestion_0_rows = content
            .buf
            .iter()
            .filter(|row| row.iter().any(|c| matches!(c.tag, Tag::Suggestion(0))))
            .count();
        assert_eq!(suggestion_0_rows, 2);

        let suggestion_1_rows = content
            .buf
            .iter()
            .filter(|row| row.iter().any(|c| matches!(c.tag, Tag::Suggestion(1))))
            .count();
        assert_eq!(suggestion_1_rows, 1);
    }

    #[test]
    fn test_render_auto_suggestions_does_not_clear_excessive_rows() {
        use crate::active_suggestions::{
            ActiveSuggestions, ActiveSuggestionsBuilder, ProcessedSuggestion,
        };
        use crate::mouse_state::mouse_state;
        use crate::settings::Settings;

        let _guard = TEST_MOUSE_LOCK.lock().unwrap();
        mouse_state(|m| m.last_mouse_over_cell_semantic = None);

        // Set maximum number of suggestion rows to 5
        let settings = Settings {
            num_suggestion_rows: 5,
            ..Settings::default()
        };

        // Create contents with 10 rows (so indices 0 to 9 are valid)
        let mut content = Contents::new(40);
        for _ in 0..10 {
            content.increase_buf_single_row();
        }

        // Pre-populate row 6 (index 6) with some sentinel text
        let tag_sentinel = Tag::Normal;
        let style_sentinel = Style::default().fg(Color::Yellow);
        content.overwrite_with_char(6, 5, "X", style_sentinel, tag_sentinel);

        // We only have 1 suggestion
        let sug = ProcessedSuggestion::new("sug1", "", "");
        let builder = ActiveSuggestionsBuilder {
            processed: vec![sug],
            unprocessed: std::collections::VecDeque::new(),
            common_prefix: None,
            auto_accept_if_solo: false,
            insert_common_prefix: false,
            comp_type: crate::tab_completion_context::CompType::FirstWord,
            nosort: false,
            compspec_was_useful: Some(true),
            should_run_flycomp: false,
        };

        let mut active = ActiveSuggestions::new(
            builder,
            flybuffer::SubString::new("", "").unwrap(),
            std::time::Duration::from_millis(0),
            true, // auto_started
            crate::settings::SuggestionSortOrder::default(),
            crate::settings::FuzzyMode::default(),
        );

        // Render auto suggestions. Since y = 0, the suggestions box should take:
        // - y = 0: top border
        // - y = 1: inner rows (1 item -> 1 row)
        // - y = 2: bottom border
        // - y = 3: cursor newline moved here
        // Row 6 (index 6) is well below the bottom of the box and should remain untouched!
        App::render_auto_suggestions(
            &settings,
            &mut active,
            &mut content,
            40,               // width
            20,               // rows_left_before_end_of_screen
            None,             // cursor_pos_maybe
            "",               // buffer
            0,                // cursor_byte_pos
            Style::default(), // scrollbar_style
            20,               // terminal_height
        );

        assert_eq!(
            content.get_buffer_lines(),
            vec![
                "                                        ".to_string(),
                "╭────────────╮                          ".to_string(),
                "│sug1        │                          ".to_string(),
                "╰─ /1; 0.0ms─╯                          ".to_string(),
                "                                        ".to_string(),
                "                                        ".to_string(),
                "     X                                  ".to_string(),
                "                                        ".to_string(),
                "                                        ".to_string(),
                "                                        ".to_string(),
            ]
        );

        // Verify that row 6 cell at index 5 still contains our sentinel "X"
        let cell = &content.buf[6][5];
        assert_eq!(cell.cell.symbol(), "X");
        assert_eq!(cell.tag, tag_sentinel);
    }

    /// Regression: a terminal reporting 0 columns (seen transiently right after
    /// `exec`, during a resize, or with some emulators) must not panic. Before
    /// the width guard, the popup box math underflowed `0u16 - 1`, which panics
    /// under the release profile's `overflow-checks` and took down the editor.
    #[test]
    fn test_render_auto_suggestions_zero_width_does_not_panic() {
        use crate::active_suggestions::{
            ActiveSuggestions, ActiveSuggestionsBuilder, ProcessedSuggestion,
        };
        use crate::settings::Settings;

        let settings = Settings::default();
        let mut content = Contents::new(0);

        let builder = ActiveSuggestionsBuilder {
            processed: vec![
                ProcessedSuggestion::new("sug1", "", ""),
                ProcessedSuggestion::new("sug2", "", ""),
            ],
            unprocessed: std::collections::VecDeque::new(),
            common_prefix: None,
            auto_accept_if_solo: false,
            insert_common_prefix: false,
            comp_type: crate::tab_completion_context::CompType::FirstWord,
            nosort: false,
            compspec_was_useful: Some(true),
            should_run_flycomp: false,
        };

        let mut active = ActiveSuggestions::new(
            builder,
            flybuffer::SubString::new("", "").unwrap(),
            std::time::Duration::from_millis(0),
            true, // auto_started
            crate::settings::SuggestionSortOrder::default(),
            crate::settings::FuzzyMode::default(),
        );
        active.selected_coord = Some((0, 0));

        // Would panic (subtract overflow) without the zero-width guard.
        App::render_auto_suggestions(
            &settings,
            &mut active,
            &mut content,
            0,                // width
            20,               // rows_left_before_end_of_screen
            None,             // cursor_pos_maybe
            "",               // buffer
            0,                // cursor_byte_pos
            Style::default(), // scrollbar_style
            20,               // terminal_height
        );

        // Nothing was drawn: no popup border on a zero-width terminal.
        assert!(
            content
                .buf
                .iter()
                .flat_map(|row| row.iter())
                .all(|c| c.cell.symbol() != "╭"),
            "no suggestion popup should be drawn at zero width",
        );
    }

    /// Companion to the above for the loading-state popup, which shares the same
    /// zero-width underflow hazard.
    #[test]
    fn test_render_auto_suggestions_loading_zero_width_does_not_panic() {
        use crate::settings::Settings;

        let settings = Settings::default();
        let mut content = Contents::new(0);
        let now = std::time::Instant::now();
        let wuc = flybuffer::SubString::new("", "").unwrap();

        // Would panic (subtract overflow) without the zero-width guard.
        App::render_auto_suggestions_loading(
            &settings,
            &mut content,
            0,    // width
            None, // cursor_pos_maybe
            "",   // buffer
            0,    // cursor_byte_pos
            &wuc,
            now,
            now,
        );

        assert!(
            content
                .buf
                .iter()
                .flat_map(|row| row.iter())
                .all(|c| c.cell.symbol() != "╭"),
            "no loading popup should be drawn at zero width",
        );
    }

    #[test]
    fn test_render_auto_suggestions_time_hover_shows_comptype_popup() {
        use crate::active_suggestions::{
            ActiveSuggestions, ActiveSuggestionsBuilder, ProcessedSuggestion,
        };
        use crate::mouse_state::mouse_state;
        use crate::settings::Settings;

        let _guard = TEST_MOUSE_LOCK.lock().unwrap();
        let settings = Settings::default();
        let mut content = Contents::new(40);

        let builder = ActiveSuggestionsBuilder {
            processed: vec![
                ProcessedSuggestion::new("sug1", "", ""),
                ProcessedSuggestion::new("sug2", "", ""),
            ],
            unprocessed: std::collections::VecDeque::new(),
            common_prefix: None,
            auto_accept_if_solo: false,
            insert_common_prefix: false,
            comp_type: crate::tab_completion_context::CompType::FirstWord,
            nosort: false,
            compspec_was_useful: Some(true),
            should_run_flycomp: false,
        };

        let mut active = ActiveSuggestions::new(
            builder,
            flybuffer::SubString::new("", "").unwrap(),
            std::time::Duration::from_millis(0),
            true, // auto_started
            crate::settings::SuggestionSortOrder::default(),
            crate::settings::FuzzyMode::default(),
        );

        // Simulate hovering over the time info tag
        mouse_state(|m| m.last_mouse_over_cell_semantic = Some(Tag::AutoCompletionTimeInfo));

        App::render_auto_suggestions(
            &settings,
            &mut active,
            &mut content,
            40,               // width
            20,               // rows_left_before_end_of_screen
            None,             // cursor_pos_maybe
            "",               // buffer
            0,                // cursor_byte_pos
            Style::default(), // scrollbar_style
            20,               // terminal_height
        );

        // Reset hover state after test
        mouse_state(|m| m.last_mouse_over_cell_semantic = None);

        // The popup with "FirstWord" should be drawn below the bottom border!
        let lines = content.get_buffer_lines();
        assert!(lines.iter().any(|l| l.contains("FirstWord")));
    }

    fn scrollback_contents(lines: &[&str]) -> Contents {
        let mut content = Contents::new(12);
        for (index, line) in lines.iter().enumerate() {
            if index > 0 {
                content.newline();
            }
            content.write_tagged_span(&TaggedSpan::new(Span::raw(*line), Tag::Command(index)));
        }
        content.set_focus_row(lines.len().saturating_sub(1) as u16);
        content
    }

    fn scrollback_terminal(height: u16) -> ratatui::Terminal<ratatui::backend::TestBackend> {
        use ratatui::{TerminalOptions, Viewport};
        ratatui::Terminal::with_options(
            ratatui::backend::TestBackend::new(12, 4),
            TerminalOptions {
                viewport: Viewport::Inline(height),
            },
        )
        .unwrap()
    }

    #[test]
    fn publishes_hidden_rows_in_order_and_resets_final_viewport() {
        let mut terminal = scrollback_terminal(4);
        let content = scrollback_contents(&["row 1", "row 2", "row 3", "row 4", "row 5", "row 6"]);
        App::publish_submitted_prefix(&mut terminal, &content).unwrap();
        terminal
            .backend()
            .assert_scrollback_lines(["row 1       ", "row 2       "]);
        terminal.backend().assert_buffer_lines(["            "; 4]);
        assert_eq!(
            terminal.backend_mut().get_cursor_position().unwrap(),
            Position::ORIGIN
        );
        assert_eq!(terminal.viewport_top(), Some(0));
    }

    #[test]
    fn partial_screen_viewport_does_not_publish_or_clear_the_editor() {
        let mut terminal = scrollback_terminal(2);
        let content = scrollback_contents(&["row 1", "row 2", "row 3", "row 4", "row 5"]);
        let before = terminal.backend().buffer().clone();
        App::publish_submitted_prefix(&mut terminal, &content).unwrap();
        assert_eq!(terminal.backend().buffer(), &before);
        terminal.backend().assert_scrollback_empty();
    }

    #[test]
    fn short_commands_and_middle_windows_leave_history_untouched() {
        let mut terminal = scrollback_terminal(4);
        App::publish_submitted_prefix(&mut terminal, &scrollback_contents(&["short"])).unwrap();
        let mut middle = scrollback_contents(&[
            "one", "two", "three", "four", "five", "six", "seven", "eight",
        ]);
        middle.set_focus_row(2);
        App::publish_submitted_prefix(&mut terminal, &middle).unwrap();
        terminal.backend().assert_scrollback_empty();
    }

    #[test]
    fn preserves_existing_history_and_wide_cells() {
        let mut terminal = scrollback_terminal(4);
        let prior = ratatui::buffer::Cell::new("P");
        terminal
            .backend_mut()
            .draw([(0, 0, &prior)].into_iter())
            .unwrap();
        terminal.backend_mut().append_lines(4).unwrap();
        App::publish_submitted_prefix(
            &mut terminal,
            &scrollback_contents(&["界a", "e\u{301}", "three", "four", "five", "six"]),
        )
        .unwrap();
        terminal.backend().assert_scrollback_lines([
            "P           ",
            "界a         ",
            "e\u{301}           ",
        ]);
    }

    #[test]
    fn empty_terminal_does_not_publish() {
        use ratatui::{TerminalOptions, Viewport};
        let mut terminal = ratatui::Terminal::with_options(
            ratatui::backend::TestBackend::new(0, 0),
            TerminalOptions {
                viewport: Viewport::Inline(0),
            },
        )
        .unwrap();
        App::publish_submitted_prefix(&mut terminal, &scrollback_contents(&["one", "two"]))
            .unwrap();
        terminal.backend().assert_scrollback_empty();
    }

    #[test]
    fn drawn_content_prompt_relative_clips_to_visible_row_range() {
        let make_contents = |prompt_row: u16, cursor_row: u16| {
            let mut contents = scrollback_contents(&[
                "P> l1", "l2", "l3", "l4", "l5", "l6", "l7", "l8", "l9", "l10",
            ]);
            contents.prompt_start = Some(Coord::new(prompt_row, 0));
            contents.prompt_end = Some(Coord::new(prompt_row, 3));
            contents.term_cursor_pos = Some(Coord::new(cursor_row, 2));
            contents
        };

        // When the viewport is scrolled down (rows 2..10), row 0 is off-screen so
        // prompt_start_relative / prompt_end_relative must return None instead of
        // emitting a clamped negative dy.
        let scrolled = DrawnContent {
            contents: make_contents(0, 9),
            viewport_start: Some(0),
            content_visible_row_range: 2..10,
        };
        assert_eq!(scrolled.prompt_start_relative(), None);
        assert_eq!(scrolled.prompt_end_relative(), None);
        assert_eq!(scrolled.prompt_start_coord(), Some(Coord::new(0, 0)));
        assert_eq!(scrolled.prompt_end_coord(), Some(Coord::new(0, 3)));

        // When both prompt and cursor are inside the visible range, dy is exact.
        let visible = DrawnContent {
            contents: make_contents(0, 4),
            viewport_start: Some(0),
            content_visible_row_range: 0..8,
        };
        assert_eq!(
            visible.prompt_start_relative(),
            Some(RelativePosition { col: 0, dy: -4 })
        );
        assert_eq!(
            visible.prompt_end_relative(),
            Some(RelativePosition { col: 3, dy: -4 })
        );

        // When the cursor itself is outside the visible range (e.g. focus_row scrolled),
        // return None rather than computing dy against a clamped cursor row.
        let cursor_offscreen = DrawnContent {
            contents: make_contents(3, 9),
            viewport_start: Some(0),
            content_visible_row_range: 2..8,
        };
        assert_eq!(cursor_offscreen.prompt_start_relative(), None);
        assert_eq!(cursor_offscreen.prompt_end_relative(), None);
    }
}

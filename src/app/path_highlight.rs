//! Highlighting of buffer words that name existing paths.

use crate::app::path_lookup::{Lookups, PathInfo, PathKind};
use crate::dparser::OpeningState;
use crate::grammar::{AnnotatedToken, TokenKind};
use crate::ls_colors::{LS_STYLES, LsStyles};
use crate::palette::Palette;
use crate::shell;
use ratatui::prelude::*;
use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::sync::{LazyLock, Mutex};

/// Upper bound on lookups per redraw, to bound the cost of long buffers.
const MAX_LOOKUPS_PER_REDRAW: usize = 64;

static LOOKUPS: LazyLock<Mutex<Lookups>> = LazyLock::new(|| Mutex::new(Lookups::new(stat_key)));

/// Forget results. Called for each new prompt.
pub(crate) fn clear_cache() {
    if let Ok(mut lookups) = LOOKUPS.lock() {
        lookups.clear();
    }
}

/// Collect late results without blocking. True if a redraw is needed.
pub(crate) fn poll_lookups() -> bool {
    LOOKUPS.lock().is_ok_and(|mut lookups| lookups.poll())
}

/// Runs in the helper process: this is the only place that touches the
/// filesystem. `~user` is expanded here because listing users reads `/home`.
fn stat_key(key: &OsStr) -> Option<PathInfo> {
    match key.to_str().filter(|k| k.starts_with('~')) {
        Some(user_path) => stat_path_info(Path::new(&expand_user(user_path)?), &LS_STYLES),
        None => stat_path_info(Path::new(key), &LS_STYLES),
    }
}

fn stat_path_info(path: &Path, ls: &LsStyles) -> Option<PathInfo> {
    let link_meta = std::fs::symlink_metadata(path).ok()?;
    let kind = if link_meta.file_type().is_symlink() {
        if std::fs::metadata(path).is_ok() {
            PathKind::Symlink
        } else {
            PathKind::BrokenSymlink
        }
    } else if link_meta.is_dir() {
        PathKind::Directory
    } else {
        PathKind::File
    };
    let ls_style = ls.style(path, &link_meta);
    Some(PathInfo { kind, ls_style })
}

/// Style for a path: palette override, else `LS_COLORS`, else
/// unrecognised-command for broken symlinks. `None` leaves the token's normal
/// styling (e.g. the quoted-text colour) in place.
fn path_style(info: &PathInfo, palette: &Palette) -> Option<Style> {
    let over = match info.kind {
        PathKind::File => palette.path_file(),
        PathKind::Directory => palette.path_directory(),
        PathKind::Symlink => palette.path_symlink(),
        PathKind::BrokenSymlink => palette.path_broken_symlink(),
    };
    over.or(info.ls_style)
        .or_else(|| (info.kind == PathKind::BrokenSymlink).then(|| palette.unrecognised_command()))
}

/// Expand `~`, `~+` and `~-` from shell variables.
fn expand_tilde_var(literal: &str) -> Option<String> {
    let rest = literal.strip_prefix('~')?;
    let (prefix, tail) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let var = match prefix {
        "" => "HOME",
        "+" => "PWD",
        "-" => "OLDPWD",
        _ => return None,
    };
    let base = shell::backend().env_var(var).filter(|v| !v.is_empty())?;
    Some(format!("{base}{tail}"))
}

/// Expand `~user` from the list in `users.rs`, avoiding NSS lookups.
fn expand_user(literal: &str) -> Option<String> {
    let rest = literal.strip_prefix('~')?;
    let (name, tail) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let user = crate::users::get_all_users()
        .iter()
        .find(|u| u.username == name)?;
    Some(format!("{}{tail}", user.home_dir))
}

/// The lookup key for a literal word: an absolute path, or `~user...` left for
/// the helper to expand. Does not touch the filesystem.
fn resolve_literal_path(literal: &str, tilde_allowed: bool) -> Option<OsString> {
    if literal.is_empty() || literal.contains('\0') {
        return None;
    }
    let expanded = if tilde_allowed && literal.starts_with('~') {
        let prefix = literal[1..].split('/').next().unwrap_or("");
        if !matches!(prefix, "" | "+" | "-") {
            return Some(literal.into());
        }
        expand_tilde_var(literal)?
    } else {
        literal.to_string()
    };
    if Path::new(&expanded).is_absolute() {
        Some(expanded.into())
    } else {
        // `push`-style joining keeps a trailing `/`.
        Some(
            std::env::current_dir()
                .ok()?
                .join(expanded)
                .into_os_string(),
        )
    }
}

/// Token kinds that legitimately end (or precede) a shell word. Anything else
/// adjacent to a word (`$`, `${`, backticks, `{`, `$(`, ...) means the word is
/// not a plain literal, so we don't try to look it up.
fn is_separator(kind: &TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Whitespace(_)
            | TokenKind::Newline
            | TokenKind::Pipe
            | TokenKind::Semicolon
            | TokenKind::DoubleSemicolon
            | TokenKind::And
            | TokenKind::Or
            | TokenKind::Background
            | TokenKind::LParen
            | TokenKind::RParen
            | TokenKind::DoubleRParen
            | TokenKind::Less
            | TokenKind::Great
            | TokenKind::DGreat
            | TokenKind::InputDup
            | TokenKind::OutputDup
            | TokenKind::ReadWrite
            | TokenKind::Clobber
            | TokenKind::Assignment
    )
}

/// Whether the token before (`before`) or after a word separates it from its
/// neighbour. Backticks and `)` depend on which end of a substitution they are.
fn is_boundary(tokens: &[AnnotatedToken], idx: usize, before: bool) -> bool {
    let tok = &tokens[idx];
    match tok.token.kind {
        TokenKind::Backtick if before => tok.annotations.opening.is_some(),
        TokenKind::Backtick => tok.annotations.closing.is_some(),
        // `$(x)file` is one word.
        TokenKind::RParen | TokenKind::DoubleRParen if before => {
            !tok.annotations.closing.as_ref().is_some_and(|closing| {
                matches!(
                    tokens[closing.opening_idx].token.kind,
                    TokenKind::CmdSubst
                        | TokenKind::ArithSubst
                        | TokenKind::ProcessSubstIn
                        | TokenKind::ProcessSubstOut
                )
            })
        }
        ref kind => is_separator(kind),
    }
}

fn previous_non_space(tokens: &[AnnotatedToken], idx: usize) -> Option<usize> {
    tokens[..idx]
        .iter()
        .rposition(|t| !t.token.kind.is_whitespace())
}

/// A reserved word used as an ordinary argument (`ls select`).
fn is_argument_keyword(tokens: &[AnnotatedToken], idx: usize) -> bool {
    let tok = &tokens[idx];
    if tok.token.kind.is_word()
        || tok.token.value.is_empty()
        || !tok.token.value.chars().all(|c| c.is_ascii_lowercase())
        || idx == 0
        || !tokens[idx - 1].token.kind.is_whitespace()
    {
        return false;
    }
    let follows_argument = previous_non_space(tokens, idx).is_some_and(|p| {
        matches!(
            tokens[p].token.kind,
            TokenKind::Word(_) | TokenKind::Quote | TokenKind::SingleQuote
        )
    });
    // Not the `in` of `for x in` or `case $x in`.
    let in_header = tok.token.kind == TokenKind::In
        && tokens[..idx]
            .iter()
            .rev()
            .filter(|t| !t.token.kind.is_whitespace())
            .take(3)
            .any(|t| {
                matches!(
                    t.token.kind,
                    TokenKind::For | TokenKind::Case | TokenKind::Select
                )
            });
    follows_argument && !in_header
}

fn is_word_token(tokens: &[AnnotatedToken], idx: usize) -> bool {
    tokens[idx].token.kind.is_word() || is_argument_keyword(tokens, idx)
}

/// `$'...'` or `$"..."`.
fn is_dollar_quote(tokens: &[AnnotatedToken], idx: usize) -> bool {
    tokens[idx].token.kind == TokenKind::Dollar
        && tokens
            .get(idx + 1)
            .is_some_and(|t| matches!(t.token.kind, TokenKind::Quote | TokenKind::SingleQuote))
}

/// Decode the escapes of `$'...'`. `None` if the result is not valid UTF-8.
fn decode_ansi_c(s: &str) -> Option<String> {
    let mut out = Vec::new();
    let mut chars = s.chars().peekable();
    let mut buf = [0u8; 4];
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            continue;
        }
        let Some(escape) = chars.next() else {
            out.push(b'\\');
            break;
        };
        let mut number = |radix: u32, max: usize, first: Option<u32>| {
            let mut value = first;
            let mut count = usize::from(first.is_some());
            while count < max
                && let Some(digit) = chars.peek().and_then(|c| c.to_digit(radix))
            {
                chars.next();
                value = Some(value.unwrap_or(0) * radix + digit);
                count += 1;
            }
            value
        };
        match escape {
            'a' => out.push(7),
            'b' => out.push(8),
            'e' | 'E' => out.push(27),
            'f' => out.push(12),
            'n' => out.push(b'\n'),
            'r' => out.push(b'\r'),
            't' => out.push(b'\t'),
            'v' => out.push(11),
            '\\' | '\'' | '"' | '?' => out.push(escape as u8),
            '0'..='7' => out.push(number(8, 3, escape.to_digit(8))? as u8),
            'x' => out.push(number(16, 2, None)? as u8),
            'u' | 'U' => {
                let max = if escape == 'u' { 4 } else { 8 };
                let c = char::from_u32(number(16, max, None)?)?;
                out.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
            }
            // Rare forms such as `\cX` are not looked up.
            'c' => return None,
            other => {
                out.push(b'\\');
                out.extend_from_slice(other.encode_utf8(&mut buf).as_bytes());
            }
        }
    }
    String::from_utf8(out).ok()
}

/// True if `raw` has an unescaped glob character (`*`, `?`, `[`, `]`).
fn has_unescaped_glob(raw: &str) -> bool {
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => {
                chars.next();
            }
            '*' | '?' | '[' | ']' => return true,
            _ => {}
        }
    }
    false
}

/// Inside double quotes a backslash only escapes `"`, `\`, `$` and `` ` ``.
fn unescape_double_quoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && matches!(chars.peek(), Some('"' | '\\' | '$' | '`')) {
            out.push(chars.next().unwrap());
        } else {
            out.push(c);
        }
    }
    out
}

/// A shell word made only of literal text: plain words, backslash escapes and
/// matched quoted sections (`~/"my dir"/a\ b`).
struct LiteralWord {
    /// Unquoted text of the word as the shell would see it.
    literal: String,
    /// Indices of the tokens that should receive the path style. Quote
    /// delimiters are excluded so rainbow-bracket / matching-pair styling of
    /// the quotes themselves is preserved.
    content_tokens: Vec<usize>,
    /// `~` expansion only happens when the tilde is unquoted and first.
    tilde_allowed: bool,
}

/// Scan the shell word starting at `start`. Returns the exclusive end index and
/// the literal word, or `None` for the word if it is not a plain literal
/// (contains globs, variables, substitutions, heredoc text, a command word, ...).
fn scan_literal_word(tokens: &[AnnotatedToken], start: usize) -> (usize, Option<LiteralWord>) {
    let n = tokens.len();
    let mut i = start;
    let mut eligible = true;
    let mut literal = String::new();
    let mut content_tokens = Vec::new();

    while i < n {
        let dollar_quoted = is_dollar_quote(tokens, i);
        if dollar_quoted {
            i += 1;
        }
        let tok = &tokens[i];
        match &tok.token.kind {
            _ if is_word_token(tokens, i) => {
                let a = &tok.annotations;
                // `is_inside_*_quotes` on a word we reach *outside* a quote pair
                // means heredoc body text, which is not a path.
                if a.is_env_var
                    || a.command_word.is_some()
                    || a.bracket_depth.is_some()
                    || a.is_comment
                    || a.is_inside_single_quotes
                    || a.is_inside_double_quotes
                    || has_unescaped_glob(&tok.token.value)
                {
                    eligible = false;
                }
                literal.push_str(&tok.token.unquoted());
                content_tokens.push(i);
                i += 1;
            }
            TokenKind::Quote | TokenKind::SingleQuote => {
                let single = matches!(tok.token.kind, TokenKind::SingleQuote);
                match &tok.annotations.opening {
                    Some(OpeningState::Matched(close))
                        if *close > i && *close < n && tok.annotations.command_word.is_none() =>
                    {
                        // Words inside a substitution are scanned on their own.
                        if tokens[i + 1..*close].iter().any(|t| {
                            matches!(t.token.kind, TokenKind::CmdSubst | TokenKind::Backtick)
                        }) {
                            return (start + 1, None);
                        }
                        for (j, inner) in tokens.iter().enumerate().take(*close).skip(i + 1) {
                            match &inner.token.kind {
                                TokenKind::Word(_) | TokenKind::Whitespace(_)
                                    if inner.annotations.command_word.is_none()
                                        && !inner.annotations.is_env_var =>
                                {
                                    if single && dollar_quoted {
                                        match decode_ansi_c(&inner.token.value) {
                                            Some(decoded) => literal.push_str(&decoded),
                                            None => eligible = false,
                                        }
                                    } else if single {
                                        literal.push_str(&inner.token.value);
                                    } else {
                                        literal
                                            .push_str(&unescape_double_quoted(&inner.token.value));
                                    }
                                    content_tokens.push(j);
                                }
                                // `$var`, backticks, newlines, ... inside the quotes.
                                _ => eligible = false,
                            }
                        }
                        i = *close + 1;
                    }
                    // Unmatched / unterminated quote, or a stray closing quote.
                    _ => {
                        eligible = false;
                        i += 1;
                    }
                }
            }
            _ => break,
        }
    }

    if i < n && !is_boundary(tokens, i, false) {
        eligible = false;
    }
    if start > 0 && !is_boundary(tokens, start - 1, true) {
        eligible = false;
    }

    // Either half of a word split by a backslash-newline is not a whole word.
    let continues = |idx: usize| {
        let trailing = tokens[idx].token.value.chars().rev();
        trailing.take_while(|&c| c == '\\').count() % 2 == 1
            && tokens
                .get(idx + 1)
                .is_some_and(|t| t.token.kind == TokenKind::Newline)
    };
    if (i > start && continues(i - 1)) || (start >= 2 && continues(start - 2)) {
        eligible = false;
    }

    // Bash only expands `~` if the whole tilde-prefix is unquoted.
    let first = &tokens[start].token;
    let tilde_allowed = matches!(first.kind, TokenKind::Word(_))
        && first.value.starts_with('~')
        && (first.value.contains('/') || i == start + 1);
    let word = (eligible && !literal.is_empty()).then_some(LiteralWord {
        literal,
        content_tokens,
        tilde_allowed,
    });
    (i.max(start + 1), word)
}

/// Tokens inside heredoc bodies and arithmetic, where words are never paths.
fn non_path_regions(tokens: &[AnnotatedToken]) -> Vec<bool> {
    let mut excluded = vec![false; tokens.len()];
    for (idx, tok) in tokens.iter().enumerate() {
        let start = match tok.token.kind {
            // The body starts on the line after the `<<` operator.
            TokenKind::HereDoc { .. } | TokenKind::HereDocDash { .. } => tokens[idx..]
                .iter()
                .position(|t| t.token.kind == TokenKind::Newline)
                .map(|offset| idx + offset),
            TokenKind::ArithCommand | TokenKind::ArithSubst => Some(idx),
            _ => None,
        };
        let Some(start) = start else { continue };
        let end = match tok.annotations.opening {
            Some(OpeningState::Matched(close)) => close.min(tokens.len()),
            _ => tokens.len(),
        };
        if start < end {
            excluded[start..end].fill(true);
        }
    }
    excluded
}

/// True if the word at `tokens[start..end]` is a file descriptor, here-string,
/// function name or loop variable rather than a path.
fn is_non_path_position(tokens: &[AnnotatedToken], start: usize, end: usize) -> bool {
    let previous_idx =
        previous_non_space(tokens, start).filter(|&p| !is_argument_keyword(tokens, p));
    let previous = previous_idx.map(|p| &tokens[p].token.kind);
    if matches!(
        previous,
        Some(TokenKind::HereString | TokenKind::Function | TokenKind::For | TokenKind::Select)
    ) {
        return true;
    }

    let word = &tokens[start].token.value;
    let is_descriptor =
        end == start + 1 && !word.is_empty() && word.chars().all(|c| c.is_ascii_digit());
    is_descriptor
        && (matches!(previous, Some(TokenKind::InputDup | TokenKind::OutputDup))
            || tokens.get(end).is_some_and(|t| {
                matches!(
                    t.token.kind,
                    TokenKind::Less
                        | TokenKind::Great
                        | TokenKind::DGreat
                        | TokenKind::InputDup
                        | TokenKind::OutputDup
                        | TokenKind::ReadWrite
                        | TokenKind::Clobber
                )
            }))
}

/// For every token, the on-disk info of the literal path word it belongs to
/// (`None` if it is not part of an existing path).
/// Byte offset of the value in `--opt=value` or `name=value`, if the `=` is in
/// the unquoted first token, and whether `~` expands there.
fn value_offset(first: &str) -> Option<(usize, bool)> {
    let (name, value) = first.split_once('=')?;
    let identifier = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    // Bash expands `~` after `name=`, but not after `--opt=`.
    (identifier || name.starts_with('-'))
        .then(|| (name.len() + 1, identifier && value.starts_with('~')))
}

/// For every token, the info of the path it is part of and the byte offset in
/// the token where the path starts.
fn compute_path_infos(
    tokens: &[AnnotatedToken],
    lookup: &mut dyn FnMut(&OsString) -> Option<PathInfo>,
) -> Vec<Option<(PathInfo, usize)>> {
    let mut out = vec![None; tokens.len()];
    let excluded = non_path_regions(tokens);
    let mut lookups = 0;
    let mut i = 0;
    while i < tokens.len() && lookups < MAX_LOOKUPS_PER_REDRAW {
        let starts_word = is_word_token(tokens, i)
            || is_dollar_quote(tokens, i)
            || matches!(
                tokens[i].token.kind,
                TokenKind::Quote | TokenKind::SingleQuote
            );
        if excluded[i] || !starts_word {
            i += 1;
            continue;
        }
        let (end, word) = scan_literal_word(tokens, i);
        if let Some(word) = word
            && !is_non_path_position(tokens, i, end)
        {
            let first = &tokens[i].token;
            let mut found = None;
            // The whole word first: a file may be called `a=b`.
            if !word.literal.starts_with('-')
                && let Some(key) = resolve_literal_path(&word.literal, word.tilde_allowed)
            {
                lookups += 1;
                found = lookup(&key).map(|info| (info, 0));
            }
            if first.kind.is_word()
                && let Some((offset, tilde)) = value_offset(&first.value)
                // The name has no quotes or escapes, so offsets line up.
                && let Some(value) = word.literal.get(offset..)
                && let Some(key) = resolve_literal_path(value, tilde)
            {
                lookups += 1;
                let value_info = lookup(&key).map(|info| (info, offset));
                found = found.or(value_info);
            }
            if let Some((info, offset)) = found {
                for idx in word.content_tokens {
                    let from = if idx == i { offset } else { 0 };
                    out[idx] = Some((info, from));
                }
            }
        }
        i = end;
    }
    out
}

/// Style and starting byte offset for each token that is part of an existing
/// path. Never blocks on the filesystem for more than a few milliseconds.
pub(crate) fn path_styles(
    tokens: &[AnnotatedToken],
    palette: &Palette,
) -> Vec<Option<(Style, usize)>> {
    let Ok(mut lookups) = LOOKUPS.lock() else {
        return Vec::new();
    };
    compute_path_infos(tokens, &mut |key| {
        lookups.request(key);
        None
    });
    lookups.flush();
    styles_from(
        compute_path_infos(tokens, &mut |key| lookups.cached(key)),
        palette,
    )
}

fn styles_from(
    infos: Vec<Option<(PathInfo, usize)>>,
    palette: &Palette,
) -> Vec<Option<(Style, usize)>> {
    infos
        .into_iter()
        .map(|found| {
            let (info, offset) = found?;
            Some((path_style(&info, palette)?, offset))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_fork::rusty_fork_test;
    use std::path::PathBuf;

    // ── Path highlighting ─────────────────────────────────────────────────

    /// Build tokens for `input` and compute the path infos.
    fn path_infos_for(input: &str) -> (Vec<AnnotatedToken>, Vec<Option<PathInfo>>) {
        let mut parser = crate::dparser::DParser::from(input);
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();
        let infos = compute_path_infos(&tokens, &mut |key| stat_key(key))
            .into_iter()
            .map(|found| found.map(|(info, _)| info))
            .collect();
        (tokens, infos)
    }

    fn info_for_value(input: &str, value: &str) -> Option<PathInfo> {
        let (tokens, infos) = path_infos_for(input);
        let idx = tokens
            .iter()
            .position(|t| t.token.value == value)
            .unwrap_or_else(|| panic!("token {value:?} not found in {input:?}"));
        infos[idx]
    }

    struct TempTree(PathBuf);
    impl TempTree {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("flyline_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("my dir")).unwrap();
            std::fs::create_dir_all(dir.join("sub")).unwrap();
            std::fs::write(dir.join("file.txt"), "x").unwrap();
            std::fs::write(dir.join("my dir").join("a b.txt"), "x").unwrap();
            std::os::unix::fs::symlink(dir.join("file.txt"), dir.join("good_link")).unwrap();
            std::os::unix::fs::symlink(dir.join("missing"), dir.join("bad_link")).unwrap();
            Self(dir)
        }
        fn p(&self, rel: &str) -> String {
            self.0.join(rel).to_string_lossy().into_owned()
        }
    }
    impl Drop for TempTree {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn test_stat_path_info_kinds() {
        let t = TempTree::new("kinds");
        let kind = |rel: &str| stat_key(OsStr::new(&t.p(rel))).map(|i| i.kind);
        assert_eq!(kind("file.txt"), Some(PathKind::File));
        assert_eq!(kind("sub"), Some(PathKind::Directory));
        assert_eq!(kind("good_link"), Some(PathKind::Symlink));
        assert_eq!(kind("bad_link"), Some(PathKind::BrokenSymlink));
        assert_eq!(kind("nope"), None);
    }

    #[test]
    fn test_path_style_precedence() {
        let palette = Palette::dark();
        let ls = Style::default().fg(Color::Magenta);
        let info = |kind, ls_style| PathInfo { kind, ls_style };

        // LS_COLORS-derived style is used when there is no override.
        assert_eq!(
            path_style(&info(PathKind::Directory, Some(ls)), &palette),
            Some(ls)
        );
        // No LS_COLORS style: normal text, or unrecognised-command for broken links.
        assert_eq!(path_style(&info(PathKind::File, None), &palette), None);
        assert_eq!(
            path_style(&info(PathKind::BrokenSymlink, None), &palette),
            Some(palette.unrecognised_command())
        );
        // An explicit palette override wins.
        let mut custom = Palette::dark();
        let over = Style::default().fg(Color::Yellow);
        custom.set(crate::palette::PaletteStyleKind::PathDirectory, over);
        assert_eq!(
            path_style(&info(PathKind::Directory, Some(ls)), &custom),
            Some(over)
        );
        // ...until it is cleared again.
        assert!(custom.clear_path_override(crate::palette::PaletteStyleKind::PathDirectory));
        assert_eq!(
            path_style(&info(PathKind::Directory, Some(ls)), &custom),
            Some(ls)
        );
    }

    #[test]
    fn test_unquoted_and_escaped_paths() {
        let t = TempTree::new("unquoted");
        let sub = t.p("sub");
        assert_eq!(
            info_for_value(&format!("ls {sub}"), &sub).map(|i| i.kind),
            Some(PathKind::Directory)
        );
        let file = t.p("file.txt");
        assert_eq!(
            info_for_value(&format!("cat {file}"), &file).map(|i| i.kind),
            Some(PathKind::File)
        );
        // Backslash-escaped space.
        let escaped = t.p("my dir").replace(' ', "\\ ");
        assert_eq!(
            info_for_value(&format!("ls {escaped}"), &escaped).map(|i| i.kind),
            Some(PathKind::Directory)
        );
        // Nonexistent paths are not highlighted.
        let missing = t.p("nope");
        assert_eq!(info_for_value(&format!("ls {missing}"), &missing), None);
    }

    #[test]
    fn test_quoted_paths_with_spaces() {
        let t = TempTree::new("quoted");
        let file = t.p("my dir/a b.txt");
        for q in ['"', '\''] {
            let input = format!("cat {q}{file}{q}");
            let (tokens, infos) = path_infos_for(&input);
            // Every token between the quotes carries the path info; the quote
            // delimiters themselves do not.
            let open = tokens
                .iter()
                .position(|t| matches!(t.token.kind, TokenKind::Quote | TokenKind::SingleQuote))
                .unwrap();
            let close = match tokens[open].annotations.opening {
                Some(OpeningState::Matched(c)) => c,
                ref o => panic!("quote not matched: {o:?}"),
            };
            assert!(infos[open].is_none() && infos[close].is_none());
            assert!(close > open + 1);
            for info in &infos[open + 1..close] {
                assert_eq!(info.map(|i| i.kind), Some(PathKind::File), "{input}");
            }
        }
        // Unterminated quote is left alone.
        let input = format!("cat \"{file}");
        assert!(path_infos_for(&input).1.iter().all(|i| i.is_none()));
    }

    #[test]
    fn test_mixed_quoted_and_unquoted_word() {
        let t = TempTree::new("mixed");
        let input = format!("ls {}/\"my dir\"", t.0.to_string_lossy());
        let (_, infos) = path_infos_for(&input);
        assert!(
            infos
                .iter()
                .any(|i| i.map(|i| i.kind) == Some(PathKind::Directory))
        );
    }

    #[test]
    fn test_non_literal_words_are_ignored() {
        let t = TempTree::new("nonliteral");
        let dir = t.0.to_string_lossy().into_owned();
        for input in [
            format!("ls {dir}/*"),              // glob
            format!("ls {dir}/$X"),             // variable
            format!("ls \"{dir}/$X\""),         // variable in quotes
            format!("ls {dir}/`x`"),            // backtick
            format!("ls {dir}/$(x)"),           // command substitution
            format!("cat <<EOF\n{dir}\nEOF\n"), // heredoc body
            format!("echo '{dir}\n'"),          // newline in quotes
        ] {
            let (tokens, infos) = path_infos_for(&input);
            for (tok, info) in tokens.iter().zip(&infos) {
                if info.is_some() {
                    panic!("{input:?}: unexpectedly highlighted {:?}", tok.token.value);
                }
            }
        }
        // Command words keep their command styling.
        let (tokens, infos) = path_infos_for(&format!("{dir}/sub"));
        assert!(tokens[0].annotations.command_word.is_some());
        assert!(infos[0].is_none());
    }

    #[test]
    fn test_tilde_prefix_expansion() {
        assert_eq!(expand_user("~no_such_user_xyz/foo"), None);
        assert_eq!(expand_tilde_var("foo"), None);
        if let Some(u) = crate::users::get_all_users().first() {
            let literal = format!("~{}/x", u.username);
            assert_eq!(expand_user(&literal), Some(format!("{}/x", u.home_dir)));
            // Left for the helper process to expand.
            assert_eq!(resolve_literal_path(&literal, true), Some(literal.into()));
        }
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(
            resolve_literal_path("~/x", false),
            Some(cwd.join("~/x").into_os_string())
        );
    }

    #[test]
    fn test_non_path_positions_are_ignored() {
        let t = TempTree::new("positions");
        let f = t.p("file.txt");
        for input in [
            format!("cat <<EOF\n\"{f}\"\nEOF\n"),
            format!("(( {f} > 1 ))"),
            format!("echo $(( {f} ))"),
            format!("cat <<< {f}"),
            format!("function {f} {{ :; }}"),
            format!("cat {f}\\\nx"),
        ] {
            assert!(
                path_infos_for(&input).1.iter().all(|i| i.is_none()),
                "{input:?}"
            );
        }
        // The command line that opens a heredoc is still highlighted.
        let input = format!("cat <<EOF {f}\nbody\nEOF\n");
        assert!(info_for_value(&input, &f).is_some());
    }

    #[test]
    fn test_ls_colors_link_settings() {
        let t = TempTree::new("lntarget");
        let style = |ls: &str, rel: &str| {
            let ls = LsStyles::parse(Some(ls.to_string()));
            stat_path_info(Path::new(&t.p(rel)), &ls).unwrap().ls_style
        };
        let magenta = Some(Style::default().fg(Color::Magenta));
        assert_eq!(style("ln=target:fi=35", "good_link"), magenta);
        assert_eq!(style("or=00", "bad_link"), Some(Style::default()));
        assert_eq!(style("", "bad_link"), None);
        assert_eq!(style("or=35", "bad_link"), magenta);
    }

    #[test]
    fn test_highlight_paths_restyles_only_paths_with_a_style() {
        let t = TempTree::new("restyle");
        let (file, link) = (t.p("file.txt"), t.p("good_link"));
        let input = format!("cat \"{file}\" {link}");
        let mut parser = crate::dparser::DParser::from(input.as_str());
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();
        let mut palette = Palette::dark();
        let over = Style::default().fg(Color::Magenta);
        palette.set(crate::palette::PaletteStyleKind::PathSymlink, over);
        let mut fb = crate::app::formatted_buffer::FormattedBuffer::from(&input, 0, None);
        let infos = compute_path_infos(&tokens, &mut |key| stat_key(key));
        fb.apply_path_styles(styles_from(infos, &palette));
        let style_of = |value: &str| {
            let part = fb.parts.iter().find(|p| p.token.token.value == value);
            part.unwrap().normal_span().style
        };
        // The default LS_COLORS has no style for regular files, so the quoted
        // file keeps its quote colour.
        assert_eq!(style_of(&file), palette.double_quoted_text());
        assert_eq!(style_of(&link), over);
    }

    // Changes the working directory, so it runs in its own process.
    rusty_fork_test! {
    #[test]
    fn test_missed_path_forms() {
        let t = TempTree::new("forms");
        let f = t.p("file.txt");
        for name in ["select", "function", "in"] {
            std::fs::write(t.p(name), "").unwrap();
        }
        let dir = t.0.to_string_lossy().into_owned();
        for input in [
            format!("ls --opt={f}"),
            format!("ls --opt=\"{f}\""),
            format!("env x={f} cmd"),
            format!("ls $'{dir}/file\\x2etxt'"),
            format!("ls $\"{f}\""),
            format!("echo `cat {f}`"),
            format!("echo \"$(cat {f})\""),
        ] {
            let found = path_infos_for(&input).1.iter().any(|i| i.is_some());
            assert!(found, "{input:?}");
        }
        for input in [format!("ls $(x){f}"), format!("ls `x`{f}")] {
            let none = path_infos_for(&input).1.iter().all(|i| i.is_none());
            assert!(none, "{input:?}");
        }
        std::env::set_current_dir(&t.0).unwrap();
        for word in ["select", "function", "in"] {
            assert!(
                info_for_value(&format!("ls {word}"), word).is_some(),
                "{word}"
            );
        }
    }
    }

    #[test]
    fn test_option_value_is_split_from_its_name() {
        let t = TempTree::new("split");
        let input = format!("ls --opt={}", t.p("sub"));
        let mut parser = crate::dparser::DParser::from(input.as_str());
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();
        // Cursor on the `s` of the temporary directory path, after the split.
        let cursor = input.len() - 3;
        let palette = Palette::dark();
        let mut fb = crate::app::formatted_buffer::FormattedBuffer::from(&input, cursor, None);
        let infos = compute_path_infos(&tokens, &mut |key| stat_key(key));
        fb.apply_path_styles(styles_from(infos, &palette));
        let [.., name, value] = fb.parts.as_slice() else {
            panic!("not split");
        };
        assert_eq!(name.token.token.value, "--opt=");
        assert_eq!(value.token.token.value, t.p("sub"));
        assert_eq!(value.token.token.position.byte, "ls --opt=".len());
        assert_eq!(name.cursor_grapheme_idx, None);
        assert_eq!(value.cursor_grapheme_idx, Some(t.p("sub").len() - 3));
    }
}

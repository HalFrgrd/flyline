//! Highlighting of buffer words that name existing paths.

use crate::app::path_lookup::{Lookups, PathInfo, PathKind};
use crate::dparser::OpeningState;
use crate::grammar::{AnnotatedToken, TokenKind};
use crate::ls_colors::{LS_STYLES, LsStyles};
use crate::palette::{Palette, PaletteStyleKind};
use crate::shell;
use ratatui::prelude::*;
use std::ffi::{OsStr, OsString};
use std::ops::Range;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

/// Upper bound on lookups per redraw, to bound the cost of long buffers. Every
/// directory in a path is looked up, so this is higher than the number of words.
const MAX_LOOKUPS_PER_REDRAW: usize = 256;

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

/// `path` without trailing slashes (but `/` stays `/`).
fn strip_trailing_slashes(path: &Path) -> &Path {
    let bytes = path.as_os_str().as_bytes();
    let end = bytes
        .iter()
        .rposition(|&b| b != b'/')
        .map_or(bytes.len().min(1), |i| i + 1);
    Path::new(OsStr::from_bytes(&bytes[..end]))
}

/// File type.
fn path_kind(path: &Path, link_meta: &std::fs::Metadata) -> PathKind {
    use std::os::unix::fs::{FileTypeExt, MetadataExt};
    let file_type = link_meta.file_type();
    let mode = link_meta.mode();
    if file_type.is_symlink() {
        if std::fs::metadata(path).is_ok() {
            PathKind::Symlink
        } else {
            PathKind::BrokenSymlink
        }
    } else if file_type.is_dir() {
        if mode & 0o1000 != 0 {
            PathKind::StickyDirectory
        } else {
            PathKind::Directory
        }
    } else if file_type.is_file() {
        if mode & 0o4000 != 0 {
            PathKind::Setuid
        } else if mode & 0o2000 != 0 {
            PathKind::Setgid
        } else if mode & 0o111 != 0 {
            PathKind::Executable
        } else {
            PathKind::File
        }
    } else if file_type.is_char_device() {
        PathKind::CharDevice
    } else if file_type.is_fifo() {
        PathKind::Fifo
    } else if file_type.is_socket() {
        PathKind::Socket
    } else if file_type.is_block_device() {
        PathKind::BlockDevice
    } else {
        PathKind::File
    }
}

fn stat_path_info(path: &Path, ls: &LsStyles) -> Option<PathInfo> {
    let mut path = path;
    let mut link_meta = std::fs::symlink_metadata(path).ok()?;
    // Link to a directory keeps its link colour.
    let stripped = strip_trailing_slashes(path);
    if stripped.as_os_str() != path.as_os_str()
        && let Ok(meta) = std::fs::symlink_metadata(stripped)
        && meta.file_type().is_symlink()
    {
        path = stripped;
        link_meta = meta;
    }
    let kind = path_kind(path, &link_meta);
    let ls_style = ls.style(path, &link_meta);
    Some(PathInfo { kind, ls_style })
}

/// The palette slot of a kind, and default `filename_*` face for it,
/// used when `LS_COLORS` has no entry for the kind: foreground and background
/// as 256-colour palette indices.
fn kind_defaults(kind: PathKind) -> (PaletteStyleKind, Option<u8>, Option<u8>) {
    use PaletteStyleKind as P;
    match kind {
        PathKind::File => (P::PathFile, None, None),
        PathKind::Executable => (P::PathExecutable, Some(2), None),
        PathKind::Setuid => (P::PathSetuid, Some(0), Some(220)),
        PathKind::Setgid => (P::PathSetgid, Some(0), Some(191)),
        PathKind::Directory => (P::PathDirectory, Some(33), None),
        PathKind::StickyDirectory => (P::PathStickyDirectory, Some(231), Some(26)),
        PathKind::Symlink => (P::PathSymlink, Some(6), None),
        PathKind::BrokenSymlink => (P::PathBrokenSymlink, Some(16), Some(224)),
        PathKind::Fifo => (P::PathFifo, Some(10), Some(0)),
        PathKind::Socket => (P::PathSocket, Some(14), Some(0)),
        PathKind::CharDevice => (P::PathCharDevice, Some(231), Some(0)),
        PathKind::BlockDevice => (P::PathBlockDevice, Some(11), Some(0)),
        PathKind::Url => (P::PathUrl, Some(12), None),
    }
}

/// Style for a path: palette override, else the `LS_COLORS` style (underlined),
/// else the default face for the file type.
fn path_style(info: &PathInfo, palette: &Palette) -> Style {
    let (slot, fg, bg) = kind_defaults(info.kind);
    if let Some(style) = palette.path_override(slot) {
        return style;
    }
    match info.ls_style {
        Some(ls_style) => ls_style.add_modifier(Modifier::UNDERLINED),
        None => {
            let mut style = Style::default().add_modifier(Modifier::UNDERLINED);
            style.fg = fg.map(Color::Indexed);
            style.bg = bg.map(Color::Indexed);
            style
        }
    }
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

/// The part of a word's literal text that one token contributed.
struct ContentPart {
    /// Index of the token that should receive the path style.
    idx: usize,
    /// Byte range of this token's text within `LiteralWord::literal`. All the
    /// tokens of a variable reference share the range of its value, which is
    /// empty for an unset variable.
    literal: Range<usize>,
}

/// A position in a word: a byte offset in its literal text, and the byte
/// offset in the text of the token that holds it.
#[derive(Clone, Copy)]
struct Cut {
    literal: usize,
    raw: usize,
}

/// A shell word made only of literal text: plain words, backslash escapes,
/// matched quoted sections and plain variable references (`~/"my dir"/a\ b`).
struct LiteralWord {
    /// Unquoted text of the word as the shell would see it.
    literal: String,
    /// The tokens that should receive the path style. Quote delimiters are
    /// excluded so rainbow-bracket / matching-pair styling of the quotes
    /// themselves is preserved.
    parts: Vec<ContentPart>,
    /// Just after each `/` that is unquoted, unescaped and not part of a
    /// variable's value. Directories are only looked up at these `/`s of the source text.
    cuts: Vec<Cut>,
    /// `~` expansion only happens when the tilde is unquoted and first.
    tilde_allowed: bool,
}

/// A plain variable reference (`$NAME` or `${NAME}`) starting at `tokens[idx]`:
/// the number of tokens it spans and the name. Special parameters (`$1`, `$?`),
/// `${NAME:-x}` and `${ARR[0]}` are not plain.
fn variable_at(tokens: &[AnnotatedToken], idx: usize) -> Option<(usize, &str)> {
    let flagged = |i: usize| tokens.get(i).filter(|t| t.annotations.is_env_var);
    let first = flagged(idx)?;
    let name = flagged(idx + 1).filter(|t| {
        let value = &t.token.value;
        t.token.kind.is_word()
            && value.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && value.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })?;
    let name = name.token.value.as_str();
    match first.token.kind {
        TokenKind::Dollar => Some((2, name)),
        TokenKind::ParamExpansion => flagged(idx + 2)
            .filter(|t| t.token.kind == TokenKind::RBrace)
            .map(|_| (3, name)),
        _ => None,
    }
}

/// Add the value of the variable at `tokens[idx..idx + count]` to the word. An
/// unset variable expands to nothing, as in the shell. False if it cannot be
/// treated as part of a path: a variable in command position, or one whose
/// unquoted value the shell would split on whitespace or expand as a glob.
fn push_variable(
    tokens: &[AnnotatedToken],
    idx: usize,
    count: usize,
    name: &str,
    quoted: bool,
    word: &mut LiteralWord,
) -> bool {
    if tokens[idx].annotations.command_word.is_some() {
        return false;
    }
    let value = shell::backend().env_var(name).unwrap_or_default();
    let expands_further = !quoted
        && value
            .chars()
            .any(|c| matches!(c, ' ' | '\t' | '\n' | '*' | '?' | '[' | ']'));
    if expands_further || value.contains('\0') {
        return false;
    }
    let from = word.literal.len();
    word.literal.push_str(&value);
    let literal = from..word.literal.len();
    word.parts.extend((idx..idx + count).map(|idx| ContentPart {
        idx,
        literal: literal.clone(),
    }));
    true
}

/// Scan the shell word starting at `start`. Returns the exclusive end index and
/// the literal word, or `None` for the word if it is not a plain literal
/// (contains globs, other expansions, substitutions, heredoc text, a command word, ...).
fn scan_literal_word(tokens: &[AnnotatedToken], start: usize) -> (usize, Option<LiteralWord>) {
    let n = tokens.len();
    let mut i = start;
    let mut eligible = true;
    let mut word = LiteralWord {
        literal: String::new(),
        parts: Vec::new(),
        cuts: Vec::new(),
        tilde_allowed: false,
    };

    while i < n {
        if let Some((count, name)) = variable_at(tokens, i) {
            let pushed = push_variable(tokens, i, count, name, false, &mut word);
            eligible &= pushed;
            i += count;
            continue;
        }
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
                let from = word.literal.len();
                let (text, slashes) = unescape_plain(&tok.token.value);
                word.cuts
                    .extend(slashes.into_iter().map(|(raw, offset)| Cut {
                        literal: from + offset,
                        raw,
                    }));
                word.literal.push_str(&text);
                word.parts.push(ContentPart {
                    idx: i,
                    literal: from..word.literal.len(),
                });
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
                        let mut j = i + 1;
                        while j < *close {
                            let inner = &tokens[j];
                            if !single && let Some((count, name)) = variable_at(tokens, j) {
                                let pushed = j + count <= *close
                                    && push_variable(tokens, j, count, name, true, &mut word);
                                eligible &= pushed;
                                j += count;
                                continue;
                            }
                            match &inner.token.kind {
                                TokenKind::Word(_) | TokenKind::Whitespace(_)
                                    if inner.annotations.command_word.is_none()
                                        && !inner.annotations.is_env_var =>
                                {
                                    let from = word.literal.len();
                                    if single && dollar_quoted {
                                        match decode_ansi_c(&inner.token.value) {
                                            Some(decoded) => word.literal.push_str(&decoded),
                                            None => eligible = false,
                                        }
                                    } else if single {
                                        word.literal.push_str(&inner.token.value);
                                    } else {
                                        word.literal
                                            .push_str(&unescape_double_quoted(&inner.token.value));
                                    }
                                    word.parts.push(ContentPart {
                                        idx: j,
                                        literal: from..word.literal.len(),
                                    });
                                }
                                // Backticks, newlines, `${x:-y}`, ... inside the quotes.
                                _ => eligible = false,
                            }
                            j += 1;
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
    word.tilde_allowed = matches!(first.kind, TokenKind::Word(_))
        && first.value.starts_with('~')
        && (first.value.contains('/') || i == start + 1);
    let word = (eligible && !word.literal.is_empty()).then_some(word);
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

/// Remove backslash escapes from unquoted text, like [`Token::unquoted`], and
/// report each unescaped `/` as the offsets just after it in `raw` and in the
/// result.
fn unescape_plain(raw: &str) -> (String, Vec<(usize, usize)>) {
    let mut out = String::with_capacity(raw.len());
    let mut slashes = Vec::new();
    let mut chars = raw.char_indices().peekable();
    while let Some((_, c)) = chars.next() {
        let escaped = c == '\\' && chars.peek().is_some();
        let c = if escaped { chars.next().unwrap().1 } else { c };
        out.push(c);
        if c == '/' && !escaped {
            slashes.push((chars.peek().map_or(raw.len(), |&(i, _)| i), out.len()));
        }
    }
    (out, slashes)
}

/// URL pattern: `^https?://[^ ^`"<>\{|}]+$`.
fn is_url(word: &str) -> bool {
    let rest = word
        .strip_prefix("https://")
        .or_else(|| word.strip_prefix("http://"));
    rest.is_some_and(|rest| {
        !rest.is_empty()
            && !rest.chars().any(|c| {
                matches!(
                    c,
                    ' ' | '^' | '`' | '"' | '<' | '>' | '\\' | '{' | '|' | '}'
                )
            })
    })
}

/// A piece of a token, from `offset` up to the start of the next run (or the
/// end of the token), together with the on-disk info of the path component it
/// belongs to. `None` means that component does not exist.
type Run = (usize, Option<PathInfo>);

/// A path component of a word: from where `from` is to byte `end` of the
/// literal text, and what it is.
struct Segment {
    from: Cut,
    end: usize,
    info: Option<PathInfo>,
}

/// One reading of a word as a path.
struct Candidate {
    /// The word split after every cut.
    segments: Vec<Segment>,
    /// The whole path exists.
    final_found: bool,
    /// Some directory in the path exists.
    any_found: bool,
}

/// Look up the path that starts at `start`, and each directory leading to it.
/// Every existing directory is coloured by its own type, so
/// `/usr/bin/nonexistent` still has a coloured `/usr/bin/`.
fn evaluate_candidate(
    word: &LiteralWord,
    start: Cut,
    tilde: bool,
    budget: &mut usize,
    lookup: &mut dyn FnMut(&OsString) -> Option<PathInfo>,
) -> Candidate {
    let literal = word.literal.as_str();
    let path = &literal[start.literal..];
    let mut find = |text: &str| -> Option<PathInfo> {
        if *budget == 0 {
            return None;
        }
        let key = resolve_literal_path(text, tilde)?;
        *budget -= 1;
        lookup(&key)
    };

    if is_url(path) {
        // A file may be called `https://x`; otherwise it is a URL.
        let info = find(path).or(Some(PathInfo {
            kind: PathKind::Url,
            ls_style: None,
        }));
        return Candidate {
            segments: vec![Segment {
                from: start,
                end: literal.len(),
                info,
            }],
            final_found: true,
            any_found: true,
        };
    }

    let mut segments = Vec::new();
    let mut any_found = false;
    let mut from = start;
    // A `/` that ends the word is part of the whole path, not a cut.
    let cuts = word
        .cuts
        .iter()
        .filter(|cut| start.literal < cut.literal && cut.literal < literal.len());
    for &cut in cuts {
        let info = find(&literal[start.literal..cut.literal]);
        any_found |= info.is_some();
        segments.push(Segment {
            from,
            end: cut.literal,
            info,
        });
        from = cut;
    }
    let info = find(path);
    any_found |= info.is_some();
    segments.push(Segment {
        from,
        end: literal.len(),
        info,
    });
    Candidate {
        segments,
        final_found: info.is_some(),
        any_found,
    }
}

/// Add the runs of each segment to the tokens that make up the word.
fn place_segments(word: &LiteralWord, segments: &[Segment], out: &mut [Vec<Run>]) {
    let len = word.literal.len();
    for seg in segments {
        for part in &word.parts {
            let range = &part.literal;
            let inside = if range.is_empty() {
                // An unset variable: it belongs to the segment it is written in.
                (seg.from.literal..seg.end).contains(&range.start)
                    || range.start == seg.end && seg.end == len
            } else {
                seg.from.literal.max(range.start) < seg.end.min(range.end)
            };
            if inside {
                // Only the token that holds the cut starts partway through.
                let offset = if range.start < seg.from.literal {
                    seg.from.raw
                } else {
                    0
                };
                out[part.idx].push((offset, seg.info));
            }
        }
    }
}

/// For every token, the runs of the path word it belongs to (empty if it is
/// not part of a path word).
fn compute_path_runs(
    tokens: &[AnnotatedToken],
    lookup: &mut dyn FnMut(&OsString) -> Option<PathInfo>,
) -> Vec<Vec<Run>> {
    let mut out: Vec<Vec<Run>> = vec![Vec::new(); tokens.len()];
    let excluded = non_path_regions(tokens);
    let mut budget = MAX_LOOKUPS_PER_REDRAW;
    let mut i = 0;
    while i < tokens.len() && budget > 0 {
        let starts_word = is_word_token(tokens, i)
            || variable_at(tokens, i).is_some()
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
            let mut candidates = Vec::new();
            // The whole word first: a file may be called `a=b`.
            if !word.literal.starts_with('-') {
                let start = Cut { literal: 0, raw: 0 };
                candidates.push(evaluate_candidate(
                    &word,
                    start,
                    word.tilde_allowed,
                    &mut budget,
                    lookup,
                ));
            }
            if first.kind.is_word()
                && let Some((offset, tilde)) = value_offset(&first.value)
            {
                let start = Cut {
                    literal: unescape_plain(&first.value[..offset]).0.len(),
                    raw: offset,
                };
                if start.literal < word.literal.len() {
                    candidates.push(evaluate_candidate(&word, start, tilde, &mut budget, lookup));
                }
            }
            let best = candidates
                .iter()
                .position(|c| c.final_found)
                .or_else(|| candidates.iter().position(|c| c.any_found));
            if let Some(best) = best {
                place_segments(&word, &candidates[best].segments, &mut out);
            }
        }
        i = end;
    }
    out
}

/// Style and starting byte offset for each run of each token that is part of a
/// path. A `None` style leaves the token's normal styling. Never blocks on the
/// filesystem for more than a few milliseconds.
pub(crate) fn path_styles(
    tokens: &[AnnotatedToken],
    palette: &Palette,
) -> Vec<Vec<(usize, Option<Style>)>> {
    let Ok(mut lookups) = LOOKUPS.lock() else {
        return Vec::new();
    };
    compute_path_runs(tokens, &mut |key| {
        lookups.request(key);
        None
    });
    lookups.flush();
    styles_from(
        compute_path_runs(tokens, &mut |key| lookups.cached(key)),
        palette,
    )
}

fn styles_from(runs: Vec<Vec<Run>>, palette: &Palette) -> Vec<Vec<(usize, Option<Style>)>> {
    runs.into_iter()
        .map(|runs| {
            if runs.iter().all(|(_, info)| info.is_none()) {
                return Vec::new();
            }
            runs.into_iter()
                .map(|(offset, info)| (offset, info.map(|info| path_style(&info, palette))))
                .collect()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusty_fork::rusty_fork_test;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;

    // ── Path highlighting ─────────────────────────────────────────────────

    /// Build tokens for `input` and compute the path runs.
    fn path_runs_for(input: &str) -> (Vec<AnnotatedToken>, Vec<Vec<Run>>) {
        let mut parser = crate::dparser::DParser::from(input);
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();
        let runs = compute_path_runs(&tokens, &mut |key| stat_key(key));
        (tokens, runs)
    }

    /// The info of the last path component of each token.
    fn path_infos_for(input: &str) -> (Vec<AnnotatedToken>, Vec<Option<PathInfo>>) {
        let (tokens, runs) = path_runs_for(input);
        let infos = runs
            .iter()
            .map(|runs| runs.last().and_then(|run| run.1))
            .collect();
        (tokens, infos)
    }

    /// Whether any part of the token was recognised as an existing path.
    fn any_path_found(input: &str) -> Vec<bool> {
        let (_, runs) = path_runs_for(input);
        runs.iter()
            .map(|runs| runs.iter().any(|run| run.1.is_some()))
            .collect()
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
            std::os::unix::fs::symlink(dir.join("sub"), dir.join("dir_link")).unwrap();
            Self(dir)
        }
        fn p(&self, rel: &str) -> String {
            self.0.join(rel).to_string_lossy().into_owned()
        }
        fn with_mode(&self, rel: &str, mode: u32) {
            std::fs::set_permissions(self.p(rel), std::fs::Permissions::from_mode(mode)).unwrap();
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
    fn test_stat_path_info_special_kinds() {
        let t = TempTree::new("special");
        let kind = |rel: &str| stat_key(OsStr::new(&t.p(rel))).map(|i| i.kind);
        t.with_mode("file.txt", 0o755);
        assert_eq!(kind("file.txt"), Some(PathKind::Executable));
        t.with_mode("file.txt", 0o4755);
        assert_eq!(kind("file.txt"), Some(PathKind::Setuid));
        t.with_mode("file.txt", 0o2755);
        assert_eq!(kind("file.txt"), Some(PathKind::Setgid));
        t.with_mode("sub", 0o1777);
        assert_eq!(kind("sub"), Some(PathKind::StickyDirectory));
        nix::unistd::mkfifo(
            Path::new(&t.p("pipe")),
            nix::sys::stat::Mode::from_bits_truncate(0o600),
        )
        .unwrap();
        assert_eq!(kind("pipe"), Some(PathKind::Fifo));
        let _socket = std::os::unix::net::UnixListener::bind(t.p("sock")).unwrap();
        assert_eq!(kind("sock"), Some(PathKind::Socket));
        assert_eq!(
            stat_key(OsStr::new("/dev/null")).map(|i| i.kind),
            Some(PathKind::CharDevice)
        );
    }

    #[test]
    fn test_symlink_to_directory_with_trailing_slash_is_a_link() {
        let t = TempTree::new("dirlink");
        let kind = |p: String| stat_key(OsStr::new(&p)).map(|i| i.kind);
        assert_eq!(kind(t.p("dir_link")), Some(PathKind::Symlink));
        assert_eq!(
            kind(format!("{}/", t.p("dir_link"))),
            Some(PathKind::Symlink)
        );
        assert_eq!(kind(format!("{}/", t.p("sub"))), Some(PathKind::Directory));
    }

    #[test]
    fn test_path_style_precedence() {
        let palette = Palette::dark();
        let ls = Style::default().fg(Color::Magenta);
        let underlined = |style: Style| style.add_modifier(Modifier::UNDERLINED);
        let info = |kind, ls_style| PathInfo { kind, ls_style };

        // An LS_COLORS style is used, underlined by default.
        assert_eq!(
            path_style(&info(PathKind::Directory, Some(ls)), &palette),
            underlined(ls)
        );
        // Without one, the default face for the file type is used.
        assert_eq!(
            path_style(&info(PathKind::File, None), &palette),
            Style::default().add_modifier(Modifier::UNDERLINED)
        );
        assert_eq!(
            path_style(&info(PathKind::BrokenSymlink, None), &palette),
            underlined(
                Style::default()
                    .fg(Color::Indexed(16))
                    .bg(Color::Indexed(224))
            )
        );
        assert_eq!(
            path_style(&info(PathKind::Directory, None), &palette),
            underlined(Style::default().fg(Color::Indexed(33)))
        );
        // An explicit palette override wins, with no added underline.
        let mut custom = Palette::dark();
        let over = Style::default().fg(Color::Yellow);
        custom.set(PaletteStyleKind::PathDirectory, over);
        assert_eq!(
            path_style(&info(PathKind::Directory, Some(ls)), &custom),
            over
        );
        // Sticky directories have their own slot.
        assert_eq!(
            path_style(&info(PathKind::StickyDirectory, Some(ls)), &custom),
            underlined(ls)
        );
        // ...until it is cleared again.
        assert!(custom.clear_path_override(PaletteStyleKind::PathDirectory));
        assert_eq!(
            path_style(&info(PathKind::Directory, Some(ls)), &custom),
            underlined(ls)
        );
        assert!(!custom.clear_path_override(PaletteStyleKind::Comment));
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
    fn test_existing_directories_are_coloured_even_if_the_file_is_missing() {
        let t = TempTree::new("prefix");
        let input = format!("ls {}/nope", t.p("sub"));
        let (_, runs) = path_runs_for(&input);
        let runs = runs.iter().find(|r| r.len() > 1).expect("split word");
        let kinds: Vec<_> = runs.iter().map(|r| r.1.map(|i| i.kind)).collect();
        // `/`, then each directory down to `sub/`, then the missing file.
        let [.., dir, missing] = kinds.as_slice() else {
            panic!("{kinds:?}")
        };
        assert_eq!(*dir, Some(PathKind::Directory));
        assert_eq!(*missing, None);
        assert_eq!(kinds[0], Some(PathKind::Directory));
        // Offsets are increasing and start at the beginning of the word.
        assert_eq!(runs[0].0, 0);
        assert!(runs.windows(2).all(|w| w[0].0 < w[1].0));
        // The last run starts right after the final slash.
        assert_eq!(
            runs.last().unwrap().0,
            input.len() - "ls ".len() - "nope".len()
        );
    }

    #[test]
    fn test_each_directory_of_a_path_has_its_own_type() {
        let t = TempTree::new("types");
        t.with_mode("sub", 0o1777);
        let file = t.p("sub/inner");
        std::fs::write(&file, "x").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (_, runs) = path_runs_for(&format!("ls {file}"));
        let runs = runs.iter().find(|r| r.len() > 1).unwrap();
        let [.., sticky, exec] = runs.as_slice() else {
            panic!()
        };
        assert_eq!(sticky.1.map(|i| i.kind), Some(PathKind::StickyDirectory));
        assert_eq!(exec.1.map(|i| i.kind), Some(PathKind::Executable));
    }

    /// Whether any token of `input` has a directory run followed by a missing last component.
    fn prefix_is_coloured(input: &str) -> bool {
        let (tokens, runs) = path_runs_for(input);
        let found = runs
            .iter()
            .flatten()
            .any(|run| run.1.is_some_and(|i| i.kind == PathKind::Directory));
        let nope = tokens.iter().rposition(|t| t.token.value.ends_with("nope"));
        if let Some(nope) = nope {
            assert_eq!(runs[nope].last().and_then(|r| r.1), None, "{input:?}");
        }
        found
    }

    /// Directories are only looked up at `/`s of the source text that are unquoted and unescaped.
    #[test]
    fn test_prefixes_only_at_unquoted_slashes() {
        let t = TempTree::new("prefix_quoted");
        let dir = t.0.to_string_lossy().into_owned();
        for input in [
            format!("ls {}/nope", t.p("my dir").replace(' ', "\\ ")),
            format!("ls {dir}/\"my dir\"/nope"),
            format!("ls \"{dir}\"/nope"),
            format!("ls {dir}/'my dir'/nope"),
        ] {
            assert!(prefix_is_coloured(&input), "{input:?}");
        }
        for input in [
            format!("ls \"{}/nope\"", t.p("my dir")),
            format!("ls '{}/nope'", t.p("my dir")),
        ] {
            assert!(!prefix_is_coloured(&input), "{input:?}");
        }

        // Earlier unescaped slashes in the absolute path still colour their
        // own prefixes (for example `/tmp/`). The escaped slash after `dir`
        // must not create another cut that colours `dir/` independently.
        let path = format!("{dir}\\/nope");
        let input = format!("ls {path}");
        let (tokens, runs) = path_runs_for(&input);
        let path_token = tokens
            .iter()
            .position(|token| token.token.value == path)
            .expect("path token");
        let after_escaped_slash = dir.len() + 2;
        assert!(
            !runs[path_token]
                .iter()
                .any(|(offset, _)| *offset == after_escaped_slash),
            "escaped slash created a path cut: {input:?}; runs: {:?}",
            runs[path_token]
        );
    }

    #[test]
    fn test_urls() {
        assert!(is_url("https://example.com/a?b=c"));
        assert!(is_url("http://x"));
        for not in [
            "https://",
            "ftp://x",
            "https://a b",
            "https://a{b}",
            "https:/x",
        ] {
            assert!(!is_url(not), "{not}");
        }
        let (_, infos) = path_infos_for("curl https://example.com/path");
        assert!(
            infos
                .iter()
                .any(|i| i.map(|i| i.kind) == Some(PathKind::Url)),
            "{infos:?}"
        );
        // URLs are not split into directories.
        let (_, runs) = path_runs_for("curl https://example.com/path");
        assert!(runs.iter().all(|r| r.len() <= 1));
        assert_eq!(
            path_style(
                &PathInfo {
                    kind: PathKind::Url,
                    ls_style: None
                },
                &Palette::dark()
            ),
            path_style(
                &PathInfo {
                    kind: PathKind::Url,
                    ls_style: None
                },
                &Palette::dark()
            )
        );
    }

    #[test]
    fn test_quoted_paths_with_spaces() {
        let t = TempTree::new("quoted");
        let file = t.p("my dir/a b.txt");
        for q in ['"', '\''] {
            let input = format!("cat {q}{file}{q}");
            let (tokens, runs) = path_runs_for(&input);
            let open = tokens
                .iter()
                .position(|t| matches!(t.token.kind, TokenKind::Quote | TokenKind::SingleQuote))
                .unwrap();
            let close = match tokens[open].annotations.opening {
                Some(OpeningState::Matched(c)) => c,
                ref o => panic!("quote not matched: {o:?}"),
            };
            // The quote delimiters themselves carry nothing.
            assert!(runs[open].is_empty() && runs[close].is_empty());
            assert!(close > open + 1);
            let kinds: Vec<_> = runs[open + 1..close]
                .iter()
                .flatten()
                .map(|run| run.1.map(|i| i.kind))
                .collect();
            // Slashes inside quotes are not cuts: one run for the whole path.
            assert_eq!(kinds, [Some(PathKind::File)], "{input}");
        }
        // Unterminated quote is left alone.
        let input = format!("cat \"{file}");
        assert!(any_path_found(&input).iter().all(|found| !found));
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
            format!("ls {dir}/${{X:-y}}"),      // complex expansion
            format!("ls {dir}/$1"),             // positional parameter
            format!("ls \"{dir}/${{X:-y}}\""),  // complex expansion in quotes
            format!("ls {dir}/`x`"),            // backtick
            format!("ls {dir}/$(x)"),           // command substitution
            format!("cat <<EOF\n{dir}\nEOF\n"), // heredoc body
            format!("echo '{dir}\n'"),          // newline in quotes
        ] {
            let (tokens, _) = path_runs_for(&input);
            for (tok, found) in tokens.iter().zip(any_path_found(&input)) {
                if found {
                    panic!("{input:?}: unexpectedly highlighted {:?}", tok.token.value);
                }
            }
        }
        // Command words keep their command styling.
        let input = format!("{dir}/sub");
        let (tokens, _) = path_runs_for(&input);
        assert!(tokens[0].annotations.command_word.is_some());
        assert!(!any_path_found(&input)[0]);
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
    fn test_unescape_plain_reports_unescaped_slashes() {
        // `a\ b/c\/d/`: the escaped slash is not reported.
        let (text, slashes) = unescape_plain("a\\ b/c\\/d/");
        assert_eq!(text, "a b/c/d/");
        assert_eq!(slashes, vec![(5, 4), (10, 8)]);
        // Multibyte characters.
        assert_eq!(unescape_plain("é/x").1, vec![(3, 3)]);
        assert_eq!(unescape_plain("a\\").0, "a\\");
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
                any_path_found(&input).iter().all(|found| !found),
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
    fn test_missing_path_component_keeps_original_style() {
        let t = TempTree::new("missing_component_style");
        let input = format!("ls {}/nope", t.p("sub"));
        let mut parser = crate::dparser::DParser::from(input.as_str());
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();
        let mut fb = crate::app::formatted_buffer::FormattedBuffer::from(&input, 0, None);
        let word = t.p("sub") + "/nope";
        let original_style = fb
            .parts
            .iter()
            .find(|part| part.token.token.value == word)
            .expect("path word")
            .normal_span()
            .style;

        let runs = compute_path_runs(&tokens, &mut |key| stat_key(key));
        fb.apply_path_styles(styles_from(runs, &Palette::dark()));

        let missing = fb
            .parts
            .iter()
            .find(|part| part.token.token.value == "nope")
            .expect("missing final component");
        assert_eq!(missing.normal_span().style, original_style);
        let directory = fb
            .parts
            .iter()
            .find(|part| part.token.token.value.ends_with("sub/"))
            .expect("existing directory prefix");
        assert_ne!(directory.normal_span().style, original_style);
    }

    #[test]
    fn test_highlight_paths_restyles_only_paths() {
        let t = TempTree::new("restyle");
        let (file, link) = (t.p("file.txt"), t.p("good_link"));
        let input = format!("cat {file} {link}");
        let mut parser = crate::dparser::DParser::from(input.as_str());
        parser.walk_to_end();
        let tokens = parser.tokens().to_vec();
        let mut palette = Palette::dark();
        let over = Style::default().fg(Color::Magenta);
        palette.set(PaletteStyleKind::PathSymlink, over);
        let mut fb = crate::app::formatted_buffer::FormattedBuffer::from(&input, 0, None);
        let runs = compute_path_runs(&tokens, &mut |key| stat_key(key));
        fb.apply_path_styles(styles_from(runs, &palette));
        let style_of = |value: &str| {
            let part = fb.parts.iter().find(|p| p.token.token.value == value);
            part.unwrap_or_else(|| panic!("no part {value:?}"))
                .normal_span()
                .style
        };
        // The file has no LS_COLORS style, so it gets a default underline.
        assert_eq!(
            style_of("file.txt"),
            Style::default().add_modifier(Modifier::UNDERLINED)
        );
        assert_eq!(style_of("good_link"), over);
        // The words that are not paths keep their styling.
        assert_eq!(style_of("cat"), fb.parts[0].normal_span().style);
        // The text is unchanged by the splitting.
        let text: String = fb
            .parts
            .iter()
            .map(|p| p.token.token.value.as_str())
            .collect();
        assert_eq!(text, input);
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
            let found = any_path_found(&input).iter().any(|found| *found);
            assert!(found, "{input:?}");
        }
        for input in [format!("ls $(x){f}"), format!("ls `x`{f}")] {
            let none = any_path_found(&input).iter().all(|found| !found);
            assert!(none, "{input:?}");
        }
        std::env::set_current_dir(&t.0).unwrap();
        for word in ["select", "function", "in"] {
            assert!(
                info_for_value(&format!("ls {word}"), word).is_some(),
                "{word}"
            );
        }
        // Relative paths colour their directories too.
        let found = any_path_found("ls sub/nope ./file.txt");
        assert_eq!(found.iter().filter(|found| **found).count(), 2);
    }
    }

    /// The kinds of the runs of every token that is part of a path.
    fn shapes(input: &str) -> Vec<(String, Vec<Option<PathKind>>)> {
        let (tokens, runs) = path_runs_for(input);
        tokens
            .iter()
            .zip(runs)
            .filter(|(_, runs)| !runs.is_empty())
            .map(|(tok, runs)| {
                let kinds = runs.iter().map(|run| run.1.map(|i| i.kind)).collect();
                (tok.token.value.clone(), kinds)
            })
            .collect()
    }

    // Sets shell variables, so it runs in its own process.
    rusty_fork_test! {
    #[test]
    fn test_variable_expansion() {
        use PathKind::{Directory as D, File as F};
        let t = TempTree::new("vars");
        std::fs::create_dir_all(t.0.join("x")).unwrap();
        std::fs::write(t.0.join("x/y"), "x").unwrap();
        let backend = shell::backend();
        let home = t.0.to_string_lossy().into_owned();
        let x = format!("{}/", t.0.display());
        for (name, value) in [
            ("HOME", home.as_str()),
            ("BASE", home.as_str()),
            ("X", x.as_str()),
            ("SUBN", "sub"),
            ("SP", "my dir"),
            ("GLOB", "*.txt"),
            ("EMPTY", ""),
        ] {
            backend.export_env_var(name, value).unwrap();
        }
        let tok = |value: &str, kinds: &[PathKind]| {
            (value.to_string(), kinds.iter().map(|k| Some(*k)).collect::<Vec<_>>())
        };

        // `$HOME` contains `/`, but only the slash typed after it is a cut.
        assert_eq!(
            shapes("ls $HOME/x"),
            [tok("$", &[D]), tok("HOME", &[D]), tok("/x", &[D, D])]
        );
        assert_eq!(
            shapes("ls $BASE/file.txt"),
            [tok("$", &[D]), tok("BASE", &[D]), tok("/file.txt", &[D, F])]
        );
        // Braces delimit the variable name; the following `x` is literal text.
        assert_eq!(
            shapes("ls ${X}x/y"),
            [tok("${", &[D]), tok("X", &[D]), tok("}", &[D]), tok("x/y", &[D, F])]
        );
        assert_eq!(
            shapes("ls ${BASE}/sub/"),
            [tok("${", &[D]), tok("BASE", &[D]), tok("}", &[D]), tok("/sub/", &[D, D])]
        );
        // Variables in the middle, and quoted with a `/` and a space in them.
        assert_eq!(
            shapes("ls $BASE/$SUBN/"),
            [
                tok("$", &[D]), tok("BASE", &[D]), tok("/", &[D]),
                tok("$", &[D]), tok("SUBN", &[D]), tok("/", &[D]),
            ]
        );
        assert_eq!(
            shapes("ls \"$BASE/$SP\"/a\\ b.txt"),
            [
                tok("$", &[D]), tok("BASE", &[D]), tok("/", &[D]),
                tok("$", &[D]), tok("SP", &[D]), tok("/a\\ b.txt", &[D, F]),
            ]
        );

        // An unset or empty variable expands to nothing, as in the shell.
        assert_eq!(
            shapes("ls $UNSET/usr"),
            [tok("$", &[D]), tok("UNSET", &[D]), tok("/usr", &[D, D])]
        );
        assert_eq!(
            shapes("ls /usr/$UNSET"),
            [tok("/usr/", &[D, D]), tok("$", &[D]), tok("UNSET", &[D])]
        );
        assert_eq!(
            shapes("ls /usr/$EMPTY/"),
            [tok("/usr/", &[D, D]), tok("$", &[D]), tok("EMPTY", &[D]), tok("/", &[D])]
        );
        assert_eq!(shapes("ls $UNSET"), []);

        // Not plain, or the shell would split or glob the value: not looked up.
        for input in [
            "ls $BASE/$SP",         // unquoted value with a space
            "ls $BASE/$GLOB",       // unquoted value with a glob
            "ls \"$BASE/$GLOB\"",   // a glob in quotes is literal, but not a file
            "ls $1/sub",            // positional parameter
            "ls ${BASE:-x}/sub",    // complex expansion
            "ls '$BASE/sub'",       // single quotes do not expand
            "$BASE/sub",            // command position
        ] {
            assert_eq!(shapes(input), [], "{input:?}");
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
        // Cursor on the `s` of `sub`, the last component.
        let cursor = input.len() - 3;
        let palette = Palette::dark();
        let mut fb = crate::app::formatted_buffer::FormattedBuffer::from(&input, cursor, None);
        let runs = compute_path_runs(&tokens, &mut |key| stat_key(key));
        fb.apply_path_styles(styles_from(runs, &palette));
        let name_idx = fb
            .parts
            .iter()
            .position(|p| p.token.token.value == "--opt=")
            .expect("name is split from the value");
        let name = &fb.parts[name_idx];
        let value = &fb.parts[name_idx + 1];
        assert!(value.token.token.value.starts_with('/'));
        assert_eq!(value.token.token.position.byte, "ls --opt=".len());
        assert_eq!(name.cursor_grapheme_idx, None);
        // The directories of the value follow, ending with `sub` under the cursor.
        let last = fb.parts.last().unwrap();
        assert_eq!(last.token.token.value, "sub");
        assert_eq!(last.token.token.position.byte, cursor);
        assert_eq!(last.cursor_grapheme_idx, Some(0));
        let text: String = fb
            .parts
            .iter()
            .map(|p| p.token.token.value.as_str())
            .collect();
        assert_eq!(text, input);
    }
}

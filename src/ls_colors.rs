//! `$LS_COLORS` handling shared by buffer path highlighting and completions.

use crate::shell;
use ratatui::style::Style;
use std::path::Path;
use std::sync::LazyLock;

pub(crate) struct LsStyles {
    colors: lscolors::LsColors,
    /// `ln=target`, which lscolors does not support itself.
    link_as_target: bool,
    /// `or=00`: broken links were explicitly given no style.
    plain_orphans: bool,
}

/// Read once from the shell. Falls back to the GNU defaults when unset.
pub(crate) static LS_STYLES: LazyLock<LsStyles> =
    LazyLock::new(|| LsStyles::parse(shell::backend().env_var("LS_COLORS")));

impl LsStyles {
    pub(crate) fn parse(value: Option<String>) -> Self {
        let raw = value.unwrap_or_default();
        let last = |key: &str| {
            raw.split(':')
                .filter_map(|e| e.strip_prefix(key))
                .next_back()
        };
        Self {
            colors: lscolors::LsColors::from_string(&raw),
            link_as_target: last("ln=") == Some("target"),
            plain_orphans: matches!(last("or="), Some("" | "0" | "00")),
        }
    }

    /// Style for an existing path. `None` means `LS_COLORS` does not say.
    /// This can block on an unresponsive mount.
    pub(crate) fn style(&self, path: &Path, link_meta: &std::fs::Metadata) -> Option<Style> {
        let is_link = link_meta.file_type().is_symlink();
        if is_link && std::fs::metadata(path).is_err() {
            if self.plain_orphans {
                return Some(Style::default());
            }
            // lscolors would render it like a working link.
            if !self
                .colors
                .has_explicit_style_for(lscolors::Indicator::OrphanedSymbolicLink)
            {
                return None;
            }
        } else if is_link && self.link_as_target {
            let target = std::fs::canonicalize(path).ok()?;
            let target_meta = std::fs::metadata(&target).ok()?;
            return self.lookup(&target, Some(&target_meta));
        }
        self.lookup(path, Some(link_meta))
    }

    /// Like [`Self::style`], for completion entries, which may not exist and
    /// have no separate fallback for broken links.
    pub(crate) fn completion_style(&self, path: &Path) -> Option<Style> {
        match std::fs::symlink_metadata(path) {
            Ok(meta) => self
                .style(path, &meta)
                .or_else(|| self.lookup(path, Some(&meta))),
            Err(_) => self
                .colors
                .style_for_path(path)
                .map(flycontent::utils::lscolors_style_to_ratatui),
        }
    }

    fn lookup(&self, path: &Path, meta: Option<&std::fs::Metadata>) -> Option<Style> {
        self.colors
            .style_for_path_with_metadata(path, meta)
            .map(flycontent::utils::lscolors_style_to_ratatui)
    }
}

//! Isolated Bash + `evp` session runner and failure artifact capture.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::atomic::{AtomicU64, Ordering};

use anyhow::{Context, Result, bail};

use crate::recording::{ChildExitStatus, Recording, RunStats, ScreenFrame};

/// Environment variables cleared from the child `evp` process so host
/// terminal multiplexers or color preferences never pollute E2E tests.
const CLEARED_ENV_VARS: &[&str] = &[
    "ZELLIJ",
    "ZELLIJ_SESSION_NAME",
    "TMUX",
    "STY",
    "BYOBU_PREFIX",
    "BYOBU_CONFIG_DIR",
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "VSCODE_NONCE",
    "NO_COLOR",
    "COLUMNS",
    "LINES",
];

static TEMP_DIR_COUNTER: AtomicU64 = AtomicU64::new(0);

/// Shared configuration for an E2E test run.
#[derive(Debug, Clone)]
pub struct E2eConfig {
    pub bash: PathBuf,
    pub flyline: PathBuf,
    pub evp: PathBuf,
    pub bash_version: (u32, u32),
    pub save_failures: Option<PathBuf>,
}

/// Lightweight RAII temp directory without adding extra crates.
#[derive(Debug)]
pub struct TempDir {
    path: PathBuf,
}

impl TempDir {
    pub fn new(prefix: &str) -> Result<Self> {
        let pid = std::process::id();
        let seq = TEMP_DIR_COUNTER.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("{prefix}-{pid}-{seq}"));
        fs::create_dir_all(&dir).with_context(|| format!("creating temp dir {}", dir.display()))?;
        Ok(Self { path: dir })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

/// POSIX single-quote a string for embedding inside a Bash script or
/// `shell_words`-parsed `Set Shell` directive.
pub fn shell_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('\'');
    for ch in s.chars() {
        if ch == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(ch);
        }
    }
    out.push('\'');
    out
}

/// Double-quote a string for an `evp` `.tape` directive.
pub fn tape_quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

/// Builder for a single isolated Bash + `flyline` session driven by `evp`.
#[derive(Debug, Clone)]
pub struct SessionBuilder {
    name: String,
    cols: u16,
    rows: u16,
    framerate: u32,
    typing_speed: String,
    wait_timeout: String,
    term: String,
    strict: bool,
    env: Vec<(String, String)>,
    rc_lines: Vec<String>,
    extra_files: Vec<(String, String)>,
    tape_lines: Vec<String>,
}

impl SessionBuilder {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            cols: 80,
            rows: 24,
            framerate: 20,
            typing_speed: "0ms".to_string(),
            wait_timeout: "5s".to_string(),
            term: "xterm-256color".to_string(),
            strict: true,
            env: Vec::new(),
            rc_lines: Vec::new(),
            extra_files: Vec::new(),
            tape_lines: Vec::new(),
        }
    }

    pub fn size(mut self, cols: u16, rows: u16) -> Self {
        self.cols = cols;
        self.rows = rows;
        self
    }

    pub fn term(mut self, term: impl Into<String>) -> Self {
        self.term = term.into();
        self
    }

    pub fn env(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((key.into(), value.into()));
        self
    }

    pub fn rc_line(mut self, line: impl Into<String>) -> Self {
        self.rc_lines.push(line.into());
        self
    }

    /// Populate `.bashrc` with a deterministic minimal Flyline configuration.
    pub fn with_default_flyline_rc(self, cfg: &E2eConfig) -> Self {
        let lib = shell_quote(&cfg.flyline.to_string_lossy());
        self.rc_line("PS1='$ '")
            .rc_line("HISTFILE=/dev/null")
            .rc_line(format!("enable -f {lib} flyline || exit 1"))
            .rc_line("flyline --set-delayed-startup-ms 0")
            .rc_line("flyline --show-animations false")
            .rc_line("flyline editor --show-inline-history false")
    }

    pub fn extra_file(mut self, rel_path: impl Into<String>, content: impl Into<String>) -> Self {
        self.extra_files.push((rel_path.into(), content.into()));
        self
    }

    pub fn tape(mut self, line: impl Into<String>) -> Self {
        self.tape_lines.push(line.into());
        self
    }

    /// Execute the configured session with `evp` and collect all outputs.
    pub fn run(self, cfg: &E2eConfig) -> Result<SessionRun> {
        let temp_dir = TempDir::new(&format!("flyline-e2e-{}", self.name))?;
        let root = temp_dir.path();

        for sub in ["data", "cache", "config", "state"] {
            fs::create_dir_all(root.join(sub))?;
        }

        let root_str = root.to_string_lossy();
        let lib_q = shell_quote(&cfg.flyline.to_string_lossy());

        for (rel, content) in &self.extra_files {
            let expanded = content.replace("{TMP}", &root_str).replace("{LIB}", &lib_q);
            let dst = root.join(rel);
            if let Some(parent) = dst.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(&dst, expanded).with_context(|| format!("writing {}", dst.display()))?;
        }

        let rc_path = root.join("bashrc");
        let rc_body = self
            .rc_lines
            .iter()
            .map(|l| l.replace("{TMP}", &root_str).replace("{LIB}", &lib_q))
            .collect::<Vec<_>>()
            .join("\n")
            + "\n";
        fs::write(&rc_path, &rc_body).with_context(|| format!("writing {}", rc_path.display()))?;

        let shell_cmd = format!(
            "{} --noprofile --rcfile {} -i",
            shell_quote(&cfg.bash.to_string_lossy()),
            shell_quote(&rc_path.to_string_lossy()),
        );

        let mut tape = String::new();
        tape.push_str(&format!("Set Shell {}\n", tape_quote(&shell_cmd)));
        tape.push_str(&format!("Set Cols {}\n", self.cols));
        tape.push_str(&format!("Set Rows {}\n", self.rows));
        tape.push_str(&format!("Set Framerate {}\n", self.framerate));
        tape.push_str(&format!("Set TypingSpeed {}\n", self.typing_speed));
        tape.push_str(&format!("Set WaitTimeout {}\n", self.wait_timeout));
        tape.push_str(&format!("Env TERM {}\n", tape_quote(&self.term)));
        tape.push_str(&format!(
            "Env XDG_DATA_HOME {}\n",
            tape_quote(&root.join("data").to_string_lossy())
        ));
        tape.push_str(&format!(
            "Env XDG_CACHE_HOME {}\n",
            tape_quote(&root.join("cache").to_string_lossy())
        ));
        tape.push_str(&format!(
            "Env XDG_CONFIG_HOME {}\n",
            tape_quote(&root.join("config").to_string_lossy())
        ));
        tape.push_str(&format!(
            "Env XDG_STATE_HOME {}\n",
            tape_quote(&root.join("state").to_string_lossy())
        ));
        for (k, v) in &self.env {
            let expanded = v.replace("{TMP}", &root_str).replace("{LIB}", &lib_q);
            tape.push_str(&format!("Env {} {}\n", k, tape_quote(&expanded)));
        }
        tape.push('\n');
        for line in &self.tape_lines {
            let expanded = line.replace("{TMP}", &root_str).replace("{LIB}", &lib_q);
            tape.push_str(&expanded);
            tape.push('\n');
        }

        let tape_path = root.join("session.tape");
        let json_path = root.join("recording.json");
        let raw_path = root.join("pty.raw");
        let stats_path = root.join("run.stats");
        fs::write(&tape_path, &tape).with_context(|| format!("writing {}", tape_path.display()))?;

        let mut cmd = Command::new(&cfg.evp);
        cmd.current_dir(root);
        for var in CLEARED_ENV_VARS {
            cmd.env_remove(var);
        }
        cmd.arg(&tape_path)
            .arg("--output")
            .arg(&json_path)
            .arg("--output")
            .arg(&raw_path)
            .arg("--output")
            .arg(&stats_path);
        if self.strict {
            cmd.arg("--strict");
        }

        let output = cmd
            .output()
            .with_context(|| format!("failed to run evp ({})", cfg.evp.display()))?;
        let evp_stderr = String::from_utf8_lossy(&output.stderr).into_owned();

        let recording = if json_path.is_file() {
            let bytes =
                fs::read(&json_path).with_context(|| format!("reading {}", json_path.display()))?;
            Some(Recording::from_json_bytes(&bytes)?)
        } else {
            None
        };

        let frames = match &recording {
            Some(rec) => rec.reconstruct_all()?,
            None => Vec::new(),
        };

        let raw_bytes = if raw_path.is_file() {
            fs::read(&raw_path).with_context(|| format!("reading {}", raw_path.display()))?
        } else {
            Vec::new()
        };

        let stats = if stats_path.is_file() {
            let bytes = fs::read(&stats_path)
                .with_context(|| format!("reading {}", stats_path.display()))?;
            serde_json::from_slice::<RunStats>(&bytes).ok()
        } else {
            None
        };

        Ok(SessionRun {
            _temp_dir: temp_dir,
            tape_path,
            json_path,
            raw_path,
            stats_path,
            evp_status: output.status,
            evp_stderr,
            recording,
            frames,
            raw_bytes,
            stats,
        })
    }
}

/// Completed `evp` session with parsed frames, raw PTY stream, and stats.
#[derive(Debug)]
#[allow(dead_code)]
pub struct SessionRun {
    _temp_dir: TempDir,
    tape_path: PathBuf,
    json_path: PathBuf,
    raw_path: PathBuf,
    stats_path: PathBuf,
    pub evp_status: ExitStatus,
    pub evp_stderr: String,
    pub recording: Option<Recording>,
    pub frames: Vec<ScreenFrame>,
    pub raw_bytes: Vec<u8>,
    pub stats: Option<RunStats>,
}

impl SessionRun {
    /// Assert that `evp` exited cleanly (status 0) and produced a recording.
    pub fn assert_evp_ok(&self) -> Result<()> {
        if !self.evp_status.success() {
            bail!(
                "evp exited with {}\n--- evp stderr ---\n{}\n--- last screen ---\n{}",
                self.evp_status,
                self.evp_stderr.trim(),
                self.screen_dump()
            );
        }
        if self.recording.is_none() || self.frames.is_empty() {
            bail!(
                "evp produced no recording frames\n--- evp stderr ---\n{}",
                self.evp_stderr.trim()
            );
        }
        Ok(())
    }

    /// Assert `evp` succeeded, zero `Wait` timeouts occurred, and the child
    /// Bash process exited normally with code 0.
    pub fn assert_clean_exit(&self) -> Result<()> {
        self.assert_evp_ok()?;
        let rec = self.recording.as_ref().expect("checked by assert_evp_ok");
        if rec.wait_timeouts > 0 {
            bail!(
                "{} Wait directive(s) timed out\n--- last screen ---\n{}",
                rec.wait_timeouts,
                self.screen_dump()
            );
        }
        if rec.child_exit_status != Some(ChildExitStatus::Exited { code: 0 }) {
            bail!(
                "expected child exit code 0, got {:?}\n--- last screen ---\n{}",
                rec.child_exit_status,
                self.screen_dump()
            );
        }
        Ok(())
    }

    pub fn last_frame(&self) -> Result<&ScreenFrame> {
        self.frames
            .last()
            .context("session recorded zero terminal frames")
    }

    pub fn screen_dump(&self) -> String {
        match self.frames.last() {
            Some(f) => format!(
                "(cols={}, rows={}, cursor={:?}, exit={:?}, timeouts={})\n{}",
                f.cols,
                f.rows,
                f.cursor,
                self.recording.as_ref().and_then(|r| r.child_exit_status),
                self.recording.as_ref().map_or(0, |r| r.wait_timeouts),
                f.screen_text()
            ),
            None => "(no frames captured)".to_string(),
        }
    }

    /// Persist debugging artifacts (`.tape`, `.json`, `.raw`, `.stats`, stderr,
    /// and a rendered `.gif` replay) into `dest_dir/<test_name>/`.
    pub fn save_failure_artifacts(
        &self,
        evp: &Path,
        dest_dir: &Path,
        test_name: &str,
    ) -> Result<PathBuf> {
        let out_dir = dest_dir.join(test_name);
        fs::create_dir_all(&out_dir)
            .with_context(|| format!("creating failure dir {}", out_dir.display()))?;

        for (src, name) in [
            (&self.tape_path, "session.tape"),
            (&self.json_path, "recording.json"),
            (&self.raw_path, "pty.raw"),
            (&self.stats_path, "run.stats"),
        ] {
            if src.is_file() {
                let _ = fs::copy(src, out_dir.join(name));
            }
        }
        if !self.evp_stderr.is_empty() {
            let _ = fs::write(out_dir.join("evp.stderr.txt"), &self.evp_stderr);
        }

        if self.json_path.is_file() {
            let gif_path = out_dir.join(format!("{test_name}.gif"));
            let _ = Command::new(evp)
                .arg(&self.json_path)
                .arg("--output")
                .arg(&gif_path)
                .output();
        }

        Ok(out_dir)
    }
}

/// Per-test context that records the latest [`SessionRun`] so the runner can
/// save failure artifacts automatically when a test returns `Err`.
pub struct TestContext<'a> {
    pub cfg: &'a E2eConfig,
    pub last_session: Option<SessionRun>,
}

impl<'a> TestContext<'a> {
    pub fn new(cfg: &'a E2eConfig) -> Self {
        Self {
            cfg,
            last_session: None,
        }
    }

    pub fn run(&mut self, builder: SessionBuilder) -> Result<&SessionRun> {
        let session = builder.run(self.cfg)?;
        self.last_session = Some(session);
        Ok(self.last_session.as_ref().expect("just inserted"))
    }
}

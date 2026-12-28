//! `evp`-backed end-to-end test runner for `flyline`.

mod harness;
mod osc_trace;
mod recording;
mod tests;

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use anyhow::{Context, Result, bail};
use clap::Parser;

use crate::harness::{E2eConfig, TestContext};

#[derive(Parser, Debug)]
#[command(
    name = "flyline-e2e",
    about = "Run evp-backed end-to-end PTY tests against libflyline"
)]
struct Cli {
    /// Path to the Bash binary to test against
    #[arg(long)]
    bash: Option<PathBuf>,

    /// Path to the compiled libflyline shared library (.so / .dylib)
    #[arg(long)]
    flyline: Option<PathBuf>,

    /// Path to the `evp` binary
    #[arg(long)]
    evp: Option<PathBuf>,

    /// Directory where failing tests save `.tape`, `.json`, `.raw`, `.stats`, and `.gif` replays
    #[arg(long)]
    save_failures: Option<PathBuf>,

    /// List registered E2E test names and exit
    #[arg(long)]
    list: bool,

    /// Optional substring filters selecting which tests to run
    filters: Vec<String>,
}

fn detect_bash_version(bash: &Path) -> Result<(u32, u32)> {
    let out = Command::new(bash)
        .args([
            "-c",
            r#"printf "%s.%s" "${BASH_VERSINFO[0]}" "${BASH_VERSINFO[1]}""#,
        ])
        .output()
        .with_context(|| format!("failed to query Bash version from {}", bash.display()))?;
    if !out.status.success() {
        bail!(
            "bash version check failed for {} (status {})",
            bash.display(),
            out.status
        );
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let (maj, min) = text
        .trim()
        .split_once('.')
        .with_context(|| format!("unexpected BASH_VERSINFO output: `{text}`"))?;
    Ok((maj.parse()?, min.parse()?))
}

fn run_main() -> Result<ExitCode> {
    let cli = Cli::parse();
    let all = tests::all_tests();

    if cli.list {
        for tc in all {
            println!("{}", tc.name);
        }
        return Ok(ExitCode::SUCCESS);
    }

    let bash = cli
        .bash
        .context("--bash is required (or invoke via `cargo xtask e2e`)")?
        .canonicalize()
        .context("resolving --bash path")?;
    let flyline = cli
        .flyline
        .context("--flyline is required (or invoke via `cargo xtask e2e`)")?
        .canonicalize()
        .context("resolving --flyline path")?;
    let evp = cli
        .evp
        .context("--evp is required (or invoke via `cargo xtask e2e`)")?
        .canonicalize()
        .context("resolving --evp path")?;

    let bash_version = detect_bash_version(&bash)?;
    let cfg = E2eConfig {
        bash,
        flyline,
        evp,
        bash_version,
        save_failures: cli.save_failures,
    };

    let selected: Vec<_> = all
        .iter()
        .filter(|tc| {
            cli.filters.is_empty() || cli.filters.iter().any(|f| tc.name.contains(f.as_str()))
        })
        .collect();

    if selected.is_empty() {
        bail!("no E2E tests matched filters {:?}", cli.filters);
    }

    println!(
        "Running {} flyline E2E test(s) with Bash {}.{} ({})",
        selected.len(),
        cfg.bash_version.0,
        cfg.bash_version.1,
        cfg.bash.display()
    );

    let suite_start = Instant::now();
    let mut passed = 0usize;
    let mut skipped = 0usize;
    let mut failed = 0usize;

    for tc in selected {
        if let Some(min_ver) = tc.min_bash
            && cfg.bash_version < min_ver
        {
            println!(
                "SKIP  {} (requires Bash >= {}.{}, running {}.{})",
                tc.name, min_ver.0, min_ver.1, cfg.bash_version.0, cfg.bash_version.1
            );
            skipped += 1;
            continue;
        }

        let start = Instant::now();
        let mut ctx = TestContext::new(&cfg);
        match (tc.run)(&mut ctx) {
            Ok(()) => {
                println!("PASS  {} ({:.2}s)", tc.name, start.elapsed().as_secs_f64());
                passed += 1;
            }
            Err(err) => {
                println!("FAIL  {} ({:.2}s)", tc.name, start.elapsed().as_secs_f64());
                eprintln!("  {err:#}");
                if let (Some(dest), Some(session)) = (&cfg.save_failures, &ctx.last_session) {
                    match session.save_failure_artifacts(&cfg.evp, dest, tc.name) {
                        Ok(dir) => eprintln!("  saved failure artifacts to {}", dir.display()),
                        Err(save_err) => {
                            eprintln!("  warning: failed to save failure artifacts: {save_err:#}")
                        }
                    }
                }
                failed += 1;
            }
        }
    }

    println!(
        "\nE2E summary: {passed} passed, {failed} failed, {skipped} skipped in {:.2}s",
        suite_start.elapsed().as_secs_f64()
    );

    if failed > 0 {
        Ok(ExitCode::FAILURE)
    } else {
        Ok(ExitCode::SUCCESS)
    }
}

fn main() -> ExitCode {
    match run_main() {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

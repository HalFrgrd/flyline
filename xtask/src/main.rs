use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use serde::Deserialize;

#[derive(Parser, Debug)]
#[command(
    name = "cargo-xtask",
    bin_name = "cargo xtask",
    about = "Developer workflow tasks for flyline (format, check, e2e)"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand, Debug)]
enum Commands {
    /// Format the entire workspace with rustfmt
    #[command(alias = "fmt")]
    Format(FormatArgs),

    /// Run code quality checks (fmt --check, clippy, doc, and optionally unit tests)
    Check(CheckArgs),

    /// Build flyline and run the evp-backed E2E test suite
    E2e(E2eArgs),
}

#[derive(Args, Debug)]
struct FormatArgs {
    /// Check formatting without modifying files
    #[arg(long)]
    check: bool,
}

#[derive(Args, Debug)]
struct CheckArgs {
    /// Also run unit tests (`cargo test --lib`)
    #[arg(long)]
    test: bool,
}

#[derive(Args, Debug)]
struct E2eArgs {
    /// Path to the Bash binary to test against (defaults to a Bash >= 4.4 on PATH)
    #[arg(long)]
    bash: Option<PathBuf>,

    /// Path to the `evp` binary (defaults to $EVP_BIN, ../evp/target/{release,debug}/evp, or PATH)
    #[arg(long)]
    evp: Option<PathBuf>,

    /// Build libflyline and flyline-e2e in release mode
    #[arg(long)]
    release: bool,

    /// Cargo features to pass when building libflyline (e.g. `pre_bash_4_4`)
    #[arg(long)]
    features: Option<String>,

    /// Directory where failing tests save `.tape`, `.json`, `.raw`, and `.gif` replays
    #[arg(long)]
    save_failures: Option<PathBuf>,

    /// List available E2E tests without running them
    #[arg(long)]
    list: bool,

    /// Run the Docker Bash version matrix via `docker buildx bake` instead of local Bash.
    /// Pass a version slug like `5_3`, `4_4_18`, or `all`.
    #[arg(long, num_args = 0..=1, default_missing_value = "5_3")]
    docker: Option<String>,

    /// Optional substring filters selecting which E2E tests to run
    filters: Vec<String>,
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let root = workspace_root()?;
    match cli.command {
        Commands::Format(args) => run_format(&root, args),
        Commands::Check(args) => run_check(&root, args),
        Commands::E2e(args) => run_e2e(&root, args),
    }
}

fn workspace_root() -> Result<PathBuf> {
    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    manifest_dir
        .parent()
        .map(Path::to_path_buf)
        .context("xtask manifest must live inside workspace root")
}

fn cargo_bin() -> String {
    std::env::var("CARGO").unwrap_or_else(|_| "cargo".to_string())
}

fn run_status(cmd: &mut Command) -> Result<()> {
    eprintln!("==> {:?}", cmd);
    let status = cmd
        .status()
        .with_context(|| format!("failed to spawn {:?}", cmd.get_program()))?;
    if !status.success() {
        bail!("command exited with status {status}");
    }
    Ok(())
}

fn run_format(root: &Path, args: FormatArgs) -> Result<()> {
    let mut cmd = Command::new(cargo_bin());
    cmd.current_dir(root).args(["fmt", "--all"]);
    if args.check {
        cmd.args(["--", "--check"]);
    }
    run_status(&mut cmd)
}

fn run_check(root: &Path, args: CheckArgs) -> Result<()> {
    run_format(root, FormatArgs { check: true })?;

    let mut clippy = Command::new(cargo_bin());
    clippy.current_dir(root).args([
        "clippy",
        "--workspace",
        "--all-features",
        "--",
        "-D",
        "warnings",
    ]);
    run_status(&mut clippy)?;

    let mut doc = Command::new(cargo_bin());
    doc.current_dir(root).args([
        "doc",
        "--workspace",
        "--no-deps",
        "--document-private-items",
    ]);
    run_status(&mut doc)?;

    if args.test {
        let mut test = Command::new(cargo_bin());
        test.current_dir(root).args(["test", "--lib"]);
        run_status(&mut test)?;
    }

    Ok(())
}

#[derive(Deserialize)]
struct CargoMessage {
    reason: String,
    #[serde(default)]
    target: Option<CargoTarget>,
    #[serde(default)]
    filenames: Vec<String>,
    #[serde(default)]
    executable: Option<String>,
}

#[derive(Deserialize)]
struct CargoTarget {
    name: String,
    kind: Vec<String>,
}

fn build_and_find_artifact(
    root: &Path,
    extra_args: &[&str],
    want_target_name: &str,
    want_kind: &str,
) -> Result<PathBuf> {
    let mut cmd = Command::new(cargo_bin());
    cmd.current_dir(root)
        .args(["build", "--message-format=json-render-diagnostics"])
        .args(extra_args)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit());

    eprintln!("==> {:?}", cmd);
    let output = cmd
        .output()
        .with_context(|| format!("failed to run cargo build for {want_target_name}"))?;
    if !output.status.success() {
        bail!(
            "cargo build for `{want_target_name}` failed with {}",
            output.status
        );
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let mut found: Option<PathBuf> = None;
    for line in stdout.lines() {
        let Ok(msg) = serde_json::from_str::<CargoMessage>(line) else {
            continue;
        };
        if msg.reason != "compiler-artifact" {
            continue;
        }
        let Some(target) = msg.target else {
            continue;
        };
        if target.name != want_target_name || !target.kind.iter().any(|k| k == want_kind) {
            continue;
        }
        if want_kind == "bin" {
            if let Some(exe) = msg.executable {
                found = Some(PathBuf::from(exe));
            }
        } else {
            for f in msg.filenames {
                if f.ends_with(".dylib") || f.ends_with(".so") {
                    found = Some(PathBuf::from(f));
                    break;
                }
            }
        }
    }

    found.with_context(|| {
        format!("could not locate built {want_kind} artifact for `{want_target_name}`")
    })
}

fn find_evp_bin(root: &Path, override_path: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(p) = override_path {
        if p.is_file() {
            return Ok(p);
        }
        bail!("--evp path does not exist: {}", p.display());
    }
    if let Some(env_p) = std::env::var_os("EVP_BIN").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(env_p);
        if p.is_file() {
            return Ok(p);
        }
        bail!("EVP_BIN points to a missing file: {}", p.display());
    }

    // Prefer a sibling ../evp checkout if built locally (release first, then debug).
    if let Some(parent) = root.parent() {
        for rel in [
            "evp/target/release/evp",
            "evp/target/debug/evp",
            "evp/target/aarch64-apple-darwin/release/evp",
            "evp/target/x86_64-unknown-linux-musl/release/evp",
        ] {
            let candidate = parent.join(rel);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }

    if let Some(on_path) = find_on_path("evp") {
        return Ok(on_path);
    }

    bail!(
        "could not find `evp` binary. Pass `--evp /path/to/evp`, set `EVP_BIN`, \
         install `evp` on PATH, or build `../evp` (`cargo build --release`)."
    );
}

fn bash_version(path: &Path) -> Option<(u32, u32)> {
    let out = Command::new(path)
        .args([
            "-c",
            r#"printf "%s.%s" "${BASH_VERSINFO[0]}" "${BASH_VERSINFO[1]}""#,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8(out.stdout).ok()?;
    let (maj, min) = text.trim().split_once('.')?;
    Some((maj.parse().ok()?, min.parse().ok()?))
}

fn find_bash_bin(override_path: Option<PathBuf>) -> Result<PathBuf> {
    if let Some(p) = override_path {
        if p.is_file() {
            return Ok(p);
        }
        bail!("--bash path does not exist: {}", p.display());
    }

    let mut candidates = Vec::new();
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let p = dir.join("bash");
            if p.is_file() {
                candidates.push(p);
            }
        }
    }
    for fixed in [
        "/run/current-system/sw/bin/bash",
        "/opt/homebrew/bin/bash",
        "/usr/local/bin/bash",
        "/bin/bash",
    ] {
        let p = PathBuf::from(fixed);
        if p.is_file() && !candidates.contains(&p) {
            candidates.push(p);
        }
    }

    // Prefer Bash >= 4.4 (supports loadable builtins and unload hooks cleanly).
    for c in &candidates {
        if let Some(ver) = bash_version(c)
            && ver >= (4, 4)
        {
            return Ok(c.clone());
        }
    }

    candidates
        .into_iter()
        .next()
        .context("could not find any `bash` binary; pass `--bash /path/to/bash`")
}

fn check_evp_supports_e2e(evp_bin: &Path) -> Result<()> {
    let out = Command::new(evp_bin)
        .arg("--help")
        .output()
        .with_context(|| format!("failed to run `{}` --help", evp_bin.display()))?;
    let help = String::from_utf8_lossy(&out.stdout);
    if !help.contains("--strict") {
        let ver = Command::new(evp_bin)
            .arg("--version")
            .output()
            .ok()
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown version".to_string());
        bail!(
            "`{}` ({ver}) is too old for `flyline-e2e` (requires evp >= v0.22.0 with `--strict`, \
             `Resize`, `FocusIn`/`FocusOut`, and `.raw` support). Upgrade `evp`, pass `--evp`, \
             or build `../evp`.",
            evp_bin.display()
        );
    }
    Ok(())
}

fn find_on_path(bin: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(bin);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

fn run_e2e(root: &Path, args: E2eArgs) -> Result<()> {
    if let Some(version) = args.docker {
        let target = if version == "all" {
            "bash-integration-tests".to_string()
        } else {
            format!("bash-integration-test-{}", version.replace('.', "_"))
        };
        let mut cmd = Command::new("docker");
        cmd.current_dir(root)
            .args(["buildx", "bake", "-f", "docker-bake.hcl", &target]);
        return run_status(&mut cmd);
    }

    let mut e2e_build_args = vec!["-p", "flyline-e2e", "--bin", "flyline-e2e"];
    if args.release {
        e2e_build_args.push("--release");
    }
    let e2e_bin = build_and_find_artifact(root, &e2e_build_args, "flyline-e2e", "bin")?;

    let mut cmd = Command::new(&e2e_bin);
    cmd.current_dir(root);

    if args.list {
        cmd.arg("--list");
        return run_status(&mut cmd);
    }

    let mut lib_build_args = vec!["--lib"];
    if args.release {
        lib_build_args.push("--release");
    }
    let feat_owned;
    if let Some(ref f) = args.features {
        feat_owned = f.clone();
        lib_build_args.push("--features");
        lib_build_args.push(&feat_owned);
    }
    let flyline_lib = build_and_find_artifact(root, &lib_build_args, "flyline", "cdylib")?;

    let bash_bin = find_bash_bin(args.bash)?;
    let evp_bin = find_evp_bin(root, args.evp)?;
    check_evp_supports_e2e(&evp_bin)?;

    cmd.arg("--bash")
        .arg(&bash_bin)
        .arg("--flyline")
        .arg(&flyline_lib)
        .arg("--evp")
        .arg(&evp_bin);

    if let Some(dir) = args.save_failures {
        cmd.arg("--save-failures").arg(dir);
    }
    for f in args.filters {
        cmd.arg(f);
    }

    run_status(&mut cmd)
}

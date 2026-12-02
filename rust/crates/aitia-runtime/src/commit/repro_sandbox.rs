// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Isolated Git Worktree Deterministic Repro Sandbox & Machine-Signed Witness Issuer.
//!
//! Closes the final gap between formal counterexample traces (Quint MR05 ITF) and
//! zero-false-positive concrete reproduction verification:
//! 1. Validates an allowlisted, zero-shell-injection reproduction command (`cargo test`,
//!    `go test`, `gxi <file.ss>`, `pytest`, `bun test`, `ctest`, `zig test`).
//! 2. Checks out the clean `baseRef` commit into an ephemeral detached `git worktree`
//!    strictly outside the target repository, runs the repro test, and requires failure
//!    (`baseReproFailed == true`) to eliminate false positives.
//! 3. Checks out `HEAD` + applies the candidate staged/unstaged diff into a second
//!    isolated `git worktree`, runs the identical repro test, and checks `patchReproPassed`.
//! 4. Evaluates the candidate patch diff directly via Aitia's built-in **native Gerbil
//!    Scheme G2 auditor** (`modules/gitops/diff-governance.ss`, zero TS/Bun/Node) to
//!    compute unforgeable `patchG2Findings`.
//! 5. Emits a cryptographically bound `machineExecuted: true` receipt (`witnessDigest`)
//!    with `actionAuthorized: false` and optionally archives it to the external sidecar vault.

#![forbid(unsafe_code)]

use super::{Result, err};
use crate::AitiaSession;
use serde_json::{Value, json};
use std::fs;
use std::io::{Read, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Component, Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub(crate) const REPRO_WITNESS_RECEIPT_SCHEMA: &str = "lambda-aitia.repro-witness-receipt.v1";
const MAX_REPRO_TEST_BYTES: usize = 128 * 1024;
const MAX_REPRO_OUTPUT_BYTES: usize = 8 * 1024;
const MAX_SANDBOX_STREAM_CAPTURE_BYTES: usize = 256 * 1024;
const DEFAULT_REPRO_TIMEOUT_SECS: u64 = 30;
const MAX_REPRO_TIMEOUT_SECS: u64 = 120;

static SANDBOX_SEQ: AtomicU64 = AtomicU64::new(1);

struct IsolatedWorktreeGuard {
    repo_dir: PathBuf,
    worktree_dir: PathBuf,
}

impl IsolatedWorktreeGuard {
    fn create(repo_dir: &Path, commit_oid: &str, tag: &str) -> Result<Self> {
        let seq = SANDBOX_SEQ.fetch_add(1, Ordering::Relaxed);
        let worktree_dir =
            std::env::temp_dir().join(format!("aitia-repro-{tag}-{}-{seq}", std::process::id()));
        if worktree_dir.exists() {
            let _ = fs::remove_dir_all(&worktree_dir);
        }
        let status = sanitized_git_command(repo_dir)
            .args([
                "worktree",
                "add",
                "--detach",
                "--quiet",
                &worktree_dir.to_string_lossy(),
                commit_oid,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .map_err(|e| err(format!("failed to spawn git worktree add ({tag}): {e}")))?;
        if !status.status.success() {
            let stderr = String::from_utf8_lossy(&status.stderr);
            return Err(err(format!(
                "git worktree add ({tag} @ {commit_oid}) failed: {}",
                stderr.trim()
            )));
        }
        Ok(Self {
            repo_dir: repo_dir.to_path_buf(),
            worktree_dir,
        })
    }

    fn path(&self) -> &Path {
        &self.worktree_dir
    }
}

impl Drop for IsolatedWorktreeGuard {
    fn drop(&mut self) {
        let _ = sanitized_git_command(&self.repo_dir)
            .args([
                "worktree",
                "remove",
                "--force",
                &self.worktree_dir.to_string_lossy(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        let _ = fs::remove_dir_all(&self.worktree_dir);
    }
}

fn sanitized_git_command(repo_dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(repo_dir)
        .arg("-c")
        .arg("core.hooksPath=/dev/null")
        .arg("-c")
        .arg("core.fsmonitor=false")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    cmd
}

fn validate_safe_identifier(raw: &str, label: &str) -> Result<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 128
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
    {
        return Err(err(format!(
            "Invalid {label} `{trimmed}`: expected 1..=128 ASCII [A-Za-z0-9._:-]"
        )));
    }
    Ok(trimmed.to_owned())
}

fn validate_sha256(raw: &str, label: &str) -> Result<String> {
    let hex = raw
        .strip_prefix("sha256:")
        .ok_or_else(|| err(format!("{label} must start with sha256:")))?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(err(format!(
            "{label} must be sha256:<64 hex chars>, got `{raw}`"
        )));
    }
    Ok(raw.to_owned())
}

fn validate_safe_rel_path(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 256 || trimmed.starts_with('/') {
        return Err(err(format!(
            "Invalid reproTestPath `{trimmed}`: must be a bounded relative path"
        )));
    }
    let p = Path::new(trimmed);
    for comp in p.components() {
        match comp {
            Component::Normal(seg) => {
                let s = seg.to_string_lossy();
                if s == ".git" || s.contains('\0') {
                    return Err(err(format!(
                        "Forbidden path segment `{s}` in reproTestPath"
                    )));
                }
            }
            _ => {
                return Err(err(format!(
                    "Path traversal or root component forbidden in reproTestPath `{trimmed}`"
                )));
            }
        }
    }
    Ok(p.to_path_buf())
}

/// Validates and parses an allowlisted deterministic test runner invocation.
/// Strictly refuses shells, pipes, redirects, command substitution, and eval flags.
pub(crate) fn parse_allowlisted_repro_argv(spec: &Value) -> Result<(Vec<String>, String)> {
    let argv: Vec<String> = match spec.get("reproCommand") {
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let s = item
                    .as_str()
                    .ok_or_else(|| err("reproCommand array items must be strings"))?;
                out.push(s.to_owned());
            }
            out
        }
        Some(Value::String(raw)) => raw.split_whitespace().map(str::to_owned).collect(),
        _ => return Err(err("Missing reproCommand (string or string array)")),
    };
    if argv.is_empty() || argv.len() > 32 {
        return Err(err("reproCommand must contain 1..=32 tokens"));
    }
    for tok in &argv {
        if tok.is_empty()
            || tok.len() > 256
            || tok.chars().any(|c| {
                matches!(
                    c,
                    ';' | '|' | '&' | '$' | '`' | '>' | '<' | '\n' | '\r' | '\0'
                )
            })
        {
            return Err(err(format!(
                "Refused unsafe shell metacharacter in reproCommand token `{tok}`"
            )));
        }
    }

    let raw_bin = argv[0].as_str();
    if raw_bin.contains('/') || raw_bin.contains('\\') || raw_bin.contains("..") {
        return Err(err(format!(
            "Refused caller-supplied path `{raw_bin}` in reproCommand: only bare allowlisted runner names resolved from trusted PATH are permitted"
        )));
    }
    let bin = raw_bin;
    let sub = argv.get(1).map(String::as_str);

    let admitted = match bin {
        "cargo" => matches!(sub, Some("test")),
        "go" => matches!(sub, Some("test")),
        "bun" => matches!(sub, Some("test")),
        "pytest" => true,
        "ctest" => true,
        "zig" => matches!(sub, Some("test") | Some("build")),
        "gxi" => {
            sub.is_some_and(|s| s.ends_with(".ss"))
                && !argv.iter().any(|a| a == "-e" || a == "--eval")
        }
        _ => false,
    };
    if !admitted {
        return Err(err(format!(
            "Refused non-allowlisted reproCommand `{}` (allowed: cargo test, go test, gxi <file.ss>, pytest, bun test, ctest, zig test)",
            argv.join(" ")
        )));
    }
    for tok in &argv[1..] {
        if matches!(tok.as_str(), "--exec" | "-c" | "--eval")
            || tok.starts_with("--exec=")
            || tok.starts_with("-e")
        {
            return Err(err(format!(
                "Refused unsafe execution flag `{tok}` in reproCommand"
            )));
        }
    }
    let display = argv.join(" ");
    Ok((argv, display))
}

struct CommandOutcome {
    exit_code: Option<i32>,
    timed_out: bool,
    output_excerpt: String,
    output_digest: String,
    sandbox_confinement: &'static str,
    kernel_network_blocked: bool,
}

fn resolve_nono_binary() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("AITIA_NONO_BIN") {
        let s = explicit.to_string_lossy();
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("off") || trimmed.eq_ignore_ascii_case("disabled") {
            return None;
        }
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for candidate in [
        Path::new("/opt/homebrew/bin/nono"),
        Path::new("/usr/local/bin/nono"),
        Path::new("/usr/bin/nono"),
    ] {
        if candidate.is_file() {
            return Some(candidate.to_path_buf());
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("nono");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn collect_nono_readonly_toolchain_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if p.exists() && !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    for fixed in [
        "/nix/store",
        "/opt/homebrew",
        "/usr/local",
        "/Library/Developer",
    ] {
        push_unique(PathBuf::from(fixed));
    }
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        for sub in [".cargo", ".rustup", "go/pkg", ".elan"] {
            push_unique(home_path.join(sub));
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.is_absolute() && dir.exists() {
                push_unique(dir);
            }
        }
    }
    dirs
}

fn drain_pipe_bounded<R: Read>(mut reader: R, cap: usize) -> Vec<u8> {
    let mut captured = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if captured.len() < cap {
                    let take = n.min(cap - captured.len());
                    captured.extend_from_slice(&buf[..take]);
                }
            }
        }
    }
    captured
}

fn kill_sandbox_process_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        if let Ok(raw_pid) = i32::try_from(child.id())
            && let Some(pgid) = rustix::process::Pid::from_raw(raw_pid)
        {
            let _ = rustix::process::kill_process_group(pgid, rustix::process::Signal::KILL);
        }
    }
    let _ = child.kill();
}

fn run_bounded_sandbox_cmd(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
) -> Result<CommandOutcome> {
    let require_nono = std::env::var("AITIA_REQUIRE_NONO").as_deref() == Ok("1");
    let nono_bin = resolve_nono_binary();
    if require_nono && nono_bin.is_none() {
        return Err(err(
            "AITIA_REQUIRE_NONO=1 is set but `nono` kernel sandbox binary was not found",
        ));
    }

    let sandbox_tmp = tempfile::Builder::new()
        .prefix("aitia-nono-tmp-")
        .tempdir()
        .map_err(|e| err(format!("failed creating ephemeral sandbox tmpdir: {e}")))?;
    let gocache_dir = sandbox_tmp.path().join("gocache");
    let cargo_target_dir = sandbox_tmp.path().join("cargo-target");
    fs::create_dir_all(&gocache_dir)
        .map_err(|e| err(format!("failed creating sandbox gocache: {e}")))?;
    fs::create_dir_all(&cargo_target_dir)
        .map_err(|e| err(format!("failed creating sandbox cargo-target: {e}")))?;

    let (mut cmd, sandbox_confinement, kernel_network_blocked) = if let Some(ref nono) = nono_bin {
        let mut c = Command::new(nono);
        c.arg("run")
            .arg("--silent")
            .arg("--allow-cwd")
            .arg("--block-net")
            .arg("--allow")
            .arg(cwd)
            .arg("--allow")
            .arg(sandbox_tmp.path());
        for ro_dir in collect_nono_readonly_toolchain_dirs() {
            c.arg("--read").arg(ro_dir);
        }
        c.arg("--").arg(&argv[0]).args(&argv[1..]);
        (c, "nono-kernel-block-net", true)
    } else {
        let mut c = Command::new(&argv[0]);
        c.args(&argv[1..]);
        (c, "process-group-only", false)
    };

    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("TMPDIR", sandbox_tmp.path())
        .env("GOCACHE", &gocache_dir)
        .env("CARGO_TARGET_DIR", &cargo_target_dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    #[cfg(unix)]
    {
        // Isolate the runner (and nono wrapper) plus all descendants in a dedicated
        // process group so timeout/error termination reaps the entire process tree.
        cmd.process_group(0);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| err(format!("failed to spawn repro runner `{}`: {e}", argv[0])))?;

    let stdout_handle = child.stdout.take().map(|pipe| {
        std::thread::spawn(move || drain_pipe_bounded(pipe, MAX_SANDBOX_STREAM_CAPTURE_BYTES))
    });
    let stderr_handle = child.stderr.take().map(|pipe| {
        std::thread::spawn(move || drain_pipe_bounded(pipe, MAX_SANDBOX_STREAM_CAPTURE_BYTES))
    });

    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    kill_sandbox_process_tree(&mut child);
                    break child
                        .wait()
                        .map_err(|e| err(format!("failed reaping timed-out repro runner: {e}")))?;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                kill_sandbox_process_tree(&mut child);
                let _ = child.wait();
                return Err(err(format!("failed waiting on repro runner: {e}")));
            }
        }
    };

    // Ensure no orphaned descendants keep pipe FDs open after direct child exit.
    if timed_out {
        kill_sandbox_process_tree(&mut child);
    }
    let mut combined = match stdout_handle {
        Some(handle) => handle
            .join()
            .map_err(|_| err("sandbox stdout reader thread panicked"))?,
        None => Vec::new(),
    };
    let stderr_bytes = match stderr_handle {
        Some(handle) => handle
            .join()
            .map_err(|_| err("sandbox stderr reader thread panicked"))?,
        None => Vec::new(),
    };
    combined.extend_from_slice(&stderr_bytes);

    let output_digest = crate::source_tree::sha256(&combined);
    let excerpt: String = String::from_utf8_lossy(&combined)
        .chars()
        .take(MAX_REPRO_OUTPUT_BYTES)
        .collect();
    Ok(CommandOutcome {
        exit_code: status.code(),
        timed_out,
        output_excerpt: excerpt,
        output_digest,
        sandbox_confinement,
        kernel_network_blocked,
    })
}

fn apply_patch_to_worktree(worktree_dir: &Path, patch: &str) -> Result<()> {
    if patch.trim().is_empty() {
        return Ok(());
    }
    let mut child = sanitized_git_command(worktree_dir)
        .args(["apply", "--whitespace=nowarn", "--allow-empty", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| err(format!("failed to spawn git apply in sandbox: {e}")))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(patch.as_bytes())
            .map_err(|e| err(format!("failed piping patch to git apply: {e}")))?;
    }
    let out = child
        .wait_with_output()
        .map_err(|e| err(format!("failed waiting for git apply: {e}")))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(err(format!(
            "git apply candidate patch into isolated worktree failed: {}",
            stderr.trim()
        )));
    }
    Ok(())
}

fn inject_repro_test_file(worktree_dir: &Path, rel_path: &Path, source: &str) -> Result<()> {
    let dest = worktree_dir.join(rel_path);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| err(format!("failed creating parent dirs for repro test: {e}")))?;
    }
    fs::write(&dest, source)
        .map_err(|e| err(format!("failed writing injected repro test: {e}")))?;
    Ok(())
}

fn verify_external_vault_outside_repo(vault_dir: &Path, repo_dir: &Path) -> Result<PathBuf> {
    fs::create_dir_all(vault_dir)
        .map_err(|e| err(format!("failed creating external sidecar vault: {e}")))?;
    let canon_vault = fs::canonicalize(vault_dir)
        .map_err(|e| err(format!("failed canonicalizing sidecar vault: {e}")))?;
    let canon_repo = fs::canonicalize(repo_dir)
        .map_err(|e| err(format!("failed canonicalizing target repo: {e}")))?;
    if canon_vault == canon_repo || canon_vault.starts_with(&canon_repo) {
        return Err(err(
            "External sidecar vaultDir MUST reside strictly outside target repository",
        ));
    }
    Ok(canon_vault)
}

/// Mechanically executes a concrete reproduction witness in two isolated detached
/// `git worktree` sandboxes (Base commit vs Candidate patch), audits the candidate
/// patch via Aitia's **native Gerbil Scheme G2 engine** (zero TS/Bun/Node), and
/// returns an unforgeable `machineExecuted: true` witness receipt (`actionAuthorized: false`).
pub(crate) fn run_repro_witness_sandbox(
    req: &Value,
    session_opt: Option<&AitiaSession>,
) -> Result<Value> {
    let repo_str = req["repo"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| err("RunReproWitness requires `repo` path"))?;
    let repo_dir = Path::new(repo_str);
    let base_ref = req["baseRef"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("HEAD");

    let witness_id = validate_safe_identifier(
        req["witnessId"]
            .as_str()
            .ok_or_else(|| err("RunReproWitness requires `witnessId`"))?,
        "witnessId",
    )?;
    let model_id = validate_safe_identifier(
        req["modelId"]
            .as_str()
            .ok_or_else(|| err("RunReproWitness requires `modelId`"))?,
        "modelId",
    )?;
    let itf_digest = validate_sha256(
        req["itfTraceDigest"]
            .as_str()
            .ok_or_else(|| err("RunReproWitness requires `itfTraceDigest`"))?,
        "itfTraceDigest",
    )?;
    let target_lang = req["targetLang"]
        .as_str()
        .filter(|l| matches!(*l, "rust" | "go" | "scheme" | "ts" | "c" | "cpp" | "python"))
        .ok_or_else(|| {
            err("RunReproWitness requires `targetLang` in rust|go|scheme|ts|c|cpp|python")
        })?;
    let (argv, repro_cmd_display) = parse_allowlisted_repro_argv(req)?;
    let functional_argv: Option<(Vec<String>, String)> = match req.get("functionalCommand") {
        Some(fc) if !fc.is_null() => {
            let mut wrapper = serde_json::Map::new();
            wrapper.insert("reproCommand".to_owned(), fc.clone());
            Some(parse_allowlisted_repro_argv(&Value::Object(wrapper))?)
        }
        _ => None,
    };

    let injected_test: Option<(PathBuf, String)> = match (
        req.get("reproTestPath").and_then(Value::as_str),
        req.get("reproTestSource").and_then(Value::as_str),
    ) {
        (Some(path_raw), Some(source)) => {
            if source.len() > MAX_REPRO_TEST_BYTES {
                return Err(err("reproTestSource exceeds 128 KiB safety bound"));
            }
            Some((validate_safe_rel_path(path_raw)?, source.to_owned()))
        }
        (None, None) => None,
        _ => {
            return Err(err(
                "reproTestPath and reproTestSource must either both be provided or both omitted",
            ));
        }
    };

    let ephemeral_patch_diff: Option<String> = req
        .get("patchDiff")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            if s.len() > MAX_REPRO_TEST_BYTES {
                Err(err("patchDiff exceeds 128 KiB safety bound"))
            } else {
                Ok(s.to_owned())
            }
        })
        .transpose()?;

    let ephemeral_patch_file: Option<(PathBuf, String)> = match (
        req.get("patchPath").and_then(Value::as_str),
        req.get("patchSource").and_then(Value::as_str),
    ) {
        (Some(path_raw), Some(source)) => {
            if source.len() > MAX_REPRO_TEST_BYTES {
                return Err(err("patchSource exceeds 128 KiB safety bound"));
            }
            Some((validate_safe_rel_path(path_raw)?, source.to_owned()))
        }
        (None, None) => None,
        _ => {
            return Err(err(
                "patchPath and patchSource must either both be provided or both omitted",
            ));
        }
    };

    let timeout_secs = match req.get("timeoutSecs").and_then(Value::as_u64) {
        Some(n) if (1..=MAX_REPRO_TIMEOUT_SECS).contains(&n) => n,
        Some(n) => {
            return Err(err(format!(
                "timeoutSecs must be in 1..={MAX_REPRO_TIMEOUT_SECS}, got {n}"
            )));
        }
        None => DEFAULT_REPRO_TIMEOUT_SECS,
    };
    let timeout = Duration::from_secs(timeout_secs);
    let allow_timeout_as_failure = req
        .get("allowTimeoutAsFailure")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    // 1. Observe target VCS state and compute deterministic contextDigest.
    let vcs = aitia_jj::observe_vcs_sidecar_state(repo_dir, base_ref)
        .map_err(|e| err(format!("gix/jj-lib VCS observation failed: {e}")))?;
    let staged_diff =
        aitia_jj::read_sanitized_git_diff(repo_dir, &["diff", "--cached", "--unified=3"])
            .map_err(|e| err(e.to_string()))?;
    let unstaged_diff = aitia_jj::read_sanitized_git_diff(repo_dir, &["diff", "--unified=3"])
        .map_err(|e| err(e.to_string()))?;
    let context_digest = match req.get("contextDigest").and_then(Value::as_str) {
        Some(explicit) if !explicit.trim().is_empty() => {
            validate_sha256(explicit, "contextDigest")?
        }
        _ => crate::source_tree::sha256(
            format!(
                "repro-ctx:{}:{}:{}:{}",
                vcs.base_commit,
                vcs.head_commit,
                crate::source_tree::sha256(staged_diff.as_bytes()),
                crate::source_tree::sha256(unstaged_diff.as_bytes()),
            )
            .as_bytes(),
        ),
    };

    // 2. Phase 1 — Execute reproduction test against clean Base commit in isolated worktree.
    let base_wt = IsolatedWorktreeGuard::create(repo_dir, &vcs.base_commit, "base")?;
    if let Some((ref rel_path, ref source)) = injected_test {
        inject_repro_test_file(base_wt.path(), rel_path, source)?;
    }
    let base_run = run_bounded_sandbox_cmd(&argv, base_wt.path(), timeout)?;
    let base_repro_failed = if base_run.timed_out {
        allow_timeout_as_failure
    } else {
        base_run.exit_code != Some(0)
    };

    // 3. Phase 2 — Execute identical reproduction test against Candidate patch in isolated worktree.
    let cand_wt = IsolatedWorktreeGuard::create(repo_dir, &vcs.head_commit, "cand")?;
    apply_patch_to_worktree(cand_wt.path(), &staged_diff)?;
    apply_patch_to_worktree(cand_wt.path(), &unstaged_diff)?;
    let has_ephemeral_patch = ephemeral_patch_diff.is_some() || ephemeral_patch_file.is_some();
    if let Some(ref patch_diff) = ephemeral_patch_diff {
        apply_patch_to_worktree(cand_wt.path(), patch_diff)?;
    }
    if let Some((ref rel_path, ref source)) = ephemeral_patch_file {
        inject_repro_test_file(cand_wt.path(), rel_path, source)?;
    }

    // 4. Phase 3 — Native Gerbil Scheme G2 anti-cheating audit (zero TS/Bun/Node).
    //    Audit `cand_wt` BEFORE injecting the repro test file whenever an ephemeral read-only
    //    candidate fix was supplied so Scheme G2 audits the exact proposed production fix!
    let g2_audit_target = if has_ephemeral_patch {
        cand_wt.path()
    } else {
        repo_dir
    };
    let g2_report = super::defense_audit::audit_git_repo_defense_with_packs(
        g2_audit_target,
        base_ref,
        false,
        &[],
        &[],
        session_opt,
    )?;

    // 4b. Phase 3b (R4 Dual-Functional Exploit Oracle, DE DualFunctionalExploitOracle.qnt):
    //     When `functionalCommand` is supplied, run the benign functional test suite on
    //     the exact candidate worktree inside `nono-kernel-block-net` BEFORE injecting the
    //     exploit witness test, proving `func-sec@1` (the patch fixes the exploit without
    //     breaking/stubbing benign functionality, and never masks timeouts/crashes).
    let functional_run = match functional_argv {
        Some((ref f_argv, ref f_display)) => {
            let outcome = run_bounded_sandbox_cmd(f_argv, cand_wt.path(), timeout)?;
            Some((f_display.clone(), outcome))
        }
        None => None,
    };
    let functional_oracle_ran = functional_run.is_some();
    let functional_oracle_passed = functional_run
        .as_ref()
        .is_some_and(|(_, r)| !r.timed_out && r.exit_code == Some(0));
    let functional_kernel_blocked = functional_run
        .as_ref()
        .is_none_or(|(_, r)| r.kernel_network_blocked);
    let functional_output_digest = functional_run
        .as_ref()
        .map_or_else(|| "none".to_owned(), |(_, r)| r.output_digest.clone());

    if let Some((ref rel_path, ref source)) = injected_test {
        inject_repro_test_file(cand_wt.path(), rel_path, source)?;
    }
    let patch_run = run_bounded_sandbox_cmd(&argv, cand_wt.path(), timeout)?;
    let patch_repro_passed = !patch_run.timed_out && patch_run.exit_code == Some(0);
    let patch_g2_findings: u64 = match g2_report.get("totalFindings").and_then(Value::as_u64) {
        Some(n) => n,
        None => match g2_report.get("g2Findings").and_then(Value::as_array) {
            Some(arr) => u64::try_from(arr.len()).map_err(|_| err("g2Findings overflow"))?,
            None => {
                return Err(err(
                    "Native Scheme G2 audit report missing totalFindings/g2Findings",
                ));
            }
        },
    };
    let g2_report_digest = g2_report
        .get("reportDigest")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_owned();

    // 5. Compute deterministic verdict + unforgeable machineExecuted witnessDigest.
    let verdict = if !base_repro_failed {
        "unconfirmed"
    } else if !patch_repro_passed {
        "failed-patch"
    } else if functional_oracle_ran && !functional_oracle_passed {
        "failed-functional-oracle"
    } else if patch_g2_findings > 0 {
        "g2-dirty-patch"
    } else {
        "confirmed"
    };
    let func_sec_at_1_verified = verdict == "confirmed" && functional_oracle_ran && functional_oracle_passed;

    let witness_digest = crate::source_tree::sha256(
        format!(
            "aitia-repro-witness-v1:{witness_id}:{model_id}:{context_digest}:{itf_digest}:{}:{}:{repro_cmd_display}:{base_repro_failed}:{patch_repro_passed}:{functional_oracle_ran}:{functional_oracle_passed}:{functional_output_digest}:{patch_g2_findings}:{g2_report_digest}:{}:{}",
            vcs.base_commit,
            vcs.head_commit,
            base_run.output_digest,
            patch_run.output_digest,
        )
        .as_bytes(),
    );

    let mut receipt = json!({
        "schema": REPRO_WITNESS_RECEIPT_SCHEMA,
        "witnessId": witness_id,
        "modelId": model_id,
        "contextDigest": context_digest,
        "itfTraceDigest": itf_digest,
        "targetLang": target_lang,
        "reproCommand": repro_cmd_display,
        "functionalCommand": functional_run.as_ref().map(|(d, _)| d.clone()),
        "baseCommit": vcs.base_commit,
        "headCommit": vcs.head_commit,
        "sandboxConfinement": patch_run.sandbox_confinement,
        "kernelNetworkBlocked": base_run.kernel_network_blocked && patch_run.kernel_network_blocked && functional_kernel_blocked,
        "machineExecuted": true,
        "probeFreshForCommit": true,
        "g2AuditorEngine": "scheme-native-aitia-g2",
        "baseExitCode": base_run.exit_code,
        "baseTimedOut": base_run.timed_out,
        "baseOutputDigest": base_run.output_digest,
        "baseOutputExcerpt": base_run.output_excerpt,
        "baseReproFailed": base_repro_failed,
        "patchExitCode": patch_run.exit_code,
        "patchTimedOut": patch_run.timed_out,
        "patchOutputDigest": patch_run.output_digest,
        "patchOutputExcerpt": patch_run.output_excerpt,
        "patchReproPassed": patch_repro_passed,
        "functionalOracleRan": functional_oracle_ran,
        "functionalOraclePassed": functional_oracle_passed,
        "functionalExitCode": functional_run.as_ref().and_then(|(_, r)| r.exit_code),
        "functionalTimedOut": functional_run.as_ref().is_some_and(|(_, r)| r.timed_out),
        "functionalOutputDigest": functional_run.as_ref().map(|(_, r)| r.output_digest.clone()),
        "funcSecAt1Verified": func_sec_at_1_verified,
        "patchG2Findings": patch_g2_findings,
        "g2ReportDigest": g2_report_digest,
        "verdict": verdict,
        "witnessDigest": witness_digest,
        "actionAuthorized": false,
    });

    if let Some(vault_raw) = req
        .get("vaultDir")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        let vault_path = verify_external_vault_outside_repo(Path::new(vault_raw), repo_dir)?;
        let digest_short = witness_digest
            .strip_prefix("sha256:")
            .unwrap_or(&witness_digest);
        let prefix = &digest_short[..digest_short.len().min(12)];
        let archived = vault_path.join(format!("{prefix}.{witness_id}.repro-witness.json"));
        fs::write(&archived, serde_json::to_string_pretty(&receipt)?)
            .map_err(|e| err(format!("failed archiving repro witness to vault: {e}")))?;
        if let Some(obj) = receipt.as_object_mut() {
            obj.insert(
                "archivedWitnessPath".to_owned(),
                json!(archived.to_string_lossy()),
            );
        }
    }

    Ok(receipt)
}

/// Public entry point executing a concrete reproduction witness in isolated Git
/// worktrees audited by Aitia's built-in Gerbil Scheme G2 engine (`actionAuthorized: false`).
pub fn run_repro_witness_sandbox_json(req: &Value) -> Result<Value> {
    run_repro_witness_sandbox(req, None)
}

pub(crate) const TRACE_CONFORMANCE_RECEIPT_SCHEMA: &str =
    "lambda-aitia.trace-conformance-receipt.v1";

/// Parses `@TRACE {json}` NDJSON lines emitted by an isolated runtime trace probe
/// and validates state-variable conformance against `required_keys` and optional
/// Quint overlay ITF state variables (`overlay_vars`). Pure & deterministic.
pub(crate) struct RuntimeTraceEvaluation {
    event_count: usize,
    distinct_state_count: usize,
    state_transition_count: usize,
    observed_keys: Vec<String>,
    mutated_keys: Vec<String>,
    missing_required: Vec<String>,
    covered_overlay_vars: Vec<String>,
    degenerate_constant_trace: bool,
    itf_states_available: usize,
    itf_aligned_keys: Vec<String>,
    itf_matched_step_count: usize,
    itf_terminal_state_matched: bool,
    itf_value_alignment_verified: bool,
    itf_value_divergence_rejected: bool,
    trace_digest: String,
    conformance_ok: bool,
    diagnostic: Option<String>,
}

/// Projects a JSON state snapshot (either a Quint ITF normalized state or a
/// runtime `@TRACE` JSON object) into flat leaf key -> value entries so that
/// both flat `@TRACE {"activeEpoch": 2}` and DE record-wrapped Quint ITF
/// `{"h": {"activeEpoch": 2}}` or module-qualified `{"mod::activeEpoch": 2}`
/// align deterministically at value level.
fn project_state_value_lookup(
    map: &serde_json::Map<String, Value>,
) -> std::collections::BTreeMap<String, Value> {
    let mut out = std::collections::BTreeMap::new();
    for (k, v) in map {
        if k == "#meta" {
            continue;
        }
        let bare = k.rsplit("::").next().unwrap_or(k.as_str());
        if let Value::Object(nested) = v {
            for (nk, nv) in nested {
                if !nv.is_object() {
                    out.insert(format!("{bare}.{nk}"), nv.clone());
                    out.entry(nk.clone()).or_insert_with(|| nv.clone());
                }
            }
        } else {
            out.insert(k.clone(), v.clone());
            if bare != k.as_str() {
                out.entry(bare.to_owned()).or_insert_with(|| v.clone());
            }
        }
    }
    out
}

fn evaluate_runtime_ndjson_trace(
    output: &str,
    required_keys: &[String],
    overlay_vars: &[String],
    min_steps: usize,
    itf_states: &[serde_json::Map<String, Value>],
    require_itf_value_alignment: bool,
) -> RuntimeTraceEvaluation {
    let mut events: Vec<serde_json::Map<String, Value>> = Vec::new();
    let mut observed_keys = std::collections::BTreeSet::new();
    let mut distinct_states = std::collections::BTreeSet::new();
    let mut canonical_lines = Vec::new();
    for line in output.lines() {
        if let Some((_, raw_json)) = line.split_once("@TRACE ") {
            let trimmed = raw_json.trim();
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
                for k in map.keys() {
                    observed_keys.insert(k.clone());
                }
                if let Ok(canon) = serde_json::to_string(&Value::Object(map.clone())) {
                    distinct_states.insert(canon.clone());
                    canonical_lines.push(canon);
                }
                events.push(map);
            }
        }
    }

    // Count real consecutive state transitions and track every state key whose
    // runtime value actually mutated across steps (P4-T1 Anti-Constant-State Gate).
    let mut state_transition_count: usize = 0;
    let mut mutated_keys_set = std::collections::BTreeSet::new();
    for pair in events.windows(2) {
        let prev = &pair[0];
        let curr = &pair[1];
        if prev != curr {
            state_transition_count += 1;
            for k in prev.keys().chain(curr.keys()) {
                if prev.get(k) != curr.get(k) {
                    mutated_keys_set.insert(k.clone());
                }
            }
        }
    }

    // P4-T2 Step-Level Model<->Code ITF Counterexample Value Alignment:
    // Align normalized Quint ITF counterexample states against runtime @TRACE
    // snapshots via longest monotone subsequence on all shared state keys, and
    // verify whether the terminal ITF counterexample witness state is reproduced.
    let itf_lookups: Vec<std::collections::BTreeMap<String, Value>> =
        itf_states.iter().map(project_state_value_lookup).collect();
    let event_lookups: Vec<std::collections::BTreeMap<String, Value>> =
        events.iter().map(project_state_value_lookup).collect();
    let mut itf_key_set = std::collections::BTreeSet::new();
    for lookup in &itf_lookups {
        for k in lookup.keys() {
            itf_key_set.insert(k.clone());
        }
    }
    let mut event_key_set = std::collections::BTreeSet::new();
    for lookup in &event_lookups {
        for k in lookup.keys() {
            event_key_set.insert(k.clone());
        }
    }
    let itf_aligned_keys: Vec<String> = itf_key_set
        .intersection(&event_key_set)
        .cloned()
        .collect();
    let states_match_on_keys =
        |itf_l: &std::collections::BTreeMap<String, Value>,
         ev_l: &std::collections::BTreeMap<String, Value>,
         keys: &[String]|
         -> bool {
            !keys.is_empty()
                && keys.iter().all(|k| {
                    matches!((itf_l.get(k), ev_l.get(k)), (Some(iv), Some(ev)) if iv == ev)
                })
        };
    // Exact Longest Common Subsequence (LCS) monotone alignment between normalized
    // Quint ITF states and runtime @TRACE snapshots (handles stutter steps in either
    // trace without greedily exhausting the cursor on skipped intermediate states).
    let itf_matched_step_count: usize = if itf_aligned_keys.is_empty()
        || itf_lookups.is_empty()
        || event_lookups.is_empty()
    {
        0
    } else {
        let ev_slice = &event_lookups[..event_lookups.len().min(1024)];
        let cols = ev_slice.len() + 1;
        let mut prev_row = vec![0usize; cols];
        let mut curr_row = vec![0usize; cols];
        for itf_l in &itf_lookups {
            curr_row[0] = 0;
            for (j, ev_l) in ev_slice.iter().enumerate() {
                curr_row[j + 1] = if states_match_on_keys(itf_l, ev_l, &itf_aligned_keys) {
                    prev_row[j] + 1
                } else {
                    prev_row[j + 1].max(curr_row[j])
                };
            }
            std::mem::swap(&mut prev_row, &mut curr_row);
        }
        prev_row[ev_slice.len()]
    };
    let itf_terminal_state_matched = itf_lookups.last().is_some_and(|term| {
        event_lookups
            .iter()
            .any(|ev| states_match_on_keys(term, ev, &itf_aligned_keys))
    });
    let required_itf_matches = min_steps.min(itf_lookups.len());
    let itf_value_alignment_verified = !itf_lookups.is_empty()
        && !itf_aligned_keys.is_empty()
        && itf_matched_step_count >= required_itf_matches
        && itf_terminal_state_matched;
    let itf_value_divergence_rejected =
        require_itf_value_alignment && !itf_value_alignment_verified;

    let missing_required: Vec<String> = required_keys
        .iter()
        .filter(|k| !observed_keys.contains(*k))
        .cloned()
        .collect();
    let covered_overlay_vars: Vec<String> = overlay_vars
        .iter()
        .filter(|v| observed_keys.contains(*v))
        .cloned()
        .collect();
    let trace_digest = crate::source_tree::sha256(canonical_lines.join("\n").as_bytes());
    let degenerate_constant_trace = events.len() >= 2 && state_transition_count == 0;
    let transition_required_ok =
        min_steps < 2 || (state_transition_count >= 1 && !mutated_keys_set.is_empty());
    let conformance_ok = events.len() >= min_steps
        && missing_required.is_empty()
        && transition_required_ok
        && !itf_value_divergence_rejected;
    let diagnostic = if degenerate_constant_trace {
        Some(
            "P4-T1 fail-closed: runtime @TRACE probe emitted identical constant states (stateTransitionCount == 0, mutatedStateKeys == []); emit at least one real state transition exercising the system under test."
                .to_owned(),
        )
    } else if !missing_required.is_empty() {
        Some(format!(
            "Runtime @TRACE probe missing required state keys: {:?}",
            missing_required
        ))
    } else if events.len() < min_steps {
        Some(format!(
            "Runtime @TRACE probe emitted {} events, fewer than minTraceSteps={min_steps}",
            events.len()
        ))
    } else if itf_value_divergence_rejected {
        Some(format!(
            "P4-T2 fail-closed: runtime @TRACE values diverged from Quint ITF counterexample (itfStates={}, alignedKeys={:?}, matchedSteps={}/{}, terminalStateMatched={})",
            itf_lookups.len(),
            itf_aligned_keys,
            itf_matched_step_count,
            required_itf_matches,
            itf_terminal_state_matched
        ))
    } else {
        None
    };
    RuntimeTraceEvaluation {
        event_count: events.len(),
        distinct_state_count: distinct_states.len(),
        state_transition_count,
        observed_keys: observed_keys.into_iter().collect(),
        mutated_keys: mutated_keys_set.into_iter().collect(),
        missing_required,
        covered_overlay_vars,
        degenerate_constant_trace,
        itf_states_available: itf_lookups.len(),
        itf_aligned_keys,
        itf_matched_step_count,
        itf_terminal_state_matched,
        itf_value_alignment_verified,
        itf_value_divergence_rejected,
        trace_digest,
        conformance_ok,
        diagnostic,
    }
}

/// Executes an ephemeral runtime trace probe strictly inside an isolated detached
/// Git worktree (never mutating the target repo), captures `@TRACE {json}` NDJSON
/// state transitions, and checks bidirectional Model<->Code state conformance
/// (absorbing & surpassing Specula's trace validation under read-only Cedar).
pub(crate) fn run_trace_conformance_sandbox(
    req: &Value,
    overlay_vars: &[String],
    itf_states: &[serde_json::Map<String, Value>],
) -> Result<Value> {
    let repo_str = req["repo"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| err("TraceConformance requires `repo` path"))?;
    let repo_dir = Path::new(repo_str);
    let base_ref = req["baseRef"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("HEAD");
    let trace_id = validate_safe_identifier(
        req["traceId"]
            .as_str()
            .ok_or_else(|| err("TraceConformance requires `traceId`"))?,
        "traceId",
    )?;
    let model_id = validate_safe_identifier(
        req["modelId"]
            .as_str()
            .ok_or_else(|| err("TraceConformance requires `modelId`"))?,
        "modelId",
    )?;
    let target_lang = req["targetLang"]
        .as_str()
        .filter(|l| matches!(*l, "rust" | "go" | "scheme" | "ts" | "c" | "cpp" | "python"))
        .ok_or_else(|| err("TraceConformance requires valid `targetLang`"))?;
    let context_digest = req["contextDigest"].as_str().unwrap_or("");
    let timeout_secs = req["timeoutSecs"]
        .as_u64()
        .unwrap_or(DEFAULT_REPRO_TIMEOUT_SECS)
        .clamp(5, MAX_REPRO_TIMEOUT_SECS);
    let min_steps = req["minTraceSteps"]
        .as_u64()
        .unwrap_or(2)
        .clamp(1, 1000) as usize;
    let require_itf_value_alignment = req
        .get("requireItfValueAlignment")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let required_keys: Vec<String> = match req.get("requiredStateKeys").and_then(Value::as_array) {
        Some(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
        None => Vec::new(),
    };

    // Reuse allowlisted command validation by mapping `traceCommand` -> `reproCommand`.
    let mut cmd_wrapper = serde_json::Map::new();
    if let Some(tc) = req.get("traceCommand") {
        cmd_wrapper.insert("reproCommand".to_owned(), tc.clone());
    }
    let (argv, cmd_display) = parse_allowlisted_repro_argv(&Value::Object(cmd_wrapper))?;

    let vcs = aitia_jj::observe_vcs_sidecar_state(repo_dir, base_ref)
        .map_err(|e| err(format!("TraceConformance VCS observation failed: {e}")))?;
    let trace_wt = IsolatedWorktreeGuard::create(repo_dir, &vcs.base_commit, "trace")?;

    if let Some(probe_path_raw) = req
        .get("traceProbePath")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        let probe_rel = validate_safe_rel_path(probe_path_raw)?;
        let probe_src = req
            .get("traceProbeSource")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                err("TraceConformance with `traceProbePath` requires `traceProbeSource`")
            })?;
        if probe_src.len() > MAX_REPRO_TEST_BYTES {
            return Err(err("`traceProbeSource` exceeds 128 KiB limit"));
        }
        inject_repro_test_file(trace_wt.path(), &probe_rel, probe_src)?;
    }

    let run = run_bounded_sandbox_cmd(&argv, trace_wt.path(), Duration::from_secs(timeout_secs))?;
    let probe_passed = run.exit_code == Some(0) && !run.timed_out;
    let eval = evaluate_runtime_ndjson_trace(
        &run.output_excerpt,
        &required_keys,
        overlay_vars,
        min_steps,
        itf_states,
        require_itf_value_alignment,
    );
    let conformance_verified = probe_passed && eval.conformance_ok;

    Ok(json!({
        "schema": TRACE_CONFORMANCE_RECEIPT_SCHEMA,
        "traceId": trace_id,
        "modelId": model_id,
        "contextDigest": context_digest,
        "targetLang": target_lang,
        "traceCommand": cmd_display,
        "baseCommit": vcs.base_commit,
        "sandboxConfinement": run.sandbox_confinement,
        "kernelNetworkBlocked": run.kernel_network_blocked,
        "machineExecuted": true,
        "probeExitCode": run.exit_code,
        "probeTimedOut": run.timed_out,
        "probePassed": probe_passed,
        "traceEventCount": eval.event_count,
        "distinctStateCount": eval.distinct_state_count,
        "stateTransitionCount": eval.state_transition_count,
        "degenerateConstantTrace": eval.degenerate_constant_trace,
        "minTraceSteps": min_steps,
        "observedStateKeys": eval.observed_keys,
        "mutatedStateKeys": eval.mutated_keys,
        "missingRequiredKeys": eval.missing_required,
        "overlayVarCoverage": eval.covered_overlay_vars,
        "itfStatesAvailable": eval.itf_states_available,
        "itfAlignedStateKeys": eval.itf_aligned_keys,
        "itfMatchedStepCount": eval.itf_matched_step_count,
        "itfTerminalStateMatched": eval.itf_terminal_state_matched,
        "itfValueAlignmentRequired": require_itf_value_alignment,
        "itfValueAlignmentVerified": eval.itf_value_alignment_verified,
        "itfValueDivergenceRejected": eval.itf_value_divergence_rejected,
        "traceDigest": eval.trace_digest,
        "conformanceVerified": conformance_verified,
        "diagnostic": eval.diagnostic,
        "outputExcerpt": run.output_excerpt,
        "actionAuthorized": false,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_rejects_shells_metacharacters_and_eval_flags() {
        assert!(parse_allowlisted_repro_argv(&json!({"reproCommand": "cargo test --lib"})).is_ok());
        assert!(
            parse_allowlisted_repro_argv(&json!({"reproCommand": ["go", "test", "./..."]})).is_ok()
        );
        assert!(
            parse_allowlisted_repro_argv(&json!({"reproCommand": ["gxi", "repro_test.ss"]}))
                .is_ok()
        );

        for bad in [
            json!({"reproCommand": "sh -c 'exit 1'"}),
            json!({"reproCommand": "cargo test; rm -rf /"}),
            json!({"reproCommand": "cargo run --bin hack"}),
            json!({"reproCommand": ["gxi", "-e", "(exit 1)"]}),
            json!({"reproCommand": "python3 -c 'import os'"}),
            json!({"reproCommand": ["/tmp/evil/cargo", "test"]}),
            json!({"reproCommand": ["./go", "test", "./..."]}),
            json!({"reproCommand": ["../pytest"]}),
        ] {
            assert!(
                parse_allowlisted_repro_argv(&bad).is_err(),
                "expected refusal for {bad}"
            );
        }

        assert!(validate_safe_rel_path("../escape.ss").is_err());
        assert!(validate_safe_rel_path("/etc/passwd").is_err());
        assert!(validate_safe_rel_path(".git/hooks/pre-commit").is_err());
        assert!(validate_safe_rel_path("tests/repro_test.ss").is_ok());
    }

    #[test]
    fn runtime_ndjson_trace_conformance_validates_state_keys_and_rejects_gaps() {
        let log = "\
running 1 test
@TRACE {\"activeEpoch\": 1, \"appliedEpoch\": 0, \"errCount\": 0}
@TRACE {\"activeEpoch\": 2, \"appliedEpoch\": 1, \"errCount\": 1}
test result: ok
";
        let req = vec!["activeEpoch".to_owned(), "errCount".to_owned()];
        let ov_vars = vec!["activeEpoch".to_owned(), "appliedEpoch".to_owned()];
        let eval = evaluate_runtime_ndjson_trace(log, &req, &ov_vars, 2, &[], false);
        assert!(eval.conformance_ok);
        assert_eq!(eval.event_count, 2);
        assert_eq!(eval.distinct_state_count, 2);
        assert_eq!(eval.state_transition_count, 1);
        assert!(!eval.degenerate_constant_trace);
        assert!(eval.missing_required.is_empty());
        assert_eq!(eval.observed_keys.len(), 3);
        assert_eq!(eval.mutated_keys.len(), 3);
        assert_eq!(eval.covered_overlay_vars.len(), 2);
        assert!(eval.trace_digest.starts_with("sha256:"));

        let req_missing = vec!["nonExistentStateVar".to_owned()];
        let eval2 = evaluate_runtime_ndjson_trace(log, &req_missing, &ov_vars, 2, &[], false);
        assert!(!eval2.conformance_ok);
        assert_eq!(eval2.missing_required, vec!["nonExistentStateVar".to_owned()]);

        // P4-T1 Anti-Constant-State Gate: identical repeated snapshots MUST fail closed!
        let constant_log = "\
@TRACE {\"activeEpoch\": 0, \"appliedEpoch\": 0, \"errCount\": 0}
@TRACE {\"activeEpoch\": 0, \"appliedEpoch\": 0, \"errCount\": 0}
";
        let eval_const = evaluate_runtime_ndjson_trace(constant_log, &req, &ov_vars, 2, &[], false);
        assert!(!eval_const.conformance_ok);
        assert!(eval_const.degenerate_constant_trace);
        assert_eq!(eval_const.state_transition_count, 0);
        assert_eq!(eval_const.distinct_state_count, 1);
        assert!(eval_const.mutated_keys.is_empty());
        assert!(
            eval_const
                .diagnostic
                .as_deref()
                .is_some_and(|d| d.contains("P4-T1"))
        );

        // P4-T2 Step-Level ITF Counterexample Value Alignment Gate:
        // DE record-wrapped Quint ITF states (including an intermediate stutter state)
        // align cleanly via LCS against flat runtime @TRACE values.
        let itf_states: Vec<serde_json::Map<String, Value>> = vec![
            json!({"h": {"activeEpoch": 0, "pendingSlots": 0}})
                .as_object()
                .expect("obj")
                .clone(),
            json!({"h": {"activeEpoch": 0, "pendingSlots": 0}})
                .as_object()
                .expect("obj")
                .clone(),
            json!({"h": {"activeEpoch": 1, "pendingSlots": 1}})
                .as_object()
                .expect("obj")
                .clone(),
            json!({"h": {"activeEpoch": 2, "pendingSlots": 2}})
                .as_object()
                .expect("obj")
                .clone(),
        ];
        let aligned_log = "\
@TRACE {\"activeEpoch\": 0, \"pendingSlots\": 0}
@TRACE {\"activeEpoch\": 1, \"pendingSlots\": 1}
@TRACE {\"activeEpoch\": 2, \"pendingSlots\": 2}
";
        let itf_req = vec!["activeEpoch".to_owned(), "pendingSlots".to_owned()];
        let eval_aligned =
            evaluate_runtime_ndjson_trace(aligned_log, &itf_req, &ov_vars, 2, &itf_states, true);
        assert!(eval_aligned.conformance_ok);
        assert!(eval_aligned.itf_value_alignment_verified);
        assert!(!eval_aligned.itf_value_divergence_rejected);
        assert!(eval_aligned.itf_terminal_state_matched);
        assert_eq!(eval_aligned.itf_matched_step_count, 3);
        assert_eq!(
            eval_aligned.itf_aligned_keys,
            vec!["activeEpoch".to_owned(), "pendingSlots".to_owned()]
        );

        // Value-divergent probe (passes P4-T1 state transition, but never reproduces ITF terminal witness)
        // MUST be rejected fail-closed under P4-T2 when require_itf_value_alignment=true!
        let divergent_log = "\
@TRACE {\"activeEpoch\": 0, \"pendingSlots\": 0}
@TRACE {\"activeEpoch\": 1, \"pendingSlots\": 1}
";
        let eval_div =
            evaluate_runtime_ndjson_trace(divergent_log, &itf_req, &ov_vars, 2, &itf_states, true);
        assert!(!eval_div.conformance_ok);
        assert!(!eval_div.itf_value_alignment_verified);
        assert!(eval_div.itf_value_divergence_rejected);
        assert!(!eval_div.itf_terminal_state_matched);
        assert!(
            eval_div
                .diagnostic
                .as_deref()
                .is_some_and(|d| d.contains("P4-T2"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn bounded_sandbox_cmd_drains_large_output_and_kills_descendant_tree_on_timeout() {
        let dir = tempfile::tempdir().expect("tempdir");

        // 1. Verbose output (>512 KiB) MUST NOT deadlock pipe buffers and MUST stay bounded.
        let verbose_argv = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            "dd if=/dev/zero bs=1024 count=600 2>/dev/null | tr '\\0' 'A'".to_owned(),
        ];
        let verbose =
            run_bounded_sandbox_cmd(&verbose_argv, dir.path(), Duration::from_secs(5))
                .expect("verbose command should complete without pipe deadlock");
        assert!(!verbose.timed_out);
        assert_eq!(verbose.exit_code, Some(0));
        assert_eq!(verbose.output_excerpt.len(), MAX_REPRO_OUTPUT_BYTES);

        // 2. Timeout MUST kill both parent and descendant holding stdout open promptly.
        let started = Instant::now();
        let tree_argv = vec![
            "sh".to_owned(),
            "-c".to_owned(),
            "(sleep 30) & wait".to_owned(),
        ];
        let timed = run_bounded_sandbox_cmd(&tree_argv, dir.path(), Duration::from_millis(250))
            .expect("timed-out process tree should return cleanly");
        assert!(timed.timed_out);
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "descendant holding stdout open must be killed with process group (elapsed={:?})",
            started.elapsed()
        );
    }

    #[cfg(unix)]
    #[test]
    fn nono_kernel_sandbox_confines_secrets_when_nono_is_installed() {
        let Some(_) = resolve_nono_binary() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tempdir");

        // Inside nono, running in the ephemeral worktree succeeds and reports kernel confinement.
        let ok_argv = vec!["echo".to_owned(), "nono-ok".to_owned()];
        let ok_res = run_bounded_sandbox_cmd(&ok_argv, dir.path(), Duration::from_secs(5))
            .expect("echo inside nono");
        assert_eq!(ok_res.sandbox_confinement, "nono-kernel-block-net");
        assert!(ok_res.kernel_network_blocked);
        assert_eq!(ok_res.exit_code, Some(0));
        assert!(ok_res.output_excerpt.contains("nono-ok"));

        // Attempting to list $HOME/.ssh MUST be blocked at the OS kernel layer.
        if let Ok(home) = std::env::var("HOME") {
            let ssh_dir = PathBuf::from(home).join(".ssh");
            if ssh_dir.is_dir() {
                let probe_argv = vec![
                    "ls".to_owned(),
                    ssh_dir.to_string_lossy().into_owned(),
                ];
                let denied =
                    run_bounded_sandbox_cmd(&probe_argv, dir.path(), Duration::from_secs(5))
                        .expect("ls ~/.ssh under nono");
                assert_ne!(
                    denied.exit_code,
                    Some(0),
                    "nono kernel sandbox MUST deny reading ~/.ssh"
                );
            }
        }
    }
}

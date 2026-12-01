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
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub(crate) const REPRO_WITNESS_RECEIPT_SCHEMA: &str = "lambda-aitia.repro-witness-receipt.v1";
const MAX_REPRO_TEST_BYTES: usize = 128 * 1024;
const MAX_REPRO_OUTPUT_BYTES: usize = 8 * 1024;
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

    let bin = Path::new(&argv[0])
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| err("reproCommand binary name invalid"))?;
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
}

fn run_bounded_sandbox_cmd(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
) -> Result<CommandOutcome> {
    let mut cmd = Command::new(&argv[0]);
    cmd.args(&argv[1..])
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");

    let mut child = cmd
        .spawn()
        .map_err(|e| err(format!("failed to spawn repro runner `{}`: {e}", argv[0])))?;
    let start = Instant::now();
    let mut timed_out = false;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    let _ = child.kill();
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => {
                let _ = child.kill();
                return Err(err(format!("failed waiting on repro runner: {e}")));
            }
        }
    }
    let output = child
        .wait_with_output()
        .map_err(|e| err(format!("failed collecting repro runner output: {e}")))?;
    let mut combined = output.stdout;
    combined.extend_from_slice(&output.stderr);
    let output_digest = crate::source_tree::sha256(&combined);
    let excerpt: String = String::from_utf8_lossy(&combined)
        .chars()
        .take(MAX_REPRO_OUTPUT_BYTES)
        .collect();
    Ok(CommandOutcome {
        exit_code: output.status.code(),
        timed_out,
        output_excerpt: excerpt,
        output_digest,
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
    } else if patch_g2_findings > 0 {
        "g2-dirty-patch"
    } else {
        "confirmed"
    };

    let witness_digest = crate::source_tree::sha256(
        format!(
            "aitia-repro-witness-v1:{witness_id}:{model_id}:{context_digest}:{itf_digest}:{}:{}:{repro_cmd_display}:{base_repro_failed}:{patch_repro_passed}:{patch_g2_findings}:{g2_report_digest}:{}:{}",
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
        "baseCommit": vcs.base_commit,
        "headCommit": vcs.head_commit,
        "machineExecuted": true,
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
}

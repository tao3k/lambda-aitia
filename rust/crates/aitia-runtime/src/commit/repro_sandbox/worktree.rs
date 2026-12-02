// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Isolated detached Git worktree guard, safe path/digest validators, and patch injection.

use std::fs;
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use crate::commit::{Result, err};

static SANDBOX_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) struct IsolatedWorktreeGuard {
    repo_dir: PathBuf,
    worktree_dir: PathBuf,
}

impl IsolatedWorktreeGuard {
    pub(super) fn create(repo_dir: &Path, commit_oid: &str, tag: &str) -> Result<Self> {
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
        #[cfg(unix)]
        mount_readonly_dep_links(repo_dir, &worktree_dir);
        Ok(Self {
            repo_dir: repo_dir.to_path_buf(),
            worktree_dir,
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.worktree_dir
    }
}

#[cfg(unix)]
fn mount_readonly_dep_links(repo_dir: &Path, worktree_dir: &Path) {
    for dir_name in ["node_modules", ".venv"] {
        let src = repo_dir.join(dir_name);
        let dst = worktree_dir.join(dir_name);
        if dst.exists() || dst.symlink_metadata().is_ok() {
            continue;
        }
        let Ok(meta) = fs::symlink_metadata(&src) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_dir() {
            continue;
        }
        if let Ok(canon) = fs::canonicalize(&src) {
            let _ = std::os::unix::fs::symlink(&canon, &dst);
        }
    }
}

impl Drop for IsolatedWorktreeGuard {
    fn drop(&mut self) {
        for dir_name in ["node_modules", ".venv"] {
            let dep_link = self.worktree_dir.join(dir_name);
            if dep_link
                .symlink_metadata()
                .is_ok_and(|m| m.file_type().is_symlink())
            {
                let _ = fs::remove_file(&dep_link);
            }
        }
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

pub(super) fn validate_safe_identifier(raw: &str, label: &str) -> Result<String> {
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

pub(super) fn validate_sha256(raw: &str, label: &str) -> Result<String> {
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

pub(super) fn validate_safe_rel_path(raw: &str) -> Result<PathBuf> {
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

pub(super) fn apply_patch_to_worktree(worktree_dir: &Path, patch: &str) -> Result<()> {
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

pub(super) fn inject_repro_test_file(
    worktree_dir: &Path,
    rel_path: &Path,
    source: &str,
) -> Result<()> {
    let dest = worktree_dir.join(rel_path);
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| err(format!("failed creating parent dirs for repro test: {e}")))?;
    }
    fs::write(&dest, source)
        .map_err(|e| err(format!("failed writing injected repro test: {e}")))?;
    Ok(())
}

pub(super) fn verify_external_vault_outside_repo(
    vault_dir: &Path,
    repo_dir: &Path,
) -> Result<PathBuf> {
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

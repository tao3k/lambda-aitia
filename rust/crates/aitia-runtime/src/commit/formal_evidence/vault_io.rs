// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Ephemeral sidecar vault confinement, artifact archiving, and bounded tool execution.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicU64;
use std::time::{Duration, Instant};

use serde_json::Value;

pub(super) static QUINT_VAULT_COUNTER: AtomicU64 = AtomicU64::new(1);
pub(super) const MAX_QUINT_OVERLAY_BYTES: usize = 128 * 1024;
pub(super) const QUINT_TIMEOUT_SECS: u64 = 45;

pub(super) struct EphemeralVaultDir(pub(super) PathBuf);

impl Drop for EphemeralVaultDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(super) fn canonicalize_or_parent_path(path: &Path) -> std::io::Result<PathBuf> {
    if path.exists() {
        return fs::canonicalize(path);
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let canon_parent = canonicalize_or_parent_path(parent)?;
    match path.file_name() {
        Some(name) => Ok(canon_parent.join(name)),
        None => Ok(canon_parent),
    }
}

pub(super) fn verify_vault_outside_repo(
    vault_dir: &Path,
    repo_dir: &Path,
) -> std::result::Result<PathBuf, String> {
    let canon_repo = fs::canonicalize(repo_dir)
        .map_err(|e| format!("Failed to canonicalize repo `{}`: {e}", repo_dir.display()))?;
    let canon_vault = canonicalize_or_parent_path(vault_dir).map_err(|e| {
        format!(
            "Failed to canonicalize vaultDir `{}`: {e}",
            vault_dir.display()
        )
    })?;
    if canon_vault == canon_repo || canon_vault.starts_with(&canon_repo) {
        return Err(
            "Vault-outside-repo violation: overlay vaultDir must live strictly outside target Git repository"
                .to_owned(),
        );
    }
    Ok(canon_vault)
}

pub(super) fn persist_verified_overlay_artifact(
    vault_dir: &Path,
    model_id: &str,
    resolver_digest: &str,
    source: &str,
    receipt: &Value,
) -> std::result::Result<(String, String), String> {
    fs::create_dir_all(vault_dir).map_err(|e| {
        format!(
            "Failed to create external vaultDir `{}`: {e}",
            vault_dir.display()
        )
    })?;
    let short_digest: String = resolver_digest
        .strip_prefix("sha256:")
        .unwrap_or(resolver_digest)
        .chars()
        .take(16)
        .collect();
    let overlay_path = vault_dir.join(format!("{short_digest}.{model_id}"));
    let receipt_path = vault_dir.join(format!("{short_digest}.{model_id}.receipt.json"));
    fs::write(&overlay_path, source).map_err(|e| {
        format!(
            "Failed to write archived overlay `{}`: {e}",
            overlay_path.display()
        )
    })?;
    let receipt_text = serde_json::to_string_pretty(receipt)
        .map_err(|e| format!("Failed to serialize overlay receipt: {e}"))?;
    fs::write(&receipt_path, format!("{receipt_text}\n")).map_err(|e| {
        format!(
            "Failed to write archived receipt `{}`: {e}",
            receipt_path.display()
        )
    })?;
    Ok((
        overlay_path.to_string_lossy().into_owned(),
        receipt_path.to_string_lossy().into_owned(),
    ))
}

pub(super) fn run_bounded_tool_cmd(
    bin: &Path,
    args: &[&str],
    workdir: &Path,
    extra_env: &[(&str, &str)],
) -> std::io::Result<(bool, String)> {
    let mut cmd = Command::new(bin);
    cmd.args(args)
        .current_dir(workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("NODE_OPTIONS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn()?;
    let deadline = Instant::now() + Duration::from_secs(QUINT_TIMEOUT_SECS);
    loop {
        if let Some(_status) = child.try_wait()? {
            let output = child.wait_with_output()?;
            let mut combined = String::from_utf8_lossy(&output.stdout).into_owned();
            if !output.stderr.is_empty() {
                if !combined.is_empty() {
                    combined.push('\n');
                }
                combined.push_str(&String::from_utf8_lossy(&output.stderr));
            }
            return Ok((output.status.success(), combined));
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            return Ok((
                false,
                format!("formal verifier timed out after {QUINT_TIMEOUT_SECS}s"),
            ));
        }
        #[cfg(unix)]
        {
            let _ = rustix::event::poll(
                &mut [],
                Some(&rustix::event::Timespec {
                    tv_sec: 0,
                    tv_nsec: 25_000_000,
                }),
            );
        }
        #[cfg(not(unix))]
        {
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

pub(super) fn run_bounded_quint_cmd(
    quint_bin: &Path,
    args: &[&str],
    workdir: &Path,
) -> std::io::Result<(bool, String)> {
    run_bounded_tool_cmd(quint_bin, args, workdir, &[])
}

// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Ultra-thin Git-REV transport loader for the Deterministic Engineering
//! declarative `.org` verification catalog (`catalog/engineering-library.org`).
//!
//! Rust ONLY resolves the Git root / pinned REV (`DE_LIBRARY_ROOT`, `DE_LIBRARY_REV`,
//! or request `deLibraryRev`) and reads the raw `.org` bytes + SHA-256 digest.
//! 100% of `.org` parsing, natural-language trigger matching, and monitoring
//! projection runs in Scheme (`modules/gitops/de-org-catalog.ss`).

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

const DEFAULT_CATALOG_REL_PATH: &str = "catalog/engineering-library.org";
const RULE_ID_CONTRACT_REL_PATH: &str = "catalog/rule-id-contract.org";
const ORG_DOSSIER_CONTRACT_REL_PATH: &str = "catalog/org-dossier-contract.org";
const MAX_CATALOG_BYTES: usize = 262_144;

/// Raw `.org` DE library catalog + declarative contract snapshots resolved from a Git REV or live worktree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DynamicDeOrgCatalogSnapshot {
    pub(crate) org_text: String,
    pub(crate) library_rev: String,
    pub(crate) catalog_digest: String,
    pub(crate) catalog_source: String,
    pub(crate) rule_id_contract_org: Option<String>,
    pub(crate) org_dossier_contract_org: Option<String>,
}

fn resolve_de_library_root() -> Option<PathBuf> {
    if let Ok(root) = std::env::var("DE_LIBRARY_ROOT") {
        let p = PathBuf::from(root.trim());
        if p.is_dir() {
            return Some(p);
        }
    }
    if let Ok(quint_root) = std::env::var("DE_QUINT_MODELS_ROOT") {
        let p = PathBuf::from(quint_root.trim());
        if let Some(root) = p.parent().and_then(Path::parent)
            && root.is_dir()
        {
            return Some(root.to_path_buf());
        }
    }
    None
}

fn is_safe_git_rev(rev: &str) -> bool {
    !rev.is_empty()
        && rev.len() <= 128
        && !rev.starts_with('-')
        && rev
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-' | b'/' | b'^' | b'~'))
}

fn run_git_capture(root: &Path, args: &[&str]) -> Option<String> {
    let out = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    String::from_utf8(out.stdout).ok()
}

fn read_optional_org_from_worktree(root: &Path, rel_path: &str) -> Option<String> {
    let file_path = root.join(rel_path);
    let meta = std::fs::symlink_metadata(&file_path).ok()?;
    if meta.file_type().is_symlink()
        || !meta.is_file()
        || usize::try_from(meta.len()).ok()? > MAX_CATALOG_BYTES
    {
        return None;
    }
    std::fs::read_to_string(&file_path).ok()
}

fn read_optional_org_from_git(root: &Path, full_oid: &str, rel_path: &str) -> Option<String> {
    let blob_spec = format!("{full_oid}:{rel_path}");
    let text = run_git_capture(root, &["show", &blob_spec])?;
    if text.len() > MAX_CATALOG_BYTES {
        return None;
    }
    Some(text)
}

/// Resolve and cold-read `catalog/engineering-library.org` (plus optional
/// `catalog/rule-id-contract.org` and `catalog/org-dossier-contract.org`)
/// from `DE_LIBRARY_ROOT` at `requested_rev` (or `DE_LIBRARY_REV` env).
pub(crate) fn load_dynamic_de_org_catalog(
    requested_rev: Option<&str>,
) -> Option<DynamicDeOrgCatalogSnapshot> {
    let root = resolve_de_library_root()?;
    let env_rev = std::env::var("DE_LIBRARY_REV").ok();
    let effective_rev = requested_rev
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| env_rev.as_deref().map(str::trim).filter(|s| !s.is_empty()))
        .unwrap_or("WORKTREE");

    let (org_text, library_rev, catalog_source, rule_id_contract_org, org_dossier_contract_org) =
        if effective_rev.eq_ignore_ascii_case("WORKTREE") {
            let text = read_optional_org_from_worktree(&root, DEFAULT_CATALOG_REL_PATH)?;
            let rule_contract = read_optional_org_from_worktree(&root, RULE_ID_CONTRACT_REL_PATH);
            let dossier_contract =
                read_optional_org_from_worktree(&root, ORG_DOSSIER_CONTRACT_REL_PATH);
            let head_oid = run_git_capture(&root, &["rev-parse", "--short=12", "HEAD"])
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "worktree".to_owned());
            let dirty = run_git_capture(
                &root,
                &["status", "--porcelain=v1", "--", "catalog"],
            )
            .is_some_and(|s| !s.trim().is_empty());
            let rev_label = if dirty {
                format!("{head_oid}-worktree")
            } else {
                head_oid
            };
            (
                text,
                rev_label,
                format!("worktree:{DEFAULT_CATALOG_REL_PATH}"),
                rule_contract,
                dossier_contract,
            )
        } else {
            if !is_safe_git_rev(effective_rev) {
                return None;
            }
            let rev_spec = format!("{effective_rev}^{{commit}}");
            let full_oid = run_git_capture(&root, &["rev-parse", "--verify", &rev_spec])?
                .trim()
                .to_owned();
            if full_oid.is_empty() {
                return None;
            }
            let text = read_optional_org_from_git(&root, &full_oid, DEFAULT_CATALOG_REL_PATH)?;
            let rule_contract =
                read_optional_org_from_git(&root, &full_oid, RULE_ID_CONTRACT_REL_PATH);
            let dossier_contract =
                read_optional_org_from_git(&root, &full_oid, ORG_DOSSIER_CONTRACT_REL_PATH);
            let short_oid = &full_oid[..full_oid.len().min(12)];
            (
                text,
                short_oid.to_owned(),
                format!("git:{short_oid}:{DEFAULT_CATALOG_REL_PATH}"),
                rule_contract,
                dossier_contract,
            )
        };

    let catalog_digest = crate::source_tree::sha256(org_text.as_bytes());
    Some(DynamicDeOrgCatalogSnapshot {
        org_text,
        library_rev,
        catalog_digest,
        catalog_source,
        rule_id_contract_org,
        org_dossier_contract_org,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/de_library_loader.rs"]
mod tests;

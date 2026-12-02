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
const MAX_CATALOG_BYTES: usize = 262_144;

/// Raw `.org` DE library catalog snapshot resolved from a Git REV or live worktree.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct DynamicDeOrgCatalogSnapshot {
    pub(crate) org_text: String,
    pub(crate) library_rev: String,
    pub(crate) catalog_digest: String,
    pub(crate) catalog_source: String,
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

/// Resolve and cold-read `catalog/engineering-library.org` from `DE_LIBRARY_ROOT`
/// at `requested_rev` (or `DE_LIBRARY_REV` env).
///
/// - When `rev` is unset or `"WORKTREE"`, reads the live file from disk (instant
///   hot-reload with 0s rebuild) and annotates `library_rev` with `HEAD` (+ `-dirty`
///   if the catalog has uncommitted changes).
/// - When `rev` is a Git commit/ref/tag (e.g. `"HEAD"`, `"7ac2508"`, `"main"`),
///   resolves the exact commit OID via `git rev-parse --verify <rev>^{commit}` and
///   reads `<oid>:catalog/engineering-library.org` directly from the Git object DB.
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

    let (org_text, library_rev, catalog_source) =
        if effective_rev.eq_ignore_ascii_case("WORKTREE") {
            let file_path = root.join(DEFAULT_CATALOG_REL_PATH);
            let meta = std::fs::symlink_metadata(&file_path).ok()?;
            if meta.file_type().is_symlink()
                || !meta.is_file()
                || usize::try_from(meta.len()).ok()? > MAX_CATALOG_BYTES
            {
                return None;
            }
            let text = std::fs::read_to_string(&file_path).ok()?;
            let head_oid = run_git_capture(&root, &["rev-parse", "--short=12", "HEAD"])
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "worktree".to_owned());
            let dirty = run_git_capture(
                &root,
                &["status", "--porcelain=v1", "--", DEFAULT_CATALOG_REL_PATH],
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
            let blob_spec = format!("{full_oid}:{DEFAULT_CATALOG_REL_PATH}");
            let text = run_git_capture(&root, &["show", &blob_spec])?;
            if text.len() > MAX_CATALOG_BYTES {
                return None;
            }
            let short_oid = &full_oid[..full_oid.len().min(12)];
            (
                text,
                short_oid.to_owned(),
                format!("git:{short_oid}:{DEFAULT_CATALOG_REL_PATH}"),
            )
        };

    let catalog_digest = crate::source_tree::sha256(org_text.as_bytes());
    Some(DynamicDeOrgCatalogSnapshot {
        org_text,
        library_rev,
        catalog_digest,
        catalog_source,
    })
}

#[cfg(test)]
#[path = "../../tests/unit/de_library_loader.rs"]
mod tests;

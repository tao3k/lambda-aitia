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
const MAX_PROJECT_DE_CONFIG_BYTES: usize = 65_536;

/// Raw target-project DE configuration snapshot (Layer 2 in NixOS precedence:
/// `DE Defaults (enable: #f)` < `Target Project Config` < `AI Runtime Overlay`).
/// Rust ONLY cold-reads bounded raw text; Scheme parses, merges, and validates.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct TargetProjectDeConfig {
    pub(crate) format: &'static str,
    pub(crate) source_rel_path: &'static str,
    pub(crate) raw_text: String,
}

/// Cold-read an optional target-project DE configuration file from `repo_dir`
/// (read-only, symlink-safe, bounded `<= 64 KiB`, zero repo mutation).
pub(crate) fn load_target_project_de_config(repo_dir: &Path) -> Option<TargetProjectDeConfig> {
    const CANDIDATES: &[(&str, &str)] = &[
        (".aitia/de-config.org", "org"),
        ("de-config.org", "org"),
        (".aitia/de-config.sexp", "sexp"),
        ("de-config.sexp", "sexp"),
        (".aitia/de-config.json", "json"),
        ("de-config.json", "json"),
    ];
    for &(rel_path, format) in CANDIDATES {
        let file_path = repo_dir.join(rel_path);
        let Ok(meta) = std::fs::symlink_metadata(&file_path) else {
            continue;
        };
        if meta.file_type().is_symlink() || !meta.is_file() {
            continue;
        }
        let Ok(len) = usize::try_from(meta.len()) else {
            continue;
        };
        if len == 0 || len > MAX_PROJECT_DE_CONFIG_BYTES {
            continue;
        }
        if let Ok(raw_text) = std::fs::read_to_string(&file_path) {
            return Some(TargetProjectDeConfig {
                format,
                source_rel_path: rel_path,
                raw_text,
            });
        }
    }
    None
}

fn bound_token_to_max_steps(text: &str) -> Option<u32> {
    let lower = text.to_ascii_lowercase();
    if lower.contains("bound.exhaustive") {
        Some(24)
    } else if lower.contains("bound.deep") {
        Some(16)
    } else if lower.contains("bound.standard") {
        Some(10)
    } else if lower.contains("bound.quick") {
        Some(6)
    } else {
        None
    }
}

/// Pure transport helper extracting the declarative `quint.bound` max-steps
/// ceiling (AI overlay > project config) for `run_ephemeral_quint_overlay`.
pub(crate) fn extract_quint_bound_max_steps_hint(
    req: &serde_json::Value,
    project_cfg: Option<&TargetProjectDeConfig>,
) -> Option<u32> {
    if let Some(b) = req.get("quintBound").and_then(serde_json::Value::as_str)
        && let Some(steps) = bound_token_to_max_steps(b)
    {
        return Some(steps);
    }
    for key in ["deConfigSexp", "deConfigOrg"] {
        if let Some(s) = req.get(key).and_then(serde_json::Value::as_str)
            && let Some(steps) = bound_token_to_max_steps(s)
        {
            return Some(steps);
        }
    }
    if let Some(cfg) = req.get("deConfig") {
        let serialized = cfg.to_string();
        if let Some(steps) = bound_token_to_max_steps(&serialized) {
            return Some(steps);
        }
    }
    project_cfg.and_then(|p| bound_token_to_max_steps(&p.raw_text))
}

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

const MAX_FORMAL_LIB_EXCERPT_LINES: usize = 90;
const MAX_FORMAL_LIB_EXCERPT_BYTES: usize = 6144;

fn read_bounded_source_excerpt(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 262_144 {
        return None;
    }
    let raw = std::fs::read_to_string(path).ok()?;
    let mut out = String::new();
    for (idx, line) in raw.lines().enumerate() {
        if idx >= MAX_FORMAL_LIB_EXCERPT_LINES || out.len() + line.len() + 1 > MAX_FORMAL_LIB_EXCERPT_BYTES {
            break;
        }
        if idx > 0 {
            out.push('\n');
        }
        out.push_str(line);
    }
    (!out.is_empty()).then_some(out)
}

/// Pure thin I/O reader: fetches bounded header excerpts of `.qnt` and `.lean`
/// library files referenced by `catalog_org_text` (plus core DE Lean bases)
/// without performing any semantic parsing or policy decisions in Rust.
/// Scheme (`progressive-library-mount.ss`) owns 100% of module selection,
/// signature extraction, progressive gating, and Org rendering.
pub(crate) fn load_formal_library_source_excerpts(catalog_org_text: &str) -> Vec<serde_json::Value> {
    let de_root = resolve_de_library_root();
    let quint_root = std::env::var_os("DE_QUINT_MODELS_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| de_root.as_ref().map(|r| r.join("packages/quint-models")));
    let lean_root = std::env::var_os("DE_LEAN_MODELS_ROOT")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .or_else(|| de_root.as_ref().map(|r| r.join("packages/lean-models")));

    let mut quint_keys = std::collections::BTreeSet::new();
    let mut lean_keys = std::collections::BTreeSet::new();
    for core in [
        "DeterministicEngineering.Core.Budget",
        "DeterministicEngineering.Core.Conservation",
        "DeterministicEngineering.Core.Transport",
    ] {
        lean_keys.insert(core.to_owned());
    }
    for line in catalog_org_text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix(":QUINT_IMPORT_PATH:") {
            let k = rest.trim();
            if k.starts_with("./de-library/") && !k.contains("..") {
                quint_keys.insert(k.to_owned());
            }
        } else if let Some(rest) = trimmed.strip_prefix(":LEAN_MODULE:") {
            let k = rest.trim();
            if k.starts_with("DeterministicEngineering.") && !k.contains("..") {
                lean_keys.insert(k.to_owned());
            }
        }
    }

    let mut out = Vec::new();
    if let Some(qroot) = quint_root.filter(|p| p.is_dir()) {
        for key in quint_keys {
            if let Some(rel) = key.strip_prefix("./de-library/") {
                let file_path = qroot.join(format!("{rel}.qnt"));
                if let Some(text) = read_bounded_source_excerpt(&file_path) {
                    out.push(serde_json::json!({ "key": key, "text": text }));
                }
            }
        }
    }
    if let Some(lroot) = lean_root.filter(|p| p.is_dir()) {
        for key in lean_keys {
            let rel = key.replace('.', "/");
            let file_path = lroot.join(format!("{rel}.lean"));
            if let Some(text) = read_bounded_source_excerpt(&file_path) {
                out.push(serde_json::json!({ "key": key, "text": text }));
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "../../tests/unit/de_library_loader.rs"]
mod tests;

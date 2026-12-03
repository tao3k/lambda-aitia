// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Ultra-thin Rust `gix` + `jj-lib` transport adapter for the Scheme-driven POO Subdomain
//! Rule-Pack, DE G2 Anti-Defensive-Programming, and Temporal Causality engine
//! (`modules/gitops/diff-governance.ss`).
//!
//! Rust provides the native VCS ecosystem (`gix` repository/worktree/ref/OID resolution,
//! `jj-lib` workspace-cut observation, and SM32-neutralized diff capture) while Scheme POO +
//! ASCENT owns 100% of governance rules, subdomain rule packs, causal trajectories, and
//! temporal causality. Never grants execution authority (`actionAuthorized: false`).

#![forbid(unsafe_code)]

use super::{Result, err};
use crate::AitiaSession;
use serde_json::{Value, json};
use std::path::Path;

/// Read-only `gix` + `jj-lib` repository observation and unified diff capture across all active
/// surfaces, routed straight to the Scheme POO rule-pack & temporal causality engine.
///
/// Always audits `staged` (`git diff --cached`), `unstaged` (`git diff`), and — whenever
/// `base_ref != "HEAD"` and `!staged_only` — `base-ref` (`git diff <gix_base_commit>..HEAD`)
/// without silently skipping `base_ref` on dirty working trees.
pub(crate) fn audit_git_repo_defense_with_packs(
    repo_dir: &Path,
    base_ref: &str,
    staged_only: bool,
    rule_packs: &[Value],
    funflow_receipts: &[Value],
    session_opt: Option<&AitiaSession>,
) -> Result<Value> {
    let vcs = aitia_jj::observe_vcs_sidecar_state(repo_dir, base_ref)
        .map_err(|e| err(format!("gix/jj-lib VCS observation failed: {e}")))?;

    let staged_diff =
        aitia_jj::read_sanitized_git_diff(repo_dir, &["diff", "--cached", "--unified=3"])
            .map_err(|e| err(e.to_string()))?;
    let unstaged_diff = if staged_only {
        String::new()
    } else {
        aitia_jj::read_sanitized_git_diff(repo_dir, &["diff", "--unified=3"])
            .map_err(|e| err(e.to_string()))?
    };
    let base_ref_diff = if !staged_only && vcs.base_commit != vcs.head_commit {
        let range = format!("{}..{}", vcs.base_commit, vcs.head_commit);
        aitia_jj::read_sanitized_git_diff(
            repo_dir,
            &[
                "diff",
                "--unified=3",
                &range,
                "--",
                ".",
                ":(exclude)src/bootstrap",
            ],
        )
        .map_err(|e| err(e.to_string()))?
    } else {
        String::new()
    };

    let request = json!({
        "baseRef": base_ref,
        "stagedOnly": staged_only,
        "stagedDiff": staged_diff,
        "unstagedDiff": unstaged_diff,
        "baseRefDiff": base_ref_diff,
        "rulePacks": rule_packs,
        "funflowReceipts": funflow_receipts,
    });
    let req_str = serde_json::to_string(&request)?;
    let raw_response = match session_opt {
        Some(session) => session
            .diff_defense_audit(req_str)
            .map_err(|e| err(format!("Scheme diff-defense audit failed: {e}")))?,
        None => {
            let session = AitiaSession::start()
                .map_err(|e| err(format!("Failed to attach to AITIA Scheme session: {e}")))?;
            session
                .diff_defense_audit(req_str)
                .map_err(|e| err(format!("Scheme diff-defense audit failed: {e}")))?
        }
    };

    let mut report: Value = serde_json::from_str(&raw_response)?;
    let digest =
        crate::source_tree::sha256(serde_json::to_string(&report["repairPacket"])?.as_bytes());
    if let Some(obj) = report.as_object_mut() {
        obj.insert("vcsObservation".to_owned(), serde_json::to_value(&vcs)?);
        obj.insert("reportDigest".to_owned(), json!(digest));
        obj.insert("actionAuthorized".to_owned(), json!(false));
    }
    Ok(report)
}

/// Built-in default NASA NPR 7150.2D + DE sidecar profile for zero-config LLM interaction.
pub(crate) fn default_sidecar_profile_json(repo_dir: &Path) -> String {
    let target_repo = repo_dir
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("external-repo");
    json!({
        "schema": "lambda-aitia.sidecar-profile.v1",
        "targetRepo": target_repo,
        "nasaProfile": "nasa/sdlc/npr-7150.2d",
        "requiredAuditLenses": ["correctness", "security", "api-regression", "nasa-swe146"],
        "forbiddenUpstreamPrefixes": [".agents/aita/", ".aitia/"],
        "commitConvention": "conventional-commits",
        "allowAuditTrailer": false,
        "epoch": 1,
    })
    .to_string()
}

/// Convenience entry point using core DE G2 rules with no extra subdomain rule packs.
pub(crate) fn audit_git_repo_defense(
    repo_dir: &Path,
    base_ref: &str,
    staged_only: bool,
) -> Result<Value> {
    audit_git_repo_defense_with_packs(repo_dir, base_ref, staged_only, &[], &[], None)
}

fn extract_sexp_clause_str(sexp: &str, clause: &str) -> Option<String> {
    let needle = format!("({clause} \"");
    let start = sexp.find(&needle)? + needle.len();
    let rest = &sexp[start..];
    let end = rest.find('"')?;
    let val = &rest[..end];
    if val.is_empty() {
        None
    } else {
        Some(val.to_owned())
    }
}

fn merge_validated_focus_paths(
    req: &Value,
    repo_dir: &Path,
    changed_paths: &mut std::collections::BTreeSet<String>,
) -> Result<Vec<String>> {
    let Some(raw_arr) = req.get("focusPaths").and_then(Value::as_array) else {
        return Ok(Vec::new());
    };
    if raw_arr.len() > 64 {
        return Err(err("focusPaths exceeds 64-path safety bound"));
    }
    let repo_canon = std::fs::canonicalize(repo_dir)
        .map_err(|e| err(format!("failed canonicalizing repo for focusPaths: {e}")))?;
    let mut accepted = Vec::with_capacity(raw_arr.len());
    for item in raw_arr {
        let raw = item
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| err("focusPaths entries must be non-empty strings"))?;
        if raw.starts_with('/') || raw.contains('\\') || raw.contains("..") {
            return Err(err(format!(
                "Refused unsafe focusPath `{raw}` (must be repo-relative without traversal)"
            )));
        }
        let full = repo_dir.join(raw);
        let meta = std::fs::symlink_metadata(&full).map_err(|_| {
            err(format!(
                "Refused focusPath `{raw}`: path does not exist inside target repo"
            ))
        })?;
        if meta.file_type().is_symlink() || !meta.is_file() {
            return Err(err(format!(
                "Refused focusPath `{raw}`: must be a regular non-symlink file"
            )));
        }
        let canon = std::fs::canonicalize(&full)
            .map_err(|e| err(format!("failed canonicalizing focusPath `{raw}`: {e}")))?;
        if !canon.starts_with(&repo_canon) {
            return Err(err(format!(
                "Refused focusPath `{raw}`: escapes target repository root"
            )));
        }
        changed_paths.insert(raw.to_owned());
        accepted.push(raw.to_owned());
    }
    Ok(accepted)
}

fn discover_cargo_workspace_members(repo_dir: &Path) -> Vec<String> {
    let cargo_toml = repo_dir.join("Cargo.toml");
    let Ok(meta) = std::fs::symlink_metadata(&cargo_toml) else {
        return Vec::new();
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 131_072 {
        return Vec::new();
    }
    let Ok(raw) = std::fs::read_to_string(&cargo_toml) else {
        return Vec::new();
    };
    let mut in_workspace = false;
    let mut in_members = false;
    let mut members = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && !trimmed.starts_with("[[") {
            in_workspace = trimmed == "[workspace]";
            in_members = false;
            continue;
        }
        if !in_workspace {
            continue;
        }
        let scan_part = if !in_members && trimmed.starts_with("members") && trimmed.contains('[') {
            in_members = true;
            trimmed.split_once('[').map_or("", |(_, rest)| rest)
        } else if in_members {
            trimmed
        } else {
            continue;
        };
        let mut rest = scan_part;
        while let Some(open) = rest.find('"') {
            let after_open = &rest[open + 1..];
            let Some(close) = after_open.find('"') else {
                break;
            };
            let entry = after_open[..close].trim();
            if !entry.is_empty() && !entry.contains("..") && members.len() < 64 {
                members.push(entry.to_owned());
            }
            rest = &after_open[close + 1..];
        }
        if scan_part.contains(']') {
            in_members = false;
        }
    }
    members
}

/// Single-entry progressive FunFlow Choice review step (`aitia review` / gRPC `StepReview`).
///
/// Observes the repository natively via `gix` + `jj-lib`, reads sanitized diff surfaces and
/// changed paths, binds a deterministic `contextDigest`, and delegates progressive FunFlow
/// Choice frontier derivation + native ASCENT Finite-Choice solving + declarative S-expr
/// plan validation to Scheme (`gitops-review-flow-step`).
pub(crate) fn run_review_flow_step_json(
    req: &Value,
    session_opt: Option<&AitiaSession>,
) -> Result<Value> {
    let plan_sexp = req["planSexp"].as_str();
    let repo_hint = req["repo"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| plan_sexp.and_then(|s| extract_sexp_clause_str(s, "repo")))
        .unwrap_or_else(|| ".".to_owned());
    let repo_dir = Path::new(&repo_hint);
    let base_ref = req["baseRef"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .or_else(|| plan_sexp.and_then(|s| extract_sexp_clause_str(s, "base-ref")))
        .unwrap_or_else(|| "HEAD".to_owned());
    let staged_only = req["stagedOnly"].as_bool().unwrap_or(false);

    let vcs = aitia_jj::observe_vcs_sidecar_state(repo_dir, &base_ref)
        .map_err(|e| err(format!("gix/jj-lib VCS observation failed: {e}")))?;
    let target_repo = req["targetRepo"]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            Path::new(&vcs.workdir)
                .file_name()
                .and_then(|n| n.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("external-repo")
                .to_owned()
        });

    let staged_diff =
        aitia_jj::read_sanitized_git_diff(repo_dir, &["diff", "--cached", "--unified=3"])
            .map_err(|e| err(e.to_string()))?;
    let unstaged_diff = if staged_only {
        String::new()
    } else {
        aitia_jj::read_sanitized_git_diff(repo_dir, &["diff", "--unified=3"])
            .map_err(|e| err(e.to_string()))?
    };
    let base_ref_diff = if !staged_only && vcs.base_commit != vcs.head_commit {
        let range = format!("{}..{}", vcs.base_commit, vcs.head_commit);
        aitia_jj::read_sanitized_git_diff(
            repo_dir,
            &[
                "diff",
                "--unified=3",
                &range,
                "--",
                ".",
                ":(exclude)src/bootstrap",
            ],
        )
        .map_err(|e| err(e.to_string()))?
    } else {
        String::new()
    };

    let status_out =
        aitia_jj::read_sanitized_git_diff(repo_dir, &["status", "--porcelain=v1", "-uall"])
            .map_err(|e| err(e.to_string()))?;
    let mut changed_paths: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    for line in status_out.lines() {
        if line.len() >= 4 {
            let raw = line[3..].trim();
            let clean = raw
                .rsplit_once(" -> ")
                .map_or(raw, |(_, dst)| dst)
                .trim_matches('"');
            if !clean.is_empty() {
                changed_paths.insert(clean.to_owned());
            }
        }
    }
    if vcs.base_commit != vcs.head_commit {
        let range = format!("{}..{}", vcs.base_commit, vcs.head_commit);
        let names = aitia_jj::read_sanitized_git_diff(repo_dir, &["diff", "--name-only", &range])
            .map_err(|e| err(e.to_string()))?;
        for line in names.lines() {
            let p = line.trim();
            if !p.is_empty() && !p.starts_with("src/bootstrap/") {
                changed_paths.insert(p.to_owned());
            }
        }
    }
    let focus_paths = merge_validated_focus_paths(req, repo_dir, &mut changed_paths)?;
    let files_vec: Vec<String> = changed_paths.into_iter().collect();
    let context_core = json!({
        "targetRepo": target_repo,
        "baseCommit": vcs.base_commit,
        "headCommit": vcs.head_commit,
        "changedPaths": files_vec,
        "focusPaths": focus_paths,
        "stagedDigest": crate::source_tree::sha256(staged_diff.as_bytes()),
        "unstagedDigest": crate::source_tree::sha256(unstaged_diff.as_bytes()),
        "baseRefDigest": crate::source_tree::sha256(base_ref_diff.as_bytes()),
    });
    let context_digest =
        crate::source_tree::sha256(serde_json::to_string(&context_core)?.as_bytes());

    let mut payload = req.as_object().cloned().unwrap_or_default();
    payload.insert("repo".to_owned(), json!(repo_hint));
    payload.insert("targetRepo".to_owned(), json!(target_repo));
    payload.insert("baseRef".to_owned(), json!(base_ref));
    payload.insert("contextDigest".to_owned(), json!(context_digest));
    payload.insert("changedPaths".to_owned(), json!(files_vec));
    payload.insert("stagedDiff".to_owned(), json!(staged_diff));
    payload.insert("unstagedDiff".to_owned(), json!(unstaged_diff));
    payload.insert("baseRefDiff".to_owned(), json!(base_ref_diff));

    // Cold-read native Yuanxu `(yuanxu! ...)` project declaration from `init.ss`
    // (regular non-symlink file, <= 128 KiB, zero eval) when not passed explicitly.
    // Skip non-DE project-internal `:test-dir` loaders (e.g. standalone Gerbil packages
    // loading `./src`) so DE `auto-signal` + `focusPaths` still activate cleanly.
    if payload
        .get("yuanxuInitSexp")
        .and_then(Value::as_str)
        .is_none_or(|s| s.trim().is_empty())
    {
        let init_path = repo_dir.join("init.ss");
        if let Ok(meta) = std::fs::symlink_metadata(&init_path)
            && !meta.file_type().is_symlink()
            && meta.is_file()
            && meta.len() <= 131_072
            && let Ok(raw) = std::fs::read_to_string(&init_path)
            && raw.contains("(yuanxu!")
            && (!raw.contains(":test-dir") || raw.contains("deterministic-engineering"))
        {
            payload.insert("yuanxuInitSexp".to_owned(), json!(raw));
            payload.insert("yuanxuInitSource".to_owned(), json!("init.ss"));
        }
    }

    // Dynamically cold-load the Deterministic Engineering `.org` library catalog
    // from `DE_LIBRARY_ROOT` at `deLibraryRev` / `DE_LIBRARY_REV` (zero rebuild!).
    // Rust ONLY reads the raw `.org` bytes + resolved Git OID; Scheme parses & matches.
    let de_catalog_snapshot = if payload
        .get("deCatalogOrgText")
        .and_then(Value::as_str)
        .is_none_or(|s| s.trim().is_empty())
    {
        let requested_rev = req.get("deLibraryRev").and_then(Value::as_str);
        super::de_library_loader::load_dynamic_de_org_catalog(requested_rev)
    } else {
        None
    };
    if let Some(ref snap) = de_catalog_snapshot {
        payload.insert("deCatalogOrgText".to_owned(), json!(snap.org_text));
        payload.insert("deLibraryRev".to_owned(), json!(snap.library_rev));
        payload.insert("deCatalogDigest".to_owned(), json!(snap.catalog_digest));
        payload.insert("deCatalogSource".to_owned(), json!(snap.catalog_source));
        if let Some(ref rc) = snap.rule_id_contract_org {
            payload.insert("deRuleIdContractOrgText".to_owned(), json!(rc));
        }
        if let Some(ref dc) = snap.org_dossier_contract_org {
            payload.insert("deOrgDossierContractOrgText".to_owned(), json!(dc));
        }
        if !payload.contains_key("formalLibrarySources") {
            let excerpts =
                super::de_library_loader::load_formal_library_source_excerpts(&snap.org_text);
            if !excerpts.is_empty() {
                payload.insert("formalLibrarySources".to_owned(), Value::Array(excerpts));
            }
        }
    }

    // Cold-sample bounded production source files for Scheme's deterministic
    // repo-wide AI Anti-Defensive-Programming (ADP) & Nine-Pillar Metrics engine.
    if !payload.contains_key("repoSourceSamples") {
        let samples = super::repo_source_sampler::sample_repo_sources_for_adp(
            repo_dir,
            &focus_paths,
            &files_vec,
        );
        if !samples.is_empty() {
            payload.insert("repoSourceSamples".to_owned(), Value::Array(samples));
        }
    }

    let archive_vault = req
        .get("vaultDir")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|dir| (Path::new(dir), repo_dir));

    // Cold-read optional target-project NixOS-style DE config (Layer 2:
    // DE defaults < Project config < AI runtime overlay; zero repo mutation).
    let project_de_cfg = if !payload.contains_key("projectDeConfigOrg")
        && !payload.contains_key("projectDeConfigSexp")
        && !payload.contains_key("projectDeConfig")
    {
        super::de_library_loader::load_target_project_de_config(repo_dir)
    } else {
        None
    };
    if let Some(ref pcfg) = project_de_cfg {
        payload.insert(
            "projectDeConfigSource".to_owned(),
            json!(pcfg.source_rel_path),
        );
        match pcfg.format {
            "org" => {
                payload.insert("projectDeConfigOrg".to_owned(), json!(pcfg.raw_text));
            }
            "sexp" => {
                payload.insert("projectDeConfigSexp".to_owned(), json!(pcfg.raw_text));
            }
            "json" => {
                payload.insert("projectDeConfig".to_owned(), json!(pcfg.raw_text));
            }
            _ => {}
        }
    }

    // Machine-execute optional LLM-authored Quint 0.33 ephemeral overlay strictly inside an
    // isolated sidecar vault and bind its verified result into Scheme ASCENT (fail-closed!).
    let quint_bound_steps = super::de_library_loader::extract_quint_bound_max_steps_hint(
        req,
        project_de_cfg.as_ref(),
    );
    let overlay_exec = req
        .get("quintOverlaySource")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|source| {
            let name = req.get("quintOverlayName").and_then(Value::as_str);
            super::formal_evidence::run_ephemeral_quint_overlay_with_bound(
                source,
                name,
                &context_digest,
                archive_vault,
                quint_bound_steps,
            )
        });
    if let Some(ref exec) = overlay_exec {
        if exec["passed"].as_bool() == Some(true)
            && exec["countermodelVerified"].as_bool() == Some(true)
        {
            let entry = json!({
                "modelId": exec["modelId"],
                "mode": "ephemeral-ai-overlay",
                "libraryPackage": exec["libraryPackage"],
                "resolverDigest": exec["resolverDigest"],
                "contextDigest": context_digest,
                "countermodelVerified": true,
                "proofClean": true,
                "passed": true,
                "storedInSidecarVault": true,
            });
            match payload
                .get_mut("formalModels")
                .and_then(Value::as_array_mut)
            {
                Some(arr) => arr.push(entry),
                None => {
                    payload.insert("formalModels".to_owned(), json!([entry]));
                }
            }
        } else {
            let oracle_tag = exec
                .get("pendingOracle")
                .and_then(Value::as_str)
                .unwrap_or("quint-ephemeral-overlay-failed");
            match payload
                .get_mut("pendingOracles")
                .and_then(Value::as_array_mut)
            {
                Some(arr) => arr.push(json!(oracle_tag)),
                None => {
                    payload.insert("pendingOracles".to_owned(), json!([oracle_tag]));
                }
            }
        }
    }

    // Machine-execute optional LLM-authored Lean 4 ephemeral overlay strictly inside an
    // isolated sidecar vault via the Lean 4 kernel and bind its verified result into Scheme ASCENT.
    let lean_overlay_exec = req
        .get("leanOverlaySource")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|source| {
            let name = req.get("leanOverlayName").and_then(Value::as_str);
            super::formal_evidence::run_ephemeral_lean_overlay(
                source,
                name,
                &context_digest,
                archive_vault,
            )
        });
    if let Some(ref exec) = lean_overlay_exec {
        if exec["passed"].as_bool() == Some(true)
            && exec["proofClean"].as_bool() == Some(true)
            && exec["countermodelVerified"].as_bool() == Some(true)
        {
            let entry = json!({
                "modelId": exec["modelId"],
                "mode": "ephemeral-ai-overlay",
                "libraryPackage": exec["libraryPackage"],
                "resolverDigest": exec["resolverDigest"],
                "contextDigest": context_digest,
                "countermodelVerified": true,
                "proofClean": true,
                "passed": true,
                "storedInSidecarVault": true,
            });
            match payload
                .get_mut("formalModels")
                .and_then(Value::as_array_mut)
            {
                Some(arr) => arr.push(entry),
                None => {
                    payload.insert("formalModels".to_owned(), json!([entry]));
                }
            }
        } else {
            let oracle_tag = exec
                .get("pendingOracle")
                .and_then(Value::as_str)
                .unwrap_or("lean-ephemeral-overlay-failed");
            match payload
                .get_mut("pendingOracles")
                .and_then(Value::as_array_mut)
            {
                Some(arr) => arr.push(json!(oracle_tag)),
                None => {
                    payload.insert("pendingOracles".to_owned(), json!([oracle_tag]));
                }
            }
        }
    }

    // Machine-execute optional deterministic repro witness specs inside isolated Git worktrees
    // audited by Aitia's native Gerbil Scheme G2 engine, injecting the signed receipts into ASCENT.
    let repro_specs: Vec<Value> = match req.get("reproWitnessSpecs") {
        Some(Value::Array(arr)) => arr.clone(),
        Some(Value::String(raw)) if !raw.trim().is_empty() => {
            serde_json::from_str::<Vec<Value>>(raw)
                .map_err(|e| err(format!("Invalid reproWitnessSpecs JSON array: {e}")))?
        }
        _ => Vec::new(),
    };
    let mut repro_sandbox_executions: Vec<Value> = Vec::with_capacity(repro_specs.len());
    let live_itf_digest = overlay_exec
        .as_ref()
        .and_then(|e| e.get("itfTraceDigest"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    let live_model_id = overlay_exec
        .as_ref()
        .and_then(|e| e.get("modelId"))
        .and_then(Value::as_str)
        .map(str::to_owned);
    for mut spec in repro_specs {
        if let Some(obj) = spec.as_object_mut() {
            obj.insert("repo".to_owned(), json!(repo_hint));
            obj.insert("baseRef".to_owned(), json!(base_ref));
            obj.insert("contextDigest".to_owned(), json!(context_digest));
            if let Some(vault) = req.get("vaultDir").and_then(Value::as_str)
                && !obj.contains_key("vaultDir")
            {
                obj.insert("vaultDir".to_owned(), json!(vault));
            }
            if !obj.contains_key("itfTraceDigest")
                && let Some(ref d) = live_itf_digest
            {
                obj.insert("itfTraceDigest".to_owned(), json!(d));
            }
            if !obj.contains_key("modelId")
                && let Some(ref m) = live_model_id
            {
                obj.insert("modelId".to_owned(), json!(m));
            }
            if !obj.contains_key("reproSandbox")
                && !obj.contains_key("reproLimits")
                && let Some(rs) = req.get("reproSandbox").or_else(|| req.get("reproLimits"))
            {
                obj.insert("reproSandbox".to_owned(), rs.clone());
            }
        }
        let receipt = super::repro_sandbox::run_repro_witness_sandbox(&spec, session_opt)?;
        repro_sandbox_executions.push(receipt.clone());
        match payload
            .get_mut("reproWitnesses")
            .and_then(Value::as_array_mut)
        {
            Some(arr) => arr.push(receipt),
            None => {
                payload.insert("reproWitnesses".to_owned(), json!([receipt]));
            }
        }
    }

    // Machine-execute optional bidirectional Model<->Code runtime trace conformance specs
    // strictly inside isolated detached Git worktrees (zero mutation to target repo).
    let trace_specs: Vec<Value> = match req.get("traceConformanceSpecs") {
        Some(Value::Array(arr)) => arr.clone(),
        Some(Value::String(raw)) if !raw.trim().is_empty() => {
            serde_json::from_str::<Vec<Value>>(raw)
                .map_err(|e| err(format!("Invalid traceConformanceSpecs JSON array: {e}")))?
        }
        _ => Vec::new(),
    };
    let live_overlay_vars: Vec<String> = match overlay_exec
        .as_ref()
        .and_then(|e| e.get("itfVars"))
        .and_then(Value::as_array)
    {
        Some(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let live_itf_states: Vec<serde_json::Map<String, Value>> = match overlay_exec
        .as_ref()
        .and_then(|e| e.get("itfNormalizedStates"))
        .and_then(Value::as_array)
    {
        Some(arr) => arr.iter().filter_map(|v| v.as_object().cloned()).collect(),
        None => Vec::new(),
    };
    let mut trace_conformance_executions: Vec<Value> = Vec::with_capacity(trace_specs.len());
    for mut spec in trace_specs {
        if let Some(obj) = spec.as_object_mut() {
            obj.insert("repo".to_owned(), json!(repo_hint));
            obj.insert("baseRef".to_owned(), json!(base_ref));
            obj.insert("contextDigest".to_owned(), json!(context_digest));
            if !obj.contains_key("modelId")
                && let Some(ref m) = live_model_id
            {
                obj.insert("modelId".to_owned(), json!(m));
            }
            if !obj.contains_key("reproSandbox")
                && !obj.contains_key("reproLimits")
                && let Some(rs) = req.get("reproSandbox").or_else(|| req.get("reproLimits"))
            {
                obj.insert("reproSandbox".to_owned(), rs.clone());
            }
        }
        let receipt = super::repro_sandbox::run_trace_conformance_sandbox(
            &spec,
            &live_overlay_vars,
            &live_itf_states,
        )?;
        trace_conformance_executions.push(receipt);
    }

    let req_str = serde_json::to_string(&Value::Object(payload))?;
    let raw_response = match session_opt {
        Some(session) => session
            .review_flow_step(req_str)
            .map_err(|e| err(format!("Scheme review-flow step failed: {e}")))?,
        None => {
            let session = AitiaSession::start()
                .map_err(|e| err(format!("Failed to attach to AITIA Scheme session: {e}")))?;
            session
                .review_flow_step(req_str)
                .map_err(|e| err(format!("Scheme review-flow step failed: {e}")))?
        }
    };
    let cargo_workspace_members = discover_cargo_workspace_members(repo_dir);
    let mut out: Value = serde_json::from_str(&raw_response)?;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("vcsObservation".to_owned(), serde_json::to_value(&vcs)?);
        if !cargo_workspace_members.is_empty() {
            obj.insert(
                "cargoWorkspaceMembers".to_owned(),
                json!(cargo_workspace_members),
            );
        }
        if let Some(exec) = overlay_exec {
            obj.insert("formalOverlayExecution".to_owned(), exec);
        }
        if let Some(exec) = lean_overlay_exec {
            obj.insert("leanOverlayExecution".to_owned(), exec);
        }
        if !repro_sandbox_executions.is_empty() {
            obj.insert(
                "reproSandboxExecutions".to_owned(),
                json!(repro_sandbox_executions),
            );
        }
        if !trace_conformance_executions.is_empty() {
            obj.insert(
                "traceConformanceExecutions".to_owned(),
                json!(trace_conformance_executions),
            );
        }
        if let Some(ref snap) = de_catalog_snapshot {
            obj.insert("deLibraryRev".to_owned(), json!(snap.library_rev));
            obj.insert("deCatalogDigest".to_owned(), json!(snap.catalog_digest));
        }
        obj.insert("actionAuthorized".to_owned(), json!(false));
    }
    Ok(out)
}

/// Single-source-of-truth `ModelToolDefinition` JSON Schema projected directly from Scheme
/// (`gitops-review-tool-schema`), used by both `aitia review --tool-schema` and gRPC
/// `GetToolSchema` for Marlin Agent Core LLM tool registration.
pub(crate) fn get_review_tool_schema_json(session_opt: Option<&AitiaSession>) -> Result<Value> {
    let req_str = r#"{"toolSchemaOnly":true}"#.to_owned();
    let raw_response = match session_opt {
        Some(session) => session
            .review_flow_step(req_str)
            .map_err(|e| err(format!("Scheme review-tool-schema failed: {e}")))?,
        None => {
            let session = AitiaSession::start()
                .map_err(|e| err(format!("Failed to attach to AITIA Scheme session: {e}")))?;
            session
                .review_flow_step(req_str)
                .map_err(|e| err(format!("Scheme review-tool-schema failed: {e}")))?
        }
    };
    let mut out: Value = serde_json::from_str(&raw_response)?;
    if let Some(obj) = out.as_object_mut() {
        obj.insert("actionAuthorized".to_owned(), json!(false));
    }
    Ok(out)
}

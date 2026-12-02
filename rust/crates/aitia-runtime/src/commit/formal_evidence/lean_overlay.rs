// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Machine-executed ephemeral Lean 4 overlays with DE `.olean` library mounting
//! and Anti-Junk-Formalization gates.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use super::vault_io::{
    EphemeralVaultDir, MAX_QUINT_OVERLAY_BYTES, QUINT_VAULT_COUNTER,
    persist_verified_overlay_artifact, run_bounded_tool_cmd, verify_vault_outside_repo,
};

pub(super) fn resolve_de_lean_models_env() -> Option<(PathBuf, Vec<PathBuf>, Option<PathBuf>)> {
    let root =
        if let Some(explicit) = std::env::var_os("DE_LEAN_MODELS_ROOT").filter(|v| !v.is_empty()) {
            PathBuf::from(explicit)
        } else if let Some(home) = std::env::var_os("HOME") {
            let mut found = None;
            for rel in [
                "ghq/github.com/hardenedlinux/deterministic-engineering-qnt/packages/lean-models",
                "ghq/github.com/hardenedlinux/deterministic-engineering/packages/lean-models",
            ] {
                let cand = PathBuf::from(&home).join(rel);
                if cand.is_dir() {
                    found = Some(cand);
                    break;
                }
            }
            found?
        } else {
            return None;
        };
    let main_lib = root.join(".lake/build/lib/lean");
    if !main_lib.is_dir() {
        return None;
    }
    let mut search_paths = vec![main_lib];
    // Parse local path dependencies (`path = "..."`) from lakefile.toml (e.g. LeanPoo).
    if let Ok(lake_toml) = fs::read_to_string(root.join("lakefile.toml")) {
        for line in lake_toml.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("path")
                && let Some((_, val)) = rest.split_once('=')
            {
                let dep_rel = val.trim().trim_matches('"');
                if !dep_rel.is_empty() {
                    let dep_lib = root.join(dep_rel).join(".lake/build/lib/lean");
                    if dep_lib.is_dir() && !search_paths.iter().any(|p| p == &dep_lib) {
                        search_paths.push(dep_lib);
                    }
                }
            }
        }
    }
    // Resolve matching elan toolchain binary from `lean-toolchain` (e.g. leanprover/lean4:v4.34.0).
    let mut matched_lean_bin = None;
    if let Ok(tc_raw) = fs::read_to_string(root.join("lean-toolchain"))
        && let Some(home) = std::env::var_os("HOME")
    {
        let tc = tc_raw.trim();
        let dir_name = tc.replace('/', "--").replace(':', "---");
        let cand = PathBuf::from(home)
            .join(".elan/toolchains")
            .join(dir_name)
            .join("bin/lean");
        if cand.is_file() {
            matched_lean_bin = Some(cand);
        }
    }
    Some((root, search_paths, matched_lean_bin))
}

fn extract_lean_de_imports(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in source.lines() {
        let code = line.split("--").next().unwrap_or("").trim();
        if let Some(rest) = code.strip_prefix("import ") {
            let module = rest.split_whitespace().next().unwrap_or("");
            if (module.starts_with("DeterministicEngineering") || module.starts_with("LeanPoo"))
                && !out.iter().any(|m| m == module)
            {
                out.push(module.to_owned());
            }
        }
    }
    out
}

/// P4 / Anti-Junk-Formalization Gate for Lean 4 overlays (aligned with NeurIPS 2026
/// Guard-Aware Junk-Value Linter): rejects vacuous tautologies (`: True`, `: 0 = 0`,
/// `: 1 = 1`, `False ->` / `False →` antecedent collapse, and trivial `True.intro` proofs).
fn detect_lean_junk_formalization(source: &str) -> Vec<String> {
    let mut findings = Vec::new();
    for (idx, line) in source.lines().enumerate() {
        let code = line.split("--").next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        let line_no = idx + 1;
        if code.starts_with("theorem ") || code.starts_with("lemma ") {
            if code.contains(": True :=")
                || code.ends_with(": True")
                || code.contains(":= True.intro")
                || code.contains(":= trivial")
            {
                findings.push(format!("line {line_no}: vacuous `True` theorem"));
            }
            if code.contains(": 0 = 0") || code.contains(": 1 = 1") {
                findings.push(format!("line {line_no}: vacuous constant-identity theorem"));
            }
            if code.contains("False ->") || code.contains("False →") {
                findings.push(format!(
                    "line {line_no}: vacuous `False -> ...` ex-falso theorem"
                ));
            }
        }
    }
    findings
}

fn sanitize_lean_basename(raw: Option<&str>) -> String {
    let base = raw.unwrap_or("EphemeralOverlay.lean").trim();
    let stem = base.strip_suffix(".lean").unwrap_or(base);
    let cleaned: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .take(48)
        .collect();
    if cleaned.is_empty()
        || !cleaned
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic())
    {
        "EphemeralOverlay.lean".to_owned()
    } else {
        format!("{cleaned}.lean")
    }
}

fn extract_lean_extends(source: &str) -> Option<String> {
    for line in source.lines() {
        let trimmed = line.trim();
        let rest = trimmed
            .strip_prefix("-- @lean-extends")
            .or_else(|| trimmed.strip_prefix("// @lean-extends"));
        if let Some(r) = rest {
            let model = r.trim().split_whitespace().next().unwrap_or("");
            if !model.is_empty() {
                return Some(model.to_owned());
            }
        }
    }
    None
}

fn scan_lean_source_meta(source: &str) -> (Vec<String>, Vec<String>) {
    let mut theorems = Vec::new();
    let mut forbidden = Vec::new();
    for line in source.lines() {
        let code_part = line.split("--").next().unwrap_or("");
        let trimmed = code_part.trim();
        if trimmed.is_empty() {
            continue;
        }
        for tok in trimmed.split(|c: char| !c.is_ascii_alphanumeric() && c != '_') {
            if matches!(
                tok,
                "sorry"
                    | "admit"
                    | "sorryAx"
                    | "axiom"
                    | "unsafe"
                    | "native_decide"
                    | "implemented_by"
            ) && !forbidden.iter().any(|f| f == tok)
            {
                forbidden.push(tok.to_owned());
            }
        }
        if let Some(rest) = trimmed.strip_prefix("theorem ")
            && let Some(name) = rest
                .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '.')
                .next()
            && !name.is_empty()
        {
            theorems.push(name.to_owned());
        }
    }
    (theorems, forbidden)
}

fn resolve_lean_binary() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("AITIA_LEAN_BIN").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        let elan_lean = PathBuf::from(home).join(".elan/bin/lean");
        if elan_lean.is_file() {
            return Some(elan_lean);
        }
    }
    for candidate in [
        Path::new("/opt/homebrew/bin/lean"),
        Path::new("/usr/local/bin/lean"),
    ] {
        if candidate.is_file() {
            return Some(candidate.to_path_buf());
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("lean");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

/// Machine-execute an LLM-authored Lean 4 ephemeral overlay strictly inside an isolated
/// temporary sidecar vault (never touching the upstream Git repo) using the Lean 4 kernel,
/// rejecting `sorry`/`axiom`/`admit`/`unsafe`/`native_decide` and enforcing MR05 non-vacuous
/// `@countermodel` theorem verification. When `archive_vault` `(vault_dir, repo_dir)` is
/// supplied, enforces vault-outside-repo confinement and persists the verified `.lean` +
/// `.receipt.json` into `vault_dir`. Never grants execution authority (`actionAuthorized: false`).
pub(crate) fn run_ephemeral_lean_overlay(
    source: &str,
    overlay_name: Option<&str>,
    context_digest: &str,
    archive_vault: Option<(&Path, &Path)>,
) -> Value {
    let model_id = sanitize_lean_basename(overlay_name);
    let extends_model = extract_lean_extends(source);
    let source_digest = crate::source_tree::sha256(source.as_bytes());
    let cm_annotation = source.contains("@countermodel");
    let (theorems, forbidden_tokens) = scan_lean_source_meta(source);
    let imported_de_lean = extract_lean_de_imports(source);
    let junk_findings = detect_lean_junk_formalization(source);
    let cm_theorem_found = theorems
        .iter()
        .any(|t| t.to_ascii_lowercase().contains("countermodel"));

    let verified_vault = match archive_vault {
        Some((vault_dir, repo_dir)) => match verify_vault_outside_repo(vault_dir, repo_dir) {
            Ok(path) => Some(path),
            Err(reason) => {
                return json!({
                    "schema": "lambda-aitia.lean-overlay-execution.v1",
                    "modelId": model_id,
                    "extendsModel": extends_model,
                    "mode": "ephemeral-ai-overlay",
                    "libraryPackage": "@deterministic-engineering/lean-models",
                    "storedInSidecarVault": false,
                    "machineExecuted": false,
                    "proofClean": false,
                    "theoremCount": theorems.len(),
                    "theorems": theorems,
                    "countermodelAnnotationFound": cm_annotation,
                    "countermodelTheoremFound": cm_theorem_found,
                    "countermodelVerified": false,
                    "passed": false,
                    "resolverDigest": source_digest,
                    "contextDigest": context_digest,
                    "diagnostics": [reason],
                    "actionAuthorized": false,
                });
            }
        },
        None => None,
    };

    if source.len() > MAX_QUINT_OVERLAY_BYTES {
        return json!({
            "schema": "lambda-aitia.lean-overlay-execution.v1",
            "modelId": model_id,
            "extendsModel": extends_model,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/lean-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "proofClean": false,
            "theoremCount": theorems.len(),
            "theorems": theorems,
            "countermodelAnnotationFound": cm_annotation,
            "countermodelTheoremFound": cm_theorem_found,
            "countermodelVerified": false,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": ["Lean overlay source exceeds 128 KiB safety bound"],
            "actionAuthorized": false,
        });
    }

    if !forbidden_tokens.is_empty() {
        return json!({
            "schema": "lambda-aitia.lean-overlay-execution.v1",
            "modelId": model_id,
            "extendsModel": extends_model,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/lean-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "proofClean": false,
            "theoremCount": theorems.len(),
            "theorems": theorems,
            "countermodelAnnotationFound": cm_annotation,
            "countermodelTheoremFound": cm_theorem_found,
            "countermodelVerified": false,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": [format!(
                "Lean kernel fail-closed: forbidden proof-bypass token(s) rejected: {}",
                forbidden_tokens.join(", ")
            )],
            "actionAuthorized": false,
        });
    }

    if !junk_findings.is_empty() {
        return json!({
            "schema": "lambda-aitia.lean-overlay-execution.v1",
            "modelId": model_id,
            "extendsModel": extends_model,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/lean-models",
            "importedDeLibraryModules": imported_de_lean,
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "proofClean": false,
            "theoremCount": theorems.len(),
            "theorems": theorems,
            "countermodelAnnotationFound": cm_annotation,
            "countermodelTheoremFound": cm_theorem_found,
            "countermodelVerified": false,
            "junkFormalizationFindings": junk_findings,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": [format!(
                "P4/Junk-Formalization gate: vacuous or junk-value Lean theorem rejected: {}",
                junk_findings.join("; ")
            )],
            "actionAuthorized": false,
        });
    }

    let de_lean_env = resolve_de_lean_models_env();
    let lean_bin_opt = if !imported_de_lean.is_empty() {
        de_lean_env
            .as_ref()
            .and_then(|(_, _, matched)| matched.clone())
            .or_else(resolve_lean_binary)
    } else {
        resolve_lean_binary()
    };
    let Some(lean_bin) = lean_bin_opt else {
        return json!({
            "schema": "lambda-aitia.lean-overlay-execution.v1",
            "modelId": model_id,
            "extendsModel": extends_model,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/lean-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "pendingOracle": "lean",
            "proofClean": false,
            "theoremCount": theorems.len(),
            "theorems": theorems,
            "countermodelAnnotationFound": cm_annotation,
            "countermodelTheoremFound": cm_theorem_found,
            "countermodelVerified": false,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": ["PendingMethod: local `lean` binary unavailable (set AITIA_LEAN_BIN or install Lean 4)"],
            "actionAuthorized": false,
        });
    };

    let seq = QUINT_VAULT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let vault_dir =
        std::env::temp_dir().join(format!("aitia-lean-vault-{}-{seq}", std::process::id()));
    if let Err(e) = fs::create_dir_all(&vault_dir) {
        return json!({
            "schema": "lambda-aitia.lean-overlay-execution.v1",
            "modelId": model_id,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/lean-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "proofClean": false,
            "countermodelVerified": false,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": [format!("Failed to create isolated Lean sidecar vault: {e}")],
            "actionAuthorized": false,
        });
    }
    let _guard = EphemeralVaultDir(vault_dir.clone());
    let lean_path = vault_dir.join(&model_id);
    if let Err(e) = fs::write(&lean_path, source) {
        return json!({
            "schema": "lambda-aitia.lean-overlay-execution.v1",
            "modelId": model_id,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/lean-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "proofClean": false,
            "countermodelVerified": false,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": [format!("Failed to write Lean overlay in sidecar vault: {e}")],
            "actionAuthorized": false,
        });
    }

    let lean_str = lean_path.to_string_lossy().into_owned();
    let lean_path_env = de_lean_env.as_ref().and_then(|(_, paths, _)| {
        std::env::join_paths(paths)
            .ok()
            .and_then(|os| os.into_string().ok())
    });
    let de_library_mounted = lean_path_env.is_some();
    let extra_env: Vec<(&str, &str)> = match lean_path_env.as_deref() {
        Some(lp) => vec![("LEAN_PATH", lp)],
        None => Vec::new(),
    };
    let (kernel_ok, kernel_out) =
        run_bounded_tool_cmd(&lean_bin, &[&lean_str], &vault_dir, &extra_env)
            .unwrap_or_else(|e| (false, format!("failed to spawn lean kernel: {e}")));
    let mut diagnostics: Vec<String> = Vec::new();
    let kernel_mentions_sorry =
        kernel_out.contains("sorryAx") || kernel_out.contains("uses 'sorry'");
    if !kernel_ok || kernel_mentions_sorry {
        diagnostics.push(kernel_out.chars().take(1200).collect());
    }
    let has_pos_and_cm = theorems.len() >= 2 && cm_theorem_found;
    if kernel_ok && !cm_annotation {
        diagnostics.push(
            "MR05 fail-closed: add `-- @countermodel` annotation to prove non-vacuous Lean overlay"
                .to_owned(),
        );
    }
    if kernel_ok && !has_pos_and_cm {
        diagnostics.push(
            "MR05 fail-closed: Lean overlay must prove >= 2 theorems including at least one `*Countermodel*` negative-control theorem"
                .to_owned(),
        );
    }

    let proof_clean = kernel_ok && !kernel_mentions_sorry && forbidden_tokens.is_empty();
    let cm_verified = proof_clean && cm_annotation && has_pos_and_cm;
    let passed = cm_verified;
    let resolver_digest = crate::source_tree::sha256(
        format!("lean4-overlay-v1:{model_id}:{source_digest}").as_bytes(),
    );

    let mut out = json!({
        "schema": "lambda-aitia.lean-overlay-execution.v1",
        "modelId": model_id,
        "extendsModel": extends_model,
        "mode": "ephemeral-ai-overlay",
        "libraryPackage": "@deterministic-engineering/lean-models",
        "deLibraryMounted": de_library_mounted,
        "importedDeLibraryModules": imported_de_lean,
        "junkFormalizationFindings": [],
        "storedInSidecarVault": true,
        "machineExecuted": true,
        "kernelPassed": kernel_ok,
        "proofClean": proof_clean,
        "theoremCount": theorems.len(),
        "theorems": theorems,
        "countermodelAnnotationFound": cm_annotation,
        "countermodelTheoremFound": cm_theorem_found,
        "countermodelVerified": cm_verified,
        "passed": passed,
        "resolverDigest": resolver_digest,
        "contextDigest": context_digest,
        "diagnostics": diagnostics,
        "actionAuthorized": false,
    });
    if passed && let Some(ref vault_path) = verified_vault {
        match persist_verified_overlay_artifact(
            vault_path,
            &model_id,
            &resolver_digest,
            source,
            &out,
        ) {
            Ok((archived_overlay, archived_receipt)) => {
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("archivedOverlayPath".to_owned(), json!(archived_overlay));
                    obj.insert("archivedReceiptPath".to_owned(), json!(archived_receipt));
                }
            }
            Err(e) => {
                if let Some(obj) = out.as_object_mut() {
                    obj.insert("passed".to_owned(), json!(false));
                    obj.insert("diagnostics".to_owned(), json!([e]));
                }
            }
        }
    }
    out
}

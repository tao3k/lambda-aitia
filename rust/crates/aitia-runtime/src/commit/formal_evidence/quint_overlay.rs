// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Machine-executed ephemeral Quint 0.33 overlays with DE library read-only mounting
//! and Anti-Junk-Formalization gates.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use super::itf::{
    capture_quint_countermodel_itf, evaluate_quint_shadow_import_coverage,
    extract_countermodel_itf_spec,
};
use super::vault_io::{
    EphemeralVaultDir, MAX_QUINT_OVERLAY_BYTES, QUINT_VAULT_COUNTER,
    persist_verified_overlay_artifact, run_bounded_quint_cmd, verify_vault_outside_repo,
};

fn sanitize_quint_basename(raw: Option<&str>) -> String {
    let base = raw.unwrap_or("EphemeralOverlay.qnt").trim();
    let stem = base.strip_suffix(".qnt").unwrap_or(base);
    let cleaned: String = stem
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .take(48)
        .collect();
    if cleaned.is_empty() {
        "EphemeralOverlay.qnt".to_owned()
    } else {
        format!("{cleaned}.qnt")
    }
}

fn extract_quint_extends(source: &str) -> Option<String> {
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("// @quint-extends") {
            let model = rest.trim().split_whitespace().next().unwrap_or("");
            if !model.is_empty() {
                return Some(model.to_owned());
            }
        }
    }
    None
}

pub(super) fn resolve_quint_binary() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("AITIA_QUINT_BIN").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Some(p);
        }
    }
    for candidate in [
        Path::new("/opt/homebrew/bin/quint"),
        Path::new("/usr/local/bin/quint"),
        Path::new("dev/proof/quint/node_modules/.bin/quint"),
    ] {
        if candidate.is_file() {
            return Some(candidate.to_path_buf());
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let cand = dir.join("quint");
            if cand.is_file() {
                return Some(cand);
            }
        }
    }
    None
}

pub(super) fn resolve_de_quint_models_root() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("DE_QUINT_MODELS_ROOT").filter(|v| !v.is_empty()) {
        let p = PathBuf::from(explicit);
        if p.is_dir() {
            return Some(p);
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        for rel in [
            "ghq/github.com/hardenedlinux/deterministic-engineering-qnt/packages/quint-models",
            "ghq/github.com/hardenedlinux/deterministic-engineering/packages/quint-models",
        ] {
            let cand = PathBuf::from(&home).join(rel);
            if cand.is_dir() {
                return Some(cand);
            }
        }
    }
    None
}

fn extract_quint_de_imports(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or("").trim();
        if let Some((_, rest)) = code.split_once("from \"./de-library/")
            && let Some((rel, _)) = rest.split_once('"')
        {
            let clean = rel.trim();
            if !clean.is_empty() && !out.iter().any(|x| x == clean) {
                out.push(clean.to_owned());
            }
        }
    }
    out
}

/// P4 / Anti-Junk-Formalization Gate for Quint 0.33 overlays:
/// rejects degenerate tautological invariants (`val inv = true`) and standalone
/// overlays lacking both state variables (`var `) and transition actions (`action `).
fn detect_quint_junk_formalization(source: &str, imported_de_modules: &[String]) -> Vec<String> {
    let mut findings = Vec::new();
    let mut has_var = false;
    let mut has_action = false;
    for line in source.lines() {
        let code = line.split("//").next().unwrap_or("").trim();
        if code.is_empty() {
            continue;
        }
        if code.starts_with("var ") || code.contains(" var ") {
            has_var = true;
        }
        if code.starts_with("action ") || code.contains(" action ") {
            has_action = true;
        }
        if (code.starts_with("val ") || code.starts_with("def "))
            && let Some((lhs, rhs)) = code.split_once('=')
        {
            let rhs_trim = rhs.trim();
            if rhs_trim == "true" || rhs_trim == "(true)" {
                findings.push(format!(
                    "degenerate constant-true predicate `{}`",
                    lhs.trim()
                ));
            }
        }
    }
    if imported_de_modules.is_empty() && (!has_var || !has_action) {
        findings.push(
            "standalone Quint overlay without DE library import must declare state `var` and transition `action`"
                .to_owned(),
        );
    }
    findings
}

fn parse_quint_passed_tests(output: &str) -> (Vec<String>, bool) {
    let mut passed = Vec::new();
    let mut has_failing = false;
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.contains("failing") {
            has_failing = true;
        }
        if let Some(rest) = trimmed.strip_prefix("ok ")
            && let Some((name, _)) = rest.split_once(" passed")
        {
            let clean = name.trim();
            if !clean.is_empty() {
                passed.push(clean.to_owned());
            }
        }
    }
    (passed, has_failing)
}

#[cfg(test)]
pub(crate) fn run_ephemeral_quint_overlay(
    source: &str,
    overlay_name: Option<&str>,
    context_digest: &str,
    archive_vault: Option<(&Path, &Path)>,
) -> Value {
    run_ephemeral_quint_overlay_with_bound(
        source,
        overlay_name,
        context_digest,
        archive_vault,
        None,
    )
}

pub(crate) fn run_ephemeral_quint_overlay_with_bound(
    source: &str,
    overlay_name: Option<&str>,
    context_digest: &str,
    archive_vault: Option<(&Path, &Path)>,
    bound_max_steps: Option<u32>,
) -> Value {
    let model_id = sanitize_quint_basename(overlay_name);
    let extends_model = extract_quint_extends(source);
    let source_digest = crate::source_tree::sha256(source.as_bytes());
    let cm_annotation = source.contains("@countermodel");

    let verified_vault = match archive_vault {
        Some((vault_dir, repo_dir)) => match verify_vault_outside_repo(vault_dir, repo_dir) {
            Ok(path) => Some(path),
            Err(reason) => {
                return json!({
                    "schema": "lambda-aitia.quint-overlay-execution.v1",
                    "modelId": model_id,
                    "extendsModel": extends_model,
                    "mode": "ephemeral-ai-overlay",
                    "libraryPackage": "@deterministic-engineering/quint-models",
                    "storedInSidecarVault": false,
                    "machineExecuted": false,
                    "typecheckPassed": false,
                    "testsPassed": false,
                    "passingTestCount": 0,
                    "countermodelAnnotationFound": cm_annotation,
                    "countermodelTestFound": false,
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
            "schema": "lambda-aitia.quint-overlay-execution.v1",
            "modelId": model_id,
            "extendsModel": extends_model,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/quint-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "typecheckPassed": false,
            "testsPassed": false,
            "passingTestCount": 0,
            "countermodelAnnotationFound": cm_annotation,
            "countermodelTestFound": false,
            "countermodelVerified": false,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": ["Quint overlay source exceeds 128 KiB safety bound"],
            "actionAuthorized": false,
        });
    }

    let Some(quint_bin) = resolve_quint_binary() else {
        return json!({
            "schema": "lambda-aitia.quint-overlay-execution.v1",
            "modelId": model_id,
            "extendsModel": extends_model,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/quint-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "pendingOracle": "quint",
            "typecheckPassed": false,
            "testsPassed": false,
            "passingTestCount": 0,
            "countermodelAnnotationFound": cm_annotation,
            "countermodelTestFound": false,
            "countermodelVerified": false,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": ["PendingMethod: local `quint` binary unavailable (set AITIA_QUINT_BIN or install quint)"],
            "actionAuthorized": false,
        });
    };

    let seq = QUINT_VAULT_COUNTER.fetch_add(1, Ordering::Relaxed);
    let vault_dir =
        std::env::temp_dir().join(format!("aitia-quint-vault-{}-{seq}", std::process::id()));
    if let Err(e) = fs::create_dir_all(&vault_dir) {
        return json!({
            "schema": "lambda-aitia.quint-overlay-execution.v1",
            "modelId": model_id,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/quint-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "passed": false,
            "countermodelVerified": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": [format!("Failed to create isolated sidecar vault: {e}")],
            "actionAuthorized": false,
        });
    }
    let _guard = EphemeralVaultDir(vault_dir.clone());
    let imported_de_modules = extract_quint_de_imports(source);
    let de_quint_root = resolve_de_quint_models_root();
    let mut de_library_mounted = false;
    if let Some(ref root) = de_quint_root {
        #[cfg(unix)]
        {
            if std::os::unix::fs::symlink(root, vault_dir.join("de-library")).is_ok() {
                de_library_mounted = true;
            }
        }
    }
    let junk_findings = detect_quint_junk_formalization(source, &imported_de_modules);
    if !junk_findings.is_empty() {
        return json!({
            "schema": "lambda-aitia.quint-overlay-execution.v1",
            "modelId": model_id,
            "extendsModel": extends_model,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/quint-models",
            "deLibraryMounted": de_library_mounted,
            "importedDeLibraryModules": imported_de_modules,
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "typecheckPassed": false,
            "testsPassed": false,
            "passingTestCount": 0,
            "countermodelAnnotationFound": cm_annotation,
            "countermodelTestFound": false,
            "countermodelVerified": false,
            "junkFormalizationFindings": junk_findings,
            "passed": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": [format!(
                "P4/Junk-Formalization gate: vacuous Quint overlay rejected: {}",
                junk_findings.join("; ")
            )],
            "actionAuthorized": false,
        });
    }
    let qnt_path = vault_dir.join(&model_id);
    if let Err(e) = fs::write(&qnt_path, source) {
        return json!({
            "schema": "lambda-aitia.quint-overlay-execution.v1",
            "modelId": model_id,
            "mode": "ephemeral-ai-overlay",
            "libraryPackage": "@deterministic-engineering/quint-models",
            "storedInSidecarVault": true,
            "machineExecuted": false,
            "passed": false,
            "countermodelVerified": false,
            "resolverDigest": source_digest,
            "contextDigest": context_digest,
            "diagnostics": [format!("Failed to write Quint overlay in sidecar vault: {e}")],
            "actionAuthorized": false,
        });
    }

    let qnt_str = qnt_path.to_string_lossy().into_owned();
    let (tc_ok, tc_out) = run_bounded_quint_cmd(&quint_bin, &["typecheck", &qnt_str], &vault_dir)
        .unwrap_or_else(|e| (false, format!("failed to spawn quint typecheck: {e}")));
    let mut diagnostics: Vec<String> = Vec::new();
    let (tests_ok, passed_tests) = if tc_ok {
        let (ok, out) = run_bounded_quint_cmd(
            &quint_bin,
            &["test", "--backend=typescript", &qnt_str],
            &vault_dir,
        )
        .unwrap_or_else(|e| (false, format!("failed to spawn quint test: {e}")));
        let (names, has_failing) = parse_quint_passed_tests(&out);
        if !ok || has_failing {
            diagnostics.push(out.chars().take(1200).collect());
        }
        (ok && !has_failing, names)
    } else {
        diagnostics.push(tc_out.chars().take(1200).collect());
        (false, Vec::new())
    };

    let cm_test_found = passed_tests
        .iter()
        .any(|name| name.to_ascii_lowercase().contains("countermodel"));
    let has_positive_and_cm = passed_tests.len() >= 2 && cm_test_found;
    if tc_ok && tests_ok && !cm_annotation {
        diagnostics.push(
            "MR05 fail-closed: add `// @countermodel` annotation to prove non-vacuous overlay"
                .to_owned(),
        );
    }
    if tc_ok && tests_ok && !has_positive_and_cm {
        diagnostics.push(
            "MR05 fail-closed: overlay must pass >= 2 Quint `run ...Test` traces including at least one `*Countermodel*Test` negative-control trace"
                .to_owned(),
        );
    }

    let cm_verified = tc_ok && tests_ok && cm_annotation && has_positive_and_cm;
    let passed = cm_verified;
    let (itf_capture, effective_max_steps) = if cm_verified
        && let Some((step_action, invariant, max_steps)) = extract_countermodel_itf_spec(source)
    {
        let eff_steps = bound_max_steps.map_or(max_steps, |b| max_steps.max(b));
        (
            capture_quint_countermodel_itf(
                &quint_bin,
                &qnt_str,
                &vault_dir,
                &step_action,
                &invariant,
                eff_steps,
            ),
            eff_steps,
        )
    } else {
        (None, bound_max_steps.unwrap_or(8))
    };
    let itf_vars: Vec<String> = itf_capture
        .as_ref()
        .map_or_else(Vec::new, |c| c.vars.clone());
    let itf_normalized_states: Vec<Value> = itf_capture
        .as_ref()
        .map_or_else(Vec::new, |c| c.normalized_states.clone());
    let (
        overlay_declared_vars,
        overlay_vars_exercised_in_itf,
        shadow_import_only_counterexample,
        shadow_import_warning,
    ) = evaluate_quint_shadow_import_coverage(source, &itf_vars, &imported_de_modules);
    if let Some(ref warn) = shadow_import_warning {
        diagnostics.push(warn.clone());
    }
    let resolver_digest = crate::source_tree::sha256(
        format!("quint-overlay-v1:{model_id}:{source_digest}").as_bytes(),
    );

    let mut out = json!({
        "schema": "lambda-aitia.quint-overlay-execution.v1",
        "modelId": model_id,
        "extendsModel": extends_model,
        "mode": "ephemeral-ai-overlay",
        "libraryPackage": "@deterministic-engineering/quint-models",
        "deLibraryMounted": de_library_mounted,
        "importedDeLibraryModules": imported_de_modules,
        "junkFormalizationFindings": [],
        "storedInSidecarVault": true,
        "machineExecuted": true,
        "typecheckPassed": tc_ok,
        "testsPassed": tests_ok,
        "passingTestCount": passed_tests.len(),
        "passingTests": passed_tests,
        "countermodelAnnotationFound": cm_annotation,
        "countermodelTestFound": cm_test_found,
        "countermodelVerified": cm_verified,
        "itfCounterexampleCaptured": itf_capture.is_some(),
        "effectiveMaxSteps": effective_max_steps,
        "itfStepCount": itf_capture.as_ref().map_or(0, |c| c.step_count),
        "itfVars": itf_vars,
        "itfNormalizedStates": itf_normalized_states,
        "overlayDeclaredVars": overlay_declared_vars,
        "overlayVarsExercisedInItf": overlay_vars_exercised_in_itf,
        "shadowImportOnlyCounterexample": shadow_import_only_counterexample,
        "shadowImportWarning": shadow_import_warning,
        "itfTraceDigest": itf_capture.as_ref().map(|c| c.digest.clone()),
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
                    if let Some(ref cap) = itf_capture {
                        let itf_out_path = vault_path.join(format!("{model_id}.itf.json"));
                        if fs::write(&itf_out_path, &cap.raw_json).is_ok() {
                            obj.insert(
                                "archivedItfPath".to_owned(),
                                json!(itf_out_path.to_string_lossy()),
                            );
                        }
                    }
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

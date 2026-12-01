// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Deterministic Engineering formal library reuse (`upstream-library-reuse`),
//! project-specific ephemeral AI overlays (`ephemeral-ai-overlay` with mandatory
//! MR05 `@countermodel` & sidecar vault isolation), G2 mechanical diff-delta
//! defects, F3 Quint `guard-probe`, and explicit `PendingMethod` verification
//! (RFC 0023). Never grants execution authority (`actionAuthorized: false`).

use super::{Result, err};
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

const FORMAL_EVIDENCE_SCHEMA: &str = "lambda-aitia.de-formal-evidence.v1";

fn require_sha256(value: &str, label: &str) -> Result<()> {
    let hex = value
        .strip_prefix("sha256:")
        .ok_or_else(|| err(format!("{label} must be a sha256:-prefixed digest")))?;
    if hex.len() != 64 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(err(format!("{label} must be a 64-hex-char sha256 digest")));
    }
    Ok(())
}

pub(crate) fn verify_formal_evidence(
    formal: &Value,
    expected_context_digest: &str,
) -> Result<Value> {
    if formal["schema"].as_str() != Some(FORMAL_EVIDENCE_SCHEMA)
        || formal["actionAuthorized"].as_bool() != Some(false)
    {
        return Err(err("Invalid DE formal evidence schema or flags"));
    }
    if let Some(pending) = formal.get("pendingOracles").and_then(Value::as_array) {
        let pending_names: Vec<&str> = pending
            .iter()
            .filter_map(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .collect();
        if !pending_names.is_empty() {
            return Err(err(format!(
                "PendingMethod: mechanical oracles unavailable ({}) — never silently passes",
                pending_names.join(", ")
            )));
        }
    }
    if let Some(g2_findings) = formal.get("g2Findings").and_then(Value::as_array)
        && !g2_findings.is_empty()
    {
        let first_id = g2_findings[0]["id"]
            .as_str()
            .or_else(|| g2_findings[0]["rule"].as_str())
            .unwrap_or("g2-defect");
        return Err(err(format!(
            "DE G2 diff-delta defect `{first_id}` blocks admission ({} findings)",
            g2_findings.len()
        )));
    }
    let mut essential_probes = 0usize;
    if let Some(probes) = formal.get("guardProbes").and_then(Value::as_array) {
        for probe in probes {
            let pid = probe["probeId"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| err("Guard probe missing probeId"))?;
            if probe["verdict"].as_str() != Some("essential") {
                return Err(err(format!(
                    "F3 Quint guard-probe `{pid}` rejected: non-essential or redundant-or-under-modeled"
                )));
            }
            essential_probes += 1;
        }
    }
    let models = formal
        .get("formalModels")
        .and_then(Value::as_array)
        .filter(|arr| !arr.is_empty())
        .ok_or_else(|| err("DE formal evidence requires at least one formalModels entry"))?;
    let mut admitted_models: Vec<Value> = Vec::with_capacity(models.len());
    let mut upstream_reuse_count = 0usize;
    let mut ephemeral_overlay_count = 0usize;
    for model in models {
        let model_id = model["modelId"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| err("Formal model entry missing modelId"))?;
        let mode = model["mode"]
            .as_str()
            .filter(|m| matches!(*m, "upstream-library-reuse" | "ephemeral-ai-overlay"))
            .ok_or_else(|| {
                err(format!(
                    "Formal model `{model_id}` has invalid mode (expected upstream-library-reuse or ephemeral-ai-overlay)"
                ))
            })?;
        let lib_pkg = model["libraryPackage"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| {
                err(format!(
                    "Formal model `{model_id}` missing pinned libraryPackage"
                ))
            })?;
        let resolver_digest = model["resolverDigest"]
            .as_str()
            .ok_or_else(|| err(format!("Formal model `{model_id}` missing resolverDigest")))?;
        require_sha256(resolver_digest, "formalModel.resolverDigest")?;
        if model["contextDigest"].as_str() != Some(expected_context_digest) {
            return Err(err(format!(
                "Stale formal model `{model_id}` rejected: contextDigest does not match current snapshot"
            )));
        }
        if model["proofClean"].as_bool() != Some(true) {
            return Err(err(format!(
                "Formal model `{model_id}` rejected: proofClean must be true (zero sorryAx/synthetic flags)"
            )));
        }
        if model["passed"].as_bool() != Some(true) {
            return Err(err(format!(
                "Formal model `{model_id}` rejected: mechanical verification did not pass"
            )));
        }
        if mode == "ephemeral-ai-overlay" {
            if model["countermodelVerified"].as_bool() != Some(true) {
                return Err(err(format!(
                    "Vacuous ephemeral-ai-overlay `{model_id}` rejected: MR05 @countermodel witness required"
                )));
            }
            if model["storedInSidecarVault"].as_bool() != Some(true) {
                return Err(err(format!(
                    "Ephemeral overlay `{model_id}` must stay in sidecar vault (zero upstream pollution)"
                )));
            }
            ephemeral_overlay_count += 1;
        } else {
            upstream_reuse_count += 1;
        }
        admitted_models.push(json!({
            "modelId": model_id,
            "mode": mode,
            "libraryPackage": lib_pkg,
            "resolverDigest": resolver_digest,
        }));
    }
    let mut confirmed_repro_witnesses: Vec<Value> = Vec::new();
    if let Some(witnesses) = formal.get("reproWitnesses").and_then(Value::as_array) {
        for witness in witnesses {
            let wid = witness["witnessId"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| err("Concrete repro witness missing witnessId"))?;
            let mid = witness["modelId"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| err(format!("Repro witness `{wid}` missing modelId")))?;
            let model_admitted = admitted_models
                .iter()
                .any(|m| m["modelId"].as_str() == Some(mid));
            if !model_admitted {
                return Err(err(format!(
                    "Repro witness `{wid}` references un-admitted modelId `{mid}`"
                )));
            }
            if witness["contextDigest"].as_str() != Some(expected_context_digest) {
                return Err(err(format!(
                    "Stale repro witness `{wid}` rejected: contextDigest does not match current snapshot"
                )));
            }
            let itf_digest = witness["itfTraceDigest"]
                .as_str()
                .ok_or_else(|| err(format!("Repro witness `{wid}` missing itfTraceDigest")))?;
            require_sha256(itf_digest, "reproWitness.itfTraceDigest")?;
            let target_lang = witness["targetLang"]
                .as_str()
                .filter(|l| matches!(*l, "rust" | "go" | "scheme" | "ts" | "c" | "cpp"))
                .ok_or_else(|| {
                    err(format!(
                        "Repro witness `{wid}` has unsupported targetLang (expected rust|go|scheme|ts|c|cpp)"
                    ))
                })?;
            let repro_cmd = witness["reproCommand"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .ok_or_else(|| err(format!("Repro witness `{wid}` missing reproCommand")))?;
            if witness["machineExecuted"].as_bool() == Some(false) {
                return Err(err(format!(
                    "Self-reported repro witness `{wid}` rejected: machineExecuted must not be false"
                )));
            }
            if witness["machineExecuted"].as_bool() == Some(true)
                && let Some(wd) = witness.get("witnessDigest").and_then(Value::as_str)
            {
                require_sha256(wd, "reproWitness.witnessDigest")?;
            }
            if witness["baseReproFailed"].as_bool() != Some(true) {
                return Err(err(format!(
                    "Unconfirmed repro witness `{wid}` rejected: baseReproFailed must be true (zero false positives)"
                )));
            }
            if witness["patchReproPassed"].as_bool() != Some(true) {
                return Err(err(format!(
                    "Repro witness `{wid}` rejected: patchReproPassed must be true"
                )));
            }
            let g2_count = witness["patchG2Findings"].as_u64().ok_or_else(|| {
                err(format!(
                    "Repro witness `{wid}` missing integer patchG2Findings"
                ))
            })?;
            if g2_count > 0 {
                return Err(err(format!(
                    "Repro witness `{wid}` rejected: candidate patch introduced {g2_count} G2 defensive defect(s)"
                )));
            }
            confirmed_repro_witnesses.push(json!({
                "witnessId": wid,
                "modelId": mid,
                "targetLang": target_lang,
                "reproCommand": repro_cmd,
                "itfTraceDigest": itf_digest,
                "verdict": "confirmed",
            }));
        }
    }
    let formal_digest = crate::source_tree::sha256(serde_json::to_string(formal)?.as_bytes());
    Ok(json!({
        "schema": "lambda-aitia.de-formal-evidence-verdict.v1",
        "verified": true,
        "epistemicStatus": "Proven",
        "formalEvidenceDigest": formal_digest,
        "admittedFormalModels": admitted_models,
        "upstreamReuseCount": upstream_reuse_count,
        "ephemeralOverlayCount": ephemeral_overlay_count,
        "essentialGuardProbeCount": essential_probes,
        "confirmedReproWitnesses": confirmed_repro_witnesses,
        "confirmedReproWitnessCount": confirmed_repro_witnesses.len(),
        "actionAuthorized": false,
    }))
}

pub(crate) fn append_formal_org_section(report: &mut String, fv: &Value) {
    let _ = write!(
        report,
        "\n** Deterministic Engineering Formal Verification (RFC 0023)\n\
         :PROPERTIES:\n\
         :AITIA_SUPPORT: SWE-083 SWE-084 SWE-146\n\
         :END:\n\
         - Formal Evidence Digest: {}\n\
         - Upstream Library Reuse Count: {}\n\
         - Ephemeral AI Overlay Count: {}\n\
         - Essential Guard-Probes: {}\n\
         - Confirmed Concrete Repro Witnesses: {}\n",
        fv["formalEvidenceDigest"].as_str().unwrap_or("unknown"),
        fv["upstreamReuseCount"].as_u64().unwrap_or(0),
        fv["ephemeralOverlayCount"].as_u64().unwrap_or(0),
        fv["essentialGuardProbeCount"].as_u64().unwrap_or(0),
        fv["confirmedReproWitnessCount"].as_u64().unwrap_or(0),
    );
}

/// Verify Deterministic Engineering formal library reuse (`upstream-library-reuse`),
/// project-specific ephemeral AI overlays (`ephemeral-ai-overlay` with mandatory MR05
/// `@countermodel` & sidecar vault isolation), G2 mechanical diff-delta defects, F3
/// Quint `guard-probe` verdicts, and explicit `PendingMethod` non-degradation (RFC 0023).
///
/// # Errors
/// Fails closed on vacuous ephemeral overlays, unresolved DE package resolvers, G2 defects,
/// redundant guard-probes, stale `contextDigest`, or unavailable `PendingMethod` oracles.
pub fn verify_de_formal_evidence_json(
    formal_evidence_json: &str,
    expected_context_digest: &str,
) -> Result<String> {
    require_sha256(expected_context_digest, "expectedContextDigest")?;
    let formal: Value = serde_json::from_str(formal_evidence_json)?;
    Ok(serde_json::to_string(&verify_formal_evidence(
        &formal,
        expected_context_digest,
    )?)?)
}

static QUINT_VAULT_COUNTER: AtomicU64 = AtomicU64::new(1);
const MAX_QUINT_OVERLAY_BYTES: usize = 128 * 1024;
const QUINT_TIMEOUT_SECS: u64 = 25;

struct EphemeralVaultDir(PathBuf);

impl Drop for EphemeralVaultDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn canonicalize_or_parent_path(path: &Path) -> std::io::Result<PathBuf> {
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

fn verify_vault_outside_repo(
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

fn persist_verified_overlay_artifact(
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

fn resolve_quint_binary() -> Option<PathBuf> {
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

fn run_bounded_quint_cmd(
    quint_bin: &Path,
    args: &[&str],
    workdir: &Path,
) -> std::io::Result<(bool, String)> {
    let mut cmd = Command::new(quint_bin);
    cmd.args(args)
        .current_dir(workdir)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env_remove("NODE_OPTIONS")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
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
                format!("quint timed out after {QUINT_TIMEOUT_SECS}s"),
            ));
        }
        std::thread::sleep(Duration::from_millis(25));
    }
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

fn extract_countermodel_itf_spec(source: &str) -> Option<(String, String, u32)> {
    let mut step_action: Option<String> = None;
    let mut max_steps: u32 = 8;
    let mut invariant: Option<String> = None;
    for line in source.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("// @countermodel") {
            for tok in rest.split_whitespace() {
                if let Some(s) = tok.strip_prefix("step=")
                    && !s.is_empty()
                    && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    step_action = Some(s.to_owned());
                } else if let Some(inv) = tok.strip_prefix("invariant=")
                    && !inv.is_empty()
                    && inv.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                {
                    invariant = Some(inv.to_owned());
                } else if let Some(m) = tok.strip_prefix("max-steps=")
                    && let Ok(parsed) = m.parse::<u32>()
                    && (1..=32).contains(&parsed)
                {
                    max_steps = parsed;
                }
            }
        }
        if invariant.is_none() {
            if trimmed.starts_with("val safety ") || trimmed.starts_with("val safety=") {
                invariant = Some("safety".to_owned());
            } else if trimmed.starts_with("val safe ") || trimmed.starts_with("val safe=") {
                invariant = Some("safe".to_owned());
            } else if trimmed.starts_with("val failClosedInv")
                || trimmed.starts_with("def failClosedInv")
            {
                invariant = Some("failClosedInv".to_owned());
            }
        }
    }
    Some((step_action?, invariant?, max_steps))
}

fn capture_quint_countermodel_itf(
    quint_bin: &Path,
    qnt_str: &str,
    vault_dir: &Path,
    step_action: &str,
    invariant: &str,
    max_steps: u32,
) -> Option<(usize, Vec<String>, String, String)> {
    let itf_path = vault_dir.join("countermodel.itf.json");
    let itf_arg = format!("--out-itf={}", itf_path.to_string_lossy());
    let step_arg = format!("--step={step_action}");
    let inv_arg = format!("--invariant={invariant}");
    let steps_arg = format!("--max-steps={max_steps}");
    let (ok, _out) = run_bounded_quint_cmd(
        quint_bin,
        &[
            "run",
            qnt_str,
            &step_arg,
            &inv_arg,
            "--seed=7",
            "--max-samples=200",
            &steps_arg,
            &itf_arg,
        ],
        vault_dir,
    )
    .ok()?;
    // Quint `run` exits non-zero (1) when the invariant is violated by the countermodel step.
    if ok {
        return None;
    }
    let raw = fs::read_to_string(&itf_path).ok()?;
    let parsed: Value = serde_json::from_str(&raw).ok()?;
    let states = parsed.get("states").and_then(Value::as_array)?;
    if states.is_empty() {
        return None;
    }
    let vars: Vec<String> = parsed
        .get("vars")
        .and_then(Value::as_array)
        .map(|arr| {
            arr.iter()
                .filter_map(Value::as_str)
                .map(str::to_owned)
                .collect()
        })
        .unwrap_or_default();
    let digest = crate::source_tree::sha256(raw.as_bytes());
    Some((states.len(), vars, digest, raw))
}

/// Machine-execute an LLM-authored Quint 0.33 ephemeral overlay strictly inside an isolated
/// temporary sidecar vault (never touching the upstream Git repo) and enforce MR05 non-vacuous
/// `@countermodel` verification. When `archive_vault` `(vault_dir, repo_dir)` is supplied,
/// enforces vault-outside-repo confinement and persists the verified `.qnt` + `.receipt.json`
/// into `vault_dir`. Never grants execution authority (`actionAuthorized: false`).
pub(crate) fn run_ephemeral_quint_overlay(
    source: &str,
    overlay_name: Option<&str>,
    context_digest: &str,
    archive_vault: Option<(&Path, &Path)>,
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
    let itf_capture = if cm_verified
        && let Some((step_action, invariant, max_steps)) = extract_countermodel_itf_spec(source)
    {
        capture_quint_countermodel_itf(
            &quint_bin,
            &qnt_str,
            &vault_dir,
            &step_action,
            &invariant,
            max_steps,
        )
    } else {
        None
    };
    let resolver_digest = crate::source_tree::sha256(
        format!("quint-overlay-v1:{model_id}:{source_digest}").as_bytes(),
    );

    let mut out = json!({
        "schema": "lambda-aitia.quint-overlay-execution.v1",
        "modelId": model_id,
        "extendsModel": extends_model,
        "mode": "ephemeral-ai-overlay",
        "libraryPackage": "@deterministic-engineering/quint-models",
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
        "itfStepCount": itf_capture.as_ref().map_or(0, |(n, _, _, _)| *n),
        "itfVars": itf_capture.as_ref().map_or_else(Vec::new, |(_, v, _, _)| v.clone()),
        "itfTraceDigest": itf_capture.as_ref().map(|(_, _, d, _)| d.clone()),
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
                    if let Some((_, _, _, ref itf_raw)) = itf_capture {
                        let itf_out_path = vault_path.join(format!("{model_id}.itf.json"));
                        if fs::write(&itf_out_path, itf_raw).is_ok() {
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

    let Some(lean_bin) = resolve_lean_binary() else {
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
    let (kernel_ok, kernel_out) = run_bounded_quint_cmd(&lean_bin, &[&lean_str], &vault_dir)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn hex64(ch: char) -> String {
        format!("sha256:{}", std::iter::repeat_n(ch, 64).collect::<String>())
    }

    fn base_formal_payload(ctx: &str) -> Value {
        json!({
            "schema": FORMAL_EVIDENCE_SCHEMA,
            "actionAuthorized": false,
            "formalModels": [{
                "modelId": "toctou-overlay.qnt",
                "mode": "ephemeral-ai-overlay",
                "libraryPackage": "@deterministic-engineering/quint-models",
                "resolverDigest": hex64('a'),
                "contextDigest": ctx,
                "countermodelVerified": true,
                "proofClean": true,
                "passed": true,
                "storedInSidecarVault": true
            }],
            "reproWitnesses": [{
                "witnessId": "wit-toctou-01",
                "modelId": "toctou-overlay.qnt",
                "contextDigest": ctx,
                "itfTraceDigest": hex64('b'),
                "targetLang": "rust",
                "reproCommand": "cargo test -p marlin-agent-kernel --test toctou_repro",
                "baseReproFailed": true,
                "patchReproPassed": true,
                "patchG2Findings": 0
            }]
        })
    }

    #[test]
    fn verify_formal_evidence_admits_confirmed_repro_witness_and_rejects_unconfirmed_or_g2_dirty() {
        let ctx = hex64('1');
        let ok = verify_formal_evidence(&base_formal_payload(&ctx), &ctx)
            .expect("confirmed witness passes");
        assert_eq!(ok["verified"], json!(true));
        assert_eq!(ok["confirmedReproWitnessCount"], json!(1));

        let mut unconfirmed = base_formal_payload(&ctx);
        unconfirmed["reproWitnesses"][0]["baseReproFailed"] = json!(false);
        assert!(verify_formal_evidence(&unconfirmed, &ctx).is_err());

        let mut patch_failed = base_formal_payload(&ctx);
        patch_failed["reproWitnesses"][0]["patchReproPassed"] = json!(false);
        assert!(verify_formal_evidence(&patch_failed, &ctx).is_err());

        let mut g2_dirty = base_formal_payload(&ctx);
        g2_dirty["reproWitnesses"][0]["patchG2Findings"] = json!(2);
        assert!(verify_formal_evidence(&g2_dirty, &ctx).is_err());

        let mut stale = base_formal_payload(&ctx);
        stale["reproWitnesses"][0]["contextDigest"] = json!(hex64('9'));
        assert!(verify_formal_evidence(&stale, &ctx).is_err());

        let mut self_reported = base_formal_payload(&ctx);
        self_reported["reproWitnesses"][0]["machineExecuted"] = json!(false);
        assert!(verify_formal_evidence(&self_reported, &ctx).is_err());
    }

    #[test]
    fn extract_countermodel_itf_spec_parses_step_and_invariant() {
        let src = "// @countermodel toctou step=stepToctouRace max-steps=10\nmodule m {\n  val safe = true\n}\n";
        assert_eq!(
            extract_countermodel_itf_spec(src),
            Some(("stepToctouRace".to_owned(), "safe".to_owned(), 10))
        );
    }

    #[test]
    fn run_ephemeral_quint_overlay_captures_live_itf_trace_when_quint_installed() {
        if resolve_quint_binary().is_none() {
            return;
        }
        let ctx = hex64('2');
        let src = r#"// @countermodel toctou step=stepRace max-steps=8
module ephemeral_toctou_itf {
  var checkedA: bool
  var checkedB: bool
  var commits: int
  var violated: bool
  action init = all { checkedA' = false, checkedB' = false, commits' = 0, violated' = false }
  action checkA = all { not(checkedA), commits == 0, checkedA' = true, checkedB' = checkedB, commits' = commits, violated' = violated }
  action checkB = all { not(checkedB), commits == 0, checkedA' = checkedA, checkedB' = true, commits' = commits, violated' = violated }
  action commitA = all { checkedA, commits' = commits + 1, violated' = (commits + 1 > 1), checkedA' = false, checkedB' = checkedB }
  action commitB = all { checkedB, commits' = commits + 1, violated' = (commits + 1 > 1), checkedA' = checkedA, checkedB' = false }
  action step = any { checkA, commitA }
  action stepRace = any { checkA, checkB, commitA, commitB }
  val safe = not(violated)
  run positiveAtomicTest = init.then(checkA).then(commitA).then(all { assert(safe), checkedA' = checkedA, checkedB' = checkedB, commits' = commits, violated' = violated })
  run raceCountermodelTest = init.then(checkA).then(checkB).then(commitA).then(commitB).then(all { assert(not(safe)), checkedA' = checkedA, checkedB' = checkedB, commits' = commits, violated' = violated })
}
"#;
        let out = run_ephemeral_quint_overlay(src, Some("ToctouItf.qnt"), &ctx, None);
        assert_eq!(out["passed"], json!(true), "overlay output: {out}");
        assert_eq!(out["countermodelVerified"], json!(true));
        assert_eq!(out["itfCounterexampleCaptured"], json!(true));
        assert!(out["itfStepCount"].as_u64().unwrap_or(0) >= 4);
        assert!(
            out["itfTraceDigest"]
                .as_str()
                .is_some_and(|d| d.starts_with("sha256:") && d.len() == 71)
        );
    }
}

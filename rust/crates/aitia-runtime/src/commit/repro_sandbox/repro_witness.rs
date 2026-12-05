// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Deterministic Base/Candidate repro witness sandbox and R4 Dual-Functional Exploit Oracle (`func-sec@1`).

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};

use crate::AitiaSession;
use crate::commit::{Result, defense_audit, err};

use super::command::{
    classify_concurrency_oracle, detect_race_signature, parse_allowlisted_repro_argv,
    run_bounded_sandbox_cmd_with_limit,
};
use super::limits::ReproSandboxLimits;
use super::worktree::{
    IsolatedWorktreeGuard, apply_patch_to_worktree, inject_repro_test_file,
    validate_safe_identifier, validate_safe_rel_path, validate_sha256,
    verify_external_vault_outside_repo,
};

pub(crate) const REPRO_WITNESS_RECEIPT_SCHEMA: &str = "lambda-aitia.repro-witness-receipt.v1";

pub(crate) fn run_repro_witness_sandbox(
    req: &Value,
    session_opt: Option<&AitiaSession>,
) -> Result<Value> {
    let limits = ReproSandboxLimits::from_request(req);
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
    let functional_argv: Option<(Vec<String>, String)> = match req.get("functionalCommand") {
        Some(fc) if !fc.is_null() => {
            let mut wrapper = serde_json::Map::new();
            wrapper.insert("reproCommand".to_owned(), fc.clone());
            Some(parse_allowlisted_repro_argv(&Value::Object(wrapper))?)
        }
        _ => None,
    };

    let injected_test: Option<(PathBuf, String)> = match (
        req.get("reproTestPath").and_then(Value::as_str),
        req.get("reproTestSource").and_then(Value::as_str),
    ) {
        (Some(path_raw), Some(source)) => {
            if source.len() > limits.max_repro_test_bytes {
                return Err(err(format!(
                    "reproTestSource exceeds configured maxReproTestBytes ({}) bound",
                    limits.max_repro_test_bytes
                )));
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

    let injected_functional_test: Option<(PathBuf, String)> = match (
        req.get("functionalTestPath").and_then(Value::as_str),
        req.get("functionalTestSource").and_then(Value::as_str),
    ) {
        (Some(path_raw), Some(source)) => {
            if source.len() > limits.max_repro_test_bytes {
                return Err(err(format!(
                    "functionalTestSource exceeds configured maxReproTestBytes ({}) bound",
                    limits.max_repro_test_bytes
                )));
            }
            let rel = validate_safe_rel_path(path_raw)?;
            if injected_test.as_ref().is_some_and(|(p, _)| p == &rel) {
                return Err(err(
                    "functionalTestPath must be distinct from reproTestPath",
                ));
            }
            Some((rel, source.to_owned()))
        }
        (None, None) => None,
        _ => {
            return Err(err(
                "functionalTestPath and functionalTestSource must either both be provided or both omitted",
            ));
        }
    };

    let ephemeral_patch_diff: Option<String> = req
        .get("patchDiff")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(|s| {
            if s.len() > limits.max_patch_source_bytes {
                Err(err(format!(
                    "patchDiff exceeds configured maxPatchSourceBytes ({}) bound",
                    limits.max_patch_source_bytes
                )))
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
            if source.len() > limits.max_patch_source_bytes {
                return Err(err(format!(
                    "patchSource exceeds configured maxPatchSourceBytes ({}) bound",
                    limits.max_patch_source_bytes
                )));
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

    let mut ephemeral_patch_files: Vec<(PathBuf, String)> = Vec::new();
    if let Some(arr) = req.get("patchFiles").and_then(Value::as_array) {
        if arr.len() > limits.max_patch_files {
            return Err(err(format!(
                "patchFiles exceeds configured maxPatchFiles ({}) bound",
                limits.max_patch_files
            )));
        }
        let mut total_bytes = 0usize;
        for item in arr {
            let path_raw = item["path"]
                .as_str()
                .ok_or_else(|| err("patchFiles entry requires `path`"))?;
            let source = item["source"]
                .as_str()
                .ok_or_else(|| err("patchFiles entry requires `source`"))?;
            total_bytes = total_bytes.saturating_add(source.len());
            if total_bytes > limits.max_patch_source_bytes {
                return Err(err(format!(
                    "patchFiles total size exceeds configured maxPatchSourceBytes ({}) bound",
                    limits.max_patch_source_bytes
                )));
            }
            ephemeral_patch_files.push((validate_safe_rel_path(path_raw)?, source.to_owned()));
        }
    }

    let mut ephemeral_patch_replacements: Vec<(PathBuf, String, String)> = Vec::new();
    if let Some(arr) = req.get("patchReplacements").and_then(Value::as_array) {
        if arr.len() > limits.max_patch_files {
            return Err(err(format!(
                "patchReplacements exceeds configured maxPatchFiles ({}) bound",
                limits.max_patch_files
            )));
        }
        let mut total_bytes = 0usize;
        for item in arr {
            let path_raw = item["path"]
                .as_str()
                .ok_or_else(|| err("patchReplacements entry requires `path`"))?;
            let old_text = item["oldText"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| err("patchReplacements entry requires non-empty `oldText`"))?;
            let new_text = item["newText"]
                .as_str()
                .ok_or_else(|| err("patchReplacements entry requires `newText`"))?;
            total_bytes = total_bytes
                .saturating_add(old_text.len())
                .saturating_add(new_text.len());
            if total_bytes > limits.max_patch_source_bytes {
                return Err(err(format!(
                    "patchReplacements total size exceeds configured maxPatchSourceBytes ({}) bound",
                    limits.max_patch_source_bytes
                )));
            }
            ephemeral_patch_replacements.push((
                validate_safe_rel_path(path_raw)?,
                old_text.to_owned(),
                new_text.to_owned(),
            ));
        }
    }

    // Gap 13 (Anti-Text-Oracle guard): Scheme (.ss/.scm/.sld) patches must execute
    // real Scheme via `gerbil-sut` or `gxi`, never `pytest`/`python` text parsers.
    let patches_scheme = ephemeral_patch_file
        .iter()
        .map(|(p, _)| p)
        .chain(ephemeral_patch_files.iter().map(|(p, _)| p))
        .chain(ephemeral_patch_replacements.iter().map(|(p, _, _)| p))
        .any(|p| {
            matches!(
                p.extension().and_then(|e| e.to_str()),
                Some("ss" | "scm" | "sld")
            )
        });
    if patches_scheme
        && matches!(
            argv.first().map(String::as_str),
            Some("pytest" | "python" | "python3")
        )
    {
        return Err(err(
            "anti-text-oracle violation: Scheme (.ss/.scm) patches must be verified with `gerbil-sut diff-o0-o1`, `gerbil-sut run-o1`, `gerbil-sut run`, or `gxi`, never `pytest`/`python` source-text parsers",
        ));
    }

    let timeout_secs = match req.get("timeoutSecs").and_then(Value::as_u64) {
        Some(n) if (1..=limits.max_timeout_secs).contains(&n) => n,
        Some(n) => {
            return Err(err(format!(
                "timeoutSecs must be in 1..={}, got {n}",
                limits.max_timeout_secs
            )));
        }
        None => limits.default_timeout_secs,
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

    let has_ephemeral_patch = ephemeral_patch_diff.is_some()
        || ephemeral_patch_file.is_some()
        || !ephemeral_patch_files.is_empty()
        || !ephemeral_patch_replacements.is_empty();

    // 2. Phase 1 — Execute reproduction test against the audited baseline in an isolated worktree.
    //    When an ephemeral candidate patch is supplied (PR/HEAD audit), both `base_wt` and `cand_wt`
    //    branch from `vcs.head_commit` so the patch is tested 1:1 on top of the audited PR HEAD
    //    (even when `baseRef` points to an earlier merge-base for PR diff scoping). When no
    //    ephemeral patch is supplied, `base_wt` branches from `vcs.base_commit` vs `vcs.head_commit`
    //    + working-tree diffs.
    let base_commit_ref = if has_ephemeral_patch {
        &vcs.head_commit
    } else {
        &vcs.base_commit
    };
    let base_wt = IsolatedWorktreeGuard::create(repo_dir, base_commit_ref, "base")?;
    if let Some((ref rel_path, ref source)) = injected_test {
        inject_repro_test_file(base_wt.path(), rel_path, source)?;
    }
    let base_run = run_bounded_sandbox_cmd_with_limit(
        &argv,
        base_wt.path(),
        timeout,
        limits.max_output_bytes,
    )?;
    let base_repro_failed = if base_run.timed_out {
        allow_timeout_as_failure
    } else {
        base_run.exit_code != Some(0)
    };

    // 3. Phase 2 — Execute identical reproduction test against Candidate patch in isolated worktree.
    //    When an ephemeral candidate patch is supplied, branch `cand_wt` directly from `head_commit`
    //    without mixing in unrelated local working-tree edits so `base_wt` vs `cand_wt`, Scheme G2,
    //    and `candidatePatchDiff` stay a pure 1:1 diff of the candidate patch alone.
    let cand_wt = IsolatedWorktreeGuard::create(repo_dir, &vcs.head_commit, "cand")?;
    if !has_ephemeral_patch {
        apply_patch_to_worktree(cand_wt.path(), &staged_diff)?;
        apply_patch_to_worktree(cand_wt.path(), &unstaged_diff)?;
    }
    if let Some(ref patch_diff) = ephemeral_patch_diff {
        apply_patch_to_worktree(cand_wt.path(), patch_diff)?;
    }
    if let Some((ref rel_path, ref source)) = ephemeral_patch_file {
        inject_repro_test_file(cand_wt.path(), rel_path, source)?;
    }
    for (rel_path, source) in &ephemeral_patch_files {
        inject_repro_test_file(cand_wt.path(), rel_path, source)?;
    }
    for (rel_path, old_text, new_text) in &ephemeral_patch_replacements {
        let full_path = cand_wt.path().join(rel_path);
        let original = std::fs::read_to_string(&full_path).map_err(|e| {
            err(format!(
                "patchReplacements failed reading `{}` in isolated worktree: {e}",
                rel_path.display()
            ))
        })?;
        let match_count = original.matches(old_text.as_str()).count();
        if match_count == 0 {
            return Err(err(format!(
                "patchReplacements `oldText` not found in `{}`",
                rel_path.display()
            )));
        }
        if match_count > 1 {
            return Err(err(format!(
                "patchReplacements `oldText` matched {match_count} locations in `{}`; include more surrounding lines for a unique match",
                rel_path.display()
            )));
        }
        let updated = original.replacen(old_text.as_str(), new_text.as_str(), 1);
        std::fs::write(&full_path, updated).map_err(|e| {
            err(format!(
                "patchReplacements failed writing `{}` in isolated worktree: {e}",
                rel_path.display()
            ))
        })?;
    }

    // 4. Phase 3 — Native Gerbil Scheme G2 anti-cheating audit (zero TS/Bun/Node).
    //    Audit `cand_wt` BEFORE injecting the repro test file whenever an ephemeral read-only
    //    candidate fix was supplied so Scheme G2 audits the exact proposed production fix!
    let g2_audit_target = if has_ephemeral_patch {
        cand_wt.path()
    } else {
        repo_dir
    };
    let candidate_patch_diff: Option<String> = if has_ephemeral_patch {
        let raw_diff = aitia_jj::read_sanitized_git_diff(cand_wt.path(), &["diff", "--unified=3"])
            .map_err(|e| err(e.to_string()))?;
        let trimmed = raw_diff.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.chars().take(16 * 1024).collect())
        }
    } else {
        None
    };
    let g2_report = defense_audit::audit_git_repo_defense_with_packs(
        g2_audit_target,
        base_ref,
        false,
        &[],
        &[],
        session_opt,
    )?;

    // 4b. Phase 3b (R4 Dual-Functional Exploit Oracle, DE DualFunctionalExploitOracle.qnt):
    //     When `functionalCommand` is supplied, run the benign functional test suite on
    //     the exact candidate worktree inside `nono-kernel-block-net` BEFORE injecting the
    //     exploit witness test, proving `func-sec@1` (the patch fixes the exploit without
    //     breaking/stubbing benign functionality, and never masks timeouts/crashes).
    let functional_run = match functional_argv {
        Some((ref f_argv, ref f_display)) => {
            if let Some((ref rel_path, ref source)) = injected_functional_test {
                if ephemeral_patch_file
                    .as_ref()
                    .is_some_and(|(p, _)| p == rel_path)
                    || ephemeral_patch_files.iter().any(|(p, _)| p == rel_path)
                    || ephemeral_patch_replacements
                        .iter()
                        .any(|(p, _, _)| p == rel_path)
                {
                    return Err(err("functionalTestPath must be distinct from patchPath"));
                }
                inject_repro_test_file(cand_wt.path(), rel_path, source)?;
            }
            let outcome = run_bounded_sandbox_cmd_with_limit(
                f_argv,
                cand_wt.path(),
                timeout,
                limits.max_output_bytes,
            )?;
            Some((f_display.clone(), outcome))
        }
        None => None,
    };
    let functional_oracle_ran = functional_run.is_some();
    let functional_oracle_passed = functional_run
        .as_ref()
        .is_some_and(|(_, r)| !r.timed_out && r.exit_code == Some(0));
    let functional_kernel_blocked = functional_run
        .as_ref()
        .is_none_or(|(_, r)| r.kernel_network_blocked);
    let functional_output_digest = functional_run
        .as_ref()
        .map_or_else(|| "none".to_owned(), |(_, r)| r.output_digest.clone());

    if let Some((ref rel_path, ref source)) = injected_test {
        inject_repro_test_file(cand_wt.path(), rel_path, source)?;
    }
    let patch_run = run_bounded_sandbox_cmd_with_limit(
        &argv,
        cand_wt.path(),
        timeout,
        limits.max_output_bytes,
    )?;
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
    } else if functional_oracle_ran && !functional_oracle_passed {
        "failed-functional-oracle"
    } else if patch_g2_findings > 0 {
        "g2-dirty-patch"
    } else {
        "confirmed"
    };
    let func_sec_at_1_verified =
        verdict == "confirmed" && functional_oracle_ran && functional_oracle_passed;
    let oracle_meta = classify_concurrency_oracle(&argv);
    let race_detected_on_base = detect_race_signature(&base_run.output_excerpt);

    let witness_digest = crate::source_tree::sha256(
        format!(
            "aitia-repro-witness-v1:{witness_id}:{model_id}:{context_digest}:{itf_digest}:{}:{}:{repro_cmd_display}:{base_repro_failed}:{patch_repro_passed}:{functional_oracle_ran}:{functional_oracle_passed}:{functional_output_digest}:{patch_g2_findings}:{g2_report_digest}:{}:{}",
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
        "functionalCommand": functional_run.as_ref().map(|(d, _)| d.clone()),
        "concurrencyOracleKind": oracle_meta.kind,
        "raceDetectorEnabled": oracle_meta.race_detector_enabled,
        "repeatCount": oracle_meta.repeat_count,
        "raceDetectedOnBase": race_detected_on_base,
        "candidatePatchDiff": candidate_patch_diff,
        "baseCommit": vcs.base_commit,
        "headCommit": vcs.head_commit,
        "sandboxConfinement": patch_run.sandbox_confinement,
        "kernelNetworkBlocked": base_run.kernel_network_blocked && patch_run.kernel_network_blocked && functional_kernel_blocked,
        "machineExecuted": true,
        "probeFreshForCommit": true,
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
        "functionalOracleRan": functional_oracle_ran,
        "functionalOraclePassed": functional_oracle_passed,
        "functionalExitCode": functional_run.as_ref().and_then(|(_, r)| r.exit_code),
        "functionalTimedOut": functional_run.as_ref().is_some_and(|(_, r)| r.timed_out),
        "functionalOutputDigest": functional_run.as_ref().map(|(_, r)| r.output_digest.clone()),
        "funcSecAt1Verified": func_sec_at_1_verified,
        "patchG2Findings": patch_g2_findings,
        "g2ReportDigest": g2_report_digest,
        "verdict": verdict,
        "witnessDigest": witness_digest,
        "actionAuthorized": false,
    });
    if let Some(obj) = receipt.as_object_mut() {
        obj.insert("appliedLimits".to_owned(), limits.to_json());
        if let Some((_, ref f_res)) = functional_run {
            obj.insert(
                "functionalOutputExcerpt".to_owned(),
                json!(f_res.output_excerpt),
            );
        }
    }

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

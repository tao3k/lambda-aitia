// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Bidirectional Model<->Code `@TRACE` NDJSON conformance engine enforcing
//! P4-T1 Anti-Constant-State and P4-T2 step-level Quint ITF LCS value alignment.

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::commit::{Result, err};

use super::command::{parse_allowlisted_repro_argv, run_bounded_sandbox_cmd_with_limit};
use super::limits::ReproSandboxLimits;
use super::worktree::{
    IsolatedWorktreeGuard, inject_repro_test_file, validate_safe_identifier, validate_safe_rel_path,
};

pub(crate) const TRACE_CONFORMANCE_RECEIPT_SCHEMA: &str =
    "lambda-aitia.trace-conformance-receipt.v1";

/// Parses `@TRACE {json}` NDJSON lines emitted by an isolated runtime trace probe
/// and validates state-variable conformance against `required_keys` and optional
/// Quint overlay ITF state variables (`overlay_vars`). Pure & deterministic.
pub(crate) struct RuntimeTraceEvaluation {
    pub(super) event_count: usize,
    pub(super) distinct_state_count: usize,
    pub(super) state_transition_count: usize,
    pub(super) observed_keys: Vec<String>,
    pub(super) mutated_keys: Vec<String>,
    pub(super) missing_required: Vec<String>,
    pub(super) covered_overlay_vars: Vec<String>,
    pub(super) degenerate_constant_trace: bool,
    pub(super) itf_states_available: usize,
    pub(super) itf_aligned_keys: Vec<String>,
    pub(super) itf_matched_step_count: usize,
    pub(super) itf_terminal_state_matched: bool,
    pub(super) itf_value_alignment_verified: bool,
    pub(super) itf_value_divergence_rejected: bool,
    pub(super) trace_digest: String,
    pub(super) conformance_ok: bool,
    pub(super) diagnostic: Option<String>,
}

/// Projects a JSON state snapshot (either a Quint ITF normalized state or a
/// runtime `@TRACE` JSON object) into flat leaf key -> value entries so that
/// both flat `@TRACE {"activeEpoch": 2}` and DE record-wrapped Quint ITF
/// `{"h": {"activeEpoch": 2}}` or module-qualified `{"mod::activeEpoch": 2}`
/// align deterministically at value level.
fn project_state_value_lookup(
    map: &serde_json::Map<String, Value>,
) -> std::collections::BTreeMap<String, Value> {
    let mut out = std::collections::BTreeMap::new();
    for (k, v) in map {
        if k == "#meta" {
            continue;
        }
        let bare = k.rsplit("::").next().unwrap_or(k.as_str());
        if let Value::Object(nested) = v {
            for (nk, nv) in nested {
                if !nv.is_object() {
                    out.insert(format!("{bare}.{nk}"), nv.clone());
                    out.entry(nk.clone()).or_insert_with(|| nv.clone());
                }
            }
        } else {
            out.insert(k.clone(), v.clone());
            if bare != k.as_str() {
                out.entry(bare.to_owned()).or_insert_with(|| v.clone());
            }
        }
    }
    out
}

pub(super) fn evaluate_runtime_ndjson_trace(
    output: &str,
    required_keys: &[String],
    overlay_vars: &[String],
    min_steps: usize,
    itf_states: &[serde_json::Map<String, Value>],
    require_itf_value_alignment: bool,
) -> RuntimeTraceEvaluation {
    let mut events: Vec<serde_json::Map<String, Value>> = Vec::new();
    let mut observed_keys = std::collections::BTreeSet::new();
    let mut distinct_states = std::collections::BTreeSet::new();
    let mut canonical_lines = Vec::new();
    for line in output.lines() {
        if let Some((_, raw_json)) = line.split_once("@TRACE ") {
            let trimmed = raw_json.trim();
            if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(trimmed) {
                for k in map.keys() {
                    observed_keys.insert(k.clone());
                }
                if let Ok(canon) = serde_json::to_string(&Value::Object(map.clone())) {
                    distinct_states.insert(canon.clone());
                    canonical_lines.push(canon);
                }
                events.push(map);
            }
        }
    }

    // Count real consecutive state transitions and track every state key whose
    // runtime value actually mutated across steps (P4-T1 Anti-Constant-State Gate).
    let mut state_transition_count: usize = 0;
    let mut mutated_keys_set = std::collections::BTreeSet::new();
    for pair in events.windows(2) {
        let prev = &pair[0];
        let curr = &pair[1];
        if prev != curr {
            state_transition_count += 1;
            for k in prev.keys().chain(curr.keys()) {
                if prev.get(k) != curr.get(k) {
                    mutated_keys_set.insert(k.clone());
                }
            }
        }
    }

    // P4-T2 Step-Level Model<->Code ITF Counterexample Value Alignment:
    // Align normalized Quint ITF counterexample states against runtime @TRACE
    // snapshots via longest monotone subsequence on all shared state keys, and
    // verify whether the terminal ITF counterexample witness state is reproduced.
    let itf_lookups: Vec<std::collections::BTreeMap<String, Value>> =
        itf_states.iter().map(project_state_value_lookup).collect();
    let event_lookups: Vec<std::collections::BTreeMap<String, Value>> =
        events.iter().map(project_state_value_lookup).collect();
    let mut itf_key_set = std::collections::BTreeSet::new();
    for lookup in &itf_lookups {
        for k in lookup.keys() {
            itf_key_set.insert(k.clone());
        }
    }
    let mut event_key_set = std::collections::BTreeSet::new();
    for lookup in &event_lookups {
        for k in lookup.keys() {
            event_key_set.insert(k.clone());
        }
    }
    let itf_aligned_keys: Vec<String> = itf_key_set.intersection(&event_key_set).cloned().collect();
    let states_match_on_keys = |itf_l: &std::collections::BTreeMap<String, Value>,
                                ev_l: &std::collections::BTreeMap<String, Value>,
                                keys: &[String]|
     -> bool {
        !keys.is_empty()
            && keys
                .iter()
                .all(|k| matches!((itf_l.get(k), ev_l.get(k)), (Some(iv), Some(ev)) if iv == ev))
    };
    // Exact Longest Common Subsequence (LCS) monotone alignment between normalized
    // Quint ITF states and runtime @TRACE snapshots (handles stutter steps in either
    // trace without greedily exhausting the cursor on skipped intermediate states).
    let itf_matched_step_count: usize =
        if itf_aligned_keys.is_empty() || itf_lookups.is_empty() || event_lookups.is_empty() {
            0
        } else {
            let ev_slice = &event_lookups[..event_lookups.len().min(1024)];
            let cols = ev_slice.len() + 1;
            let mut prev_row = vec![0usize; cols];
            let mut curr_row = vec![0usize; cols];
            for itf_l in &itf_lookups {
                curr_row[0] = 0;
                for (j, ev_l) in ev_slice.iter().enumerate() {
                    curr_row[j + 1] = if states_match_on_keys(itf_l, ev_l, &itf_aligned_keys) {
                        prev_row[j] + 1
                    } else {
                        prev_row[j + 1].max(curr_row[j])
                    };
                }
                std::mem::swap(&mut prev_row, &mut curr_row);
            }
            prev_row[ev_slice.len()]
        };
    let itf_terminal_state_matched = itf_lookups.last().is_some_and(|term| {
        event_lookups
            .iter()
            .any(|ev| states_match_on_keys(term, ev, &itf_aligned_keys))
    });
    let required_itf_matches = min_steps.min(itf_lookups.len());
    let itf_value_alignment_verified = !itf_lookups.is_empty()
        && !itf_aligned_keys.is_empty()
        && itf_matched_step_count >= required_itf_matches
        && itf_terminal_state_matched;
    let itf_value_divergence_rejected =
        require_itf_value_alignment && !itf_value_alignment_verified;

    let missing_required: Vec<String> = required_keys
        .iter()
        .filter(|k| !observed_keys.contains(*k))
        .cloned()
        .collect();
    let covered_overlay_vars: Vec<String> = overlay_vars
        .iter()
        .filter(|v| observed_keys.contains(*v))
        .cloned()
        .collect();
    let trace_digest = crate::source_tree::sha256(canonical_lines.join("\n").as_bytes());
    let degenerate_constant_trace = events.len() >= 2 && state_transition_count == 0;
    let transition_required_ok =
        min_steps < 2 || (state_transition_count >= 1 && !mutated_keys_set.is_empty());
    let conformance_ok = events.len() >= min_steps
        && missing_required.is_empty()
        && transition_required_ok
        && !itf_value_divergence_rejected;
    let diagnostic = if degenerate_constant_trace {
        Some(
            "P4-T1 fail-closed: runtime @TRACE probe emitted identical constant states (stateTransitionCount == 0, mutatedStateKeys == []); emit at least one real state transition exercising the system under test."
                .to_owned(),
        )
    } else if !missing_required.is_empty() {
        Some(format!(
            "Runtime @TRACE probe missing required state keys: {:?}",
            missing_required
        ))
    } else if events.len() < min_steps {
        Some(format!(
            "Runtime @TRACE probe emitted {} events, fewer than minTraceSteps={min_steps}",
            events.len()
        ))
    } else if itf_value_divergence_rejected {
        Some(format!(
            "P4-T2 fail-closed: runtime @TRACE values diverged from Quint ITF counterexample (itfStates={}, alignedKeys={:?}, matchedSteps={}/{}, terminalStateMatched={})",
            itf_lookups.len(),
            itf_aligned_keys,
            itf_matched_step_count,
            required_itf_matches,
            itf_terminal_state_matched
        ))
    } else {
        None
    };
    RuntimeTraceEvaluation {
        event_count: events.len(),
        distinct_state_count: distinct_states.len(),
        state_transition_count,
        observed_keys: observed_keys.into_iter().collect(),
        mutated_keys: mutated_keys_set.into_iter().collect(),
        missing_required,
        covered_overlay_vars,
        degenerate_constant_trace,
        itf_states_available: itf_lookups.len(),
        itf_aligned_keys,
        itf_matched_step_count,
        itf_terminal_state_matched,
        itf_value_alignment_verified,
        itf_value_divergence_rejected,
        trace_digest,
        conformance_ok,
        diagnostic,
    }
}

/// Executes an ephemeral runtime trace probe strictly inside an isolated detached
/// Git worktree (never mutating the target repo), captures `@TRACE {json}` NDJSON
/// state transitions, and checks bidirectional Model<->Code state conformance
/// (absorbing & surpassing Specula's trace validation under read-only Cedar).
pub(crate) fn run_trace_conformance_sandbox(
    req: &Value,
    overlay_vars: &[String],
    itf_states: &[serde_json::Map<String, Value>],
) -> Result<Value> {
    let repo_str = req["repo"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| err("TraceConformance requires `repo` path"))?;
    let repo_dir = Path::new(repo_str);
    let base_ref = req["baseRef"]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("HEAD");
    let trace_id = validate_safe_identifier(
        req["traceId"]
            .as_str()
            .ok_or_else(|| err("TraceConformance requires `traceId`"))?,
        "traceId",
    )?;
    let model_id = validate_safe_identifier(
        req["modelId"]
            .as_str()
            .ok_or_else(|| err("TraceConformance requires `modelId`"))?,
        "modelId",
    )?;
    let target_lang = req["targetLang"]
        .as_str()
        .filter(|l| matches!(*l, "rust" | "go" | "scheme" | "ts" | "c" | "cpp" | "python"))
        .ok_or_else(|| err("TraceConformance requires valid `targetLang`"))?;
    let limits = ReproSandboxLimits::from_request(req);
    let context_digest = req["contextDigest"].as_str().unwrap_or("");
    let timeout_secs = req["timeoutSecs"]
        .as_u64()
        .unwrap_or(limits.default_timeout_secs)
        .clamp(1, limits.max_timeout_secs);
    let min_steps = req["minTraceSteps"].as_u64().unwrap_or(2).clamp(1, 1000) as usize;
    let require_itf_value_alignment = req
        .get("requireItfValueAlignment")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let required_keys: Vec<String> = match req.get("requiredStateKeys").and_then(Value::as_array) {
        Some(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect(),
        None => Vec::new(),
    };

    // Reuse allowlisted command validation by mapping `traceCommand` -> `reproCommand`.
    let mut cmd_wrapper = serde_json::Map::new();
    if let Some(tc) = req.get("traceCommand") {
        cmd_wrapper.insert("reproCommand".to_owned(), tc.clone());
    }
    let (argv, cmd_display) = parse_allowlisted_repro_argv(&Value::Object(cmd_wrapper))?;

    let vcs = aitia_jj::observe_vcs_sidecar_state(repo_dir, base_ref)
        .map_err(|e| err(format!("TraceConformance VCS observation failed: {e}")))?;
    // Always observe trace conformance against the audited HEAD commit (not an earlier merge-base
    // passed via `baseRef` for PR diff scoping). When `baseRef == "HEAD"`, head == base.
    let trace_wt = IsolatedWorktreeGuard::create(repo_dir, &vcs.head_commit, "trace")?;

    if let Some(probe_path_raw) = req
        .get("traceProbePath")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
    {
        let probe_rel = validate_safe_rel_path(probe_path_raw)?;
        let probe_src = req
            .get("traceProbeSource")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                err("TraceConformance with `traceProbePath` requires `traceProbeSource`")
            })?;
        if probe_src.len() > limits.max_repro_test_bytes {
            return Err(err(format!(
                "`traceProbeSource` exceeds configured maxReproTestBytes ({}) limit",
                limits.max_repro_test_bytes
            )));
        }
        inject_repro_test_file(trace_wt.path(), &probe_rel, probe_src)?;
    }

    let run = run_bounded_sandbox_cmd_with_limit(
        &argv,
        trace_wt.path(),
        Duration::from_secs(timeout_secs),
        limits.max_output_bytes,
    )?;
    let probe_passed = run.exit_code == Some(0) && !run.timed_out;
    let eval = evaluate_runtime_ndjson_trace(
        &run.output_excerpt,
        &required_keys,
        overlay_vars,
        min_steps,
        itf_states,
        require_itf_value_alignment,
    );
    let conformance_verified = probe_passed && eval.conformance_ok;

    Ok(json!({
        "schema": TRACE_CONFORMANCE_RECEIPT_SCHEMA,
        "traceId": trace_id,
        "modelId": model_id,
        "contextDigest": context_digest,
        "targetLang": target_lang,
        "traceCommand": cmd_display,
        "baseCommit": vcs.base_commit,
        "sandboxConfinement": run.sandbox_confinement,
        "kernelNetworkBlocked": run.kernel_network_blocked,
        "machineExecuted": true,
        "probeExitCode": run.exit_code,
        "probeTimedOut": run.timed_out,
        "probePassed": probe_passed,
        "traceEventCount": eval.event_count,
        "distinctStateCount": eval.distinct_state_count,
        "stateTransitionCount": eval.state_transition_count,
        "degenerateConstantTrace": eval.degenerate_constant_trace,
        "minTraceSteps": min_steps,
        "observedStateKeys": eval.observed_keys,
        "mutatedStateKeys": eval.mutated_keys,
        "missingRequiredKeys": eval.missing_required,
        "overlayVarCoverage": eval.covered_overlay_vars,
        "itfStatesAvailable": eval.itf_states_available,
        "itfAlignedStateKeys": eval.itf_aligned_keys,
        "itfMatchedStepCount": eval.itf_matched_step_count,
        "itfTerminalStateMatched": eval.itf_terminal_state_matched,
        "itfValueAlignmentRequired": require_itf_value_alignment,
        "itfValueAlignmentVerified": eval.itf_value_alignment_verified,
        "itfValueDivergenceRejected": eval.itf_value_divergence_rejected,
        "traceDigest": eval.trace_digest,
        "conformanceVerified": conformance_verified,
        "diagnostic": eval.diagnostic,
        "outputExcerpt": run.output_excerpt,
        "actionAuthorized": false,
    }))
}

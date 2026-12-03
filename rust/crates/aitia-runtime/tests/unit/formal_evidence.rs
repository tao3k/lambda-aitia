// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Unit tests for DE formal evidence validation, ephemeral Quint/Lean overlays,
//! Anti-Shadow-Import coverage, and Quint ITF value normalization.

use serde_json::{Value, json};

use super::itf::{
    evaluate_quint_shadow_import_coverage, extract_countermodel_itf_spec,
    extract_normalized_itf_states,
};
use super::lean_overlay::{resolve_de_lean_models_env, run_ephemeral_lean_overlay};
use super::quint_overlay::{
    resolve_de_quint_models_root, resolve_quint_binary, run_ephemeral_quint_overlay,
};
use super::validator::{FORMAL_EVIDENCE_SCHEMA, verify_formal_evidence};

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
    let ok =
        verify_formal_evidence(&base_formal_payload(&ctx), &ctx).expect("confirmed witness passes");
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

#[test]
fn anti_junk_formalization_gate_rejects_vacuous_quint_and_lean_overlays() {
    let ctx = hex64('3');
    let junk_quint =
        "// @countermodel step=step invariant=safe max-steps=4\nmodule j {\n  val safe = true\n}\n";
    let q_out = run_ephemeral_quint_overlay(junk_quint, Some("Junk.qnt"), &ctx, None);
    assert_eq!(q_out["passed"], json!(false));
    assert!(
        q_out["junkFormalizationFindings"]
            .as_array()
            .is_some_and(|a| !a.is_empty()),
        "expected junk findings: {q_out}"
    );

    let junk_lean = "-- @countermodel\ntheorem fake : True := trivial\ntheorem fakeCountermodel : 0 = 0 := rfl\n";
    let l_out = run_ephemeral_lean_overlay(junk_lean, Some("Junk.lean"), &ctx, None);
    assert_eq!(l_out["passed"], json!(false));
    assert_eq!(l_out["proofClean"], json!(false));
    assert!(
        l_out["junkFormalizationFindings"]
            .as_array()
            .is_some_and(|a| a.len() >= 2),
        "expected Lean junk findings: {l_out}"
    );

    // Phase 26: General syntactic reflexive identities (`2 = 2`, `x = x`) and domainless
    // ground-arithmetic overlays MUST also be rejected fail-closed.
    let junk_refl_const = "-- @countermodel\ntheorem t : 2 = 2 := rfl\ntheorem idCountermodel (x : Nat) :\n  x = x := by rfl\n";
    let l_refl = run_ephemeral_lean_overlay(junk_refl_const, Some("JunkRefl.lean"), &ctx, None);
    assert_eq!(l_refl["passed"], json!(false));
    assert!(
        l_refl["junkFormalizationFindings"]
            .as_array()
            .is_some_and(|a| a.len() >= 2),
        "expected reflexive identity findings: {l_refl}"
    );

    let junk_domainless = "-- @countermodel\ntheorem add_one : 1 + 1 = 2 := by decide\ntheorem addCountermodel : 2 + 2 = 4 := rfl\n";
    let l_dom =
        run_ephemeral_lean_overlay(junk_domainless, Some("JunkDomainless.lean"), &ctx, None);
    assert_eq!(l_dom["passed"], json!(false));
    assert!(
        l_dom["junkFormalizationFindings"]
            .as_array()
            .is_some_and(|a| a
                .iter()
                .any(|v| v.as_str().unwrap_or("").contains("domainless"))),
        "expected domainless overlay finding: {l_dom}"
    );

    // Legitimate standalone overlay WITH domain `def` + non-reflexive countermodel witness passes junk check.
    if resolve_de_lean_models_env().is_some() {
        let real_domain_lean = r#"-- @countermodel
def clampCap (cap : Int) : Int := if cap < 0 then 0 else cap

theorem clampCapNonNeg (n : Int) (h : 0 ≤ n) : clampCap n = n := by
  unfold clampCap
  split <;> omega

theorem negativeCapCountermodel : clampCap (-1) = 0 := rfl
"#;
        let l_real =
            run_ephemeral_lean_overlay(real_domain_lean, Some("RealDomain.lean"), &ctx, None);
        assert_eq!(
            l_real["passed"],
            json!(true),
            "real domain overlay should pass: {l_real}"
        );
        assert_eq!(l_real["proofClean"], json!(true));
    }
}

#[test]
fn de_library_direct_import_works_for_quint_and_lean_overlays() {
    let ctx = hex64('4');
    if resolve_quint_binary().is_some() && resolve_de_quint_models_root().is_some() {
        let src = r#"// @quint-extends engineering.concurrency.fenced-coalescing-mailbox
// @countermodel step=stepMailboxFlood invariant=safety max-steps=6
module de_import_overlay {
  import concurrency_fenced_mailbox.* from "./de-library/engineering/concurrency/fenced-coalescing-mailbox/FencedCoalescingMailbox"
  run overlayPositiveTest = coalescedStaleDropTest
  run overlayCountermodelTest = mailboxFloodViolatesSafetyTest
}
"#;
        let out = run_ephemeral_quint_overlay(src, Some("DeImportOverlay.qnt"), &ctx, None);
        assert_eq!(out["passed"], json!(true), "quint de import output: {out}");
        assert_eq!(out["deLibraryMounted"], json!(true));
        assert_eq!(out["itfCounterexampleCaptured"], json!(true));
        assert!(
            out["importedDeLibraryModules"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        );
    }

    if resolve_de_lean_models_env().is_some() {
        let lean_src = r#"-- @lean-extends DeterministicEngineering.Engineering.Backpressure
-- @countermodel
import DeterministicEngineering.Engineering.Backpressure

theorem bounded_add_comm (a b : Nat) : a + b = b + a := Nat.add_comm a b

theorem unboundedCountermodel (n : Nat) : n < n + 1 := Nat.lt_succ_self n
"#;
        let l_out =
            run_ephemeral_lean_overlay(lean_src, Some("DeImportLeanOverlay.lean"), &ctx, None);
        assert_eq!(
            l_out["passed"],
            json!(true),
            "lean de import output: {l_out}"
        );
        assert_eq!(l_out["deLibraryMounted"], json!(true));
        assert_eq!(l_out["proofClean"], json!(true));
        assert!(
            l_out["importedDeLibraryModules"]
                .as_array()
                .is_some_and(|a| !a.is_empty())
        );
    }
}

#[test]
fn shadow_import_coverage_gate_detects_base_only_itf_traces() {
    let src = r#"
module sandbox_overlay {
  import tool_sandbox.* from "./de-library/engineering/defense/tool-sandbox-rpc-boundary/ToolSandboxRpcBoundary"
  var childAlive: bool
  var pipeBlocked: bool
}
"#;
    let imported =
        vec!["engineering/defense/tool-sandbox-rpc-boundary/ToolSandboxRpcBoundary".to_owned()];

    // Case 1: ITF only exercised imported base variable `h` -> shadow-import warning fires!
    let (decl, exercised, shadow_only, warn) =
        evaluate_quint_shadow_import_coverage(src, &["h".to_owned()], &imported);
    assert_eq!(
        decl,
        vec!["childAlive".to_owned(), "pipeBlocked".to_owned()]
    );
    assert!(exercised.is_empty());
    assert!(shadow_only);
    assert!(warn.is_some());

    // Case 2: ITF exercised overlay-specific variable -> clean!
    let (_, exercised2, shadow_only2, warn2) = evaluate_quint_shadow_import_coverage(
        src,
        &["h".to_owned(), "sandbox_overlay::childAlive".to_owned()],
        &imported,
    );
    assert_eq!(exercised2, vec!["childAlive".to_owned()]);
    assert!(!shadow_only2);
    assert!(warn2.is_none());
}

#[test]
fn normalize_itf_value_decodes_quint_bigint_records_sets_maps_and_strips_meta() {
    let raw_states = vec![json!({
        "#meta": { "index": 0 },
        "h": {
            "activeEpoch": { "#bigint": "2" },
            "pendingSlots": { "#bigint": "3" },
            "ready": true
        },
        "tags": { "#set": ["b", "a"] },
        "pair": { "#tup": [{ "#bigint": "1" }, "ok"] },
        "counts": { "#map": [[{ "#bigint": "7" }, { "#bigint": "9" }]] }
    })];
    let norm = extract_normalized_itf_states(&raw_states);
    assert_eq!(norm.len(), 1);
    assert!(norm[0].get("#meta").is_none());
    assert_eq!(norm[0]["h"]["activeEpoch"], json!(2));
    assert_eq!(norm[0]["h"]["pendingSlots"], json!(3));
    assert_eq!(norm[0]["h"]["ready"], json!(true));
    assert_eq!(norm[0]["tags"], json!(["a", "b"]));
    assert_eq!(norm[0]["pair"], json!([1, "ok"]));
    assert_eq!(norm[0]["counts"], json!({ "7": 9 }));
}

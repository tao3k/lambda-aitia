// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Unit tests for allowlisted runner parsing, `nono` kernel sandbox confinement,
//! bounded pipe draining, and P4-T1/P4-T2 runtime `@TRACE` conformance gates.

#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::command::{
    MAX_REPRO_OUTPUT_BYTES, parse_allowlisted_repro_argv, resolve_nono_binary,
    run_bounded_sandbox_cmd,
};
use super::trace_conformance::evaluate_runtime_ndjson_trace;
use super::worktree::validate_safe_rel_path;

#[test]
fn allowlist_rejects_shells_metacharacters_and_eval_flags() {
    assert!(parse_allowlisted_repro_argv(&json!({"reproCommand": "cargo test --lib"})).is_ok());
    assert!(
        parse_allowlisted_repro_argv(&json!({"reproCommand": ["go", "test", "./..."]})).is_ok()
    );
    assert!(
        parse_allowlisted_repro_argv(&json!({"reproCommand": ["gxi", "repro_test.ss"]})).is_ok()
    );
    assert!(
        parse_allowlisted_repro_argv(&json!({"reproCommand": ["gerbil-sut", "run", "probe.ss"]}))
            .is_ok()
    );
    assert!(
        parse_allowlisted_repro_argv(
            &json!({"reproCommand": ["gerbil-sut", "run-o1", "probe.ss"]})
        )
        .is_ok()
    );
    assert!(
        parse_allowlisted_repro_argv(
            &json!({"reproCommand": ["gerbil-sut", "diff-o0-o1", "repro.ss"]})
        )
        .is_ok()
    );
    assert!(
        parse_allowlisted_repro_argv(&json!({
            "reproCommand": ["cc-test", "-fsanitize=address,undefined", "-I.", "cJSON.c", "tests/aitia_repro.c"]
        }))
        .is_ok()
    );
    assert!(
        parse_allowlisted_repro_argv(&json!({
            "reproCommand": ["c++-test", "-std=c++17", "-I", "include", "tests/repro.cpp"]
        }))
        .is_ok()
    );

    for bad in [
        json!({"reproCommand": "sh -c 'exit 1'"}),
        json!({"reproCommand": "cargo test; rm -rf /"}),
        json!({"reproCommand": "cargo run --bin hack"}),
        json!({"reproCommand": ["gxi", "-e", "(exit 1)"]}),
        json!({"reproCommand": "python3 -c 'import os'"}),
        json!({"reproCommand": ["/tmp/evil/cargo", "test"]}),
        json!({"reproCommand": ["./go", "test", "./..."]}),
        json!({"reproCommand": ["../pytest"]}),
        json!({"reproCommand": ["cc-test", "-o", "/tmp/evil", "a.c"]}),
        json!({"reproCommand": ["cc-test", "-I/etc", "a.c"]}),
        json!({"reproCommand": ["cc-test", "../escape.c"]}),
        json!({"reproCommand": ["cc-test", "not_c.py"]}),
        json!({"reproCommand": ["cc-test", "-fsanitize=address"]}),
    ] {
        assert!(
            parse_allowlisted_repro_argv(&bad).is_err(),
            "expected refusal for {bad}"
        );
    }

    assert!(validate_safe_rel_path("../escape.ss").is_err());
    assert!(validate_safe_rel_path("/etc/passwd").is_err());
    assert!(validate_safe_rel_path(".git/hooks/pre-commit").is_err());
    assert!(validate_safe_rel_path("tests/repro_test.ss").is_ok());
}

#[test]
fn runtime_ndjson_trace_conformance_validates_state_keys_and_rejects_gaps() {
    let log = "\
running 1 test
@TRACE {\"activeEpoch\": 1, \"appliedEpoch\": 0, \"errCount\": 0}
@TRACE {\"activeEpoch\": 2, \"appliedEpoch\": 1, \"errCount\": 1}
test result: ok
";
    let req = vec!["activeEpoch".to_owned(), "errCount".to_owned()];
    let ov_vars = vec!["activeEpoch".to_owned(), "appliedEpoch".to_owned()];
    let eval = evaluate_runtime_ndjson_trace(log, &req, &ov_vars, 2, &[], false);
    assert!(eval.conformance_ok);
    assert_eq!(eval.event_count, 2);
    assert_eq!(eval.distinct_state_count, 2);
    assert_eq!(eval.state_transition_count, 1);
    assert!(!eval.degenerate_constant_trace);
    assert!(eval.missing_required.is_empty());
    assert_eq!(eval.observed_keys.len(), 3);
    assert_eq!(eval.mutated_keys.len(), 3);
    assert_eq!(eval.covered_overlay_vars.len(), 2);
    assert!(eval.trace_digest.starts_with("sha256:"));

    let req_missing = vec!["nonExistentStateVar".to_owned()];
    let eval2 = evaluate_runtime_ndjson_trace(log, &req_missing, &ov_vars, 2, &[], false);
    assert!(!eval2.conformance_ok);
    assert_eq!(
        eval2.missing_required,
        vec!["nonExistentStateVar".to_owned()]
    );

    // P4-T1 Anti-Constant-State Gate: identical repeated snapshots MUST fail closed!
    let constant_log = "\
@TRACE {\"activeEpoch\": 0, \"appliedEpoch\": 0, \"errCount\": 0}
@TRACE {\"activeEpoch\": 0, \"appliedEpoch\": 0, \"errCount\": 0}
";
    let eval_const = evaluate_runtime_ndjson_trace(constant_log, &req, &ov_vars, 2, &[], false);
    assert!(!eval_const.conformance_ok);
    assert!(eval_const.degenerate_constant_trace);
    assert_eq!(eval_const.state_transition_count, 0);
    assert_eq!(eval_const.distinct_state_count, 1);
    assert!(eval_const.mutated_keys.is_empty());
    assert!(
        eval_const
            .diagnostic
            .as_deref()
            .is_some_and(|d| d.contains("P4-T1"))
    );

    // P4-T2 Step-Level ITF Counterexample Value Alignment Gate:
    // DE record-wrapped Quint ITF states (including an intermediate stutter state)
    // align cleanly via LCS against flat runtime @TRACE values.
    let itf_states: Vec<serde_json::Map<String, Value>> = vec![
        json!({"h": {"activeEpoch": 0, "pendingSlots": 0}})
            .as_object()
            .expect("obj")
            .clone(),
        json!({"h": {"activeEpoch": 0, "pendingSlots": 0}})
            .as_object()
            .expect("obj")
            .clone(),
        json!({"h": {"activeEpoch": 1, "pendingSlots": 1}})
            .as_object()
            .expect("obj")
            .clone(),
        json!({"h": {"activeEpoch": 2, "pendingSlots": 2}})
            .as_object()
            .expect("obj")
            .clone(),
    ];
    let aligned_log = "\
@TRACE {\"activeEpoch\": 0, \"pendingSlots\": 0}
@TRACE {\"activeEpoch\": 1, \"pendingSlots\": 1}
@TRACE {\"activeEpoch\": 2, \"pendingSlots\": 2}
";
    let itf_req = vec!["activeEpoch".to_owned(), "pendingSlots".to_owned()];
    let eval_aligned =
        evaluate_runtime_ndjson_trace(aligned_log, &itf_req, &ov_vars, 2, &itf_states, true);
    assert!(eval_aligned.conformance_ok);
    assert!(eval_aligned.itf_value_alignment_verified);
    assert!(!eval_aligned.itf_value_divergence_rejected);
    assert!(eval_aligned.itf_terminal_state_matched);
    assert_eq!(eval_aligned.itf_matched_step_count, 3);
    assert_eq!(
        eval_aligned.itf_aligned_keys,
        vec!["activeEpoch".to_owned(), "pendingSlots".to_owned()]
    );

    // Value-divergent probe (passes P4-T1 state transition, but never reproduces ITF terminal witness)
    // MUST be rejected fail-closed under P4-T2 when require_itf_value_alignment=true!
    let divergent_log = "\
@TRACE {\"activeEpoch\": 0, \"pendingSlots\": 0}
@TRACE {\"activeEpoch\": 1, \"pendingSlots\": 1}
";
    let eval_div =
        evaluate_runtime_ndjson_trace(divergent_log, &itf_req, &ov_vars, 2, &itf_states, true);
    assert!(!eval_div.conformance_ok);
    assert!(!eval_div.itf_value_alignment_verified);
    assert!(eval_div.itf_value_divergence_rejected);
    assert!(!eval_div.itf_terminal_state_matched);
    assert!(
        eval_div
            .diagnostic
            .as_deref()
            .is_some_and(|d| d.contains("P4-T2"))
    );
}

#[cfg(unix)]
#[test]
fn bounded_sandbox_cmd_drains_large_output_and_kills_descendant_tree_on_timeout() {
    let dir = tempfile::tempdir().expect("tempdir");

    // 1. Verbose output (>512 KiB) MUST NOT deadlock pipe buffers and MUST stay bounded.
    let verbose_argv = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        "dd if=/dev/zero bs=1024 count=600 2>/dev/null | tr '\\0' 'A'".to_owned(),
    ];
    let verbose = run_bounded_sandbox_cmd(&verbose_argv, dir.path(), Duration::from_secs(5))
        .expect("verbose command should complete without pipe deadlock");
    assert!(!verbose.timed_out);
    assert_eq!(verbose.exit_code, Some(0));
    assert_eq!(verbose.output_excerpt.len(), MAX_REPRO_OUTPUT_BYTES);

    // 2. Timeout MUST kill both parent and descendant holding stdout open promptly.
    let started = Instant::now();
    let tree_argv = vec![
        "sh".to_owned(),
        "-c".to_owned(),
        "(sleep 30) & wait".to_owned(),
    ];
    let timed = run_bounded_sandbox_cmd(&tree_argv, dir.path(), Duration::from_millis(250))
        .expect("timed-out process tree should return cleanly");
    assert!(timed.timed_out);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "descendant holding stdout open must be killed with process group (elapsed={:?})",
        started.elapsed()
    );
}

#[cfg(unix)]
#[test]
fn nono_kernel_sandbox_confines_secrets_when_nono_is_installed() {
    let Some(_) = resolve_nono_binary() else {
        return;
    };
    let dir = tempfile::tempdir().expect("tempdir");

    // Inside nono, running in the ephemeral worktree succeeds and reports kernel confinement.
    let ok_argv = vec!["echo".to_owned(), "nono-ok".to_owned()];
    let ok_res = run_bounded_sandbox_cmd(&ok_argv, dir.path(), Duration::from_secs(5))
        .expect("echo inside nono");
    assert_eq!(ok_res.sandbox_confinement, "nono-kernel-block-net");
    assert!(ok_res.kernel_network_blocked);
    assert_eq!(ok_res.exit_code, Some(0));
    assert!(ok_res.output_excerpt.contains("nono-ok"));

    // Attempting to list $HOME/.ssh MUST be blocked at the OS kernel layer.
    if let Ok(home) = std::env::var("HOME") {
        let ssh_dir = PathBuf::from(home).join(".ssh");
        if ssh_dir.is_dir() {
            let probe_argv = vec!["ls".to_owned(), ssh_dir.to_string_lossy().into_owned()];
            let denied = run_bounded_sandbox_cmd(&probe_argv, dir.path(), Duration::from_secs(5))
                .expect("ls ~/.ssh under nono");
            assert_ne!(
                denied.exit_code,
                Some(0),
                "nono kernel sandbox MUST deny reading ~/.ssh"
            );
        }
    }
}

#[test]
fn gerbil_sut_runner_allowlist_enforces_m3_isolation_and_safe_paths() {
    let ok_run = parse_allowlisted_repro_argv(&json!({
        "reproCommand": ["gerbil-sut", "run", "tests/repro_probe.ss"]
    }));
    assert!(
        ok_run.is_ok(),
        "gerbil-sut run <rel.ss> must be admitted: {ok_run:?}"
    );

    let ok_diff = parse_allowlisted_repro_argv(&json!({
        "reproCommand": ["gerbil-sut", "diff-o0-o1", "tests/repro_o0_o1.ss"]
    }));
    assert!(
        ok_diff.is_ok(),
        "gerbil-sut diff-o0-o1 <rel.ss> must be admitted: {ok_diff:?}"
    );

    let bad_sub = parse_allowlisted_repro_argv(&json!({
        "reproCommand": ["gerbil-sut", "eval", "tests/repro.ss"]
    }));
    assert!(
        bad_sub.is_err(),
        "unknown gerbil-sut subcommand must fail closed"
    );

    let bad_trav = parse_allowlisted_repro_argv(&json!({
        "reproCommand": ["gerbil-sut", "diff-o0-o1", "../outside.ss"]
    }));
    assert!(
        bad_trav.is_err(),
        "path traversal in gerbil-sut must fail closed"
    );

    let bad_ext = parse_allowlisted_repro_argv(&json!({
        "reproCommand": ["gerbil-sut", "run", "tests/repro.sh"]
    }));
    assert!(
        bad_ext.is_err(),
        "non-.ss input in gerbil-sut must fail closed"
    );
}

#[test]
fn anti_text_oracle_rejects_pytest_for_scheme_patches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = super::repro_witness::run_repro_witness_sandbox(
        &json!({
            "repo": dir.path().display().to_string(),
            "witnessId": "gap13-pytest-scheme-reject",
            "modelId": "compiler-soundness",
            "targetLang": "scheme",
            "itfTraceDigest": "sha256:0000000000000000000000000000000000000000000000000000000000000000",
            "reproCommand": ["pytest", "tests/test_parse_ss.py"],
            "reproTestPath": "tests/test_parse_ss.py",
            "reproTestSource": "def test_x(): assert False\n",
            "patchReplacements": [{
                "path": "src/gerbil/core/type.ss",
                "oldText": "foo",
                "newText": "bar"
            }]
        }),
        None,
    )
    .expect_err("pytest on .ss patch must fail closed under Gap 13");
    let msg = err.to_string();
    assert!(
        msg.contains("anti-text-oracle"),
        "expected anti-text-oracle diagnostic, got: {msg}"
    );
}

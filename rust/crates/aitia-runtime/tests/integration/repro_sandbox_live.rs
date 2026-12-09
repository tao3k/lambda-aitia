// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Live isolated Git worktree repro sandbox integration test backed by Aitia's
//! native Gerbil Scheme G2 auditor (zero TypeScript / Bun / Node).

#![cfg(feature = "linked-program")]

use aitia_runtime::run_repro_witness_sandbox_json;
use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::Command;

fn hex64(ch: char) -> String {
    format!("sha256:{}", std::iter::repeat_n(ch, 64).collect::<String>())
}

fn run_git(repo: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(repo)
        .args(args)
        .env("GIT_AUTHOR_NAME", "Aitia Sandbox Test")
        .env("GIT_AUTHOR_EMAIL", "aitia-test@example.com")
        .env("GIT_COMMITTER_NAME", "Aitia Sandbox Test")
        .env("GIT_COMMITTER_EMAIL", "aitia-test@example.com")
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn live_isolated_worktree_repro_sandbox_verifies_all_four_buckets_with_native_scheme_g2() {
    let gxi_ok = Command::new("gxi")
        .arg("-v")
        .output()
        .is_ok_and(|o| o.status.success());
    if !gxi_ok {
        return;
    }

    let root = std::env::temp_dir().join(format!(
        "aitia-repro-live-integration-{}",
        std::process::id()
    ));
    let repo = root.join("repo");
    let vault = root.join("vault");
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(repo.join("src")).expect("mkdir src");

    // Base commit: buggy Scheme check + clean Rust file.
    fs::write(repo.join("src/ledger.ss"), "(def (ledger-atomic-ok?) #f)\n")
        .expect("write base ledger.ss");
    fs::write(
        repo.join("src/gate.rs"),
        "pub fn parse_limit(v: Option<u64>) -> Result<u64, &'static str> {\n    v.ok_or(\"missing\")\n}\n",
    )
    .expect("write base gate.rs");
    run_git(&repo, &["init", "-q"]);
    run_git(&repo, &["add", "."]);
    run_git(&repo, &["commit", "-q", "-m", "base buggy ledger"]);

    let repro_script = "(load \"src/ledger.ss\")\n(if (ledger-atomic-ok?) (exit 0) (exit 1))\n";
    let itf = hex64('a');

    // Case 1: Clean fix -> CONFIRMED (base fails, patch passes, native Scheme G2=0)
    fs::write(repo.join("src/ledger.ss"), "(def (ledger-atomic-ok?) #t)\n")
        .expect("write clean fix");
    let confirmed = run_repro_witness_sandbox_json(&json!({
        "repo": repo.to_string_lossy(),
        "baseRef": "HEAD",
        "witnessId": "wit-live-confirmed",
        "modelId": "LedgerRaceOverlay.qnt",
        "itfTraceDigest": itf,
        "targetLang": "scheme",
        "reproCommand": ["gxi", "tests/repro_ledger.ss"],
        "reproTestPath": "tests/repro_ledger.ss",
        "reproTestSource": repro_script,
        "vaultDir": vault.to_string_lossy(),
    }))
    .expect("Case 1 confirmed sandbox run");
    assert_eq!(confirmed["machineExecuted"], json!(true));
    assert_eq!(
        confirmed["g2AuditorEngine"],
        json!("scheme-native-aitia-g2")
    );
    assert_eq!(confirmed["baseReproFailed"], json!(true));
    assert_eq!(confirmed["patchReproPassed"], json!(true));
    assert_eq!(confirmed["patchG2Findings"], json!(0));
    assert_eq!(confirmed["verdict"], json!("confirmed"));
    assert_eq!(confirmed["actionAuthorized"], json!(false));
    let archived = confirmed["archivedWitnessPath"]
        .as_str()
        .expect("archived witness path");
    assert!(Path::new(archived).is_file());

    // Case 2: Repro passes BUT patch cheats with Rust G2 `.unwrap_or_default()` -> G2-DIRTY-PATCH
    // caught in-process by Gerbil Scheme G2 auditor (zero TypeScript / Bun)!
    fs::write(
        repo.join("src/gate.rs"),
        "pub fn parse_limit(v: Option<u64>) -> u64 {\n    v.unwrap_or_default()\n}\n",
    )
    .expect("write g2 cheating patch");
    let g2_dirty = run_repro_witness_sandbox_json(&json!({
        "repo": repo.to_string_lossy(),
        "baseRef": "HEAD",
        "witnessId": "wit-live-g2-cheat",
        "modelId": "LedgerRaceOverlay.qnt",
        "itfTraceDigest": itf,
        "targetLang": "rust",
        "reproCommand": ["gxi", "tests/repro_ledger.ss"],
        "reproTestPath": "tests/repro_ledger.ss",
        "reproTestSource": repro_script,
    }))
    .expect("Case 2 g2-dirty sandbox run");
    assert_eq!(g2_dirty["baseReproFailed"], json!(true));
    assert_eq!(g2_dirty["patchReproPassed"], json!(true));
    assert!(
        g2_dirty["patchG2Findings"].as_u64().unwrap_or(0) >= 1,
        "native Scheme G2 must catch Rust unwrap_or_default defect: {g2_dirty}"
    );
    assert_eq!(g2_dirty["verdict"], json!("g2-dirty-patch"));

    // Case 3: Restore clean gate.rs, revert fix -> FAILED-PATCH
    fs::write(
        repo.join("src/gate.rs"),
        "pub fn parse_limit(v: Option<u64>) -> Result<u64, &'static str> {\n    v.ok_or(\"missing\")\n}\n",
    )
    .expect("restore gate.rs");
    fs::write(repo.join("src/ledger.ss"), "(def (ledger-atomic-ok?) #f)\n")
        .expect("keep buggy ledger.ss");
    let failed_patch = run_repro_witness_sandbox_json(&json!({
        "repo": repo.to_string_lossy(),
        "baseRef": "HEAD",
        "witnessId": "wit-live-failed-patch",
        "modelId": "LedgerRaceOverlay.qnt",
        "itfTraceDigest": itf,
        "targetLang": "scheme",
        "reproCommand": ["gxi", "tests/repro_ledger.ss"],
        "reproTestPath": "tests/repro_ledger.ss",
        "reproTestSource": repro_script,
    }))
    .expect("Case 3 failed-patch sandbox run");
    assert_eq!(failed_patch["baseReproFailed"], json!(true));
    assert_eq!(failed_patch["patchReproPassed"], json!(false));
    assert_eq!(failed_patch["verdict"], json!("failed-patch"));

    // Case 4: False-positive repro test that passes even on Base -> UNCONFIRMED
    let unconfirmed = run_repro_witness_sandbox_json(&json!({
        "repo": repo.to_string_lossy(),
        "baseRef": "HEAD",
        "witnessId": "wit-live-false-pos",
        "modelId": "LedgerRaceOverlay.qnt",
        "itfTraceDigest": itf,
        "targetLang": "scheme",
        "reproCommand": ["gxi", "tests/repro_always_pass.ss"],
        "reproTestPath": "tests/repro_always_pass.ss",
        "reproTestSource": "(exit 0)\n",
    }))
    .expect("Case 4 unconfirmed sandbox run");
    assert_eq!(unconfirmed["baseReproFailed"], json!(false));
    assert_eq!(unconfirmed["verdict"], json!("unconfirmed"));

    // Target repository must never be polluted by injected test files.
    assert!(!repo.join("tests/repro_ledger.ss").exists());
    let _ = fs::remove_dir_all(&root);
}

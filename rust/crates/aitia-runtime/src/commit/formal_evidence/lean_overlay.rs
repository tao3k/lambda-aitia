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

/// Strip line (`-- ...`) comments and detect whether the overlay defines at least
/// one domain model item (`def`, `structure`, `inductive`, `abbrev`, `class`, `opaque`).
fn has_lean_domain_definition(source: &str) -> bool {
    for line in source.lines() {
        let code = line.split("--").next().unwrap_or("").trim();
        let trimmed = code
            .strip_prefix("private ")
            .or_else(|| code.strip_prefix("protected "))
            .or_else(|| code.strip_prefix("noncomputable "))
            .unwrap_or(code)
            .trim_start();
        if trimmed.starts_with("def ")
            || trimmed.starts_with("structure ")
            || trimmed.starts_with("inductive ")
            || trimmed.starts_with("abbrev ")
            || trimmed.starts_with("class ")
            || trimmed.starts_with("opaque ")
        {
            return true;
        }
    }
    false
}

/// Extract `(start_line, signature_before_assign, body_after_assign)` for each
/// `theorem` / `lemma` declaration, supporting multi-line headers and bodies.
fn extract_lean_theorem_blocks(source: &str) -> Vec<(usize, String, String)> {
    let lines: Vec<&str> = source.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let code = lines[i].split("--").next().unwrap_or("").trim();
        let unprefixed = code
            .strip_prefix("private ")
            .or_else(|| code.strip_prefix("protected "))
            .unwrap_or(code)
            .trim_start();
        if unprefixed.starts_with("theorem ") || unprefixed.starts_with("lemma ") {
            let start_line = i + 1;
            let mut joined = unprefixed.to_owned();
            let mut j = i + 1;
            while j < lines.len() {
                let next_code = lines[j].split("--").next().unwrap_or("").trim();
                let next_unp = next_code
                    .strip_prefix("private ")
                    .or_else(|| next_code.strip_prefix("protected "))
                    .or_else(|| next_code.strip_prefix("noncomputable "))
                    .unwrap_or(next_code)
                    .trim_start();
                if next_unp.starts_with("theorem ")
                    || next_unp.starts_with("lemma ")
                    || next_unp.starts_with("def ")
                    || next_unp.starts_with("structure ")
                    || next_unp.starts_with("inductive ")
                    || next_unp.starts_with("abbrev ")
                    || next_unp.starts_with("end ")
                    || next_unp.starts_with("namespace ")
                {
                    break;
                }
                if !next_code.is_empty() {
                    joined.push(' ');
                    joined.push_str(next_code);
                }
                j += 1;
            }
            let (sig, body) = match joined.split_once(":=") {
                Some((s, b)) => (s.trim().to_owned(), b.trim().to_owned()),
                None => (joined.trim().to_owned(), String::new()),
            };
            blocks.push((start_line, sig, body));
            i = j;
        } else {
            i += 1;
        }
    }
    blocks
}

/// Extract the return proposition after the theorem's top-level `:` (skipping
/// `(...)`, `{...}`, `[...]` binders).
fn extract_theorem_return_prop(sig: &str) -> Option<&str> {
    let bytes = sig.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => depth = depth.saturating_sub(1),
            b':' if depth == 0 => {
                // Skip `:=` if somehow encountered.
                if i + 1 < bytes.len() && bytes[i + 1] == b'=' {
                    i += 2;
                    continue;
                }
                return Some(sig[i + 1..].trim());
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// True when `prop` is a syntactic reflexive identity `lhs = rhs` where
/// normalized `lhs == rhs` (e.g. `0 = 0`, `2 = 2`, `x = x`, `true = true`,
/// `(n + 1) = (n + 1)`).
fn is_syntactic_reflexive_identity(prop: &str) -> bool {
    let bytes = prop.as_bytes();
    let mut depth = 0usize;
    let mut eq_pos = None;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => depth = depth.saturating_sub(1),
            b'=' if depth == 0 => {
                let prev = i.checked_sub(1).map(|k| bytes[k]);
                let next = bytes.get(i + 1).copied();
                let is_compound = matches!(prev, Some(b'!' | b'<' | b'>' | b':' | b'='))
                    || matches!(next, Some(b'=' | b'>'));
                if !is_compound {
                    if eq_pos.is_some() {
                        // Multiple top-level `=` (unlikely in simple prop) -> bail conservatively.
                        return false;
                    }
                    eq_pos = Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    let Some(pos) = eq_pos else {
        return false;
    };
    let norm = |s: &str| -> String {
        let mut t = s.trim();
        while t.starts_with('(') && t.ends_with(')') && t.len() >= 2 {
            let inner = &t[1..t.len() - 1];
            let mut d = 0i32;
            let mut balanced = true;
            for ch in inner.chars() {
                match ch {
                    '(' => d += 1,
                    ')' => {
                        d -= 1;
                        if d < 0 {
                            balanced = false;
                            break;
                        }
                    }
                    _ => {}
                }
            }
            if balanced && d == 0 {
                t = inner.trim();
            } else {
                break;
            }
        }
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    };
    let lhs = norm(&prop[..pos]);
    let rhs = norm(&prop[pos + 1..]);
    !lhs.is_empty() && lhs == rhs
}

fn is_trivial_ground_proof_body(body: &str) -> bool {
    let normalized = body.split_whitespace().collect::<Vec<_>>().join(" ");
    matches!(
        normalized.as_str(),
        "rfl"
            | "by rfl"
            | "trivial"
            | "by trivial"
            | "True.intro"
            | "by decide"
            | "decide"
            | "by simp"
            | "by omega"
    ) || normalized.starts_with("Eq.refl ")
}

/// P4 / Anti-Junk-Formalization Gate for Lean 4 overlays (aligned with NeurIPS 2026
/// Guard-Aware Junk-Value Linter): rejects vacuous tautologies (`: True`, `False ->`,
/// syntactic reflexive identities `a = a` / `2 = 2` / `x = x`), and domainless
/// overlays that declare zero domain definitions (`def`/`structure`/`inductive`/`abbrev`)
/// and zero DE imports while proving only trivial ground tactics (`rfl`/`decide`/`simp`/`omega`).
fn detect_lean_junk_formalization(source: &str) -> Vec<String> {
    let mut findings = Vec::new();
    let blocks = extract_lean_theorem_blocks(source);
    let mut all_trivial_ground = !blocks.is_empty();

    for (line_no, sig, body) in &blocks {
        let prop = extract_theorem_return_prop(sig).unwrap_or("");
        if prop == "True"
            || body == "True.intro"
            || body == "trivial"
            || body == "by trivial"
        {
            findings.push(format!("line {line_no}: vacuous `True` theorem"));
        }
        if prop.contains("False ->") || prop.contains("False →") {
            findings.push(format!(
                "line {line_no}: vacuous `False -> ...` ex-falso theorem"
            ));
        }
        if is_syntactic_reflexive_identity(prop) {
            findings.push(format!(
                "line {line_no}: vacuous reflexive identity theorem `{prop}` (lhs == rhs)"
            ));
        }
        if !is_trivial_ground_proof_body(body) {
            all_trivial_ground = false;
        }
    }

    if all_trivial_ground
        && !has_lean_domain_definition(source)
        && extract_lean_de_imports(source).is_empty()
    {
        findings.push(
            "domainless Lean overlay: declares zero domain definitions (def/structure/inductive/abbrev) and zero DE library imports while proving only trivial ground tactics; formalize the target state/transition instead"
                .to_owned(),
        );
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

// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Quint ITF counterexample capture, `#bigint`/`#set`/`#map` normalization, and
//! Anti-Shadow-Import coverage detection.

use std::fs;
use std::path::Path;

use serde_json::Value;

use super::vault_io::run_bounded_quint_cmd;

pub(super) fn extract_countermodel_itf_spec(source: &str) -> Option<(String, String, u32)> {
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

const MAX_NORMALIZED_ITF_STATES: usize = 64;

pub(super) fn normalize_itf_value(val: &Value) -> Value {
    match val {
        Value::Object(map) => {
            if map.len() == 1 {
                if let Some(Value::String(raw_int)) = map.get("#bigint") {
                    if let Ok(n) = raw_int.parse::<i64>() {
                        return Value::Number(n.into());
                    }
                    if let Ok(n) = raw_int.parse::<u64>() {
                        return Value::Number(n.into());
                    }
                    return Value::String(raw_int.clone());
                }
                if let Some(Value::Array(items)) = map.get("#tup") {
                    return Value::Array(items.iter().map(normalize_itf_value).collect());
                }
                if let Some(Value::Array(items)) = map.get("#set") {
                    let mut normalized: Vec<Value> =
                        items.iter().map(normalize_itf_value).collect();
                    normalized.sort_by_cached_key(|v| match serde_json::to_string(v) {
                        Ok(s) => s,
                        Err(_) => String::new(),
                    });
                    return Value::Array(normalized);
                }
                if let Some(Value::Array(pairs)) = map.get("#map") {
                    let mut out_obj = serde_json::Map::new();
                    let mut all_scalar_keys = true;
                    for pair in pairs {
                        if let Some(arr) = pair.as_array()
                            && arr.len() == 2
                        {
                            let k_norm = normalize_itf_value(&arr[0]);
                            let v_norm = normalize_itf_value(&arr[1]);
                            let key_str = match k_norm {
                                Value::String(s) => Some(s),
                                Value::Number(n) => Some(n.to_string()),
                                Value::Bool(b) => Some(b.to_string()),
                                _ => None,
                            };
                            if let Some(ks) = key_str {
                                out_obj.insert(ks, v_norm);
                            } else {
                                all_scalar_keys = false;
                                break;
                            }
                        } else {
                            all_scalar_keys = false;
                            break;
                        }
                    }
                    if all_scalar_keys {
                        return Value::Object(out_obj);
                    }
                    return Value::Array(pairs.iter().map(normalize_itf_value).collect());
                }
            }
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                if k == "#meta" {
                    continue;
                }
                out.insert(k.clone(), normalize_itf_value(v));
            }
            Value::Object(out)
        }
        Value::Array(items) => Value::Array(items.iter().map(normalize_itf_value).collect()),
        other => other.clone(),
    }
}

pub(super) fn extract_normalized_itf_states(states: &[Value]) -> Vec<Value> {
    states
        .iter()
        .take(MAX_NORMALIZED_ITF_STATES)
        .filter_map(|st| {
            let Value::Object(_) = st else {
                return None;
            };
            Some(normalize_itf_value(st))
        })
        .collect()
}

pub(super) struct CapturedQuintItf {
    pub(super) step_count: usize,
    pub(super) vars: Vec<String>,
    pub(super) normalized_states: Vec<Value>,
    pub(super) digest: String,
    pub(super) raw_json: String,
}

pub(super) fn capture_quint_countermodel_itf(
    quint_bin: &Path,
    qnt_str: &str,
    vault_dir: &Path,
    step_action: &str,
    invariant: &str,
    max_steps: u32,
) -> Option<CapturedQuintItf> {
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
    let vars: Vec<String> = match parsed.get("vars").and_then(Value::as_array) {
        Some(arr) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let normalized_states = extract_normalized_itf_states(states);
    let digest = crate::source_tree::sha256(raw.as_bytes());
    Some(CapturedQuintItf {
        step_count: states.len(),
        vars,
        normalized_states,
        digest,
        raw_json: raw,
    })
}

fn extract_quint_declared_vars(source: &str) -> Vec<String> {
    let mut vars = Vec::new();
    for line in source.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("//") {
            continue;
        }
        if let Some(rest) = trimmed.strip_prefix("var ") {
            let ident: String = rest
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
                .collect();
            if !ident.is_empty() && !vars.contains(&ident) {
                vars.push(ident);
            }
        }
    }
    vars
}

pub(super) fn evaluate_quint_shadow_import_coverage(
    source: &str,
    itf_vars: &[String],
    imported_de_modules: &[String],
) -> (Vec<String>, Vec<String>, bool, Option<String>) {
    let declared = extract_quint_declared_vars(source);
    let exercised: Vec<String> = declared
        .iter()
        .filter(|v| {
            itf_vars
                .iter()
                .any(|iv| iv == *v || iv.ends_with(&format!("::{v}")))
        })
        .cloned()
        .collect();
    let shadow_only = !imported_de_modules.is_empty()
        && !itf_vars.is_empty()
        && !declared.is_empty()
        && exercised.is_empty();
    let warning = if shadow_only {
        Some(format!(
            "Shadow-import coverage warning: overlay declares project-specific state {:?} and imports DE library {:?}, but the captured ITF trace only exercised imported variables {:?} (0 overlay-specific variables exercised). Do NOT represent this ITF digest as a project-specific counterexample until the countermodel step mutates overlay-declared state.",
            declared, imported_de_modules, itf_vars
        ))
    } else {
        None
    };
    (declared, exercised, shadow_only, warning)
}


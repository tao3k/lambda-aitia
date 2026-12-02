// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Ultra-thin bounded read-only production source sampler for Scheme's
//! repo-wide AI Anti-Defensive-Programming (ADP) Scanner & Engineering Metrics
//! engine (`modules/gitops/repo-adp-metrics.ss`).
//!
//! Rust ONLY lists tracked non-test source files inside `repo_dir` and reads
//! bounded regular non-symlink UTF-8 text within strict file/byte budgets.
//! ZERO pattern matching, ZERO regex, ZERO metric computation runs in Rust.

#![forbid(unsafe_code)]

use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::path::Path;
use std::process::Command;

const DEFAULT_MAX_FILES: usize = 36;
const MAX_SINGLE_FILE_BYTES: u64 = 98_304;
const MAX_TOTAL_BYTES: usize = 327_680;

fn is_supported_source_ext(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        ".rs", ".py", ".go", ".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".ts", ".tsx", ".mts",
        ".js", ".jsx", ".mjs", ".ss", ".scm",
    ]
    .iter()
    .any(|ext| lower.ends_with(ext))
}

fn is_excluded_non_production_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    [
        "vendor/",
        "third_party/",
        "node_modules/",
        "target/",
        ".venv/",
        "tests/",
        "test/",
        "t/",
        "examples/",
        "benchmarks/",
        "bench/",
        "docs/",
        "migrations/",
        "__pycache__/",
    ]
    .iter()
    .any(|prefix| lower.starts_with(prefix) || lower.contains(&format!("/{prefix}")))
        || [
            "_test.rs",
            "_test.go",
            "-test.ss",
            ".test.ts",
            ".spec.ts",
            ".test.js",
            "test_",
        ]
        .iter()
        .any(|pat| {
            if pat.starts_with("test_") {
                lower
                    .rsplit('/')
                    .next()
                    .is_some_and(|base| base.starts_with("test_"))
            } else {
                lower.ends_with(pat)
            }
        })
}

fn read_confined_source_file(
    repo_dir: &Path,
    repo_canon: &Path,
    rel_path: &str,
    max_file_bytes: u64,
) -> Option<String> {
    if rel_path.starts_with('/') || rel_path.contains('\\') || rel_path.contains("..") {
        return None;
    }
    let full = repo_dir.join(rel_path);
    let meta = std::fs::symlink_metadata(&full).ok()?;
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() == 0 || meta.len() > max_file_bytes
    {
        return None;
    }
    let canon = std::fs::canonicalize(&full).ok()?;
    if !canon.starts_with(repo_canon) {
        return None;
    }
    std::fs::read_to_string(&canon).ok()
}

fn list_tracked_source_candidates(repo_dir: &Path) -> Vec<String> {
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(repo_dir)
        .args(["ls-files"])
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    let Ok(stdout) = String::from_utf8(out.stdout) else {
        return Vec::new();
    };
    stdout
        .lines()
        .map(str::trim)
        .filter(|p| !p.is_empty() && is_supported_source_ext(p) && !is_excluded_non_production_path(p))
        .map(str::to_owned)
        .collect()
}

/// Sample bounded production source files from `repo_dir`, prioritizing
/// `focus_paths` and `changed_paths` first, then deterministic evenly-strided
/// tracked production files across the repository so Scheme computes real
/// repo-wide AI Anti-Defensive-Programming metrics in `< 0.5s`.
pub(crate) fn sample_repo_sources_for_adp(
    repo_dir: &Path,
    focus_paths: &[String],
    changed_paths: &[String],
) -> Vec<Value> {
    let Ok(repo_canon) = std::fs::canonicalize(repo_dir) else {
        return Vec::new();
    };
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut ordered: Vec<String> = Vec::new();

    for p in focus_paths {
        if is_supported_source_ext(p) && seen.insert(p.clone()) {
            ordered.push(p.clone());
        }
    }
    for p in changed_paths {
        if is_supported_source_ext(p)
            && !is_excluded_non_production_path(p)
            && seen.insert(p.clone())
        {
            ordered.push(p.clone());
        }
    }

    let tracked = list_tracked_source_candidates(repo_dir);
    if !tracked.is_empty() && ordered.len() < DEFAULT_MAX_FILES {
        let remaining_slots = DEFAULT_MAX_FILES.saturating_sub(ordered.len());
        let stride = (tracked.len() / remaining_slots.max(1)).max(1);
        for p in tracked.iter().step_by(stride) {
            if ordered.len() >= DEFAULT_MAX_FILES * 2 {
                break;
            }
            if seen.insert(p.clone()) {
                ordered.push(p.clone());
            }
        }
    }

    let mut samples: Vec<Value> = Vec::new();
    let mut total_bytes: usize = 0;
    for rel in ordered {
        if samples.len() >= DEFAULT_MAX_FILES || total_bytes >= MAX_TOTAL_BYTES {
            break;
        }
        let allow_bytes = if focus_paths.iter().any(|f| f == &rel) {
            MAX_SINGLE_FILE_BYTES * 2
        } else {
            MAX_SINGLE_FILE_BYTES
        };
        if let Some(text) = read_confined_source_file(repo_dir, &repo_canon, &rel, allow_bytes) {
            if total_bytes + text.len() > MAX_TOTAL_BYTES && !samples.is_empty() {
                continue;
            }
            total_bytes += text.len();
            samples.push(json!({ "path": rel, "text": text }));
        }
    }
    samples
}

#[cfg(test)]
#[path = "../../tests/unit/repo_source_sampler.rs"]
mod tests;

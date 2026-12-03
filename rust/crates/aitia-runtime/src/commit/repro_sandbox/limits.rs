// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Caller-configured JSON execution limits for the repro sandbox framework.
//!
//! Architectural boundary:
//! - Deterministic Engineering (DE) owns formal libraries and Org contracts ONLY.
//! - Marlin (or any sandbox host) owns the Scheme POO extension + JSON sandbox
//!   configuration and passes `reproSandbox` / `reproLimits` JSON in requests
//!   (or via `AITIA_REPRO_SANDBOX_CONFIG`).
//! - Rust (`aitia-runtime`) acts strictly as the bounded execution framework with
//!   minimal fallback defaults and anti-OOM kernel hard caps.

use std::path::Path;

use serde_json::{Value, json};

const FALLBACK_MAX_REPRO_TEST_BYTES: usize = 128 * 1024;
const FALLBACK_MAX_PATCH_SOURCE_BYTES: usize = 512 * 1024;
const FALLBACK_MAX_PATCH_FILES: usize = 8;
const FALLBACK_DEFAULT_TIMEOUT_SECS: u64 = 60;
const FALLBACK_MAX_TIMEOUT_SECS: u64 = 300;
const FALLBACK_MAX_OUTPUT_BYTES: usize = 8 * 1024;

// Extreme anti-OOM / runaway kernel caps enforced by the Rust framework layer.
const HARD_CAP_TEST_OR_PATCH_BYTES: usize = 64 * 1024 * 1024;
const HARD_CAP_PATCH_FILES: usize = 256;
const HARD_CAP_TIMEOUT_SECS: u64 = 3600;
const HARD_CAP_OUTPUT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct ReproSandboxLimits {
    pub(crate) max_repro_test_bytes: usize,
    pub(crate) max_patch_source_bytes: usize,
    pub(crate) max_patch_files: usize,
    pub(crate) default_timeout_secs: u64,
    pub(crate) max_timeout_secs: u64,
    pub(crate) max_output_bytes: usize,
}

impl Default for ReproSandboxLimits {
    fn default() -> Self {
        Self {
            max_repro_test_bytes: FALLBACK_MAX_REPRO_TEST_BYTES,
            max_patch_source_bytes: FALLBACK_MAX_PATCH_SOURCE_BYTES,
            max_patch_files: FALLBACK_MAX_PATCH_FILES,
            default_timeout_secs: FALLBACK_DEFAULT_TIMEOUT_SECS,
            max_timeout_secs: FALLBACK_MAX_TIMEOUT_SECS,
            max_output_bytes: FALLBACK_MAX_OUTPUT_BYTES,
        }
    }
}

impl ReproSandboxLimits {
    /// Resolves execution limits with clean host-driven precedence:
    /// 1. Framework fallback defaults
    /// 2. Optional host JSON / JSON file via `AITIA_REPRO_SANDBOX_CONFIG`
    /// 3. Optional caller-supplied `reproSandbox` / `reproLimits` JSON object on `req`
    pub(crate) fn from_request(req: &Value) -> Self {
        let mut limits = Self::default();

        if let Ok(raw_env) = std::env::var("AITIA_REPRO_SANDBOX_CONFIG") {
            let trimmed = raw_env.trim();
            if !trimmed.is_empty() {
                if trimmed.starts_with('{') {
                    if let Ok(v) = serde_json::from_str::<Value>(trimmed) {
                        limits.apply_json_value(&v);
                    }
                } else if let Ok(text) = std::fs::read_to_string(Path::new(trimmed))
                    && let Ok(v) = serde_json::from_str::<Value>(&text)
                {
                    limits.apply_json_value(&v);
                }
            }
        }

        for key in [
            "reproSandbox",
            "repro-sandbox",
            "reproLimits",
            "repro_limits",
        ] {
            if let Some(obj) = req.get(key) {
                match obj {
                    Value::String(raw) => {
                        if let Ok(v) = serde_json::from_str::<Value>(raw) {
                            limits.apply_json_value(&v);
                        }
                    }
                    other => limits.apply_json_value(other),
                }
            }
        }

        limits.normalize();
        limits
    }

    pub(crate) fn to_json(&self) -> Value {
        json!({
            "maxReproTestBytes": self.max_repro_test_bytes,
            "maxPatchSourceBytes": self.max_patch_source_bytes,
            "maxPatchFiles": self.max_patch_files,
            "defaultTimeoutSecs": self.default_timeout_secs,
            "maxTimeoutSecs": self.max_timeout_secs,
            "maxOutputBytes": self.max_output_bytes,
        })
    }

    fn normalize(&mut self) {
        self.max_repro_test_bytes = self
            .max_repro_test_bytes
            .clamp(1024, HARD_CAP_TEST_OR_PATCH_BYTES);
        self.max_patch_source_bytes = self
            .max_patch_source_bytes
            .clamp(1024, HARD_CAP_TEST_OR_PATCH_BYTES);
        self.max_patch_files = self.max_patch_files.clamp(1, HARD_CAP_PATCH_FILES);
        self.max_timeout_secs = self.max_timeout_secs.clamp(1, HARD_CAP_TIMEOUT_SECS);
        self.default_timeout_secs = self.default_timeout_secs.clamp(1, self.max_timeout_secs);
        self.max_output_bytes = self.max_output_bytes.clamp(256, HARD_CAP_OUTPUT_BYTES);
    }

    fn apply_json_value(&mut self, value: &Value) {
        let Some(obj) = value.as_object() else {
            return;
        };
        for section_key in [
            "reproSandbox",
            "repro-sandbox",
            "repro_sandbox",
            "reproLimits",
        ] {
            if let Some(sub) = obj.get(section_key) {
                self.apply_json_value(sub);
            }
        }
        if let Some(v) = read_u64_any(
            obj,
            &[
                "maxReproTestBytes",
                "max-repro-test-bytes",
                "max_repro_test_bytes",
            ],
        ) {
            self.max_repro_test_bytes = v as usize;
        }
        if let Some(v) = read_u64_any(
            obj,
            &[
                "maxPatchSourceBytes",
                "max-patch-source-bytes",
                "max_patch_source_bytes",
            ],
        ) {
            self.max_patch_source_bytes = v as usize;
        }
        if let Some(v) = read_u64_any(
            obj,
            &["maxPatchFiles", "max-patch-files", "max_patch_files"],
        ) {
            self.max_patch_files = v as usize;
        }
        if let Some(v) = read_u64_any(
            obj,
            &[
                "defaultTimeoutSecs",
                "default-timeout-secs",
                "default_timeout_secs",
            ],
        ) {
            self.default_timeout_secs = v;
        }
        if let Some(v) = read_u64_any(
            obj,
            &["maxTimeoutSecs", "max-timeout-secs", "max_timeout_secs"],
        ) {
            self.max_timeout_secs = v;
        }
        if let Some(v) = read_u64_any(
            obj,
            &["maxOutputBytes", "max-output-bytes", "max_output_bytes"],
        ) {
            self.max_output_bytes = v as usize;
        }
    }
}

fn read_u64_any(obj: &serde_json::Map<String, Value>, keys: &[&str]) -> Option<u64> {
    for &k in keys {
        if let Some(v) = obj.get(k).and_then(Value::as_u64) {
            return Some(v);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caller_json_overrides_repro_sandbox_limits_and_clamps_hard_caps() {
        let req = json!({
            "reproSandbox": {
                "maxReproTestBytes": 262144,
                "maxPatchSourceBytes": 1048576,
                "maxPatchFiles": 16,
                "defaultTimeoutSecs": 90,
                "maxTimeoutSecs": 420,
                "maxOutputBytes": 32768
            }
        });
        let limits = ReproSandboxLimits::from_request(&req);
        assert_eq!(limits.max_repro_test_bytes, 262144);
        assert_eq!(limits.max_patch_source_bytes, 1048576);
        assert_eq!(limits.max_patch_files, 16);
        assert_eq!(limits.default_timeout_secs, 90);
        assert_eq!(limits.max_timeout_secs, 420);
        assert_eq!(limits.max_output_bytes, 32768);

        let extreme = json!({
            "reproLimits": {
                "max-patch-source-bytes": 999_999_999u64,
                "max-patch-files": 9999u64,
                "default-timeout-secs": 5000u64,
                "max-timeout-secs": 4000u64,
                "max-output-bytes": 10u64
            }
        });
        let clamped = ReproSandboxLimits::from_request(&extreme);
        assert_eq!(clamped.max_patch_source_bytes, HARD_CAP_TEST_OR_PATCH_BYTES);
        assert_eq!(clamped.max_patch_files, HARD_CAP_PATCH_FILES);
        assert_eq!(clamped.max_timeout_secs, HARD_CAP_TIMEOUT_SECS);
        assert_eq!(clamped.default_timeout_secs, HARD_CAP_TIMEOUT_SECS);
        assert_eq!(clamped.max_output_bytes, 256);
    }
}

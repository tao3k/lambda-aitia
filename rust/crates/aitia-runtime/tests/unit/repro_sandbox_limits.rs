// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
//
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

use serde_json::json;

use super::{
    HARD_CAP_PATCH_FILES, HARD_CAP_TEST_OR_PATCH_BYTES, HARD_CAP_TIMEOUT_SECS, ReproSandboxLimits,
};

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

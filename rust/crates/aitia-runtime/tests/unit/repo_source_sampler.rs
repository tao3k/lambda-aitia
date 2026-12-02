// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

use super::{is_excluded_non_production_path, is_supported_source_ext};

#[test]
fn classifies_supported_production_and_test_paths() {
    assert!(is_supported_source_ext("src/cache.py"));
    assert!(is_supported_source_ext("crates/core/src/lib.rs"));
    assert!(is_supported_source_ext("cJSON.c"));
    assert!(!is_supported_source_ext("README.md"));

    assert!(is_excluded_non_production_path("tests/test_cache.py"));
    assert!(is_excluded_non_production_path("python/sglang/test/foo.py"));
    assert!(is_excluded_non_production_path("src/test_helper.py"));
    assert!(is_excluded_non_production_path("vendor/pkg/a.go"));
    assert!(!is_excluded_non_production_path(
        "python/sglang/runtime/bounded_cache.py"
    ));
    assert!(!is_excluded_non_production_path("crates/cli/src/escape.rs"));
}

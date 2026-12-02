// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Strictly allowlisted C/C++ build-and-run test validator (`cc-test`, `c++-test`)
//! supporting ASan/UBSan/TSan execution inside `nono --block-net` without shell invocation.

use crate::commit::{Result, err};

use super::worktree::validate_safe_rel_path;

pub(super) const C_SANITIZER_ENV: &[(&str, &str)] = &[
    ("ASAN_OPTIONS", "detect_leaks=0:halt_on_error=1"),
    ("UBSAN_OPTIONS", "print_stacktrace=1:halt_on_error=1"),
];

pub(super) fn is_c_test_runner(bin: &str) -> bool {
    matches!(bin, "cc-test" | "c++-test")
}

pub(super) fn c_compiler_for_runner(bin: &str) -> &'static str {
    #[cfg(target_os = "macos")]
    {
        let apple = if bin == "c++-test" {
            "/usr/bin/c++"
        } else {
            "/usr/bin/cc"
        };
        if std::path::Path::new(apple).is_file() {
            return apple;
        }
    }
    if bin == "c++-test" { "c++" } else { "cc" }
}

pub(super) fn validate_c_test_argv(argv: &[String]) -> Result<()> {
    if argv.len() < 2 {
        return Err(err(format!(
            "{} requires at least one C/C++ source file argument",
            argv[0]
        )));
    }
    let mut source_count = 0usize;
    let mut expect_include_dir = false;
    for tok in &argv[1..] {
        if expect_include_dir {
            if tok.is_empty() || tok.starts_with('/') || tok.contains("..") || tok.contains('\\') {
                return Err(err(format!(
                    "Refused unsafe include dir `{tok}` after -I in {}",
                    argv[0]
                )));
            }
            expect_include_dir = false;
            continue;
        }
        if tok == "-I" {
            expect_include_dir = true;
            continue;
        }
        if let Some(flag) = tok.strip_prefix('-') {
            if !is_allowed_c_flag(tok, flag) {
                return Err(err(format!(
                    "Refused non-allowlisted C/C++ compiler flag `{tok}` in {}",
                    argv[0]
                )));
            }
        } else {
            let rel = validate_safe_rel_path(tok)?;
            let ext = rel.extension().and_then(|s| s.to_str()).unwrap_or("");
            if !matches!(ext, "c" | "cc" | "cpp" | "cxx") {
                return Err(err(format!(
                    "Refused non-C/C++ source input `{tok}` in {} (expected .c/.cc/.cpp/.cxx)",
                    argv[0]
                )));
            }
            source_count += 1;
        }
    }
    if expect_include_dir {
        return Err(err(format!("Trailing -I without directory in {}", argv[0])));
    }
    if source_count == 0 {
        return Err(err(format!(
            "{} requires at least one repo-relative C/C++ source file",
            argv[0]
        )));
    }
    Ok(())
}

fn is_allowed_c_flag(raw: &str, flag: &str) -> bool {
    if matches!(
        raw,
        "-g" | "-O0"
            | "-O1"
            | "-O2"
            | "-Wall"
            | "-Wextra"
            | "-Werror"
            | "-pedantic"
            | "-lm"
            | "-lpthread"
            | "-fno-omit-frame-pointer"
    ) {
        return true;
    }
    if let Some(inc) = raw.strip_prefix("-I") {
        return !inc.is_empty()
            && !inc.starts_with('/')
            && !inc.contains("..")
            && !inc.contains('\\');
    }
    if let Some(def) = raw.strip_prefix("-D") {
        return !def.is_empty()
            && def
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '=' | '.' | '-'));
    }
    if let Some(std_val) = raw.strip_prefix("-std=") {
        return !std_val.is_empty()
            && std_val
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-'));
    }
    if let Some(san) = raw.strip_prefix("-fsanitize=") {
        return !san.is_empty()
            && san
                .split(',')
                .all(|part| matches!(part, "address" | "undefined" | "thread" | "bounds"));
    }
    if let Some(warn) = flag.strip_prefix("Wno-") {
        return !warn.is_empty() && warn.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    }
    false
}

// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Allowlisted runner argv parser, `nono --block-net` kernel sandbox wrapper,
//! bounded pipe draining, and Unix process-group tree reaping.

use std::fs;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::commit::{Result, err};

use super::c_runner::{
    C_SANITIZER_ENV, c_compiler_for_runner, is_c_test_runner, validate_c_test_argv,
};
use super::gerbil_sut_runner::{
    is_gerbil_sut_runner, run_gerbil_sut_sandbox_cmd, validate_gerbil_sut_argv,
};

pub(super) const DEFAULT_REPRO_OUTPUT_BYTES: usize = 8 * 1024;
#[cfg(test)]
pub(super) const MAX_REPRO_OUTPUT_BYTES: usize = DEFAULT_REPRO_OUTPUT_BYTES;
const MAX_SANDBOX_STREAM_CAPTURE_BYTES: usize = 256 * 1024;

pub(crate) fn parse_allowlisted_repro_argv(spec: &Value) -> Result<(Vec<String>, String)> {
    let argv: Vec<String> = match spec.get("reproCommand") {
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let s = item
                    .as_str()
                    .ok_or_else(|| err("reproCommand array items must be strings"))?;
                out.push(s.to_owned());
            }
            out
        }
        Some(Value::String(raw)) => raw.split_whitespace().map(str::to_owned).collect(),
        _ => return Err(err("Missing reproCommand (string or string array)")),
    };
    if argv.is_empty() || argv.len() > 32 {
        return Err(err("reproCommand must contain 1..=32 tokens"));
    }
    for tok in &argv {
        if tok.is_empty()
            || tok.len() > 256
            || tok.chars().any(|c| {
                matches!(
                    c,
                    ';' | '|' | '&' | '$' | '`' | '>' | '<' | '\n' | '\r' | '\0'
                )
            })
        {
            return Err(err(format!(
                "Refused unsafe shell metacharacter in reproCommand token `{tok}`"
            )));
        }
    }

    let raw_bin = argv[0].as_str();
    if raw_bin.contains('/') || raw_bin.contains('\\') || raw_bin.contains("..") {
        return Err(err(format!(
            "Refused caller-supplied path `{raw_bin}` in reproCommand: only bare allowlisted runner names resolved from trusted PATH are permitted"
        )));
    }
    let bin = raw_bin;
    let sub = argv.get(1).map(String::as_str);

    let admitted = match bin {
        "cargo" => matches!(sub, Some("test")),
        "go" => matches!(sub, Some("test")),
        "bun" => matches!(sub, Some("test")),
        "pytest" => true,
        "ctest" => true,
        "cc-test" | "c++-test" => {
            validate_c_test_argv(&argv)?;
            true
        }
        "zig" => matches!(sub, Some("test") | Some("build")),
        "gxi" => {
            sub.is_some_and(|s| s.ends_with(".ss"))
                && !argv.iter().any(|a| a == "-e" || a == "--eval")
        }
        "gerbil-sut" => {
            validate_gerbil_sut_argv(&argv)?;
            true
        }
        _ => false,
    };
    if !admitted {
        return Err(err(format!(
            "Refused non-allowlisted reproCommand `{}` (allowed: cargo test, go test, gxi <file.ss>, gerbil-sut <run|run-o1|diff-o0-o1> <file.ss>, pytest, bun test, ctest, cc-test, c++-test, zig test)",
            argv.join(" ")
        )));
    }
    for tok in &argv[1..] {
        if matches!(tok.as_str(), "--exec" | "-c" | "--eval")
            || tok.starts_with("--exec=")
            || tok.starts_with("-e")
        {
            return Err(err(format!(
                "Refused unsafe execution flag `{tok}` in reproCommand"
            )));
        }
    }
    let display = argv.join(" ");
    Ok((argv, display))
}

pub(super) struct CommandOutcome {
    pub(super) exit_code: Option<i32>,
    pub(super) timed_out: bool,
    pub(super) output_excerpt: String,
    pub(super) output_digest: String,
    pub(super) sandbox_confinement: &'static str,
    pub(super) kernel_network_blocked: bool,
}

/// Classification of the concurrency/race amplification oracle invoked by `reproCommand`.
pub(super) struct ConcurrencyOracleMeta {
    pub(super) kind: &'static str,
    pub(super) race_detector_enabled: bool,
    pub(super) repeat_count: Option<u32>,
}

pub(super) fn classify_concurrency_oracle(argv: &[String]) -> ConcurrencyOracleMeta {
    let bin = argv.first().map(String::as_str).unwrap_or("");
    let has_go_race = bin == "go" && argv.iter().any(|t| t == "-race");
    let has_rust_loom_shuttle = bin == "cargo"
        && argv.iter().any(|t| {
            let lower = t.to_ascii_lowercase();
            lower.contains("loom") || lower.contains("shuttle")
        });
    let mut repeat_count: Option<u32> = None;
    for (idx, tok) in argv.iter().enumerate() {
        if let Some(rest) = tok.strip_prefix("-count=") {
            if let Ok(n) = rest.parse::<u32>() {
                repeat_count = Some(n);
            }
        } else if tok == "-count"
            && let Some(next) = argv.get(idx + 1)
            && let Ok(n) = next.parse::<u32>()
        {
            repeat_count = Some(n);
        }
    }
    let has_c_sanitizer =
        is_c_test_runner(bin) && argv.iter().any(|t| t.starts_with("-fsanitize="));
    let is_gerbil_diff =
        is_gerbil_sut_runner(bin) && argv.get(1).map(String::as_str) == Some("diff-o0-o1");
    let race_detector_enabled =
        has_go_race || has_rust_loom_shuttle || has_c_sanitizer || is_gerbil_diff;
    let kind = if has_go_race {
        "go-race"
    } else if has_rust_loom_shuttle {
        "rust-loom-shuttle"
    } else if has_c_sanitizer {
        "c-sanitizer"
    } else if is_gerbil_diff {
        "gerbil-sut-o0-o1-diff"
    } else if repeat_count.is_some_and(|n| n >= 2) {
        "stress-repeat"
    } else {
        "standard-test"
    };
    ConcurrencyOracleMeta {
        kind,
        race_detector_enabled,
        repeat_count,
    }
}

pub(super) fn detect_race_signature(output: &str) -> bool {
    output.contains("WARNING: DATA RACE")
        || output.contains("ThreadSanitizer")
        || output.contains("AddressSanitizer")
        || output.contains("UndefinedBehaviorSanitizer")
        || output.contains("race detected during execution")
        || output.contains("loom::")
        || output.contains("shuttle::")
}

pub(super) fn resolve_nono_binary() -> Option<PathBuf> {
    if let Some(explicit) = std::env::var_os("AITIA_NONO_BIN") {
        let s = explicit.to_string_lossy();
        let trimmed = s.trim();
        if trimmed.eq_ignore_ascii_case("off") || trimmed.eq_ignore_ascii_case("disabled") {
            return None;
        }
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }
    for candidate in [
        Path::new("/opt/homebrew/bin/nono"),
        Path::new("/usr/local/bin/nono"),
        Path::new("/usr/bin/nono"),
    ] {
        if candidate.is_file() {
            return Some(candidate.to_path_buf());
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join("nono");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

fn collect_nono_readonly_toolchain_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if p.exists() && !dirs.contains(&p) {
            dirs.push(p);
        }
    };
    for fixed in [
        "/nix/store",
        "/opt/homebrew",
        "/usr/local",
        "/Library/Developer",
        "/Applications/Xcode.app",
    ] {
        push_unique(PathBuf::from(fixed));
    }
    if let Ok(home) = std::env::var("HOME") {
        let home_path = PathBuf::from(home);
        for sub in [".cargo", ".rustup", "go/pkg", ".elan"] {
            push_unique(home_path.join(sub));
        }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            if dir.is_absolute() && dir.exists() {
                push_unique(dir);
            }
        }
    }
    dirs
}

fn collect_worktree_readonly_dep_dirs(cwd: &Path) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for dir_name in ["node_modules", ".venv"] {
        let dep = cwd.join(dir_name);
        if dep
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_symlink())
            && let Ok(canon) = fs::canonicalize(&dep)
            && canon.is_dir()
        {
            dirs.push(canon.clone());
            if dir_name == "node_modules"
                && let Some(parent) = canon.parent()
            {
                let pnpm_store = parent.join(".pnpm-store");
                if pnpm_store.is_dir() {
                    dirs.push(pnpm_store);
                }
            }
        }
    }
    dirs
}

fn collect_worktree_pythonpath_entries(cwd: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = Vec::new();
    for candidate in [cwd.join("src"), cwd.join("python"), cwd.to_path_buf()] {
        if candidate.is_dir() && !entries.contains(&candidate) {
            entries.push(candidate);
        }
    }
    let venv_lib = cwd.join(".venv").join("lib");
    if let Ok(read_dir) = fs::read_dir(&venv_lib) {
        for entry in read_dir.flatten() {
            let sp = entry.path().join("site-packages");
            if sp.is_dir() {
                let resolved = fs::canonicalize(&sp).unwrap_or(sp);
                if !entries.contains(&resolved) {
                    entries.push(resolved);
                }
            }
        }
    }
    entries
}

fn build_worktree_pythonpath(cwd: &Path) -> Option<std::ffi::OsString> {
    let mut entries = collect_worktree_pythonpath_entries(cwd);
    if let Some(existing) = std::env::var_os("PYTHONPATH") {
        for p in std::env::split_paths(&existing) {
            if !p.as_os_str().is_empty() && !entries.contains(&p) {
                entries.push(p);
            }
        }
    }
    std::env::join_paths(entries).ok()
}

fn build_pytest_pythonpath_override(cwd: &Path) -> Option<String> {
    // `nono run` strips PYTHONPATH for sandbox hygiene; pytest 7+ supports
    // `-o pythonpath=...` (whitespace-delimited linelist) directly in-process.
    let parts: Vec<String> = collect_worktree_pythonpath_entries(cwd)
        .into_iter()
        .filter_map(|p| {
            let s = p.to_str()?.to_owned();
            (!s.is_empty() && !s.chars().any(char::is_whitespace)).then_some(s)
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(format!("pythonpath={}", parts.join(" ")))
    }
}

fn drain_pipe_bounded<R: Read>(mut reader: R, cap: usize) -> Vec<u8> {
    let mut captured = Vec::new();
    let mut buf = [0u8; 8192];
    loop {
        match reader.read(&mut buf) {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                if captured.len() < cap {
                    let take = n.min(cap - captured.len());
                    captured.extend_from_slice(&buf[..take]);
                }
            }
        }
    }
    captured
}

fn kill_sandbox_process_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        if let Ok(raw_pid) = i32::try_from(child.id())
            && let Some(pgid) = rustix::process::Pid::from_raw(raw_pid)
        {
            let _ = rustix::process::kill_process_group(pgid, rustix::process::Signal::KILL);
        }
    }
    let _ = child.kill();
}

fn resolve_sandbox_build_cache_dirs(
    sandbox_tmp: &Path,
) -> Result<(PathBuf, PathBuf, Option<PathBuf>)> {
    if let Some(explicit) = std::env::var_os("AITIA_SANDBOX_CACHE_DIR") {
        let trimmed = explicit.to_string_lossy();
        let trimmed = trimmed.trim();
        if !trimmed.is_empty() {
            let root = PathBuf::from(trimmed);
            if root.is_absolute() {
                let gocache = root.join("gocache");
                let cargo_target = root.join("cargo-target");
                fs::create_dir_all(&gocache)
                    .map_err(|e| err(format!("failed creating warm sandbox gocache: {e}")))?;
                fs::create_dir_all(&cargo_target)
                    .map_err(|e| err(format!("failed creating warm sandbox cargo-target: {e}")))?;
                return Ok((gocache, cargo_target, Some(root)));
            }
        }
    }
    let gocache = sandbox_tmp.join("gocache");
    let cargo_target = sandbox_tmp.join("cargo-target");
    fs::create_dir_all(&gocache)
        .map_err(|e| err(format!("failed creating sandbox gocache: {e}")))?;
    fs::create_dir_all(&cargo_target)
        .map_err(|e| err(format!("failed creating sandbox cargo-target: {e}")))?;
    Ok((gocache, cargo_target, None))
}

#[cfg(test)]
pub(super) fn run_bounded_sandbox_cmd(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
) -> Result<CommandOutcome> {
    run_bounded_sandbox_cmd_with_limit(argv, cwd, timeout, DEFAULT_REPRO_OUTPUT_BYTES)
}

pub(super) fn run_bounded_sandbox_cmd_with_limit(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<CommandOutcome> {
    if let Some(bin) = argv.first().map(String::as_str)
        && is_gerbil_sut_runner(bin)
    {
        return run_gerbil_sut_sandbox_cmd(argv, cwd, timeout, max_output_bytes);
    }
    if let Some(bin) = argv.first().map(String::as_str)
        && is_c_test_runner(bin)
    {
        validate_c_test_argv(argv)?;
        let build_dir = tempfile::Builder::new()
            .prefix("aitia-ctest-bin-")
            .tempdir()
            .map_err(|e| err(format!("failed creating C test build dir: {e}")))?;
        let bin_path = build_dir.path().join("aitia_c_test_bin");
        let mut compile_argv: Vec<String> = Vec::with_capacity(argv.len() + 3);
        compile_argv.push(c_compiler_for_runner(bin).to_owned());
        compile_argv.extend(argv[1..].iter().cloned());
        compile_argv.push("-o".to_owned());
        compile_argv.push(bin_path.to_string_lossy().into_owned());
        let started = Instant::now();
        let compile_out = run_bounded_sandbox_cmd_inner_with_limit(
            &compile_argv,
            cwd,
            timeout,
            Some(build_dir.path()),
            None,
            &[],
            max_output_bytes,
        )?;
        if compile_out.timed_out || compile_out.exit_code != Some(0) {
            return Ok(compile_out);
        }
        let remaining = timeout
            .checked_sub(started.elapsed())
            .unwrap_or_else(|| Duration::from_secs(1))
            .max(Duration::from_secs(1));
        let exec_argv = vec![bin_path.to_string_lossy().into_owned()];
        return run_bounded_sandbox_cmd_inner_with_limit(
            &exec_argv,
            cwd,
            remaining,
            Some(build_dir.path()),
            None,
            C_SANITIZER_ENV,
            max_output_bytes,
        );
    }
    run_bounded_sandbox_cmd_inner_with_limit(argv, cwd, timeout, None, None, &[], max_output_bytes)
}

pub(super) fn run_bounded_sandbox_cmd_inner(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
    extra_allow_dir: Option<&Path>,
    extra_ro_dir: Option<&Path>,
    extra_env: &[(&str, &str)],
) -> Result<CommandOutcome> {
    run_bounded_sandbox_cmd_inner_with_limit(
        argv,
        cwd,
        timeout,
        extra_allow_dir,
        extra_ro_dir,
        extra_env,
        DEFAULT_REPRO_OUTPUT_BYTES,
    )
}

pub(super) fn run_bounded_sandbox_cmd_inner_with_limit(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
    extra_allow_dir: Option<&Path>,
    extra_ro_dir: Option<&Path>,
    extra_env: &[(&str, &str)],
    max_output_bytes: usize,
) -> Result<CommandOutcome> {
    let require_nono = std::env::var("AITIA_REQUIRE_NONO").as_deref() == Ok("1");
    let nono_bin = resolve_nono_binary();
    if require_nono && nono_bin.is_none() {
        return Err(err(
            "AITIA_REQUIRE_NONO=1 is set but `nono` kernel sandbox binary was not found",
        ));
    }

    let sandbox_tmp = tempfile::Builder::new()
        .prefix("aitia-nono-tmp-")
        .tempdir()
        .map_err(|e| err(format!("failed creating ephemeral sandbox tmpdir: {e}")))?;
    let (gocache_dir, cargo_target_dir, warm_cache_root) =
        resolve_sandbox_build_cache_dirs(sandbox_tmp.path())?;

    let pytest_pypath_opt = (argv.first().map(String::as_str) == Some("pytest"))
        .then(|| build_pytest_pythonpath_override(cwd))
        .flatten();
    let (mut cmd, sandbox_confinement, kernel_network_blocked) = if let Some(ref nono) = nono_bin {
        let mut c = Command::new(nono);
        c.arg("run")
            .arg("--silent")
            .arg("--allow-cwd")
            .arg("--block-net")
            .arg("--allow")
            .arg(cwd)
            .arg("--allow")
            .arg(sandbox_tmp.path());
        if let Some(ref cache_root) = warm_cache_root {
            c.arg("--allow").arg(cache_root);
        }
        if let Some(extra_dir) = extra_allow_dir {
            c.arg("--allow").arg(extra_dir);
        }
        if let Some(ro_dir) = extra_ro_dir {
            c.arg("--read").arg(ro_dir);
        }
        for ro_dir in collect_nono_readonly_toolchain_dirs() {
            c.arg("--read").arg(ro_dir);
        }
        for ro_dep in collect_worktree_readonly_dep_dirs(cwd) {
            c.arg("--read").arg(ro_dep);
        }
        c.arg("--").arg(&argv[0]);
        if let Some(ref opt) = pytest_pypath_opt {
            c.arg("-o").arg(opt);
        }
        c.args(&argv[1..]);
        (c, "nono-kernel-block-net", true)
    } else {
        let mut c = Command::new(&argv[0]);
        if let Some(ref opt) = pytest_pypath_opt {
            c.arg("-o").arg(opt);
        }
        c.args(&argv[1..]);
        (c, "process-group-only", false)
    };

    cmd.current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("TMPDIR", sandbox_tmp.path())
        .env("GOCACHE", &gocache_dir)
        .env("CARGO_TARGET_DIR", &cargo_target_dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE");
    if argv.first().map(String::as_str) == Some("pytest")
        && let Some(pypath) = build_worktree_pythonpath(cwd)
    {
        cmd.env("PYTHONPATH", pypath);
    }
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    #[cfg(unix)]
    {
        // Isolate the runner (and nono wrapper) plus all descendants in a dedicated
        // process group so timeout/error termination reaps the entire process tree.
        cmd.process_group(0);
    }

    let mut child = cmd
        .spawn()
        .map_err(|e| err(format!("failed to spawn repro runner `{}`: {e}", argv[0])))?;

    let stdout_handle = child.stdout.take().map(|pipe| {
        std::thread::spawn(move || drain_pipe_bounded(pipe, MAX_SANDBOX_STREAM_CAPTURE_BYTES))
    });
    let stderr_handle = child.stderr.take().map(|pipe| {
        std::thread::spawn(move || drain_pipe_bounded(pipe, MAX_SANDBOX_STREAM_CAPTURE_BYTES))
    });

    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait() {
            Ok(Some(st)) => break st,
            Ok(None) => {
                if start.elapsed() >= timeout {
                    timed_out = true;
                    kill_sandbox_process_tree(&mut child);
                    break child
                        .wait()
                        .map_err(|e| err(format!("failed reaping timed-out repro runner: {e}")))?;
                }
                // Avoid both `std::thread::sleep` (`nanosleep` EINVAL panic on Darwin)
                // and `Condvar::wait_timeout` (`pthread_cond_timedwait` EINTR panic) under
                // Gambit's SIGVTALRM heartbeat timer; `rustix::event::poll` returns `Err(EINTR)`
                // cleanly without panicking.
                #[cfg(unix)]
                {
                    let _ = rustix::event::poll(
                        &mut [],
                        Some(&rustix::event::Timespec {
                            tv_sec: 0,
                            tv_nsec: 25_000_000,
                        }),
                    );
                }
                #[cfg(not(unix))]
                {
                    std::thread::sleep(Duration::from_millis(25));
                }
            }
            Err(e) => {
                kill_sandbox_process_tree(&mut child);
                let _ = child.wait();
                return Err(err(format!("failed waiting on repro runner: {e}")));
            }
        }
    };

    // Ensure no orphaned descendants keep pipe FDs open after direct child exit.
    if timed_out {
        kill_sandbox_process_tree(&mut child);
    }
    let mut combined = match stdout_handle {
        Some(handle) => handle
            .join()
            .map_err(|_| err("sandbox stdout reader thread panicked"))?,
        None => Vec::new(),
    };
    let stderr_bytes = match stderr_handle {
        Some(handle) => handle
            .join()
            .map_err(|_| err("sandbox stderr reader thread panicked"))?,
        None => Vec::new(),
    };
    combined.extend_from_slice(&stderr_bytes);

    let output_digest = crate::source_tree::sha256(&combined);
    let excerpt: String = String::from_utf8_lossy(&combined)
        .chars()
        .take(max_output_bytes)
        .collect();
    Ok(CommandOutcome {
        exit_code: status.code(),
        timed_out,
        output_excerpt: excerpt,
        output_digest,
        sandbox_confinement,
        kernel_network_blocked,
    })
}

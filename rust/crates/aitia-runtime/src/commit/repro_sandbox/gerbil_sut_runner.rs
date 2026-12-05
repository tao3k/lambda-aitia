// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Strictly allowlisted isolated Gerbil SUT compiler runner (`gerbil-sut`)
//! enforcing M3 Host-vs-SUT toolchain isolation inside `nono --block-net`.
//!
//! Supported subcommands:
//!   - `gerbil-sut run <repo-rel.ss>`: execute `<repo-rel.ss>` under the isolated SUT `gxi`.
//!   - `gerbil-sut run-o1 <repo-rel.ss>`: compile `<repo-rel.ss>` with SUT `gxc -O1` (honoring
//!     any patched compiler/runtime/builtin.ssxi overlay) and run the compiled `.o1` module
//!     under isolated SUT `gxi`, returning its raw stdout and exit code (enables Stage 3
//!     `@TRACE` probes to observe `-O1` optimization/lowering/SSXI behavior with `exit=0`).
//!   - `gerbil-sut diff-o0-o1 <repo-rel.ss>`: compile `<repo-rel.ss>` with SUT `gxc` at
//!     safe (`-O0` / no `-O`) and optimized (`-O`) modes, run both compiled `.o1` modules
//!     via isolated SUT `gxi`, and fail closed on O1 crash/ASan error or O0-vs-O1 divergence.
//!
//! Whenever the isolated worktree contains patched `src/gerbil/compiler/*.ss` or
//! `src/gerbil/runtime/*.ss` files (e.g., during Patch-Pass), those patched modules are
//! compiled first into an ephemeral overlay `GERBIL_LOADPATH` directory so the differential
//! oracle genuinely exercises the patched compiler without touching host Gerbil or target repo.

#![forbid(unsafe_code)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use crate::commit::{Result, err};

use super::c_runner::C_SANITIZER_ENV;
use super::command::{CommandOutcome, run_bounded_sandbox_cmd_inner};
use super::worktree::validate_safe_rel_path;

pub(super) fn is_gerbil_sut_runner(bin: &str) -> bool {
    bin == "gerbil-sut"
}

pub(super) fn validate_gerbil_sut_argv(argv: &[String]) -> Result<()> {
    if argv.len() != 3 {
        return Err(err(
            "gerbil-sut requires exact form: `gerbil-sut run <file.ss>`, `gerbil-sut run-o1 <file.ss>`, or `gerbil-sut diff-o0-o1 <file.ss>`",
        ));
    }
    let sub = argv[1].as_str();
    if !matches!(sub, "run" | "run-o1" | "diff-o0-o1") {
        return Err(err(format!(
            "Refused unsupported gerbil-sut subcommand `{sub}` (allowed: run, run-o1, diff-o0-o1)"
        )));
    }
    let rel = validate_safe_rel_path(&argv[2])?;
    let ext = rel.extension().and_then(|s| s.to_str()).unwrap_or("");
    if ext != "ss" {
        return Err(err(format!(
            "Refused non-Scheme input `{}` for gerbil-sut (expected .ss)",
            argv[2]
        )));
    }
    Ok(())
}

fn resolve_gerbil_sut_prefix(cwd: &Path) -> Result<PathBuf> {
    if let Some(explicit) = std::env::var_os("AITIA_GERBIL_SUT_PREFIX") {
        let s = explicit.to_string_lossy();
        let trimmed = s.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.join("bin/gxi").is_file() && p.join("bin/gxc").is_file() {
                return fs::canonicalize(&p).map_err(|e| {
                    err(format!(
                        "failed canonicalizing AITIA_GERBIL_SUT_PREFIX `{trimmed}`: {e}"
                    ))
                });
            }
            return Err(err(format!(
                "AITIA_GERBIL_SUT_PREFIX `{trimmed}` is missing bin/gxi or bin/gxc"
            )));
        }
    }
    let in_tree = cwd.join("build");
    if in_tree.join("bin/gxi").is_file() && in_tree.join("bin/gxc").is_file() {
        return fs::canonicalize(&in_tree).map_err(|e| {
            err(format!(
                "failed canonicalizing in-tree Gerbil build dir: {e}"
            ))
        });
    }
    Err(err(
        "gerbil-sut requires AITIA_GERBIL_SUT_PREFIX pointing to an isolated prebuilt Gerbil SUT prefix (containing bin/gxi and bin/gxc)",
    ))
}

fn collect_modified_compiler_sources(cwd: &Path) -> Vec<String> {
    let Ok(out) = Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args([
            "status",
            "--porcelain=v1",
            "--",
            "src/gerbil/compiler",
            "src/gerbil/runtime",
            "src/gerbil/core",
            "src/gerbil/expander",
            "src/gerbil/builtin.ssxi.ss",
            "src/gerbil/builtin-inline-rules.ssxi.ss",
        ])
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
    let mut files = Vec::new();
    for line in stdout.lines() {
        if line.len() >= 4 {
            let raw = line[3..].trim().trim_matches('"');
            if raw.ends_with(".ss")
                && !raw.contains("..")
                && cwd.join(raw).is_file()
                && !files.iter().any(|existing| existing == raw)
            {
                files.push(raw.to_owned());
            }
        }
    }
    files.sort();
    files
}

fn compute_overlay_cache_key(
    sut_prefix: &Path,
    cwd: &Path,
    modified_files: &[String],
) -> Option<String> {
    let mut buf = Vec::new();
    buf.extend_from_slice(b"gerbil-sut-overlay-v1\0");
    buf.extend_from_slice(sut_prefix.display().to_string().as_bytes());
    buf.push(0);
    for rel in modified_files {
        let bytes = fs::read(cwd.join(rel)).ok()?;
        buf.extend_from_slice(rel.as_bytes());
        buf.push(0);
        buf.extend_from_slice(&(bytes.len() as u64).to_le_bytes());
        buf.extend_from_slice(&bytes);
        buf.push(0);
    }
    let digest = crate::source_tree::sha256(&buf);
    Some(digest.strip_prefix("sha256:").unwrap_or(&digest).to_owned())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if ty.is_file() {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn build_sut_env(
    sut_prefix: &Path,
    gerbil_path: &Path,
    loadpath_dirs: &[&Path],
) -> Vec<(String, String)> {
    let sut_bin = sut_prefix.join("bin");
    let sut_lib = sut_prefix.join("lib");
    let sut_inc = sut_prefix.join("include");
    let gambopt = format!(
        "~~bin={},~~lib={},~~include={}",
        sut_bin.display(),
        sut_lib.display(),
        sut_inc.display()
    );
    let mut lp_parts: Vec<String> = loadpath_dirs
        .iter()
        .map(|p| p.display().to_string())
        .collect();
    lp_parts.push(sut_lib.display().to_string());
    let loadpath = lp_parts.join(":");

    let sut_gsc = sut_bin.join("gsc");
    let sut_path = format!("{}:/usr/bin:/bin:/opt/homebrew/bin", sut_bin.display());
    let mut env_pairs = vec![
        ("GERBIL_HOME".to_owned(), sut_prefix.display().to_string()),
        ("GERBIL_PATH".to_owned(), gerbil_path.display().to_string()),
        ("GERBIL_LOADPATH".to_owned(), loadpath),
        ("GERBIL_GSC".to_owned(), sut_gsc.display().to_string()),
        ("GAMBOPT".to_owned(), gambopt),
        ("PATH".to_owned(), sut_path),
        (
            "DYLD_LIBRARY_PATH".to_owned(),
            sut_lib.display().to_string(),
        ),
        (
            "DYLD_FALLBACK_LIBRARY_PATH".to_owned(),
            sut_lib.display().to_string(),
        ),
        ("LD_LIBRARY_PATH".to_owned(), sut_lib.display().to_string()),
    ];
    for (k, v) in C_SANITIZER_ENV {
        env_pairs.push(((*k).to_owned(), (*v).to_owned()));
    }
    env_pairs
}

fn run_with_sut_env(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
    build_dir: &Path,
    sut_prefix: &Path,
    env_pairs: &[(String, String)],
) -> Result<CommandOutcome> {
    let borrowed: Vec<(&str, &str)> = env_pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    run_bounded_sandbox_cmd_inner(
        argv,
        cwd,
        timeout,
        Some(build_dir),
        Some(sut_prefix),
        &borrowed,
    )
}

fn remaining_budget(started: Instant, total: Duration) -> Duration {
    total
        .checked_sub(started.elapsed())
        .unwrap_or_else(|| Duration::from_secs(2))
        .max(Duration::from_secs(2))
}

fn safe_module_stem(rel_path: &Path) -> Result<String> {
    let stem = rel_path
        .file_stem()
        .and_then(|s| s.to_str())
        .filter(|s| {
            !s.is_empty()
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        })
        .ok_or_else(|| {
            err(format!(
                "gerbil-sut module filename stem must be ASCII alphanumeric/_/-: `{}`",
                rel_path.display()
            ))
        })?;
    Ok(stem.to_owned())
}

fn collect_files_with_extension(root: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut children: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    children.sort();
    for path in children {
        if path.is_dir() {
            collect_files_with_extension(&path, ext, out);
        } else if path.extension().and_then(|s| s.to_str()) == Some(ext) {
            out.push(path);
        }
    }
}

fn scheme_string_literal(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(ch),
        }
    }
    out.push('"');
    out
}

fn discover_compiled_module_id(lib_dir: &Path, fallback_stem: &str) -> String {
    let mut ssi_files = Vec::new();
    collect_files_with_extension(lib_dir, "ssi", &mut ssi_files);
    if let Some(first) = ssi_files.first()
        && let Ok(rel) = first.strip_prefix(lib_dir)
    {
        let without_ext = rel.with_extension("");
        let rendered = without_ext.to_string_lossy().replace('\\', "/");
        if !rendered.is_empty()
            && rendered
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/'))
        {
            return rendered;
        }
    }
    fallback_stem.to_owned()
}

fn write_overlay_compile_driver(
    driver_path: &Path,
    overlay_o1s: &[PathBuf],
    source_rel: &Path,
    out_lib: &Path,
    optimize: bool,
) -> Result<()> {
    let mut script = String::from("(import :gerbil/expander :gerbil/compiler)\n");
    for o1 in overlay_o1s {
        script.push_str(&format!(
            "(load {})\n",
            scheme_string_literal(&o1.display().to_string())
        ));
    }
    // Match `boot-gxc.ss` default `:gerbil/base` module prelude when available on v0.19 SUTs
    // so Base (`gxc`) and Patch (`compile-module` with overlays) expand under identical preludes.
    script.push_str(
        "(with-catch (lambda (_) (void)) (lambda () (current-expander-module-prelude (make-prelude-context (import-module ':gerbil/base)))))\n",
    );
    script.push_str(&format!(
        "(compile-module {} [invoke-gsc: #t target: 'C optimize: {} static: #t output-dir: {}])\n",
        scheme_string_literal(&source_rel.display().to_string()),
        if optimize { "#t" } else { "#f" },
        scheme_string_literal(&out_lib.display().to_string()),
    ));
    fs::write(driver_path, script).map_err(|e| {
        err(format!(
            "failed writing gerbil-sut overlay compile driver: {e}"
        ))
    })
}

pub(super) fn run_gerbil_sut_sandbox_cmd(
    argv: &[String],
    cwd: &Path,
    timeout: Duration,
    max_output_bytes: usize,
) -> Result<CommandOutcome> {
    validate_gerbil_sut_argv(argv)?;
    let sut_prefix = resolve_gerbil_sut_prefix(cwd)?;
    let sub = argv[1].as_str();
    let rel = validate_safe_rel_path(&argv[2])?;
    let started = Instant::now();

    let build_dir = tempfile::Builder::new()
        .prefix("aitia-gerbil-sut-")
        .tempdir()
        .map_err(|e| err(format!("failed creating gerbil-sut temp dir: {e}")))?;
    let overlay_lib = build_dir.path().join("overlay-lib");
    let o0_lib = build_dir.path().join("o0-lib");
    let o1_lib = build_dir.path().join("o1-lib");
    fs::create_dir_all(&overlay_lib)
        .map_err(|e| err(format!("failed creating gerbil-sut overlay-lib: {e}")))?;
    fs::create_dir_all(&o0_lib)
        .map_err(|e| err(format!("failed creating gerbil-sut o0-lib: {e}")))?;
    fs::create_dir_all(&o1_lib)
        .map_err(|e| err(format!("failed creating gerbil-sut o1-lib: {e}")))?;

    let gxc_bin = sut_prefix.join("bin/gxc").display().to_string();
    let gxi_bin = sut_prefix.join("bin/gxi").display().to_string();

    // If the candidate patch modified compiler/runtime/core/expander/builtin.ssxi.ss
    // modules in the isolated worktree, compile them into `overlay_lib` (reusing the
    // content-addressed overlay cache so `patchRepro` + `functionalOracle` + retries
    // never pay duplicate `gxc`/`gsc`/`clang` compilation time!).
    let modified_compiler = collect_modified_compiler_sources(cwd);
    let mut overlay_o1s: Vec<PathBuf> = Vec::new();
    if !modified_compiler.is_empty() {
        let cache_dir_opt =
            compute_overlay_cache_key(&sut_prefix, cwd, &modified_compiler).map(|k| {
                std::env::temp_dir()
                    .join("aitia-gerbil-overlay-cache")
                    .join(k)
            });
        let mut cache_hit = false;
        if let Some(ref cache_dir) = cache_dir_opt
            && cache_dir.join(".ready").is_file()
            && copy_dir_recursive(cache_dir, &overlay_lib).is_ok()
        {
            cache_hit = true;
        }
        if !cache_hit {
            let overlay_env =
                build_sut_env(&sut_prefix, build_dir.path(), &[overlay_lib.as_path()]);
            let is_builtin_ssxi_src = |p: &str| {
                matches!(
                    p,
                    "src/gerbil/builtin.ssxi.ss" | "src/gerbil/builtin-inline-rules.ssxi.ss"
                )
            };
            let builtin_ssxi: Vec<String> = modified_compiler
                .iter()
                .filter(|p| is_builtin_ssxi_src(p.as_str()))
                .cloned()
                .collect();
            let compile_mods: Vec<String> = modified_compiler
                .iter()
                .filter(|p| !is_builtin_ssxi_src(p.as_str()))
                .cloned()
                .collect();

            if !builtin_ssxi.is_empty() {
                let target_gerbil_dir = overlay_lib.join("gerbil");
                fs::create_dir_all(&target_gerbil_dir)
                    .map_err(|e| err(format!("failed creating overlay gerbil dir: {e}")))?;
                let ssxi_out_path = target_gerbil_dir.join("builtin.ssxi");
                let build_builtin_script = cwd.join("src/build/build-builtin-ssxi.ss");
                let ssxi_out = if build_builtin_script.is_file() {
                    let mut ssxi_env = overlay_env.clone();
                    ssxi_env.push((
                        "GERBIL_BUILTIN_SSXI".to_owned(),
                        ssxi_out_path.display().to_string(),
                    ));
                    let ssxi_argv = vec![
                        gxi_bin.clone(),
                        build_builtin_script.display().to_string(),
                    ];
                    run_with_sut_env(
                        &ssxi_argv,
                        &cwd.join("src"),
                        remaining_budget(started, timeout),
                        build_dir.path(),
                        &sut_prefix,
                        &ssxi_env,
                    )?
                } else {
                    let ssxi_driver = build_dir.path().join("compile_builtin_ssxi.ss");
                    let driver_src = format!(
                        "(import :gerbil/compiler/ir-ssxi)\n(ir-compile-builtin-ssxi {} {})\n",
                        scheme_string_literal(
                            &cwd.join("src/gerbil/builtin.ssxi.ss").display().to_string()
                        ),
                        scheme_string_literal(&ssxi_out_path.display().to_string()),
                    );
                    fs::write(&ssxi_driver, driver_src)
                        .map_err(|e| err(format!("failed writing builtin.ssxi driver: {e}")))?;
                    let ssxi_argv = vec![gxi_bin.clone(), ssxi_driver.display().to_string()];
                    run_with_sut_env(
                        &ssxi_argv,
                        cwd,
                        remaining_budget(started, timeout),
                        build_dir.path(),
                        &sut_prefix,
                        &overlay_env,
                    )?
                };
                if ssxi_out.timed_out || ssxi_out.exit_code != Some(0) {
                    return Ok(ssxi_out);
                }
            }

            if !compile_mods.is_empty() {
                let mut compile_overlay_argv = vec![
                    gxc_bin.clone(),
                    "-gsc-option".to_owned(),
                    "-e".to_owned(),
                    "(include \"~~lib/_gambit#.scm\")".to_owned(),
                    "-d".to_owned(),
                    overlay_lib.display().to_string(),
                ];
                compile_overlay_argv.extend(compile_mods.iter().cloned());
                let overlay_out = run_with_sut_env(
                    &compile_overlay_argv,
                    cwd,
                    remaining_budget(started, timeout),
                    build_dir.path(),
                    &sut_prefix,
                    &overlay_env,
                )?;
                if overlay_out.timed_out || overlay_out.exit_code != Some(0) {
                    return Ok(overlay_out);
                }
            }

            if let Some(ref cache_dir) = cache_dir_opt
                && let Some(parent) = cache_dir.parent()
                && fs::create_dir_all(parent).is_ok()
            {
                let stage = parent.join(format!(
                    ".stage-{}-{}",
                    std::process::id(),
                    started.elapsed().as_nanos()
                ));
                if copy_dir_recursive(&overlay_lib, &stage).is_ok()
                    && fs::write(stage.join(".ready"), b"ok").is_ok()
                    && fs::rename(&stage, cache_dir).is_err()
                {
                    let _ = fs::remove_dir_all(&stage);
                }
            }
        }
        collect_files_with_extension(&overlay_lib, "o1", &mut overlay_o1s);
    }

    let runtime_overlay_o1s: Vec<PathBuf> = overlay_o1s
        .iter()
        .filter(|p| p.to_string_lossy().contains("gerbil/runtime/"))
        .cloned()
        .collect();
    let compiler_overlay_o1s: Vec<PathBuf> = overlay_o1s
        .iter()
        .filter(|p| !p.to_string_lossy().contains("gerbil/runtime/"))
        .cloned()
        .collect();

    if sub == "run" {
        let run_env = build_sut_env(&sut_prefix, build_dir.path(), &[overlay_lib.as_path()]);
        if overlay_o1s.is_empty() {
            let run_argv = vec![gxi_bin, rel.display().to_string()];
            return run_with_sut_env(
                &run_argv,
                cwd,
                remaining_budget(started, timeout),
                build_dir.path(),
                &sut_prefix,
                &run_env,
            );
        }
        let run_driver = build_dir.path().join("run_with_overlay.ss");
        let mut script = String::new();
        if !compiler_overlay_o1s.is_empty() {
            script.push_str("(import :gerbil/expander :gerbil/compiler)\n");
            for o1 in &compiler_overlay_o1s {
                script.push_str(&format!(
                    "(load {})\n",
                    scheme_string_literal(&o1.display().to_string())
                ));
            }
        }
        for o1 in &runtime_overlay_o1s {
            script.push_str(&format!(
                "(load {})\n",
                scheme_string_literal(&o1.display().to_string())
            ));
        }
        script.push_str(&format!(
            "(include {})\n",
            scheme_string_literal(&cwd.join(&rel).display().to_string())
        ));
        fs::write(&run_driver, script)
            .map_err(|e| err(format!("failed writing gerbil-sut run overlay driver: {e}")))?;
        let run_argv = vec![gxi_bin, run_driver.display().to_string()];
        return run_with_sut_env(
            &run_argv,
            cwd,
            remaining_budget(started, timeout),
            build_dir.path(),
            &sut_prefix,
            &run_env,
        );
    }

    if sub == "run-o1" {
        let mod_stem = safe_module_stem(&rel)?;
        let o1_env = build_sut_env(
            &sut_prefix,
            build_dir.path(),
            &[o1_lib.as_path(), overlay_lib.as_path()],
        );
        let o1_compile = if overlay_o1s.is_empty() {
            let o1_compile_argv = vec![
                gxc_bin,
                "-O1".to_owned(),
                "-d".to_owned(),
                o1_lib.display().to_string(),
                rel.display().to_string(),
            ];
            run_with_sut_env(
                &o1_compile_argv,
                cwd,
                remaining_budget(started, timeout),
                build_dir.path(),
                &sut_prefix,
                &o1_env,
            )?
        } else {
            let driver = build_dir.path().join("compile_o1_overlay.ss");
            write_overlay_compile_driver(&driver, &overlay_o1s, &rel, &o1_lib, true)?;
            let argv = vec![gxi_bin.clone(), driver.display().to_string()];
            run_with_sut_env(
                &argv,
                cwd,
                remaining_budget(started, timeout),
                build_dir.path(),
                &sut_prefix,
                &o1_env,
            )?
        };
        if o1_compile.timed_out || o1_compile.exit_code != Some(0) {
            return Ok(o1_compile);
        }
        let mod_id = discover_compiled_module_id(&o1_lib, &mod_stem);
        let invoke_script = build_dir.path().join("invoke_sut_module.ss");
        let mut invoke_src = String::new();
        for o1 in &runtime_overlay_o1s {
            invoke_src.push_str(&format!(
                "(load {})\n",
                scheme_string_literal(&o1.display().to_string())
            ));
        }
        invoke_src.push_str(&format!("(import :{mod_id})\n"));
        fs::write(&invoke_script, invoke_src)
            .map_err(|e| err(format!("failed writing gerbil-sut module invoker: {e}")))?;
        let invoke_argv = vec![gxi_bin, invoke_script.display().to_string()];
        return run_with_sut_env(
            &invoke_argv,
            cwd,
            remaining_budget(started, timeout),
            build_dir.path(),
            &sut_prefix,
            &o1_env,
        );
    }

    // `diff-o0-o1`: compile `<rel.ss>` explicitly at `-O0` and `-O1`, run both
    // compiled modules under isolated SUT `gxi`, and assert exact equivalence.
    let mod_stem = safe_module_stem(&rel)?;

    // 1. Safe O0 compilation & execution (explicit `-O0` because Gerbil v0.19 defaults to `-O1`!)
    let o0_env = build_sut_env(
        &sut_prefix,
        build_dir.path(),
        &[o0_lib.as_path(), overlay_lib.as_path()],
    );
    let o0_compile = if overlay_o1s.is_empty() {
        let o0_compile_argv = vec![
            gxc_bin.clone(),
            "-O0".to_owned(),
            "-d".to_owned(),
            o0_lib.display().to_string(),
            rel.display().to_string(),
        ];
        run_with_sut_env(
            &o0_compile_argv,
            cwd,
            remaining_budget(started, timeout),
            build_dir.path(),
            &sut_prefix,
            &o0_env,
        )?
    } else {
        let driver = build_dir.path().join("compile_o0_overlay.ss");
        write_overlay_compile_driver(&driver, &overlay_o1s, &rel, &o0_lib, false)?;
        let argv = vec![gxi_bin.clone(), driver.display().to_string()];
        run_with_sut_env(
            &argv,
            cwd,
            remaining_budget(started, timeout),
            build_dir.path(),
            &sut_prefix,
            &o0_env,
        )?
    };
    if o0_compile.timed_out || o0_compile.exit_code != Some(0) {
        return Ok(o0_compile);
    }
    let mod_id = discover_compiled_module_id(&o0_lib, &mod_stem);
    let invoke_script = build_dir.path().join("invoke_sut_module.ss");
    let mut invoke_src = String::new();
    for o1 in &runtime_overlay_o1s {
        invoke_src.push_str(&format!(
            "(load {})\n",
            scheme_string_literal(&o1.display().to_string())
        ));
    }
    invoke_src.push_str(&format!("(import :{mod_id})\n"));
    fs::write(&invoke_script, invoke_src)
        .map_err(|e| err(format!("failed writing gerbil-sut module invoker: {e}")))?;

    let invoke_argv = vec![gxi_bin.clone(), invoke_script.display().to_string()];
    let o0_run = run_with_sut_env(
        &invoke_argv,
        cwd,
        remaining_budget(started, timeout),
        build_dir.path(),
        &sut_prefix,
        &o0_env,
    )?;
    if o0_run.timed_out || o0_run.exit_code != Some(0) {
        return Ok(o0_run);
    }

    // 2. Optimized O1 compilation & execution
    let o1_env = build_sut_env(
        &sut_prefix,
        build_dir.path(),
        &[o1_lib.as_path(), overlay_lib.as_path()],
    );
    let o1_compile = if overlay_o1s.is_empty() {
        let o1_compile_argv = vec![
            gxc_bin,
            "-O1".to_owned(),
            "-d".to_owned(),
            o1_lib.display().to_string(),
            rel.display().to_string(),
        ];
        run_with_sut_env(
            &o1_compile_argv,
            cwd,
            remaining_budget(started, timeout),
            build_dir.path(),
            &sut_prefix,
            &o1_env,
        )?
    } else {
        let driver = build_dir.path().join("compile_o1_overlay.ss");
        write_overlay_compile_driver(&driver, &overlay_o1s, &rel, &o1_lib, true)?;
        let argv = vec![gxi_bin, driver.display().to_string()];
        run_with_sut_env(
            &argv,
            cwd,
            remaining_budget(started, timeout),
            build_dir.path(),
            &sut_prefix,
            &o1_env,
        )?
    };
    if o1_compile.timed_out || o1_compile.exit_code != Some(0) {
        return Ok(o1_compile);
    }
    let o1_run = run_with_sut_env(
        &invoke_argv,
        cwd,
        remaining_budget(started, timeout),
        build_dir.path(),
        &sut_prefix,
        &o1_env,
    )?;

    let matched = !o1_run.timed_out
        && o1_run.exit_code == Some(0)
        && o0_run.output_excerpt.trim() == o1_run.output_excerpt.trim();
    let combined_text = if matched {
        format!(
            "{}\n[GERBIL-SUT-O0-VS-O1-EQUIVALENT] exit=0\n",
            o1_run.output_excerpt.trim_end()
        )
    } else {
        format!(
            "[GERBIL-SUT-O0-VS-O1-DIVERGENCE]\n--- O0 (exit={:?}) ---\n{}\n--- O1 (exit={:?}, timed_out={}) ---\n{}\n",
            o0_run.exit_code,
            o0_run.output_excerpt.trim_end(),
            o1_run.exit_code,
            o1_run.timed_out,
            o1_run.output_excerpt.trim_end()
        )
    };
    let excerpt: String = combined_text.chars().take(max_output_bytes).collect();
    let digest = crate::source_tree::sha256(combined_text.as_bytes());
    Ok(CommandOutcome {
        exit_code: if matched { Some(0) } else { Some(1) },
        timed_out: o1_run.timed_out,
        output_excerpt: excerpt,
        output_digest: digest,
        sandbox_confinement: o1_run.sandbox_confinement,
        kernel_network_blocked: o1_run.kernel_network_blocked,
    })
}

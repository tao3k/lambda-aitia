// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

use super::{is_safe_git_rev, run_git_capture};
use std::process::Command;

#[test]
fn rejects_unsafe_git_rev_flag_injection() {
    assert!(!is_safe_git_rev(""));
    assert!(!is_safe_git_rev("-HEAD"));
    assert!(!is_safe_git_rev("--upload-pack=sh"));
    assert!(!is_safe_git_rev("HEAD; rm -rf /"));
    assert!(is_safe_git_rev("HEAD"));
    assert!(is_safe_git_rev("7ac2508"));
    assert!(is_safe_git_rev("refs/tags/v0.1.0"));
}

#[test]
fn resolves_pinned_git_rev_and_live_worktree_hot_updates() {
    let dir = std::env::temp_dir().join(format!(
        "aitia-de-loader-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos())
    ));
    let catalog_dir = dir.join("catalog");
    std::fs::create_dir_all(&catalog_dir).expect("mkdir catalog");
    let catalog_path = catalog_dir.join("engineering-library.org");
    std::fs::write(
        &catalog_path,
        "* Rev1 Module\n:PROPERTIES:\n:DE_MODULE: rev1-mod\n:END:\n",
    )
    .expect("write v1");

    let init = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&dir)
        .status()
        .expect("git init");
    assert!(init.success());
    let _ = Command::new("git")
        .args(["config", "user.email", "test@example.com"])
        .current_dir(&dir)
        .status();
    let _ = Command::new("git")
        .args(["config", "user.name", "Test"])
        .current_dir(&dir)
        .status();
    assert!(
        Command::new("git")
            .args(["add", "catalog/engineering-library.org"])
            .current_dir(&dir)
            .status()
            .expect("git add")
            .success()
    );
    assert!(
        Command::new("git")
            .args(["commit", "-q", "-m", "v1"])
            .current_dir(&dir)
            .status()
            .expect("git commit")
            .success()
    );

    let rev1_oid = run_git_capture(&dir, &["rev-parse", "--short=12", "HEAD"])
        .expect("rev-parse")
        .trim()
        .to_owned();

    // Hot-edit worktree without committing
    std::fs::write(
        &catalog_path,
        "* Rev2 Hot Module\n:PROPERTIES:\n:DE_MODULE: rev2-hot\n:END:\n",
    )
    .expect("write v2");

    let blob_v1 = run_git_capture(
        &dir,
        &[
            "show",
            &format!("{rev1_oid}:catalog/engineering-library.org"),
        ],
    )
    .expect("git show v1");
    assert!(blob_v1.contains("rev1-mod"));
    let wt_v2 = std::fs::read_to_string(&catalog_path).expect("read v2");
    assert!(wt_v2.contains("rev2-hot"));
    assert_ne!(
        crate::source_tree::sha256(blob_v1.as_bytes()),
        crate::source_tree::sha256(wt_v2.as_bytes())
    );

    let _ = std::fs::remove_dir_all(&dir);
}

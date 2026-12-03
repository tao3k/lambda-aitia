// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Isolated Git Worktree Deterministic Repro Sandbox, R4 Dual-Functional Exploit
//! Oracle (`func-sec@1`), and P4-T1/P4-T2 Bidirectional Trace Conformance Engine.

#![forbid(unsafe_code)]

mod c_runner;
mod command;
mod gerbil_sut_runner;
mod limits;
mod repro_witness;
mod trace_conformance;
mod worktree;

pub(crate) use repro_witness::run_repro_witness_sandbox;
pub use repro_witness::run_repro_witness_sandbox_json;
pub(crate) use trace_conformance::run_trace_conformance_sandbox;

#[cfg(test)]
#[path = "../../../tests/unit/repro_sandbox.rs"]
mod tests;

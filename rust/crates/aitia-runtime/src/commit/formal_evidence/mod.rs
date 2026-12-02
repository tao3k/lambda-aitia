// SPDX-FileCopyrightText: 2026 tao3k team and Contributors
// SPDX-License-Identifier: Apache-2.0 AND LGPL-2.1-or-later

//! Deterministic Engineering formal library reuse, ephemeral Quint/Lean overlays,
//! ITF counterexample normalization, Anti-Junk-Formalization, and witness validation.

mod itf;
mod lean_overlay;
mod quint_overlay;
mod validator;
mod vault_io;

pub(crate) use lean_overlay::run_ephemeral_lean_overlay;
pub(crate) use quint_overlay::run_ephemeral_quint_overlay_with_bound;
pub use validator::verify_de_formal_evidence_json;
pub(crate) use validator::{append_formal_org_section, verify_formal_evidence};

#[cfg(test)]
#[path = "../../../tests/unit/formal_evidence.rs"]
mod tests;

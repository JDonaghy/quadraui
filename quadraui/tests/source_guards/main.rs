//! Platform-neutral source-guard and structure tests: ratchets, doc/version
//! guards, and compile-time policy checks that run on every leg regardless
//! of feature set. One binary, one `cargo test` build and link, for the
//! whole guard suite below instead of one per module.
//!
//! `tests/readme_truth.rs` stays a separate, tiny binary — see its own doc
//! comment.

#[path = "../common/syn_source.rs"]
mod syn_source;

mod backend_method_ratchet;
mod backend_module_doc_hidden;
mod backend_todo_gate;
mod container_variant_ratchet;
mod downstream_struct_literals;
mod duplicate_symbols_deny_list;
mod macos_appkit_features;
mod macos_safety_docs;
mod package_hygiene;
mod paint_surface_public_api;
mod per_backend_file_ratchet;
mod terminal_matrix;
mod widget_contract_coverage;
mod win_safety_docs;
mod win_sxs_manifest;

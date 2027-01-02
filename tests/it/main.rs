#[path = "../common/mod.rs"]
mod common;

mod agents;
mod api_reference;
mod app_launcher;
mod architecture;
mod audit;
#[cfg(feature = "backup")]
mod backup_cli;
#[cfg(feature = "backup")]
mod backup_config;
#[cfg(feature = "backup")]
mod backup_crypto;
#[cfg(feature = "backup")]
mod backup_drive;
#[cfg(feature = "backup")]
mod backup_manifest;
#[cfg(feature = "backup")]
mod backup_prune;
#[cfg(feature = "backup")]
mod backup_restore;
#[cfg(feature = "backup")]
mod backup_run;
#[cfg(feature = "backup")]
mod backup_s3;
#[cfg(feature = "backup")]
mod backup_snapshot;
mod bench_diagnosis;
mod bench_first_result;
mod bench_footprint;
mod bench_hubs;
mod bench_several;
#[cfg(feature = "local-embed")]
mod bulk_backend;
mod chunk;
mod cli;
mod compact_backlog;
mod config_edit;
mod connected;
mod context_cli;
mod dashboard_core;
mod digests;
mod document_summaries;
mod embed;
mod embed_openai;
mod embed_probe;
mod embed_source;
mod enrich;
mod entities_index;
mod env_file;
mod frontmatter_reindex;
mod hook_contract;
mod imports;
mod incremental_index;
mod index_graph;
mod index_paths;
mod install_local;
mod install_sh;
mod links;
mod loaders_codex;
mod loaders_markdown;
mod loaders_transcript;
mod loaders_web;
mod local_files;
#[cfg(feature = "local-embed")]
mod local_hook;
#[cfg(feature = "local-embed")]
mod local_model;
mod local_serve;
#[cfg(feature = "local-embed")]
mod local_status;
mod mcp;
mod mcp_bundle;
mod memory;
mod memory_concurrency;
mod memory_distill;
mod memory_safety;
mod migrate;
mod pack;
mod pack_graph;
mod plugin_launcher;
mod plugin_manifest;
mod prehook;
mod probe_chunk;
mod probe_insert;
mod project;
mod project_memories;
mod reindex_safety;
mod remote_misconfigured;
mod rerank;
mod restart;
mod retrieve_graph;
mod retrieve_memory;
mod retrieve_primitives;
mod retrieve_profile;
mod scope;
mod setup_app;
mod setup_claude;
mod setup_homebrew;
mod setup_install;
mod setup_model;
mod setup_ollama;
mod setup_plugin;
mod shell_path;
mod slices;
mod store;
mod superseded_label;
mod surface_weights;
mod update;
mod usage;

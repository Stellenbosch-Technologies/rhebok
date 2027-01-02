use rhebok::shared::infrastructure::files::{set_aside, shadow_of};
use rhebok::shared::infrastructure::index_paths::IndexPaths;
use std::path::{Path, PathBuf};

#[test]
fn every_index_file_keeps_the_name_that_is_already_on_disk() {
    let paths = IndexPaths::of("/data/db");
    let names: Vec<(PathBuf, &str)> = vec![
        (paths.shadow(), "db.new"),
        (paths.set_aside(), "db.old"),
        (paths.stamps(), "db.stamps"),
        (paths.extraction_stamp(), "db.entities"),
        (paths.summaries_failed(), "db.summaries-failed"),
        (paths.progress(), "db.progress"),
        (paths.index_run(), "db.indexrun"),
        (paths.indexing_backend(), "db.ibackend"),
        (paths.backfill_marker(), "db.backfill"),
        (paths.query_marker(7), "db.qwait.7"),
        (paths.session_marker("s-1"), "db.mod.s-1"),
        (paths.usage(), "db.usage.json"),
        (paths.staged_usage(7), "db.usage.json.7.tmp"),
        (paths.usage_log(7), "db.usage.7"),
        (paths.dashboard_record(7), "db.dashboard.7"),
        (paths.log(), "db.log"),
        (paths.ollama_log(), "db.ollama.log"),
        (paths.ollama_starts(), "db.ostart"),
        (paths.reranker_log(), "db.reranker.log"),
        (paths.reranker_starts(), "db.rstart"),
        (paths.embed_socket(), "db.embed.sock"),
        (paths.embed_load_marker(), "db.eload"),
        (paths.embed_load_failure(), "db.efail"),
        (paths.embed_setup(), "db.embedsetup"),
        (paths.embed_setup_outcome(), "db.embedsetup.outcome"),
        (paths.backup_lock(), "db.backup.lock"),
        (paths.backup_log(), "db.backup.log"),
        (paths.backup_stamp(), "db.backup.stamp"),
        (paths.backup_staging(), "db.backup.staging"),
        (paths.restore_staging(), "db.restore.staging"),
    ];
    for (path, name) in names {
        assert_eq!(path, Path::new("/data").join(name));
    }
}

#[test]
fn a_prefix_finds_the_files_its_own_names_make() {
    let paths = IndexPaths::of("/data/db");
    let starts = |file: PathBuf, prefix: &str| {
        file.file_name()
            .and_then(|n| n.to_str())
            .and_then(|n| n.strip_prefix(prefix))
            .map(str::to_string)
    };
    let seven = Some("7".to_string());
    assert_eq!(
        starts(paths.query_marker(7), &paths.query_marker_prefix().unwrap()),
        seven
    );
    assert_eq!(
        starts(
            paths.session_marker("7"),
            &paths.session_marker_prefix().unwrap()
        ),
        seven
    );
    assert_eq!(starts(paths.usage_log(7), &paths.usage_log_prefix()), seven);
    assert_eq!(
        starts(
            paths.dashboard_record(7),
            &paths.dashboard_record_prefix().unwrap()
        ),
        seven
    );
}

#[test]
fn a_file_beside_the_database_leads_back_to_the_same_names() {
    let paths = IndexPaths::of("/data/db");
    assert_eq!(
        IndexPaths::beside(&paths.log()).embed_load_marker(),
        paths.embed_load_marker()
    );
}

#[test]
fn a_shadow_and_a_set_aside_copy_sit_beside_the_live_folder() {
    let live = Path::new("/data/memory/pack");
    assert_eq!(shadow_of(live), Path::new("/data/memory/pack.new"));
    assert_eq!(set_aside(live), Path::new("/data/memory/pack.old"));
}

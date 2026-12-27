use crate::common;

use crate::common::memory::{
    edit_at, export_at, forget_at, import_at, list_at, promote_at, rebuild_at, remember_at,
    republish_an_outdated_pack_at, Remember,
};
use rhebok::contexts::memory::{pack_dir, store_dir, Filter, MemoryKind, Origin, Outcome};
use rhebok::shared::domain::config::Config;
use rhebok::shared::infrastructure::pack::records;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const DATABASE: &str = "graph.kz";

fn fake() -> Box<dyn rhebok::contexts::embedding::Embedder> {
    Box::new(common::FakeEmbedder::default())
}

fn fake_embedders() -> anyhow::Result<Box<dyn rhebok::contexts::embedding::Embedder>> {
    Ok(fake())
}

fn cfg_that_finds_duplicates_above(similarity: f32) -> Config {
    let mut cfg = Config::default();
    cfg.embed.dimensions = 4;
    cfg.memory.duplicate_similarity = similarity;
    cfg
}

fn everything_is_a_duplicate() -> Config {
    cfg_that_finds_duplicates_above(0.0)
}

fn nothing_is_a_duplicate() -> Config {
    cfg_that_finds_duplicates_above(1.1)
}

fn lesson(text: &str) -> Remember {
    Remember::builder(MemoryKind::Lesson, text, Origin::User).build()
}

fn project_lesson(text: &str, project: &str) -> Remember {
    Remember::builder(MemoryKind::Lesson, text, Origin::User)
        .project(PathBuf::from(project))
        .build()
}

fn episode(text: &str, session: &str, created: i64) -> Remember {
    Remember::builder(MemoryKind::Episode, text, Origin::Distill)
        .title("rhebok session".to_string())
        .session(format!("claude-session:///{session}.jsonl"))
        .created(created)
        .build()
}

fn save(root: &Path, cfg: &Config, memory: Remember) -> Outcome {
    remember_at(root, cfg, fake(), memory).unwrap()
}

fn saved_id(outcome: Outcome) -> String {
    match outcome {
        Outcome::Saved { id } => id,
        other => panic!("expected Saved, got {other:?}"),
    }
}

fn listed(root: &Path) -> Vec<String> {
    let all = list_at(root, &Filter::default()).unwrap();
    let mut texts: Vec<String> = all.into_iter().map(|m| m.text).collect();
    texts.sort();
    texts
}

fn exported(root: &Path) -> Vec<String> {
    let all = export_at(root, 4).unwrap();
    let mut texts: Vec<String> = all.into_iter().map(|m| m.text).collect();
    texts.sort();
    texts
}

fn text_with_two_long_sections() -> String {
    let alpha = "one two three four five. ".repeat(45);
    let beta = "six seven eight nine ten. ".repeat(25);
    format!("## Alpha\n\n{alpha}\n\n## Beta\n\n{beta}END")
}

fn beside(dir: &Path, extension: &str) -> PathBuf {
    dir.with_extension(extension)
}

#[test]
fn a_save_never_changes_the_live_database_file_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    save(&root, &cfg, lesson("Never comment code unless asked."));
    let live = store_dir(&root).join(DATABASE);
    let same_file = dir.path().join("the-file-that-was-live");
    std::fs::hard_link(&live, &same_file).unwrap();
    let before = std::fs::read(&same_file).unwrap();

    save(&root, &cfg, lesson("Always squash before opening a PR."));
    let rows = export_at(&root, 4).unwrap();
    import_at(&root, &cfg, &fake_embedders, &rows).unwrap();
    let id = list_at(&root, &Filter::default()).unwrap()[0].id.clone();
    forget_at(&root, &cfg, &id).unwrap();

    assert!(std::fs::read(&same_file).unwrap() == before);
    assert_eq!(listed(&root).len(), 1);
    assert_eq!(listed(&root), exported(&root));
}

#[test]
fn killing_a_save_at_any_moment_leaves_a_store_that_still_saves() {
    let home = Home::new();
    home.add("The staging database lives in Frankfurt.");
    for round in 0..16u64 {
        let embeds = home.embeds.load(Ordering::SeqCst);
        let mut child = home
            .command(&[
                "memory",
                "add",
                "--global",
                &format!("Killed note {round}."),
            ])
            .spawn()
            .unwrap();
        home.wait_for_embeds(embeds + 2, &mut child);
        std::thread::sleep(Duration::from_millis(round * 6));
        let _ = child.kill();
        child.wait().unwrap();

        home.add(&format!("Saved after kill {round}."));
        let export = home.run(&["memory", "export"]);
        let export = String::from_utf8(export.stdout).unwrap();
        for earlier in 0..=round {
            assert!(
                export.contains(&format!("Saved after kill {earlier}.")),
                "round {round} lost the note of round {earlier}: {export}"
            );
        }
    }
}

#[test]
fn a_rebuild_recovers_an_unreadable_store_from_the_published_pack() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    let long = text_with_two_long_sections();
    save(&root, &cfg, lesson("Never comment code unless asked."));
    save(&root, &cfg, project_lesson(&long, "/work/api"));
    let before = list_at(&root, &Filter::default()).unwrap();
    let database = store_dir(&root).join(DATABASE);
    std::fs::write(&database, b"not a database").unwrap();
    let refused = remember_at(&root, &cfg, fake(), lesson("Squash the branch.")).unwrap_err();
    assert!(
        format!("{refused:#}").contains("rhebok memory rebuild"),
        "{refused:#}"
    );

    assert_eq!(rebuild_at(&root, &cfg, &fake_embedders).unwrap(), 2);

    assert_eq!(list_at(&root, &Filter::default()).unwrap(), before);
    assert_eq!(listed(&root), exported(&root));
    let kept = std::fs::read_dir(&root).unwrap().flatten().find(|entry| {
        let name = entry.file_name();
        name.to_string_lossy().starts_with("db.unreadable-")
    });
    let kept = kept.expect("the unreadable store must be kept").path();
    assert_eq!(
        std::fs::read(kept.join(DATABASE)).unwrap(),
        b"not a database"
    );
    save(&root, &cfg, lesson("Squash the branch."));
    assert_eq!(listed(&root).len(), 3);
}

#[test]
fn a_rebuild_of_an_unreadable_store_with_no_pack_refuses() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    save(&root, &cfg, lesson("Never comment code unless asked."));
    let database = store_dir(&root).join(DATABASE);
    std::fs::write(&database, b"not a database").unwrap();
    std::fs::remove_dir_all(pack_dir(&root)).unwrap();
    rebuild_at(&root, &cfg, &fake_embedders).unwrap_err();
    assert_eq!(std::fs::read(&database).unwrap(), b"not a database");
}

#[test]
fn a_long_memory_with_headings_is_listed_and_promoted_whole() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    let text = text_with_two_long_sections();
    let id = saved_id(save(&root, &cfg, project_lesson(&text, "/work/api")));
    assert_eq!(listed(&root), [text.as_str()]);

    promote_at(&root, &cfg, fake(), &id).unwrap();
    assert_eq!(listed(&root), [text.as_str()]);
    assert_eq!(exported(&root), [text]);
    assert!(list_at(&root, &Filter::default()).unwrap()[0]
        .facts
        .project
        .is_none());
}

#[test]
fn a_confidence_edit_that_sends_the_listed_text_back_keeps_a_long_memory_whole() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    let text = text_with_two_long_sections();
    let id = saved_id(save(&root, &cfg, lesson(&text)));

    let mut less_sure = lesson(&listed(&root)[0]);
    less_sure.confidence = 85;
    edit_at(&root, &cfg, fake(), &id, less_sure).unwrap();

    let after = list_at(&root, &Filter::default()).unwrap();
    assert_eq!(after.len(), 1);
    assert_eq!(
        (after[0].id.as_str(), after[0].facts.confidence),
        (&*id, 85)
    );
    assert_eq!(exported(&root), [text]);
}

fn publish_the_way_an_older_version_did(root: &Path) {
    let dir = pack_dir(root);
    let reader = records::Reader::open(&dir).unwrap();
    let rows: Vec<records::Record> = (0..reader.len())
        .map(|row| records::Record {
            memory_text: None,
            ..reader.get(row).unwrap()
        })
        .collect();
    drop(reader);
    assert_eq!(rows.len(), 2);
    records::write(&dir, &rows).unwrap();
}

#[test]
fn a_long_memory_in_a_pack_from_an_older_version_loses_no_text() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    let text = text_with_two_long_sections();
    let id = saved_id(save(&root, &cfg, project_lesson(&text, "/work/api")));

    publish_the_way_an_older_version_did(&root);
    assert!(listed(&root)[0].contains("## Alpha") && listed(&root)[0].ends_with("END"));

    promote_at(&root, &cfg, fake(), &id).unwrap();
    assert_eq!(listed(&root), [text.as_str()]);
    assert_eq!(exported(&root), [text]);
    assert_eq!(list_at(&root, &Filter::default()).unwrap()[0].id, id);
}

#[test]
fn a_pack_from_an_older_version_is_republished_once_with_whole_texts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let text = text_with_two_long_sections();
    save(&root, &nothing_is_a_duplicate(), lesson(&text));
    publish_the_way_an_older_version_did(&root);
    assert!(republish_an_outdated_pack_at(&root, 4).unwrap());
    assert_eq!(listed(&root), [text]);
    assert!(!republish_an_outdated_pack_at(&root, 4).unwrap());
}

#[test]
fn an_unreadable_store_with_a_pack_from_an_older_version_is_recovered_whole() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    save(&root, &cfg, lesson(&text_with_two_long_sections()));
    publish_the_way_an_older_version_did(&root);
    std::fs::write(store_dir(&root).join(DATABASE), b"not a database").unwrap();
    assert_eq!(rebuild_at(&root, &cfg, &fake_embedders).unwrap(), 1);
    let recovered = &exported(&root)[0];
    assert!(recovered.contains("## Beta") && recovered.ends_with("END"));
}

#[test]
fn a_near_duplicate_replaces_only_a_memory_of_its_own_scope() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = everything_is_a_duplicate();
    let api = "Use tabs for indentation in the api.";
    let web = "Use tabs for indentation in the web.";
    let everywhere = "Use tabs for indentation in all code.";
    saved_id(save(&root, &cfg, project_lesson(api, "/work/api")));
    saved_id(save(&root, &cfg, project_lesson(web, "/work/web")));
    saved_id(save(&root, &cfg, lesson(everywhere)));
    assert_eq!(listed(&root).len(), 3);

    let newer = "Use spaces for indentation in the api.";
    let replaced = save(&root, &cfg, project_lesson(newer, "/work/api"));
    assert!(matches!(replaced, Outcome::Replaced { .. }), "{replaced:?}");
    assert_eq!(listed(&root), [newer, everywhere, web]);

    let newer_everywhere = "Use spaces for indentation in all code.";
    let replaced = save(&root, &cfg, lesson(newer_everywhere));
    assert!(matches!(replaced, Outcome::Replaced { .. }), "{replaced:?}");
    assert_eq!(listed(&root), [newer_everywhere, newer, web]);
}

#[test]
fn a_near_duplicate_is_found_behind_many_nearer_memories_of_other_projects() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = everything_is_a_duplicate();
    save(
        &root,
        &cfg,
        project_lesson("Zebras graze: quiet, zippy!", "/work/own"),
    );
    for other in 0..12 {
        let text = format!("Use tabs for indentation in this repo {other}.");
        let project = format!("/work/other-{other}");
        saved_id(save(&root, &cfg, project_lesson(&text, &project)));
    }
    let newer = project_lesson("Use tabs for indentation in this repo.", "/work/own");
    let outcome = save(&root, &cfg, newer);
    assert!(matches!(outcome, Outcome::Replaced { .. }), "{outcome:?}");
    assert_eq!(listed(&root).len(), 13);
}

#[test]
fn a_near_duplicate_saved_from_another_folder_of_the_same_project_is_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let mut cfg = everything_is_a_duplicate();
    let rules = rhebok::shared::domain::project_rules::ProjectConfig {
        roots: vec![PathBuf::from("/work/api")],
        ..Default::default()
    };
    cfg.projects.insert("api".into(), rules);
    let older = project_lesson("Use tabs for indentation in the api.", "/work/api");
    save(&root, &cfg, older);
    let newer = "Use spaces for indentation in the api.";
    let outcome = save(&root, &cfg, project_lesson(newer, "/work/api/docs"));
    assert!(matches!(outcome, Outcome::Replaced { .. }), "{outcome:?}");
    assert_eq!(listed(&root), [newer]);
}

#[test]
fn a_store_left_aside_by_an_interrupted_swap_is_restored_before_a_write() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    let older = "Never comment code unless asked.";
    let newer = "Always squash before opening a PR.";
    save(&root, &cfg, lesson(older));
    let live = store_dir(&root);
    std::fs::rename(&live, beside(&live, "old")).unwrap();
    assert_eq!(exported(&root), [older]);

    save(&root, &cfg, lesson(newer));
    assert_eq!(listed(&root), [newer, older]);
    assert_eq!(exported(&root), [newer, older]);
    assert_eq!(rebuild_at(&root, &cfg, &fake_embedders).unwrap(), 2);
    assert_eq!(listed(&root), [newer, older]);
}

#[test]
fn a_rebuild_right_after_an_interrupted_swap_keeps_every_memory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    let text = "Never comment code unless asked.";
    save(&root, &cfg, lesson(text));
    let live = store_dir(&root);
    std::fs::rename(&live, beside(&live, "old")).unwrap();
    assert_eq!(rebuild_at(&root, &cfg, &fake_embedders).unwrap(), 1);
    assert_eq!(exported(&root), [text]);
}

#[test]
fn a_pack_left_aside_by_an_interrupted_swap_is_still_listed_and_still_deduplicates() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    let text = "Never comment code unless asked.";
    let id = saved_id(save(&root, &cfg, lesson(text)));
    let live = pack_dir(&root);
    std::fs::rename(&live, beside(&live, "old")).unwrap();
    assert_eq!(listed(&root), [text]);

    let again = save(&root, &cfg, lesson(text));
    assert_eq!(again, Outcome::Duplicate { of: id.clone() });
    forget_at(&root, &cfg, &id).unwrap();
    assert!(listed(&root).is_empty());
}

#[test]
fn what_a_killed_write_left_behind_is_cleared_and_never_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    save(&root, &cfg, lesson("Never comment code unless asked."));
    for part in [store_dir(&root), pack_dir(&root)] {
        for extension in ["new", "old"] {
            let leftover = beside(&part, extension);
            std::fs::create_dir_all(&leftover).unwrap();
            std::fs::write(leftover.join(DATABASE), b"half a copy").unwrap();
        }
    }
    save(&root, &cfg, lesson("Always squash before opening a PR."));
    assert_eq!(listed(&root).len(), 2);
    assert_eq!(listed(&root), exported(&root));
    let mut left: Vec<String> = std::fs::read_dir(&root)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["db", "pack"]);
}

#[test]
fn updating_the_oldest_episode_at_the_cap_drops_no_memory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let mut cfg = nothing_is_a_duplicate();
    cfg.memory.max_memories = 2;
    save(&root, &cfg, episode("Moved the store.", "older", 100));
    save(&root, &cfg, episode("Moved the pack.", "newer", 200));

    let longer = "Moved the store and its lock.";
    save(&root, &cfg, episode(longer, "older", 100));
    assert_eq!(listed(&root), ["Moved the pack.", longer]);
}

#[test]
fn importing_newer_text_for_the_oldest_episode_at_the_cap_drops_no_memory() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let mut cfg = nothing_is_a_duplicate();
    cfg.memory.max_memories = 2;
    save(&root, &cfg, episode("Moved the store.", "older", 100));
    save(&root, &cfg, episode("Moved the pack.", "newer", 200));

    let mut rows = export_at(&root, 4).unwrap();
    rows.retain(|row| row.created == 100);
    rows[0].text = "Moved the store and its lock.".into();
    import_at(&root, &cfg, &fake_embedders, &rows).unwrap();
    assert_eq!(
        listed(&root),
        ["Moved the pack.", "Moved the store and its lock."]
    );
}

#[test]
fn a_memory_that_is_only_a_heading_is_listed_and_can_be_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("memory");
    let cfg = nothing_is_a_duplicate();
    let text = "# Always squash commits before the PR";
    let id = saved_id(save(&root, &cfg, lesson(text)));
    assert_eq!(listed(&root), [text]);
    let again = save(&root, &cfg, lesson(text));
    assert_eq!(again, Outcome::Duplicate { of: id.clone() });
    forget_at(&root, &cfg, &id).unwrap();
    assert!(exported(&root).is_empty());
}

#[test]
fn importing_a_memory_that_is_only_a_heading_lists_it() {
    let dir = tempfile::tempdir().unwrap();
    let from = dir.path().join("from");
    let to = dir.path().join("to");
    let cfg = nothing_is_a_duplicate();
    let text = "# Always squash commits before the PR";
    save(&from, &cfg, lesson(text));
    let rows = export_at(&from, 4).unwrap();
    import_at(&to, &cfg, &fake_embedders, &rows).unwrap();
    assert_eq!(listed(&to), [text]);
}

struct Home {
    dir: tempfile::TempDir,
    embeds: Arc<AtomicUsize>,
}

impl Home {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let embeds = Arc::new(AtomicUsize::new(0));
        let seen = embeds.clone();
        let url = common::fake_ollama_answering(move |inputs| {
            seen.fetch_add(1, Ordering::SeqCst);
            inputs.iter().map(|text| unlike_any_other(text)).collect()
        });
        std::fs::write(
            dir.path().join("config.toml"),
            format!("sources = []\nindex_transcripts = false\n\n[embed]\nollama_url = \"{url}\"\n"),
        )
        .unwrap();
        Self { dir, embeds }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rhebok"));
        command
            .env("HOME", self.dir.path())
            .env("RHEBOK_DB", self.dir.path().join("db"))
            .env("RHEBOK_CONFIG", self.dir.path().join("config.toml"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        let out = self.command(args).output().unwrap();
        assert!(out.status.success(), "{args:?}: {out:?}");
        out
    }

    fn add(&self, text: &str) {
        self.run(&["memory", "add", "--global", "--kind", "fact", text]);
    }

    fn wait_for_embeds(&self, count: usize, child: &mut std::process::Child) {
        let started = Instant::now();
        while self.embeds.load(Ordering::SeqCst) < count && child.try_wait().unwrap().is_none() {
            assert!(started.elapsed() < Duration::from_secs(20), "no embed came");
            std::thread::sleep(Duration::from_millis(1));
        }
    }
}

fn unlike_any_other(text: &str) -> Vec<f32> {
    let bits = (0u8..2).flat_map(|part| Sha256::digest([&[part], text.as_bytes()].concat()));
    let signs = bits.flat_map(|byte| (0..8).map(move |bit| byte >> bit & 1));
    signs.map(|bit| if bit == 1 { 1.0 } else { -1.0 }).collect()
}

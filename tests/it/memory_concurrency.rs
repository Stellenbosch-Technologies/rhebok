use crate::common;

use crate::common::memory::list_at;
use rhebok::contexts::memory::{pack_dir, store_dir, Filter, MemoryKind};
use rhebok::shared::infrastructure::index_lock::IndexLock;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const DIMENSIONS: usize = 512;
const TIME_TO_REACH_THE_LOCK: Duration = Duration::from_millis(500);

#[test]
fn a_near_duplicate_saved_while_a_save_waits_for_the_lock_is_replaced() {
    let race = Race::seeded_with_a_fact();
    let other = race.store_that_also_holds("Use tabs for indentation in this repo.");
    let lock = race.hold_the_lock();
    let embeds_before = race.lock_states().len();
    let child = race.spawn(&save("Use spaces for indentation in this repo."));
    race.wait_for_both_embeds_after(embeds_before);
    std::thread::sleep(TIME_TO_REACH_THE_LOCK);
    race.swap_in(&other);
    drop(lock);
    let out = child.wait_with_output().unwrap();
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("replacing"),
        "{out:?}"
    );
    assert_eq!(race.lessons(), ["Use spaces for indentation in this repo."]);
}

#[test]
fn forgetting_a_memory_that_vanished_while_waiting_says_it_was_not_found() {
    let race = Race::seeded_with_a_fact();
    let without_the_lesson = race.copy_of_the_store();
    let id = race.save_lesson("Use tabs for indentation in this repo.");
    let lock = race.hold_the_lock();
    let child = race.spawn(&["memory", "forget", &id]);
    std::thread::sleep(TIME_TO_REACH_THE_LOCK);
    race.swap_in(&without_the_lesson);
    drop(lock);
    let out = child.wait_with_output().unwrap();
    assert!(!out.status.success(), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("no memory with id"),
        "{out:?}"
    );
}

#[test]
fn a_memory_is_still_found_while_another_process_is_swapping_the_pack() {
    for action in ["forget", "promote"] {
        let race = Race::seeded_with_a_fact();
        let id = race.save_project_lesson("Use tabs for indentation in this repo.");
        let complete = race.copy_of_the_store();
        let lock = race.hold_the_lock();
        std::fs::remove_dir_all(pack_dir(&memory_in(race.home.path()))).unwrap();
        let child = race.spawn(&["memory", action, &id]);
        std::thread::sleep(TIME_TO_REACH_THE_LOCK);
        race.swap_in(&complete);
        drop(lock);
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success(), "{action}: {out:?}");
    }
}

#[test]
fn a_save_never_embeds_while_it_holds_the_lock() {
    let race = Race::seeded_with_a_fact();
    let before = race.lock_states().len();
    race.save_lesson("Use tabs for indentation in this repo.");
    let held = race.lock_states().split_off(before);
    assert!(!held.is_empty() && held.iter().all(|h| !h), "{held:?}");
}

fn save(text: &str) -> [&str; 6] {
    ["memory", "add", "--global", "--kind", "lesson", text]
}

struct Race {
    home: tempfile::TempDir,
    locked_at_each_embed: Arc<Mutex<Vec<bool>>>,
}

impl Race {
    fn seeded_with_a_fact() -> Self {
        let home = tempfile::tempdir().unwrap();
        let locked_at_each_embed = Arc::new(Mutex::new(Vec::new()));
        let seen = locked_at_each_embed.clone();
        let store = store_dir(&memory_in(home.path()));
        let url = common::fake_ollama_answering(move |inputs| {
            seen.lock().unwrap().push(IndexLock::is_held(&store));
            let mut same = vec![0.0; DIMENSIONS];
            same[0] = 1.0;
            vec![same; inputs.len()]
        });
        std::fs::write(
            home.path().join("config.toml"),
            format!("sources = []\nindex_transcripts = false\n\n[embed]\nollama_url = \"{url}\"\n"),
        )
        .unwrap();
        let race = Self {
            home,
            locked_at_each_embed,
        };
        let fact = "The staging database lives in Frankfurt.";
        let seeded = race.run_in(
            race.home.path(),
            &["memory", "add", "--global", "--kind", "fact", fact],
        );
        assert!(seeded.starts_with("Saved fact "), "{seeded}");
        race
    }

    fn command(&self, home: &Path, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_rhebok"));
        command
            .env("RHEBOK_DB", home.join("db"))
            .env("RHEBOK_CONFIG", self.home.path().join("config.toml"))
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run_in(&self, home: &Path, args: &[&str]) -> String {
        let out = self.command(home, args).output().unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    }

    fn spawn(&self, args: &[&str]) -> Child {
        self.command(self.home.path(), args).spawn().unwrap()
    }

    fn save_lesson(&self, text: &str) -> String {
        self.id_saved_by(&save(text))
    }

    fn save_project_lesson(&self, text: &str) -> String {
        self.id_saved_by(&["memory", "add", "--kind", "lesson", text])
    }

    fn id_saved_by(&self, args: &[&str]) -> String {
        let said = self.run_in(self.home.path(), args);
        let id = said.trim().trim_end_matches('.').rsplit(' ').next();
        id.unwrap().to_string()
    }

    fn copy_of_the_store(&self) -> tempfile::TempDir {
        let copy = tempfile::tempdir().unwrap();
        copy_store(self.home.path(), copy.path());
        copy
    }

    fn store_that_also_holds(&self, lesson: &str) -> tempfile::TempDir {
        let other = self.copy_of_the_store();
        self.run_in(other.path(), &save(lesson));
        other
    }

    fn swap_in(&self, other: &tempfile::TempDir) {
        copy_store(other.path(), self.home.path());
    }

    fn hold_the_lock(&self) -> IndexLock {
        IndexLock::acquire(&store_dir(&memory_in(self.home.path()))).unwrap()
    }

    fn lock_states(&self) -> Vec<bool> {
        self.locked_at_each_embed.lock().unwrap().clone()
    }

    fn wait_for_both_embeds_after(&self, count: usize) {
        let started = Instant::now();
        while self.lock_states().len() < count + 2 {
            assert!(started.elapsed() < Duration::from_secs(20), "no embed came");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn lessons(&self) -> Vec<String> {
        let only_lessons = Filter {
            kind: Some(MemoryKind::Lesson),
            project: None,
        };
        let listed = list_at(&memory_in(self.home.path()), &only_lessons).unwrap();
        listed.into_iter().map(|m| m.text).collect()
    }
}

fn memory_in(home: &Path) -> PathBuf {
    rhebok::contexts::memory::root(&home.join("db"))
}

fn copy_store(from: &Path, to: &Path) {
    let (from, to) = (memory_in(from), memory_in(to));
    for part in [store_dir, pack_dir] {
        let target = part(&to);
        if target.is_dir() {
            std::fs::remove_dir_all(&target).unwrap();
        }
        copy_folder(&part(&from), &target);
    }
}

fn copy_folder(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_folder(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

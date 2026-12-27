use crate::common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const GEMMA: &str = "embeddinggemma-2:270m-bf16-text";
const ANNOUNCEMENT: &str = "this run embeds with";

struct Scratch {
    dir: tempfile::TempDir,
    ollama: String,
}

impl Scratch {
    fn new(ollama: String) -> Scratch {
        let dir = tempfile::Builder::new()
            .prefix("r")
            .tempdir_in("/tmp")
            .unwrap();
        let notes = dir.path().join("notes");
        std::fs::create_dir_all(&notes).unwrap();
        std::fs::write(
            notes.join("n.md"),
            "# Pooling\n\nPgBouncer runs in transaction mode and drops session state.",
        )
        .unwrap();
        Scratch { dir, ollama }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn db(&self) -> PathBuf {
        self.path().join("data").join("db")
    }

    fn ibackend(&self) -> PathBuf {
        self.path().join("data").join("db.ibackend")
    }

    fn write_config(&self, embed: &str) {
        std::fs::write(
            self.path().join("config.toml"),
            format!(
                "index_transcripts = false\nsources = [\"{}\"]\n\n[embed]\nollama_url = \"{}\"\n{embed}",
                self.path().join("notes").display(),
                self.ollama
            ),
        )
        .unwrap();
    }

    fn write_local_config(&self, index_backend: &str) {
        self.write_config(&format!(
            "model = \"{GEMMA}\"\ndimensions = 512\nbackend = \"local\"\nindex_backend = \"{index_backend}\"\n"
        ));
    }

    fn place_placeholder_model_files(&self) {
        let dir = self
            .path()
            .join("data")
            .join("models")
            .join("embeddinggemma-2");
        std::fs::create_dir_all(&dir).unwrap();
        for file in rhebok::contexts::embedding::local_model::files::FILES {
            std::fs::write(dir.join(file.local), b"").unwrap();
        }
    }

    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_rhebok"))
            .args(args)
            .env("RHEBOK_DB", self.db())
            .env("RHEBOK_CONFIG", self.path().join("config.toml"))
            .env("HOME", self.path())
            .env("CODEX_HOME", self.path().join("codex"))
            .env_remove("RHEBOK_EMBED_URL")
            .env_remove("RHEBOK_EMBED_MODEL")
            .env_remove("RHEBOK_EMBED_TOKEN")
            .env_remove("ORT_DYLIB_PATH")
            .output()
            .unwrap()
    }
}

fn rows_with_vectors(s: &Scratch) -> (u64, u64) {
    let manifest: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(s.db().join("pack.manifest")).unwrap())
            .unwrap();
    (
        manifest["rows_with_vectors"].as_u64().unwrap(),
        manifest["rows"].as_u64().unwrap(),
    )
}

fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

#[test]
fn an_ollama_index_neither_announces_nor_records_its_backend() {
    let s = Scratch::new(common::fake_ollama());
    s.write_config("");
    let out = s.run(&["index"]);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(!err.contains(ANNOUNCEMENT), "{err}");
    assert!(s.db().exists(), "{err}");
    assert!(!s.ibackend().exists(), "{err}");
}

#[test]
fn a_first_local_index_without_model_files_still_publishes_keyword_search() {
    let s = Scratch::new("http://127.0.0.1:1".to_string());
    s.write_local_config("local");
    let out = s.run(&["index"]);
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains(rhebok::contexts::embedding::local::MODEL_FILES_MISSING_NOTE),
        "{err}"
    );
    assert!(
        err.contains("keyword search is live, with 1 chunk not yet embedded"),
        "{err}"
    );
    assert!(!err.contains("ONNX"), "{err}");
    assert_eq!(rows_with_vectors(&s), (0, 1), "{err}");
    let found = s.run(&["search", "PgBouncer", "--quality", "1"]);
    assert!(
        String::from_utf8_lossy(&found.stdout).contains("transaction mode"),
        "{}",
        stderr(&found)
    );
}

#[test]
fn a_later_local_index_without_model_files_refuses_before_writing_anything() {
    let s = Scratch::new(common::fake_ollama());
    s.write_config("");
    assert!(s.run(&["index"]).status.success());
    let before = std::fs::read(s.db().join("pack.manifest")).unwrap();
    std::fs::write(
        s.path().join("notes").join("n.md"),
        "# Pooling\n\nPgBouncer in session mode keeps prepared statements.",
    )
    .unwrap();
    s.write_local_config("local");
    let out = s.run(&["index"]);
    let err = stderr(&out);
    assert!(!out.status.success(), "{err}");
    assert!(
        err.contains(rhebok::contexts::embedding::local::MODEL_FILES_MISSING_NOTE),
        "{err}"
    );
    assert_eq!(std::fs::read(s.db().join("pack.manifest")).unwrap(), before);
}

#[test]
fn a_first_local_index_publishes_keyword_search_before_it_embeds() {
    let s = Scratch::new("http://127.0.0.1:1".to_string());
    s.write_local_config("local");
    s.place_placeholder_model_files();
    let out = s.run(&["index"]);
    let err = stderr(&out);
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("indexed: 1 added"),
        "{out:?}"
    );
    assert!(err.contains("keyword search is ready"), "{err}");
    assert!(
        err.contains("this run embeds with the local model \u{2014} index_backend = \"local\""),
        "{err}"
    );
    assert!(err.contains("does not match its pinned checksum"), "{err}");
    assert!(
        err.contains(
            "keyword search is live, with 1 chunk not yet embedded; run `rhebok index --backfill` to embed them"
        ),
        "{err}"
    );
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("run `rhebok index --backfill`"),
        "{out:?}"
    );
    assert!(!out.status.success(), "{err}");
    let recorded: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(s.ibackend()).unwrap()).unwrap();
    assert_eq!(recorded["chosen"], "local");
    let found = s.run(&["search", "PgBouncer", "transaction"]);
    assert!(
        String::from_utf8_lossy(&found.stdout).contains("Pooling"),
        "{found:?}"
    );
}

#[test]
fn a_local_incremental_run_embeds_what_an_earlier_run_left_without_vectors() {
    let s = Scratch::new(common::fake_ollama());
    s.write_local_config("ollama");
    let keyword_only = s.run(&["index", "--no-embed"]);
    assert!(keyword_only.status.success(), "{}", stderr(&keyword_only));
    assert_eq!(rows_with_vectors(&s), (0, 1));
    let out = s.run(&["index"]);
    let err = stderr(&out);
    assert!(out.status.success(), "{err}");
    assert!(err.contains("1 chunk not yet embedded"), "{err}");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("backfilled: 1 embedded, 0 still pending"),
        "{out:?}"
    );
    assert_eq!(rows_with_vectors(&s), (1, 1));
}

#[test]
fn an_ollama_run_leaves_a_keyword_only_index_as_it_always_has() {
    let s = Scratch::new(common::fake_ollama());
    s.write_config("");
    let keyword_only = s.run(&["index", "--no-embed"]);
    assert!(keyword_only.status.success(), "{}", stderr(&keyword_only));
    let out = s.run(&["index"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("backfilled"),
        "{out:?}"
    );
    assert_eq!(rows_with_vectors(&s), (0, 1));
}

#[test]
fn a_run_that_loses_the_index_lock_announces_and_records_nothing() {
    let s = Scratch::new("http://127.0.0.1:1".to_string());
    s.write_local_config("local");
    s.place_placeholder_model_files();
    std::fs::create_dir_all(s.db()).unwrap();
    let _held = rhebok::shared::infrastructure::index_lock::IndexLock::acquire(&s.db())
        .expect("a fresh scratch lock");
    let out = s.run(&["index"]);
    let err = stderr(&out);
    assert!(err.contains("already running"), "{err}");
    assert!(!err.contains(ANNOUNCEMENT), "{err}");
    assert!(!s.ibackend().exists(), "{err}");
}

#[test]
fn a_local_run_that_embeds_nothing_neither_announces_nor_records_a_backend() {
    let s = Scratch::new(common::fake_ollama());
    s.write_local_config("ollama");
    let first = s.run(&["index"]);
    assert!(first.status.success(), "{}", stderr(&first));
    assert!(s.ibackend().exists());
    std::fs::remove_file(s.ibackend()).unwrap();

    let again = s.run(&["index"]);
    let err = stderr(&again);
    assert!(again.status.success(), "{err}");
    assert!(!err.contains(ANNOUNCEMENT), "{err}");
    assert!(!s.ibackend().exists(), "{err}");
}

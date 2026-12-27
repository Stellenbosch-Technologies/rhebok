use rhebok::shared::infrastructure::store::{IndexReader, IndexWriter};
use std::path::{Path, PathBuf};

struct Sandbox {
    dir: tempfile::TempDir,
}

impl Sandbox {
    fn with_three_unembedded_notes() -> Sandbox {
        let dir = tempfile::tempdir().unwrap();
        let notes = dir.path().join("notes");
        std::fs::create_dir_all(&notes).unwrap();
        for (name, body) in [
            ("a.md", "# Alpha\n\nThe zebrafish pigment study."),
            ("b.md", "# Beta\n\nQuasar harmonics and marmalade."),
            ("c.md", "# Gamma\n\nPgBouncer transaction mode."),
        ] {
            std::fs::write(notes.join(name), body).unwrap();
        }
        let ollama = crate::common::fake_ollama();
        std::fs::write(
            dir.path().join("config.toml"),
            format!(
                "index_transcripts = false\nsources = [\"{}\"]\n[embed]\nollama_url = \"{ollama}\"\n",
                notes.display()
            ),
        )
        .unwrap();
        let sandbox = Sandbox { dir };
        sandbox.run(&["index", "--no-embed"]);
        sandbox
    }

    fn point_at(&self, ollama: &str) {
        let config = self.dir.path().join("config.toml");
        let text = std::fs::read_to_string(&config).unwrap();
        let replaced: String = text
            .lines()
            .map(|line| {
                if line.starts_with("ollama_url") {
                    format!("ollama_url = \"{ollama}\"\n")
                } else {
                    format!("{line}\n")
                }
            })
            .collect();
        std::fs::write(config, replaced).unwrap();
    }

    fn db(&self) -> PathBuf {
        self.dir.path().join("db")
    }

    fn command(&self, args: &[&str]) -> std::process::Output {
        std::process::Command::new(env!("CARGO_BIN_EXE_rhebok"))
            .args(args)
            .env("RHEBOK_DB", self.db())
            .env("RHEBOK_CONFIG", self.dir.path().join("config.toml"))
            .env("HOME", self.dir.path())
            .output()
            .unwrap()
    }

    fn run(&self, args: &[&str]) -> String {
        self.run_both(args).0
    }

    fn run_both(&self, args: &[&str]) -> (String, String) {
        let out = self.command(args);
        assert!(
            out.status.success(),
            "rhebok {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        )
    }

    fn manifest(&self) -> serde_json::Value {
        serde_json::from_str(&std::fs::read_to_string(self.db().join("pack.manifest")).unwrap())
            .unwrap()
    }

    fn pending(&self) -> i64 {
        IndexReader::open(&self.db(), 512)
            .unwrap()
            .count_chunks_without_vectors()
            .unwrap()
    }

    fn embed_one_chunk(&self) {
        let store = IndexWriter::open(&self.db(), 512).unwrap();
        let (id, _) = store
            .chunks_without_vectors(1)
            .unwrap()
            .into_iter()
            .next()
            .unwrap();
        let mut vector = vec![0.0_f32; 512];
        vector[0] = 1.0;
        store.set_chunk_embeddings(&[(id, vector)]).unwrap();
    }
}

fn hits(output: &str) -> bool {
    output.contains("zebrafish")
}

fn assert_search_answers_by_keyword(sandbox: &Sandbox) {
    let out = sandbox.run(&["search", "zebrafish", "--quality", "1"]);
    assert!(hits(&out), "BM25 must still answer: {out}");
}

#[test]
fn compact_repairs_an_index_that_was_published_without_embeddings() {
    let sandbox = Sandbox::with_three_unembedded_notes();
    assert_eq!(sandbox.pending(), 3);

    let (_, stderr) = sandbox.run_both(&["index", "--compact"]);
    assert!(!stderr.contains("have no vector yet"), "{stderr}");

    let manifest = sandbox.manifest();
    assert_eq!(manifest["rows"], 3, "{manifest}");
    assert_eq!(manifest["rows_with_vectors"], 0, "{manifest}");
    assert_eq!(sandbox.pending(), 3, "the backlog must survive");
    assert_search_answers_by_keyword(&sandbox);

    sandbox.run(&["index", "--backfill"]);
    assert_eq!(sandbox.pending(), 0);
    assert_eq!(sandbox.manifest()["rows_with_vectors"], 3);
}

#[test]
fn compact_keeps_the_vectors_of_a_partly_embedded_index_and_backfill_still_drains_the_rest() {
    let sandbox = Sandbox::with_three_unembedded_notes();
    sandbox.embed_one_chunk();
    assert_eq!(sandbox.pending(), 2);

    let (_, stderr) = sandbox.run_both(&["index", "--compact"]);
    assert!(
        stderr.contains(
            "rhebok: 2 of 3 chunks have no vector yet, so this pack answers by keywords only; run `rhebok index --backfill` to restore vector search"
        ),
        "{stderr}"
    );

    let manifest = sandbox.manifest();
    assert_eq!(manifest["rows"], 3, "{manifest}");
    assert_eq!(
        sandbox.pending(),
        2,
        "compaction must keep the stored vector and the backlog"
    );
    assert_search_answers_by_keyword(&sandbox);

    sandbox.run(&["index", "--backfill"]);
    assert_eq!(sandbox.pending(), 0);
    assert_eq!(sandbox.manifest()["rows_with_vectors"], 3);
    assert!(Path::new(&sandbox.db()).join("pack.vec").exists());
}

fn vector_for(text: &str) -> Vec<f32> {
    let mut vector = vec![0.0_f32; 512];
    let slot = if text.contains("walrus") {
        1
    } else if text.contains("zebrafish") {
        2
    } else {
        3
    };
    vector[slot] = 1.0;
    vector
}

#[test]
fn backfill_lets_an_index_run_while_it_embeds_and_never_stores_a_vector_for_changed_text() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    let sandbox = Sandbox::with_three_unembedded_notes();
    let first = Arc::new(AtomicBool::new(true));
    let seen = Arc::new(Mutex::new(Vec::<String>::new()));
    let (first_call, record) = (first.clone(), seen.clone());
    let (db, root) = (sandbox.db(), sandbox.dir.path().to_path_buf());
    let ollama = crate::common::fake_ollama_answering(move |inputs| {
        if first_call.swap(false, Ordering::SeqCst) {
            std::fs::write(
                root.join("notes").join("a.md"),
                "# Alpha\n\nThe walrus migration log.",
            )
            .unwrap();
            let reindex = std::process::Command::new(env!("CARGO_BIN_EXE_rhebok"))
                .args(["index", "--no-embed"])
                .env("RHEBOK_DB", &db)
                .env("RHEBOK_CONFIG", root.join("config.toml"))
                .env("HOME", &root)
                .output()
                .unwrap();
            record.lock().unwrap().push(format!(
                "reindex: {} {}",
                reindex.status.success(),
                String::from_utf8_lossy(&reindex.stderr).trim()
            ));
        }
        inputs.iter().map(|text| vector_for(text)).collect()
    });
    sandbox.point_at(&ollama);

    sandbox.run(&["index", "--backfill"]);

    let seen = seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert!(seen[0].starts_with("reindex: true"), "{seen:?}");
    assert_eq!(sandbox.pending(), 0);
    let rows = IndexReader::open(&sandbox.db(), 512)
        .unwrap()
        .all_rows_for_pack()
        .unwrap();
    let (_, alpha) = rows
        .iter()
        .find(|(record, _)| record.text.contains("walrus"))
        .expect("the edited note is indexed");
    assert!(
        alpha[1] > 0.99,
        "a vector for the old text was stored: {alpha:?}"
    );
}

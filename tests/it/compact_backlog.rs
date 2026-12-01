use rhebok::store::Store;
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
        Store::open_existing(&self.db(), 512)
            .unwrap()
            .count_chunks_without_vectors()
            .unwrap()
    }

    fn embed_one_chunk(&self) {
        let store = Store::open(&self.db(), 512).unwrap();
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

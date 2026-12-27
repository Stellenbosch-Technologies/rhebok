use rhebok::contexts::embedding::local_model::model::{LocalModel, OrtGemma, NATIVE_DIMS};
use rhebok::contexts::embedding::ollama::PrefixScheme;
use std::path::PathBuf;

#[derive(serde::Deserialize)]
struct Reference {
    ollama_version: String,
    model: String,
    texts: Vec<String>,
    kinds: Vec<String>,
    vectors: Vec<Vec<f32>>,
}

fn reference() -> Reference {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/gemma2-ollama-reference.json");
    serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap()
}

fn prefixed(kind: &str, text: &str) -> String {
    match kind {
        "query" => PrefixScheme::Gemma.query(text),
        "document" => PrefixScheme::Gemma.doc(text),
        other => panic!("unknown kind {other}"),
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    dot / (norm(a) * norm(b))
}

#[test]
fn the_reference_fixture_holds_raw_native_vectors_for_a_query_and_documents() {
    let fixture = reference();
    assert_eq!(
        fixture.model,
        rhebok::contexts::embedding::choice::GEMMA.model
    );
    assert!(!fixture.ollama_version.is_empty());
    assert_eq!(fixture.texts.len(), fixture.vectors.len());
    assert_eq!(fixture.texts.len(), fixture.kinds.len());
    assert!(fixture.kinds.iter().any(|k| k == "query"));
    assert!(fixture.kinds.iter().any(|k| k == "document"));
    for vector in &fixture.vectors {
        assert_eq!(vector.len(), NATIVE_DIMS);
    }
}

#[test]
#[ignore = "needs ONNX Runtime and the 1 GB model; RHEBOK_LOCAL_MODEL_DIR"]
fn the_local_model_agrees_with_ollama() {
    let dir = PathBuf::from(
        std::env::var_os("RHEBOK_LOCAL_MODEL_DIR").expect("set RHEBOK_LOCAL_MODEL_DIR"),
    );
    let fixture = reference();
    let mut model = OrtGemma::open(&dir, None).unwrap();
    let mut lowest = f32::MAX;
    for ((text, kind), expected) in fixture
        .texts
        .iter()
        .zip(&fixture.kinds)
        .zip(&fixture.vectors)
    {
        let vector = model.embed_one(&prefixed(kind, text)).unwrap();
        assert_eq!(vector.len(), NATIVE_DIMS);
        let agreement = cosine(&vector, expected);
        println!("{kind}: cosine {agreement:.6}");
        lowest = lowest.min(agreement);
    }
    println!(
        "minimum cosine against Ollama {}: {lowest:.6}",
        fixture.ollama_version
    );
    assert!(lowest >= 0.9999, "minimum cosine {lowest}");
}

const WITHOUT_RUNTIME: &str = "RHEBOK_TEST_WITHOUT_RUNTIME";

#[test]
fn opening_without_model_files_names_the_install_command() {
    if std::env::var_os(WITHOUT_RUNTIME).is_none() {
        let child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "local_model::opening_without_model_files_names_the_install_command",
                "--nocapture",
            ])
            .env(WITHOUT_RUNTIME, "1")
            .env("ORT_DYLIB_PATH", "/nonexistent/libonnxruntime.dylib")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&child.stdout);
        assert!(
            child.status.success() && stdout.contains("1 passed"),
            "{stdout}\n{}",
            String::from_utf8_lossy(&child.stderr)
        );
        return;
    }
    let empty = tempfile::tempdir().unwrap();
    let err = OrtGemma::open(empty.path(), None)
        .err()
        .expect("an empty folder must not open");
    assert!(
        format!("{err:#}").contains("rhebok install --embed-backend local"),
        "{err:#}"
    );
}

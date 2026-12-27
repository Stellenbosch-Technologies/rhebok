use rhebok::contexts::corpus::loaders::pdf::PdfLoader;
use rhebok::shared::domain::config::{OcrEngineChoice, OcrMode, PdfConfig};
use rhebok::shared::domain::pdf_error::PdfError;

static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Text-layer extraction only.
///
/// Every test below that asserts pre-OCR behaviour passes this explicitly. The
/// alternative — relying on the default — would make the result depend on
/// whether an OCR engine happens to be available on the machine
/// running the suite, which is precisely the kind of invisible dependency this
/// project keeps getting bitten by.
fn no_ocr() -> PdfConfig {
    PdfConfig {
        ocr: OcrMode::Off,
        ..PdfConfig::default()
    }
}

fn load(name: &str, cfg: &PdfConfig) -> anyhow::Result<rhebok::shared::domain::model::Document> {
    PdfLoader::load_file_with(
        std::path::Path::new(&format!("tests/fixtures/corpus/{name}")),
        cfg,
    )
}

/// The OCR tests below bypass `main`, so they must resolve the native library
/// paths themselves — `resolve_ocr_libraries`'s doc comment says exactly this
/// of any consumer that does not go through the binary. Before the env write
/// moved to `main`, `extract_with_ocr` did it lazily on this path.
fn ocr_ready() -> PdfConfig {
    ocr_ready_with(OcrEngineChoice::Auto)
}

fn ocr_ready_with(ocr_engine: OcrEngineChoice) -> PdfConfig {
    let cfg = PdfConfig {
        ocr_engine,
        ..PdfConfig::default()
    };
    rhebok::contexts::corpus::loaders::pdf::resolve_ocr_libraries();
    rhebok::contexts::embedding::onnx::resolve_runtime_path(&with_pdf(cfg.clone()));
    cfg
}

fn with_pdf(pdf: PdfConfig) -> rhebok::shared::domain::config::Config {
    rhebok::shared::domain::config::Config {
        pdf,
        ..rhebok::shared::domain::config::Config::default()
    }
}

fn engines_on_this_machine() -> Vec<OcrEngineChoice> {
    if cfg!(target_os = "macos") {
        vec![OcrEngineChoice::Vision, OcrEngineChoice::Oar]
    } else {
        vec![OcrEngineChoice::Oar]
    }
}

#[test]
fn extracts_text_pdf_to_markdown_with_page_offsets() {
    let doc = load("paper.pdf", &no_ocr()).unwrap();
    assert!(!doc.text.trim().is_empty());
    let pages = doc.meta["pages"].as_array().expect("page offsets recorded");
    assert!(!pages.is_empty());
    assert!(pages[0]["page"].as_i64().is_some());
    assert!(pages[0]["offset"].as_i64().is_some());
}

#[test]
fn page_offsets_point_at_the_start_of_each_page_in_a_multi_page_document() {
    // The single-page fixture cannot exercise this, and a wrong offset here
    // silently mis-attributes citations ("p. 4" pointing at page 3's text).
    let doc = load("two-page.pdf", &no_ocr()).unwrap();
    let pages = doc.meta["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 2, "fixture must span two pages");

    // Pages are stored 1-indexed for display, converted from pdf_oxide's 0-indexed page index.
    assert_eq!(pages[0]["page"].as_i64(), Some(1));
    assert_eq!(pages[1]["page"].as_i64(), Some(2));

    let off1 = pages[0]["offset"].as_u64().unwrap() as usize;
    let off2 = pages[1]["offset"].as_u64().unwrap() as usize;
    assert!(off2 > off1, "page 2 must start after page 1");
    assert!(doc.text[off1..].contains("PAGE ONE MARKER"));
    assert!(
        doc.text[off2..].starts_with("```\nPAGE TWO MARKER")
            || doc.text[off2..].contains("PAGE TWO MARKER")
    );
    assert!(
        !doc.text[off2..].contains("PAGE ONE MARKER"),
        "page 2's offset must not point back into page 1"
    );
}

#[test]
fn mixed_pdf_keeps_good_pages_with_true_original_page_numbers() {
    // Three pages: 1 and 3 have a real text layer, page 2 was rasterized to
    // strip its text (pdf_oxide classifies it as scanned).
    let doc = load("mixed.pdf", &no_ocr()).unwrap();

    // Not rejected outright: partial signal beats total rejection.
    let pages = doc.meta["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 2, "only the two good pages should be indexed");

    // True original page numbers, not renumbered to close the gap left by
    // dropping page 2: a citation to "p. 3" must still mean page 3.
    assert_eq!(pages[0]["page"].as_i64(), Some(1));
    assert_eq!(pages[1]["page"].as_i64(), Some(3));

    let off1 = pages[0]["offset"].as_u64().unwrap() as usize;
    let off3 = pages[1]["offset"].as_u64().unwrap() as usize;
    assert!(doc.text[off1..].contains("MIXED PAGE ONE MARKER"));
    assert!(doc.text[off3..].contains("MIXED PAGE THREE MARKER"));
    assert!(
        !doc.text.contains("MIXED PAGE TWO MARKER"),
        "the scanned middle page must not be indexed"
    );
}

#[test]
fn scanned_pdf_is_rejected_loudly_when_ocr_is_off() {
    let err = load("scanned.pdf", &no_ocr()).unwrap_err();
    assert!(matches!(
        err.downcast_ref::<PdfError>(),
        Some(PdfError::Scanned { .. })
    ));
}

#[test]
fn text_pages_are_never_marked_as_recognized() {
    // The `ocr` flag is what tells a reader whether to trust a chunk. A text
    // page wrongly flagged would be as misleading as an unflagged scan.
    let doc = load("two-page.pdf", &no_ocr()).unwrap();
    for page in doc.meta["pages"].as_array().unwrap() {
        assert_eq!(page["ocr"], false);
    }
}

// --- Recognition. Requires ONNX Runtime for oar-ocr; never runs in CI. ---
//
// Run deliberately:
//   cargo test --test loaders_pdf -- --ignored

#[test]
#[ignore = "needs ONNX Runtime installed, and the OCR model download"]
fn every_engine_recovers_text_from_a_scanned_page() {
    for engine in engines_on_this_machine() {
        let doc = load("scanned-plain.pdf", &ocr_ready_with(engine)).unwrap();
        let text = doc.text.to_lowercase();
        for phrase in [
            "retrieval augmented generation",
            "dense vectors",
            "text layer",
        ] {
            assert!(
                text.contains(phrase),
                "{engine:?} missed {phrase:?}: {text:?}"
            );
        }
        let pages = doc.meta["pages"].as_array().unwrap();
        assert_eq!(pages.len(), 1, "{engine:?}");
        assert_eq!(pages[0]["ocr"], true, "{engine:?}");
    }
}

#[test]
#[ignore = "needs ONNX Runtime installed, and the OCR model download"]
fn oar_recovers_text_from_lines_set_without_leading() {
    let doc = load("scanned.pdf", &ocr_ready_with(OcrEngineChoice::Oar)).unwrap();

    // The fixture's page carries this sentence. Recognizing it end to end is
    // the entire point of the feature.
    assert!(
        doc.text
            .to_lowercase()
            .contains("retrieval augmented generation"),
        "OCR should have recovered the page text, got: {:?}",
        doc.text
    );
    let pages = doc.meta["pages"].as_array().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0]["page"].as_i64(), Some(1));
    assert_eq!(pages[0]["ocr"], true, "the page must be marked recognized");
}

#[test]
#[ignore = "needs ONNX Runtime installed, and the OCR model download"]
fn ocr_fills_the_gap_in_a_mixed_pdf_without_renumbering() {
    let doc = load("mixed.pdf", &ocr_ready()).unwrap();
    let pages = doc.meta["pages"].as_array().unwrap();

    assert_eq!(pages.len(), 3, "the scanned middle page should now be read");
    assert_eq!(pages[0]["page"].as_i64(), Some(1));
    assert_eq!(pages[1]["page"].as_i64(), Some(2));
    assert_eq!(pages[2]["page"].as_i64(), Some(3));

    // Only the middle page was recognized; the others keep their text layer.
    assert_eq!(pages[0]["ocr"], false);
    assert_eq!(pages[1]["ocr"], true);
    assert_eq!(pages[2]["ocr"], false);

    assert!(doc.text.contains("MIXED PAGE TWO MARKER"));

    // Offsets must still be ascending once a page is inserted into the gap.
    let offsets: Vec<u64> = pages
        .iter()
        .map(|p| p["offset"].as_u64().unwrap())
        .collect();
    assert!(
        offsets.windows(2).all(|w| w[1] > w[0]),
        "offsets: {offsets:?}"
    );
}

#[test]
#[ignore = "needs ONNX Runtime installed, and the OCR model download"]
fn ocr_recognizes_every_page_of_a_multi_page_scan_in_order() {
    for engine in engines_on_this_machine() {
        let (done, finished) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = done.send(load("scanned-six-pages.pdf", &ocr_ready_with(engine)));
        });

        let doc = finished
            .recv_timeout(std::time::Duration::from_secs(180))
            .unwrap_or_else(|_| panic!("{engine:?} never finished a six-page scan"))
            .unwrap();
        let pages = doc.meta["pages"].as_array().unwrap();
        let numbers: Vec<i64> = pages.iter().map(|p| p["page"].as_i64().unwrap()).collect();
        assert_eq!(numbers, [1, 2, 3, 4, 5, 6], "{engine:?}");
        assert!(
            pages.iter().all(|p| p["ocr"] == true),
            "{engine:?}: {pages:?}"
        );
    }
}

#[test]
#[ignore = "needs ONNX Runtime installed, and the OCR model download"]
fn ocr_enabled_mode_does_not_perturb_a_text_pdf() {
    // NOT an OCR-success test: a text PDF short-circuits recognition either
    // way, so this passes whether or not ONNX Runtime resolves.
    //
    // Enabling OCR must not perturb documents that never needed it. If this
    // ever fails, recognition has started running where it should not.
    let off = load("paper.pdf", &no_ocr()).unwrap();
    let on = load("paper.pdf", &ocr_ready()).unwrap();
    assert_eq!(off.text, on.text);
}

/// The env write moved out of the loader and into `main`, because
/// `std::env::set_var` races any concurrent `getenv` and the MCP server
/// already runs indexing and search on different threads of one runtime.
#[test]
fn resolve_ocr_libraries_sets_only_what_is_unset() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("libonnxruntime.dylib");
    std::fs::write(&fake, b"x").unwrap();

    let prior_ort = std::env::var_os("ORT_DYLIB_PATH");
    let prior_home = std::env::var_os("OAR_HOME");

    // Unset: the explicit config path must win and be written.
    std::env::remove_var("ORT_DYLIB_PATH");
    std::env::remove_var("OAR_HOME");
    let cfg = with_pdf(rhebok::shared::domain::config::PdfConfig {
        ocr_engine: OcrEngineChoice::Oar,
        ort_dylib_path: Some(fake.clone()),
        ..rhebok::shared::domain::config::PdfConfig::default()
    });
    rhebok::contexts::corpus::loaders::pdf::resolve_ocr_libraries();
    rhebok::contexts::embedding::onnx::resolve_runtime_path(&cfg);
    let wrote = std::env::var_os("ORT_DYLIB_PATH");
    let models = std::env::var_os("OAR_HOME");

    // Already set: an existing value must never be overwritten.
    std::env::set_var("ORT_DYLIB_PATH", "/set/by/the/user.dylib");
    std::env::set_var("OAR_HOME", "/set/by/the/user/models");
    rhebok::contexts::corpus::loaders::pdf::resolve_ocr_libraries();
    rhebok::contexts::embedding::onnx::resolve_runtime_path(&cfg);
    let kept = std::env::var_os("ORT_DYLIB_PATH");
    let kept_models = std::env::var_os("OAR_HOME");

    for (key, prior) in [("ORT_DYLIB_PATH", prior_ort), ("OAR_HOME", prior_home)] {
        match prior {
            Some(v) => std::env::set_var(key, v),
            None => std::env::remove_var(key),
        }
    }

    assert_eq!(
        wrote.as_deref(),
        Some(fake.as_os_str()),
        "an unset variable is resolved"
    );
    assert_eq!(
        models.as_deref(),
        Some(rhebok::contexts::corpus::loaders::pdf::ocr_model_cache().as_os_str()),
        "the model cache defaults to rhebok's own data folder"
    );
    assert_eq!(
        kept.as_deref(),
        Some(std::ffi::OsStr::new("/set/by/the/user.dylib")),
        "a variable the user set must never be overwritten"
    );
    assert_eq!(
        kept_models.as_deref(),
        Some(std::ffi::OsStr::new("/set/by/the/user/models"))
    );
}

#[test]
fn resolve_runtime_path_sets_the_variable_only_when_a_runtime_is_wanted() {
    let _env = ENV.lock().unwrap_or_else(|e| e.into_inner());
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("libonnxruntime.dylib");
    std::fs::write(&fake, b"x").unwrap();
    let prior = std::env::var_os("ORT_DYLIB_PATH");
    let config = |backend| rhebok::shared::domain::config::Config {
        pdf: rhebok::shared::domain::config::PdfConfig {
            ocr_engine: OcrEngineChoice::Vision,
            ort_dylib_path: Some(fake.clone()),
            ..rhebok::shared::domain::config::PdfConfig::default()
        },
        embed: rhebok::shared::domain::config::EmbedConfig {
            backend,
            ..rhebok::shared::domain::config::Config::default().embed
        },
        ..rhebok::shared::domain::config::Config::default()
    };

    std::env::remove_var("ORT_DYLIB_PATH");
    rhebok::contexts::embedding::onnx::resolve_runtime_path(&config(
        rhebok::shared::domain::config::EmbedBackend::Ollama,
    ));
    let unwanted = std::env::var_os("ORT_DYLIB_PATH");
    rhebok::contexts::embedding::onnx::resolve_runtime_path(&config(
        rhebok::shared::domain::config::EmbedBackend::Local,
    ));
    let wanted = std::env::var_os("ORT_DYLIB_PATH");

    match prior {
        Some(v) => std::env::set_var("ORT_DYLIB_PATH", v),
        None => std::env::remove_var("ORT_DYLIB_PATH"),
    }

    assert_eq!(unwanted, None, "Vision OCR with Ollama needs no runtime");
    assert_eq!(wanted.as_deref(), Some(fake.as_os_str()));
}

/// Phase 1 loads with OCR off and has to know which PDFs still owe work. The
/// dropped pages were previously printed to stderr and discarded, so the
/// caller could not tell a clean text PDF from a mixed one.
#[test]
fn load_file_reporting_names_the_pages_that_still_need_ocr() {
    // `mixed.pdf` has a text layer on some pages and a scan on another.
    let mixed = rhebok::contexts::corpus::loaders::pdf::PdfLoader::load_file_reporting(
        std::path::Path::new("tests/fixtures/corpus/mixed.pdf"),
        &no_ocr(),
    )
    .expect("the good pages still load");
    assert!(
        !mixed.pending_ocr.is_empty(),
        "a mixed PDF read without OCR still owes its scanned pages"
    );
    assert!(
        !mixed.doc.text.trim().is_empty(),
        "its good pages are still indexed"
    );

    // A clean text PDF owes nothing.
    let clean = rhebok::contexts::corpus::loaders::pdf::PdfLoader::load_file_reporting(
        std::path::Path::new("tests/fixtures/corpus/paper.pdf"),
        &no_ocr(),
    )
    .expect("a text PDF loads");
    assert!(
        clean.pending_ocr.is_empty(),
        "a clean text PDF must not be queued for OCR, got {:?}",
        clean.pending_ocr
    );
}

#[test]
fn a_pdf_records_where_its_link_annotations_and_printed_addresses_point() {
    use pdf_oxide::geometry::Rect;
    use pdf_oxide::writer::PdfWriter;

    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("plan.md"), "# Plan\n").unwrap();
    let pdf = dir.path().join("report.pdf");
    let mut writer = PdfWriter::new();
    {
        let mut page = writer.add_page(612.0, 792.0);
        page.add_text(
            "Quarterly findings. Details at https://example.com/appendix/.",
            72.0,
            720.0,
            "Helvetica",
            12.0,
        );
        page.link(
            Rect::new(72.0, 700.0, 100.0, 12.0),
            "https://example.com/spec#part",
        );
        page.link(Rect::new(72.0, 680.0, 100.0, 12.0), "plan.md");
        page.finish();
    }
    std::fs::write(&pdf, writer.finish().unwrap()).unwrap();

    let doc = PdfLoader::load_file_with(&pdf, &no_ocr()).unwrap();

    let plan = format!(
        "file://{}",
        dir.path().join("plan.md").canonicalize().unwrap().display()
    );
    for expected in [
        "https://example.com/spec".to_string(),
        "https://example.com/appendix".to_string(),
        plan,
    ] {
        assert!(
            doc.link_uris.contains(&expected),
            "{expected} missing from {:?}",
            doc.link_uris
        );
    }
}

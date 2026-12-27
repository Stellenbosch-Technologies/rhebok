use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// When a scanned page may be recognized rather than skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrMode {
    /// Recognize only pages the detector already flags as unreadable. This is
    /// the default: clean pages are never re-recognized, so a text PDF costs
    /// nothing — measured at 10ms with the renderer never loaded.
    #[default]
    Auto,
    /// Never recognize. Restores the pre-OCR behaviour exactly.
    Off,
    /// Recognize every page, including pages that already have good text.
    /// Slow and rarely what you want; kept for diagnosing a bad text layer.
    Force,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OcrEngineChoice {
    #[default]
    Auto,
    Vision,
    Oar,
    Command,
    Http,
}

/// Whether a missing OCR model may be fetched over the network.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ModelDownloads {
    /// Fetch the pinned model set on first use. Today's behaviour, and the
    /// default, because the alternative makes a fresh install fail on its
    /// first scanned PDF.
    #[default]
    IfMissing,
    /// Never touch the network. A missing model becomes a loud failure and
    /// OCR degrades to text-layer extraction, which is what a machine with no
    /// model cache should do on a tool that promises to stay local.
    Offline,
}

/// Scanned-PDF recognition.
///
/// oar-ocr needs ONNX Runtime, which is NOT bundled and, on macOS, is not
/// discoverable by default — `/opt/homebrew/lib` is not on the dyld search
/// path, so its path must be resolved before the first call.
/// `ort_dylib_path` is the explicit escape hatch when probing the usual
/// prefixes fails.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfConfig {
    #[serde(default)]
    pub ocr: OcrMode,
    #[serde(default)]
    pub ocr_engine: OcrEngineChoice,
    /// Recognition spans below this confidence are dropped.
    ///
    /// The crate defaults to 0.0, which keeps everything. That is the wrong
    /// default for a knowledge base: the character soup a scanner produces on
    /// noise would be embedded and would then compete with real text for the
    /// hook's attention. A floor costs a little recall on faint scans and buys
    /// chunks that are worth retrieving.
    #[serde(default = "default_ocr_min_confidence")]
    pub ocr_min_confidence: f32,
    /// Rasterization resolution for pages routed to OCR. 150 is the crate
    /// default.
    #[serde(default = "default_pdf_dpi")]
    pub dpi: f32,
    /// Directory holding a pre-downloaded model set, for offline installs.
    #[serde(default)]
    pub model_dir: Option<PathBuf>,
    /// Whether a missing model may be downloaded. See `ModelDownloads`.
    #[serde(default)]
    pub model_downloads: ModelDownloads,
    #[serde(default)]
    pub ort_dylib_path: Option<PathBuf>,
    #[serde(default)]
    pub ocr_command: Option<Vec<String>>,
    #[serde(default)]
    pub ocr_url: Option<String>,
    #[serde(default = "default_ocr_timeout_secs")]
    pub ocr_timeout_secs: u64,
}

fn default_ocr_min_confidence() -> f32 {
    0.5
}

fn default_ocr_timeout_secs() -> u64 {
    120
}

fn default_pdf_dpi() -> f32 {
    150.0
}

impl Default for PdfConfig {
    fn default() -> Self {
        PdfConfig {
            ocr: OcrMode::default(),
            ocr_engine: OcrEngineChoice::default(),
            ocr_min_confidence: default_ocr_min_confidence(),
            dpi: default_pdf_dpi(),
            model_dir: None,
            model_downloads: ModelDownloads::default(),
            ort_dylib_path: None,
            ocr_command: None,
            ocr_url: None,
            ocr_timeout_secs: default_ocr_timeout_secs(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared::domain::config::Config;

    #[test]
    fn pdf_defaults_are_ocr_auto_with_a_confidence_floor() {
        // OCR is on by default, so a config that never mentions `[pdf]` still
        // reads scanned documents. The floor matters as much as the mode: the
        // crate's own default of 0.0 would index recognition noise.
        let empty: Config = toml::from_str("").unwrap();
        for c in [Config::default(), empty] {
            assert_eq!(c.pdf.ocr, OcrMode::Auto);
            assert_eq!(c.pdf.ocr_engine, OcrEngineChoice::Auto);
            assert_eq!(c.pdf.ocr_min_confidence, 0.5);
            assert_eq!(c.pdf.model_dir, None);
            assert_eq!(c.pdf.ort_dylib_path, None);
        }
    }

    #[test]
    fn a_partial_pdf_table_keeps_the_defaults_of_its_siblings() {
        // The hazard `[weights]` already has: naming one key must not silently
        // zero the rest. Someone turning OCR off should not also lose the
        // confidence floor that protects them when they turn it back on.
        let c: Config = toml::from_str(
            r#"
            [pdf]
            ocr = "off"
            "#,
        )
        .unwrap();
        assert_eq!(c.pdf.ocr, OcrMode::Off);
        assert_eq!(
            c.pdf.ocr_min_confidence, 0.5,
            "an unmentioned sibling must keep its default, not reset to zero"
        );
    }

    #[test]
    fn each_ocr_engine_name_reads_from_config() {
        for (name, engine) in [
            ("auto", OcrEngineChoice::Auto),
            ("vision", OcrEngineChoice::Vision),
            ("oar", OcrEngineChoice::Oar),
            ("command", OcrEngineChoice::Command),
            ("http", OcrEngineChoice::Http),
        ] {
            let c: Config = toml::from_str(&format!("[pdf]\nocr_engine = \"{name}\"\n")).unwrap();
            assert_eq!(c.pdf.ocr_engine, engine, "{name}");
            assert_eq!(c.pdf.ocr, OcrMode::Auto, "{name}");
        }
        assert!(toml::from_str::<Config>("[pdf]\nocr_engine = \"tesseract\"\n").is_err());
    }

    #[test]
    fn an_ocr_command_and_endpoint_read_from_config() {
        let c: Config = toml::from_str(
            r#"
            [pdf]
            ocr_engine = "command"
            ocr_command = ["tesseract", "{image}", "-"]
            ocr_url = "http://ocr.local:8080/read"
            ocr_timeout_secs = 30
            "#,
        )
        .unwrap();
        assert_eq!(
            c.pdf.ocr_command,
            Some(vec!["tesseract".into(), "{image}".into(), "-".into()])
        );
        assert_eq!(c.pdf.ocr_url.as_deref(), Some("http://ocr.local:8080/read"));
        assert_eq!(c.pdf.ocr_timeout_secs, 30);
        assert_eq!(PdfConfig::default().ocr_timeout_secs, 120);
    }

    #[test]
    fn pdf_library_paths_round_trip_from_config() {
        let c: Config = toml::from_str(
            r#"
            [pdf]
            ocr = "force"
            ocr_min_confidence = 0.8
            ort_dylib_path = "/somewhere/libonnxruntime.dylib"
            "#,
        )
        .unwrap();
        assert_eq!(c.pdf.ocr, OcrMode::Force);
        assert_eq!(c.pdf.ocr_min_confidence, 0.8);
        assert_eq!(
            c.pdf.ort_dylib_path.as_deref(),
            Some(std::path::Path::new("/somewhere/libonnxruntime.dylib"))
        );
    }
}

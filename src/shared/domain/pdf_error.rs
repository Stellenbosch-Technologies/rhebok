#[derive(Debug, thiserror::Error)]
pub enum PdfError {
    #[error(
        "`{path}` appears to be a scanned PDF with no reliable text layer; skipping ({})",
        scanned_reason(*.ocr_attempted)
    )]
    Scanned {
        path: String,
        /// Whether recognition was actually run against this file before it
        /// was given up on.
        ///
        /// The caller cannot infer it from `[pdf] ocr` alone: `OCR_DISABLED`
        /// is a PROCESS-WIDE latch, so the second scanned PDF of a run on a
        /// machine with no ONNX Runtime is never attempted at all even though
        /// the user asked for recognition. `consider_into` stamps an attempted
        /// failure (the anti-retry rule) and must NOT stamp this one — a
        /// stamp here makes a document that was never even looked at
        /// permanently invisible. See the `Err` arm of `consider_into`.
        ocr_attempted: bool,
    },
    #[error("`{path}` yielded no extractable text")]
    Empty { path: String },
}

fn scanned_reason(ocr_attempted: bool) -> &'static str {
    if ocr_attempted {
        "OCR ran and recovered no text"
    } else {
        "OCR has not run on it: it is off, waiting for the OCR pass, or was unavailable earlier in this run"
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IndexPhase {
    #[default]
    Index,
    OcrRecognize,
    OcrIndex,
}

impl IndexPhase {
    pub fn as_str(self) -> &'static str {
        match self {
            IndexPhase::Index => "index",
            IndexPhase::OcrRecognize => "ocr_recognize",
            IndexPhase::OcrIndex => "ocr_index",
        }
    }
}

/// Whether THIS PASS may recognize scanned pages.
///
/// Orthogonal to `[pdf] ocr`, which says whether the USER wants recognition at
/// all. This says whether the pass currently running is the one that does it.
/// Phase 1 publishes without waiting for OCR, so it always skips; phase 2 is
/// the pass that pays for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OcrPass {
    /// Load PDFs from the text layer only, whatever `[pdf] ocr` says, and
    /// record what was left unread in `Discovered::ocr_pending`.
    Skip,
    /// Recognize as `[pdf] ocr` directs.
    Run,
}

/// Which corpus `reindex` builds the shadow from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RebuildMode {
    /// Seed the shadow from the live index, discover what changed on disk,
    /// and write only that. What a plain `rhebok index` does.
    Incremental,
    /// Discard the existing index: skip the seed copy, so every document is
    /// re-read from disk and re-embedded. What `--reindex` means.
    FromScratch,
    /// Rebuild the shadow from the LIVE STORE's own rows — never the corpus,
    /// never the embedder — reusing every stored embedding verbatim. What
    /// `--compact` means: lbug cannot reclaim space on its own (`CHECKPOINT`
    /// frees 0 bytes, `VACUUM` does not exist), so this is the only way to
    /// reclaim it, and it must not cost a single embedding round trip.
    Compact,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[must_use]
pub struct IndexRun {
    pub(crate) mode: RebuildMode,
    pub(crate) embed: bool,
    pub(crate) pass: OcrPass,
    pub(crate) ocr_queue: usize,
}

impl IndexRun {
    pub fn incremental() -> Self {
        Self::of(RebuildMode::Incremental)
    }

    pub fn from_scratch() -> Self {
        Self::of(RebuildMode::FromScratch)
    }

    pub fn compacting() -> Self {
        Self::of(RebuildMode::Compact)
    }

    fn of(mode: RebuildMode) -> Self {
        Self {
            mode,
            embed: true,
            pass: OcrPass::Skip,
            ocr_queue: 0,
        }
    }

    pub fn embedding(mut self, embed: bool) -> Self {
        self.embed = embed;
        self
    }

    pub(crate) fn recognizing(mut self, queued: usize) -> Self {
        self.pass = OcrPass::Run;
        self.ocr_queue = queued;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_progress_file_written_before_phases_reads_as_an_ordinary_index() {
        let raw = r#"{"pct":1.0,"docs_done":1,"docs_total":9,"chunks":0,"bytes_done":0,"bytes_total":0,"elapsed_s":0,"eta_s":0,"pid":1}"#;
        let p: crate::contexts::corpus::index_runs::RunningProgress =
            serde_json::from_str(raw).unwrap();
        assert_eq!(p.phase, IndexPhase::Index);
    }
}

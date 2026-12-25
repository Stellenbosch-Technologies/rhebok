use crate::contexts::corpus::domain::index_run::IndexPhase;
use crate::contexts::corpus::index_runs;
use crate::shared::domain::model::Document;

struct ProgressLine {
    phase: IndexPhase,
    pct: f64,
    docs_done: usize,
    docs_total: usize,
    chunks: usize,
    bytes_done: u64,
    bytes_total: u64,
    elapsed_s: f64,
    eta_s: f64,
}

impl ProgressLine {
    fn json(&self) -> String {
        format!(
            r#"{{"phase":"{}","pct":{:.1},"docs_done":{},"docs_total":{},"chunks":{},"bytes_done":{},"bytes_total":{},"elapsed_s":{:.0},"eta_s":{:.0},"pid":{}}}"#,
            self.phase.as_str(),
            self.pct,
            self.docs_done,
            self.docs_total,
            self.chunks,
            self.bytes_done,
            self.bytes_total,
            self.elapsed_s,
            self.eta_s,
            std::process::id()
        )
    }
}

pub struct RecognitionProgress {
    path: std::path::PathBuf,
    total: usize,
    done: std::sync::atomic::AtomicUsize,
    started: std::time::Instant,
    writing: std::sync::Mutex<()>,
}

impl RecognitionProgress {
    pub fn start(path: std::path::PathBuf, total: usize) -> RecognitionProgress {
        let progress = RecognitionProgress {
            path,
            total,
            done: std::sync::atomic::AtomicUsize::new(0),
            started: std::time::Instant::now(),
            writing: std::sync::Mutex::new(()),
        };
        progress.publish(0);
        progress
    }

    pub fn recognized_one(&self) {
        let done = self
            .done
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            .saturating_add(1)
            .min(self.total);
        self.publish(done);
    }

    fn publish(&self, done: usize) {
        let elapsed_s = self.started.elapsed().as_secs_f64();
        let eta_s = if done > 0 && done < self.total {
            (self.total - done) as f64 * elapsed_s / done as f64
        } else {
            0.0
        };
        let pct = if self.total == 0 {
            100.0
        } else {
            done as f64 / self.total as f64 * 100.0
        };
        let json = ProgressLine {
            phase: IndexPhase::OcrRecognize,
            pct,
            docs_done: done,
            docs_total: self.total,
            chunks: 0,
            bytes_done: 0,
            bytes_total: 0,
            elapsed_s,
            eta_s,
        }
        .json();
        let _held = self.writing.lock();
        let staged = self.path.with_extension("progress.staged");
        if std::fs::write(&staged, json).is_ok() {
            let _ = std::fs::rename(&staged, &self.path);
        }
    }
}

pub(crate) fn clear_own_progress(path: &std::path::Path) {
    let own = std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str::<index_runs::RunningProgress>(&raw).ok())
        .is_some_and(|p| p.pid == std::process::id());
    if own {
        let _ = std::fs::remove_file(path);
    }
}

/// Live ingestion progress.
///
/// Counting DOCUMENTS is close to useless here: a transcript can be three
/// orders of magnitude larger than a note, so "40/330" tells you nothing about
/// how much work is left. This tracks BYTES of text, which is what actually
/// determines how many embedding round-trips remain.
///
/// Emits on a timer rather than every N documents, for the same reason — one
/// huge document can otherwise go minutes without a line.
pub(crate) struct Progress {
    total_bytes: u64,
    done_bytes: u64,
    total_docs: usize,
    done_docs: usize,
    chunks: usize,
    started: std::time::Instant,
    last: std::time::Instant,
    published: std::time::Instant,
    /// Documents covered by the most recent emitted line, so the closing line
    /// does not repeat one the timer already printed.
    emitted_at: usize,
    tty: bool,
    /// Where to publish machine-readable progress, so `rhebok status` can report
    /// a run it did not start. The `SessionStart` indexer is detached and its
    /// stderr goes to a log file — without this there is no way to ask how far
    /// a background index has got.
    state_path: Option<std::path::PathBuf>,
    quiet: bool,
    pub(crate) phase: IndexPhase,
    extraction: Option<ExtractionProgress>,
}

struct ExtractionProgress {
    done: usize,
    total: usize,
    started: std::time::Instant,
}

impl ExtractionProgress {
    fn pct(&self) -> f64 {
        if self.total == 0 {
            100.0
        } else {
            self.done as f64 / self.total as f64 * 100.0
        }
    }

    fn eta_s(&self) -> f64 {
        if self.done > 0 && self.done < self.total {
            (self.total - self.done) as f64 * self.started.elapsed().as_secs_f64()
                / self.done as f64
        } else {
            0.0
        }
    }
}

impl Progress {
    pub(crate) fn new_at(
        docs: &[Document],
        state_path: Option<std::path::PathBuf>,
        quiet: bool,
    ) -> Progress {
        use std::io::IsTerminal;
        let now = std::time::Instant::now();
        Progress {
            total_bytes: docs.iter().map(|d| d.text.len() as u64).sum(),
            done_bytes: 0,
            total_docs: docs.len(),
            done_docs: 0,
            chunks: 0,
            started: now,
            // Force the first tick to print, so something appears immediately
            // rather than after the first interval.
            last: now - std::time::Duration::from_secs(10),
            published: now - std::time::Duration::from_secs(10),
            emitted_at: usize::MAX,
            tty: std::io::stderr().is_terminal(),
            state_path,
            quiet,
            phase: IndexPhase::Index,
            extraction: None,
        }
    }

    pub(crate) fn begin_extraction(&mut self, total: usize) {
        self.extraction = Some(ExtractionProgress {
            done: 0,
            total,
            started: std::time::Instant::now(),
        });
        self.last = std::time::Instant::now() - std::time::Duration::from_secs(10);
        self.published = self.last;
        self.advance_extraction(0);
    }

    pub(crate) fn advance_extraction(&mut self, chunks: usize) {
        let Some(extraction) = &mut self.extraction else {
            return;
        };
        extraction.done += chunks;
        let interval = if self.tty { 200 } else { 2000 };
        if self.last.elapsed().as_millis() >= interval {
            self.emit(false);
            if self.published.elapsed().as_millis() >= 2000 {
                self.publish(false);
                self.published = std::time::Instant::now();
            }
            self.last = std::time::Instant::now();
        }
    }

    /// Publish the current state as JSON. Best-effort: a progress file that
    /// cannot be written must never stop an index.
    pub(crate) fn publish(&self, done: bool) {
        let Some(path) = &self.state_path else { return };
        if done {
            let _ = std::fs::remove_file(path);
            return;
        }
        let elapsed = self.started.elapsed().as_secs_f64();
        let eta = if self.done_bytes > 0 && self.done_bytes < self.total_bytes {
            ((self.total_bytes - self.done_bytes) as f64) * (elapsed / self.done_bytes as f64)
        } else {
            0.0
        };
        let pct = if self.total_bytes == 0 {
            100.0
        } else {
            self.done_bytes as f64 / self.total_bytes as f64 * 100.0
        };
        let (pct, eta, chunks) = match &self.extraction {
            Some(extraction) => (extraction.pct(), extraction.eta_s(), extraction.done),
            None => (pct, eta, self.chunks),
        };
        let json = ProgressLine {
            phase: self.phase,
            pct,
            docs_done: self.done_docs,
            docs_total: self.total_docs,
            chunks,
            bytes_done: self.done_bytes,
            bytes_total: self.total_bytes,
            elapsed_s: elapsed,
            eta_s: eta,
        }
        .json();
        let _ = std::fs::write(path, json);
    }

    pub(crate) fn advance(&mut self, doc: &Document, chunks: usize) {
        self.done_bytes += doc.text.len() as u64;
        self.done_docs += 1;
        self.chunks += chunks;
        // A terminal can take frequent in-place redraws; a log file gets one
        // line every two seconds so it stays readable.
        let interval = if self.tty { 200 } else { 2000 };
        if self.last.elapsed().as_millis() >= interval {
            self.emit(false);
            // Publish on the same 2s cadence regardless of terminal, so a
            // status query never reads a file that is minutes stale.
            if self.published.elapsed().as_millis() >= 2000 {
                self.publish(false);
                self.published = std::time::Instant::now();
            }
            self.last = std::time::Instant::now();
        }
    }

    pub(crate) fn emit(&mut self, final_line: bool) {
        if self.quiet {
            return;
        }
        // On a log the timer may already have printed this exact state; a
        // terminal redraws in place, so repeating there is free.
        let position = self
            .extraction
            .as_ref()
            .map_or(self.done_docs, |e| self.total_docs + e.done);
        if !self.tty && self.emitted_at == position {
            return;
        }
        self.emitted_at = position;
        use std::io::Write;
        let elapsed = self.started.elapsed().as_secs_f64();
        let pct = if self.total_bytes == 0 {
            100.0
        } else {
            self.done_bytes as f64 / self.total_bytes as f64 * 100.0
        };
        let mb = |b: u64| b as f64 / 1_048_576.0;
        let rate = if elapsed > 0.0 {
            self.chunks as f64 / elapsed
        } else {
            0.0
        };
        // ETA from the byte rate, not the chunk rate: bytes are the thing we
        // know the total of.
        let eta = if self.done_bytes > 0 && self.done_bytes < self.total_bytes {
            let per_byte = elapsed / self.done_bytes as f64;
            let left = (self.total_bytes - self.done_bytes) as f64 * per_byte;
            format!("{}m{:02}s left", (left as u64) / 60, (left as u64) % 60)
        } else {
            "—".into()
        };

        let bar = {
            let filled = ((pct / 100.0) * 24.0).round() as usize;
            format!("{}{}", "█".repeat(filled), "·".repeat(24 - filled.min(24)))
        };

        let line = match &self.extraction {
            Some(extraction) => {
                let left = extraction.eta_s();
                let left = if left > 0.0 {
                    format!("{}m{:02}s left", (left as u64) / 60, (left as u64) % 60)
                } else {
                    "—".into()
                };
                let pct = extraction.pct();
                let filled = ((pct / 100.0) * 24.0).round() as usize;
                format!(
                    "{}{} {pct:5.1}%  entity extraction  {}/{} chunks  {left}",
                    "█".repeat(filled),
                    "·".repeat(24 - filled.min(24)),
                    extraction.done,
                    extraction.total,
                )
            }
            None => format!(
                "{bar} {pct:5.1}%  {}/{} docs  {} chunks  {:.1}/{:.1} MB  {rate:.0} ch/s  {eta}",
                self.done_docs,
                self.total_docs,
                self.chunks,
                mb(self.done_bytes),
                mb(self.total_bytes),
            ),
        };

        let mut err = std::io::stderr();
        if self.tty {
            // \r redraw, padded so a shorter line cannot leave debris behind.
            let _ = write!(err, "\r\x1b[2K{line}");
            if final_line {
                let _ = writeln!(err);
            }
        } else {
            let _ = writeln!(err, "rhebok: {line}");
        }
        let _ = err.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dashboard_reads_every_field_of_the_progress_file_this_writer_publishes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.progress");
        let mut progress = Progress::new_at(&[], Some(path.clone()), true);
        progress.total_bytes = 400;
        progress.done_bytes = 100;
        progress.total_docs = 9;
        progress.done_docs = 3;
        progress.chunks = 17;
        progress.phase = IndexPhase::OcrIndex;
        progress.started = std::time::Instant::now() - std::time::Duration::from_secs(7);
        progress.publish(false);

        let read = crate::contexts::corpus::index_runs::progress_at(&path);
        let crate::contexts::corpus::index_runs::Progress::Running(running) = read else {
            panic!("a live writer's file must read as running: {read:?}");
        };
        assert_eq!(running.pct, 25.0);
        assert_eq!(running.docs_done, 3);
        assert_eq!(running.docs_total, 9);
        assert_eq!(running.chunks, 17);
        assert_eq!(running.bytes_done, 100);
        assert_eq!(running.bytes_total, 400);
        assert_eq!(running.elapsed_s, 7);
        assert_eq!(running.eta_s, 21);
        assert_eq!(running.pid, std::process::id());
        assert_eq!(running.phase, IndexPhase::OcrIndex);
    }

    #[test]
    fn the_ocr_pass_publishes_how_many_queued_pdfs_it_has_recognized() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.progress");
        let recognition = RecognitionProgress::start(path.clone(), 4);
        recognition.recognized_one();
        recognition.recognized_one();

        let read = crate::contexts::corpus::index_runs::progress_at(&path);
        let crate::contexts::corpus::index_runs::Progress::Running(running) = read else {
            panic!("the OCR pass must read as running: {read:?}");
        };
        assert_eq!(running.phase, IndexPhase::OcrRecognize);
        assert_eq!(running.docs_done, 2);
        assert_eq!(running.docs_total, 4);
        assert_eq!(running.pct, 50.0);
        assert!(!dir.path().join("db.progress.staged").exists());
    }

    #[test]
    fn recognition_never_counts_past_the_queue() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.progress");
        let recognition = RecognitionProgress::start(path.clone(), 1);
        recognition.recognized_one();
        recognition.recognized_one();
        let crate::contexts::corpus::index_runs::Progress::Running(running) =
            crate::contexts::corpus::index_runs::progress_at(&path)
        else {
            panic!("the OCR pass must read as running");
        };
        assert_eq!((running.docs_done, running.docs_total), (1, 1));
    }

    #[test]
    fn the_ocr_pass_clears_only_its_own_progress_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.progress");
        RecognitionProgress::start(path.clone(), 2);
        clear_own_progress(&path);
        assert!(!path.exists(), "its own file must go");

        let another = r#"{"phase":"index","pct":1.0,"docs_done":1,"docs_total":9,"chunks":0,"bytes_done":0,"bytes_total":0,"elapsed_s":0,"eta_s":0,"pid":1}"#;
        std::fs::write(&path, another).unwrap();
        clear_own_progress(&path);
        assert!(path.exists(), "another run's progress must stay");
    }

    #[test]
    fn the_extraction_pass_publishes_its_chunks_done_out_of_the_total() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("db.progress");
        let mut progress = Progress::new_at(&[], Some(path.clone()), true);
        progress.begin_extraction(8);
        progress.advance_extraction(2);
        progress.publish(false);
        let published: crate::contexts::corpus::index_runs::RunningProgress =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(published.chunks, 2);
        assert_eq!(published.pct, 25.0);
        progress.advance_extraction(6);
        progress.publish(false);
        let published: crate::contexts::corpus::index_runs::RunningProgress =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((published.chunks, published.pct), (8, 100.0));
    }
}

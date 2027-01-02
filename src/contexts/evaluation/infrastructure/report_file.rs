use crate::contexts::evaluation::domain::bench_report::{BenchReport, BenchTier};
use crate::shared::domain::config::Config;
use anyhow::Result;

/// Beside the config, so `RHEBOK_CONFIG` relocates both together.
pub fn report_path() -> std::path::PathBuf {
    Config::config_path().with_file_name("bench-latest.json")
}

// ---------------------------------------------------------------------------
// Report I/O.
// ---------------------------------------------------------------------------

pub fn write_report(report: &BenchReport) -> Result<()> {
    write_report_at(&report_path(), report)
}

/// Path-taking form, so a test can exercise the shipped codec without setting
/// `RHEBOK_CONFIG` — a process-wide mutation that races every other test in the
/// same binary.
pub fn write_report_at(path: &std::path::Path, report: &BenchReport) -> Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }
    std::fs::write(path, serde_json::to_string_pretty(report)?)?;
    Ok(())
}

/// The tier table alone. `rhebok dashboard` reads this and has never wanted
/// anything else; provenance reaches callers through `read_report_full`.
pub fn read_report() -> Option<Vec<BenchTier>> {
    read_report_full().map(|r| r.tiers)
}

pub fn read_report_full() -> Option<BenchReport> {
    read_report_at(&report_path())
}

pub fn read_report_at(path: &std::path::Path) -> Option<BenchReport> {
    parse_report(&std::fs::read_to_string(path).ok()?)
}

/// Decode either on-disk shape.
///
/// Before provenance existed the file was a bare JSON array of tiers, and one
/// is sitting on every machine that has ever run `rhebok bench`. Reading it must
/// not fail: a failed read is indistinguishable from no previous run, and "no
/// previous run" is the one verdict that prints no warning at all — so a
/// too-strict parser would silently wave through exactly the comparison this
/// module exists to stop. The array shape decodes with `provenance: None`,
/// which is its own verdict.
pub fn parse_report(text: &str) -> Option<BenchReport> {
    if let Ok(report) = serde_json::from_str::<BenchReport>(text) {
        return Some(report);
    }
    let tiers: Vec<BenchTier> = serde_json::from_str(text).ok()?;
    Some(BenchReport {
        provenance: None,
        tiers,
        several: Vec::new(),
        first_results: Vec::new(),
        hubs: None,
    })
}

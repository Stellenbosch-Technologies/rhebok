use anyhow::{anyhow, bail, Result};
use std::path::Path;

pub const CRON_SENTINEL: &str = "# rhebok-backup";

pub const LEGACY_CRON_SENTINEL: &str = "# br8n-backup";

const CRON_MACROS: [&str; 8] = [
    "@reboot",
    "@yearly",
    "@annually",
    "@monthly",
    "@weekly",
    "@daily",
    "@midnight",
    "@hourly",
];

fn cron_schedule(schedule: &str) -> Result<String> {
    let fields: Vec<&str> = schedule.split_whitespace().collect();
    let is_macro = fields.len() == 1 && CRON_MACROS.contains(&fields[0]);
    let is_five_fields = fields.len() == 5
        && fields.iter().all(|f| {
            f.chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '*' | '/' | ',' | '-'))
        });
    if !(is_macro || is_five_fields) {
        bail!(
            "{schedule:?} is not a cron schedule: give five fields (minute hour day month \
             weekday, e.g. \"0 13 * * *\") or one of {}",
            CRON_MACROS.join(", ")
        );
    }
    Ok(fields.join(" "))
}

pub fn cron_quote(path: &Path) -> Result<String> {
    let text = path.to_str().ok_or_else(|| {
        anyhow!(
            "{} is not valid UTF-8, so cron cannot run it",
            path.display()
        )
    })?;
    if text.contains(['\n', '\r']) {
        bail!("{text:?} contains a line break, which a crontab line cannot hold");
    }
    Ok(format!(
        "'{}'",
        text.replace('\'', "'\\''").replace('%', "\\%")
    ))
}

pub fn cron_line(schedule: &str, exe: &Path, config: Option<&Path>) -> Result<String> {
    let env = match config {
        Some(p) => format!("RHEBOK_CONFIG={} ", cron_quote(p)?),
        None => String::new(),
    };
    Ok(format!(
        "{} {env}{} backup >/dev/null 2>&1 {CRON_SENTINEL}",
        cron_schedule(schedule)?,
        cron_quote(exe)?
    ))
}

pub fn is_backup_cron_line(line: &str) -> bool {
    let line = line.trim_end();
    line.ends_with(CRON_SENTINEL) || line.ends_with(LEGACY_CRON_SENTINEL)
}

pub fn crontab_with(existing: &str, line: Option<&str>) -> String {
    let mut kept: Vec<&str> = existing
        .lines()
        .filter(|l| !is_backup_cron_line(l))
        .collect();
    kept.extend(line);
    let mut body = kept.join("\n");
    body.push('\n');
    body
}

pub fn describe_age_at(
    stamp: Option<chrono::DateTime<chrono::Utc>>,
    now: chrono::DateTime<chrono::Utc>,
) -> String {
    let Some(t) = stamp else {
        return "never".into();
    };
    match (now - t).num_hours() {
        h if h < 1 => "under an hour ago".into(),
        1 => "1 hour ago".into(),
        h if h < 48 => format!("{h} hours ago"),
        h => format!("{} days ago", h / 24),
    }
}

pub fn answer_is_yes(line: &str, default_yes: bool) -> bool {
    match line.trim() {
        "" => default_yes,
        "y" | "Y" | "yes" | "YES" => true,
        _ => false,
    }
}

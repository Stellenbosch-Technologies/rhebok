fn read(p: &str) -> serde_json::Value {
    serde_json::from_str(&std::fs::read_to_string(p).expect(p)).expect(p)
}

#[test]
fn plugin_manifest_declares_name_and_mcp_server_and_carries_the_cargo_version() {
    let m = read("plugin/.claude-plugin/plugin.json");
    assert_eq!(m["name"], "rhebok");
    assert_eq!(
        m["version"],
        env!("CARGO_PKG_VERSION"),
        "bump plugin.json with Cargo.toml: a marketplace install reads this version"
    );
    assert_eq!(
        m["mcpServers"]["rhebok"]["command"],
        "${CLAUDE_PLUGIN_ROOT}/scripts/rhebok.sh"
    );
    assert_eq!(m["mcpServers"]["rhebok"]["args"][0], "mcp");
    let market = read("plugin/.claude-plugin/marketplace.json");
    assert_eq!(market["plugins"][0]["source"], "./");
    assert!(
        market["plugins"][0].get("version").is_none(),
        "plugin.json is the one place the plugin's version lives"
    );
}

#[test]
fn hooks_run_the_launcher_from_the_plugin_root() {
    let h = read("plugin/hooks/hooks.json");
    for (event, which) in [
        ("UserPromptSubmit", "prompt"),
        ("SessionStart", "session-start"),
    ] {
        let cmd = h["hooks"][event][0]["hooks"][0]["command"]
            .as_str()
            .unwrap();
        assert_eq!(
            cmd,
            format!("\"${{CLAUDE_PLUGIN_ROOT}}/scripts/rhebok.sh\" hook {which}"),
            "{event}"
        );
    }
}

#[test]
fn the_launcher_is_an_executable_posix_shell_script() {
    use std::os::unix::fs::PermissionsExt;
    let p = "plugin/scripts/rhebok.sh";
    let mode = std::fs::metadata(p).unwrap().permissions().mode();
    assert_eq!(mode & 0o111, 0o111, "{p} must be executable: {mode:o}");
    assert!(std::fs::read_to_string(p)
        .unwrap()
        .starts_with("#!/bin/sh\n"));
}

#[test]
fn the_repository_root_is_a_marketplace_that_lists_the_plugin() {
    let market = read(".claude-plugin/marketplace.json");
    assert_eq!(market["name"], "rhebok");
    assert_eq!(market["plugins"][0]["name"], "rhebok");
    assert_eq!(market["plugins"][0]["source"], "./plugin");
}

#[test]
fn every_command_file_has_frontmatter_with_a_description() {
    for name in [
        "rhebok-index",
        "rhebok-search",
        "rhebok-status",
        "rhebok-bench",
        "rhebok-golden",
        "rhebok-add",
        "rhebok-remember",
        "rhebok-memories",
    ] {
        let p = format!("plugin/commands/{name}.md");
        let s = std::fs::read_to_string(&p).expect(&p);
        assert!(s.starts_with("---"), "{p} needs frontmatter");
        assert!(s.contains("description:"), "{p} needs a description");
    }
}

#[test]
fn skill_has_a_trigger_oriented_description() {
    let s = std::fs::read_to_string("plugin/skills/rhebok-retrieval/SKILL.md").unwrap();
    assert!(s.starts_with("---"));
    assert!(s.contains("name: rhebok-retrieval"));
    assert!(s.to_lowercase().contains("use when"));
}

#[test]
fn the_memory_skill_names_both_tools_and_when_to_use_them() {
    let s = std::fs::read_to_string("plugin/skills/rhebok-memory/SKILL.md").unwrap();
    assert!(s.starts_with("---"));
    assert!(s.contains("name: rhebok-memory"));
    assert!(s.to_lowercase().contains("use when"));
    assert!(s.contains("rhebok_save_memory") && s.contains("rhebok_delete_memory"));
    assert!(s.contains("<rhebok-lessons>"));
}

#[test]
fn the_memory_skill_names_every_origin_as_rhebok_renders_it() {
    use rhebok::contexts::memory::{saved_by, Origin};
    let s = std::fs::read_to_string("plugin/skills/rhebok-memory/SKILL.md")
        .unwrap()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for origin in [Origin::User, Origin::Claude, Origin::Distill] {
        let rendered = format!("`{}`", saved_by(origin));
        assert!(s.contains(&rendered), "the skill must name {rendered}");
    }
}

#[test]
fn the_directory_listing_fields_point_at_a_png_in_the_plugin_and_https_pages() {
    let m = read("plugin/.claude-plugin/plugin.json");
    let icon = m["icon"].as_str().expect("plugin.json names an icon");
    let path = std::path::Path::new("plugin").join(icon.trim_start_matches("./"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    assert!(
        bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
        "{} is not a PNG",
        path.display()
    );
    for field in ["documentationUrl", "supportUrl", "privacyPolicyUrl"] {
        let url = m[field]
            .as_str()
            .unwrap_or_else(|| panic!("{field} is set"));
        assert!(url.starts_with("https://"), "{field} is {url}");
    }
}

fn files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .flat_map(|path| {
            if path.is_dir() {
                files_under(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

#[test]
fn every_plugin_file_is_one_the_claude_directory_can_inspect() {
    const LARGEST_INSPECTED_FILE: u64 = 256 * 1024;
    let files = files_under(std::path::Path::new("plugin"));
    assert!(files.iter().any(|f| f.ends_with("hooks/hooks.json")));
    for file in files {
        if file.extension().is_some_and(|ext| ext == "png") {
            continue;
        }
        let bytes = std::fs::read(&file).unwrap();
        assert!(
            (bytes.len() as u64) < LARGEST_INSPECTED_FILE,
            "{} is {} bytes; the directory holds a plugin with a file this large",
            file.display(),
            bytes.len()
        );
        assert!(
            std::str::from_utf8(&bytes).is_ok(),
            "{} is not text",
            file.display()
        );
    }
}

#[test]
fn the_plugin_folder_holds_only_the_claude_code_plugin() {
    let mut entries: Vec<String> = std::fs::read_dir("plugin")
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    entries.sort();
    assert_eq!(
        entries,
        [
            ".claude-plugin",
            "README.md",
            "commands",
            "hooks",
            "icon.png",
            "scripts",
            "skills"
        ],
        "other agents' plugins belong in integrations/"
    );
}

#[test]
fn the_privacy_policy_the_manifest_links_to_is_in_the_repository() {
    let m = read("plugin/.claude-plugin/plugin.json");
    let url = m["privacyPolicyUrl"].as_str().unwrap();
    let path = url
        .strip_prefix("https://github.com/Stellenbosch-Technologies/rhebok/blob/main/")
        .unwrap_or_else(|| panic!("{url} is not a page in this repository"));
    assert!(std::path::Path::new(path).is_file(), "{path} is missing");
}

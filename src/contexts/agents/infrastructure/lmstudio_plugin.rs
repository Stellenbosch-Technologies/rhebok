use crate::shared::infrastructure::install_paths;
use anyhow::{bail, Context, Result};
use clap::Subcommand;
use rust_embed::RustEmbed;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(RustEmbed)]
#[folder = "integrations/lmstudio"]
struct Templates;

const PLUGIN_NAME: &str = "lmstudio";
const MARKER: &str = ".rhebok-plugin";
const BIN_MARKER: &str = "__RHEBOK_BIN_PATH__";
const LM_STUDIO_PLUGINS: &str = ".lmstudio/extensions/plugins";
const LEGACY_PLUGIN_ROOT: &str = ".lmstudio/extensions/plugins/lmstudio/rhebok";
const BACKUPS: &str = ".lmstudio/extensions/rhebok-plugin-backups";
const WRITTEN_BY_LM_STUDIO: [&str; 2] = ["node_modules", "install-state.json"];

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv_byte(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
}

fn hash_files(files: &BTreeMap<String, Vec<u8>>) -> u64 {
    let mut hash = FNV_OFFSET;
    for (name, bytes) in files {
        hash = name
            .as_bytes()
            .iter()
            .fold(hash, |hash, byte| fnv_byte(hash, *byte));
        hash = fnv_byte(hash, 0);
        hash = bytes.iter().fold(hash, |hash, byte| fnv_byte(hash, *byte));
        hash = fnv_byte(hash, 0);
    }
    hash
}

fn fingerprint(files: &BTreeMap<String, Vec<u8>>) -> u64 {
    hash_files(files)
}

fn bin_literal(bin: &Path) -> String {
    let quoted =
        serde_json::to_string(&bin.to_string_lossy()).expect("a path is always valid JSON");
    quoted[1..quoted.len() - 1].to_string()
}

fn render(version: &str, bin: &Path) -> BTreeMap<String, Vec<u8>> {
    let bin = bin_literal(bin);
    let mut files = BTreeMap::new();
    for name in Templates::iter() {
        let name = name.into_owned();
        if name.starts_with("node_modules/") || name == MARKER {
            continue;
        }
        let data = Templates::get(&name)
            .unwrap_or_else(|| panic!("embedded template {name} is missing"))
            .data;
        let text = String::from_utf8_lossy(&data);
        let replaced = text.replace(BIN_MARKER, &bin);
        // The marker records the rhebok version even though the plugin
        // templates carry their own package version.
        let _ = version;
        files.insert(name, replaced.into_bytes());
    }
    files
}

fn manifest() -> Value {
    let data = Templates::get("manifest.json")
        .expect("the plugin ships a manifest")
        .data;
    serde_json::from_slice(&data).expect("the plugin manifest is JSON")
}

fn manifest_field(field: &str) -> String {
    manifest()
        .get(field)
        .and_then(Value::as_str)
        .unwrap_or_else(|| panic!("the plugin manifest has no {field}"))
        .to_string()
}

fn marker_json(version: &str, bin: &Path, fingerprint: u64) -> String {
    serde_json::to_string_pretty(&serde_json::json!({
        "version": version,
        "bin": bin,
        "fingerprint": fingerprint,
    }))
    .expect("marker serialization cannot fail")
}

fn write_marker(dir: &Path, version: &str, bin: &Path, fingerprint: u64) -> Result<()> {
    let path = dir.join(MARKER);
    std::fs::write(&path, marker_json(version, bin, fingerprint))
        .with_context(|| format!("write {}", path.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("chmod {}", path.display()))?;
    }
    Ok(())
}

fn read_marker(dir: &Path) -> Option<Value> {
    let text = std::fs::read_to_string(dir.join(MARKER)).ok()?;
    serde_json::from_str(&text).ok()
}

fn marker_fingerprint(marker: &Value) -> Option<u64> {
    marker.get("fingerprint").and_then(Value::as_u64)
}

fn marker_is_for(marker: &Value, version: &str, bin: &Path) -> bool {
    marker.get("version").and_then(Value::as_str) == Some(version)
        && marker.get("bin").and_then(Value::as_str) == Some(bin.to_string_lossy().as_ref())
}

#[derive(Debug, PartialEq, Eq)]
pub enum State {
    Current,
    Outdated,
    Modified,
    Missing,
}

pub fn plugin_root(home: &Path) -> PathBuf {
    home.join(LM_STUDIO_PLUGINS)
        .join(manifest_field("owner"))
        .join(manifest_field("name"))
}

fn legacy_root(home: &Path) -> PathBuf {
    home.join(LEGACY_PLUGIN_ROOT)
}

pub fn backups_root(home: &Path) -> PathBuf {
    home.join(BACKUPS)
}

fn installed_files(dir: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    fn walk(dir: &Path, base: &Path, files: &mut BTreeMap<String, Vec<u8>>) -> Result<()> {
        for entry in std::fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
            let entry = entry.with_context(|| format!("read {}", dir.display()))?;
            let path = entry.path();
            if dir == base {
                let name = entry.file_name();
                if name == MARKER || WRITTEN_BY_LM_STUDIO.iter().any(|owned| name == *owned) {
                    continue;
                }
            }
            if path.is_dir() {
                walk(&path, base, files)?;
            } else {
                let name = path
                    .strip_prefix(base)
                    .map_err(|error| anyhow::anyhow!("{error}"))?
                    .to_string_lossy()
                    .replace('\\', "/");
                let bytes =
                    std::fs::read(&path).with_context(|| format!("read {}", path.display()))?;
                files.insert(name, bytes);
            }
        }
        Ok(())
    }
    let mut files = BTreeMap::new();
    walk(dir, dir, &mut files)?;
    Ok(files)
}

fn state_of(dir: &Path, bin: &Path, version: &str) -> Result<State> {
    if !dir.exists() {
        return Ok(State::Missing);
    }
    let Some(marker) = read_marker(dir) else {
        return Ok(State::Modified);
    };
    if marker_fingerprint(&marker) != Some(fingerprint(&installed_files(dir)?)) {
        return Ok(State::Modified);
    }
    Ok(if marker_is_for(&marker, version, bin) {
        State::Current
    } else {
        State::Outdated
    })
}

pub fn state(home: &Path, bin: &Path, version: &str) -> Result<State> {
    state_of(&plugin_root(home), bin, version)
}

fn move_to_backup(home: &Path, dir: &Path) -> Result<PathBuf> {
    let root = backups_root(home);
    std::fs::create_dir_all(&root).with_context(|| format!("create {}", root.display()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0);
    let mut destination = root.join(format!("rhebok-{stamp}"));
    let mut suffix = 1;
    while destination.exists() {
        destination = root.join(format!("rhebok-{stamp}-{suffix}"));
        suffix += 1;
    }
    std::fs::rename(dir, &destination)
        .with_context(|| format!("move {} to {}", dir.display(), destination.display()))?;
    Ok(destination)
}

fn remove(dir: &Path) -> Result<()> {
    std::fs::remove_dir_all(dir).with_context(|| format!("remove {}", dir.display()))
}

pub fn install(home: &Path, bin: &Path, version: &str) -> Result<()> {
    let dir = plugin_root(home);
    let files = render(version, bin);
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    for (name, bytes) in &files {
        let path = dir.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("create {}", parent.display()))?;
        }
        std::fs::write(&path, bytes).with_context(|| format!("write {}", path.display()))?;
    }
    write_marker(&dir, version, bin, fingerprint(&files))
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Updated {
    pub written: bool,
    pub backups: Vec<PathBuf>,
    pub removed: Vec<PathBuf>,
}

fn clear_legacy(home: &Path, bin: &Path, version: &str, updated: &mut Updated) -> Result<()> {
    let legacy = legacy_root(home);
    match state_of(&legacy, bin, version)? {
        State::Missing => {}
        State::Current | State::Outdated => {
            remove(&legacy)?;
            updated.removed.push(legacy);
        }
        State::Modified => updated.backups.push(move_to_backup(home, &legacy)?),
    }
    Ok(())
}

pub fn update(home: &Path, bin: &Path, version: &str) -> Result<Updated> {
    let mut updated = Updated::default();
    clear_legacy(home, bin, version, &mut updated)?;
    let dir = plugin_root(home);
    match state_of(&dir, bin, version)? {
        State::Current => return Ok(updated),
        State::Missing => {}
        State::Outdated => remove(&dir)?,
        State::Modified => updated.backups.push(move_to_backup(home, &dir)?),
    }
    install(home, bin, version)?;
    updated.written = true;
    Ok(updated)
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Uninstalled {
    pub removed: Vec<PathBuf>,
    pub kept: Vec<PathBuf>,
}

pub fn uninstall(home: &Path, bin: &Path, version: &str) -> Result<Uninstalled> {
    let mut uninstalled = Uninstalled::default();
    for dir in [plugin_root(home), legacy_root(home)] {
        match state_of(&dir, bin, version)? {
            State::Missing => {}
            State::Current | State::Outdated => {
                remove(&dir)?;
                uninstalled.removed.push(dir);
            }
            State::Modified => uninstalled.kept.push(dir),
        }
    }
    Ok(uninstalled)
}

fn supported(name: &str) -> Result<()> {
    if name == PLUGIN_NAME {
        Ok(())
    } else {
        bail!(
            "unsupported plugin {name:?}; this build ships the lmstudio plugin (try: rhebok plugin {PLUGIN_NAME} install)"
        )
    }
}

fn installed_binary() -> PathBuf {
    install_paths::Paths::from_env().bin
}

pub fn run(command: PluginCmd) -> Result<i32> {
    let name = match &command {
        PluginCmd::Install { name }
        | PluginCmd::Status { name, .. }
        | PluginCmd::Update { name }
        | PluginCmd::Uninstall { name } => name,
    };
    supported(name)?;
    let home = std::env::var_os("HOME")
        .map(PathBuf::from)
        .or_else(|| directories::BaseDirs::new().map(|dirs| dirs.home_dir().to_path_buf()))
        .context("could not determine your home directory")?;
    let bin = installed_binary();
    let version = env!("CARGO_PKG_VERSION");

    match command {
        PluginCmd::Status { .. } => match state(&home, &bin, version)? {
            State::Current => {
                println!("current: {}", bin.display());
                Ok(0)
            }
            State::Outdated => {
                println!(
                    "outdated: built for another rhebok version or binary; run `rhebok plugin update {PLUGIN_NAME}`"
                );
                Ok(1)
            }
            State::Modified => {
                println!("modified; run `rhebok plugin update {PLUGIN_NAME}` to replace it");
                Ok(1)
            }
            State::Missing => {
                println!("not installed; run `rhebok plugin {PLUGIN_NAME} install {PLUGIN_NAME}`");
                Ok(1)
            }
        },
        PluginCmd::Install { .. } | PluginCmd::Update { .. } => {
            if !bin.is_file() {
                bail!(
                    "the rhebok binary is missing at {}; run `rhebok install` first",
                    bin.display()
                );
            }
            let updated = update(&home, &bin, version)?;
            for path in &updated.removed {
                println!("removed the old plugin at {}", path.display());
            }
            for path in &updated.backups {
                println!("backed up the old plugin to {}", path.display());
            }
            if updated.written {
                println!(
                    "installed the lmstudio plugin at {}",
                    plugin_root(&home).display()
                );
            } else {
                println!("current: {}", bin.display());
            }
            println!("restart LM Studio so the plugin loads");
            Ok(0)
        }
        PluginCmd::Uninstall { .. } => {
            let uninstalled = uninstall(&home, &bin, version)?;
            for path in &uninstalled.removed {
                println!("removed {}", path.display());
            }
            for path in &uninstalled.kept {
                println!(
                    "left the modified plugin at {} in place; move it aside or delete it manually",
                    path.display()
                );
            }
            if uninstalled.removed.is_empty() && uninstalled.kept.is_empty() {
                println!("not installed");
            }
            Ok(0)
        }
    }
}

#[derive(Subcommand)]
pub enum PluginCmd {
    Install { name: String },
    Status { name: String },
    Update { name: String },
    Uninstall { name: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);

    struct TempHome(PathBuf);

    impl TempHome {
        fn new(label: &str) -> Self {
            let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "rhebok-lmstudio-{label}-{}-{unique}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TempHome {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn fake_bin(home: &TempHome) -> PathBuf {
        let bin = home.0.join("rhebok");
        std::fs::write(&bin, "#!/bin/sh\nexit 0\n").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        bin
    }

    fn edit_readme(dir: &Path) -> String {
        let readme = dir.join("README.md");
        let original = std::fs::read_to_string(&readme).unwrap();
        std::fs::write(&readme, format!("{original}\nuser edit\n")).unwrap();
        original
    }

    #[test]
    fn install_writes_a_baked_plugin_and_reports_current() {
        let home = TempHome::new("install");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();
        assert_eq!(state(&home.0, &bin, "0.3.0").unwrap(), State::Current);

        let production =
            std::fs::read_to_string(plugin_root(&home.0).join(".lmstudio/production.js")).unwrap();
        let bin_text = bin.to_string_lossy();
        assert!(production.contains(bin_text.as_ref()));
        assert!(!production.contains(BIN_MARKER));
        let bundle =
            std::fs::read_to_string(plugin_root(&home.0).join("test/preprocessor.bundle.js"))
                .unwrap();
        assert!(bundle.contains(bin_text.as_ref()));
        assert!(!bundle.contains(BIN_MARKER));
    }

    #[test]
    fn the_plugin_installs_under_its_manifest_owner_and_name() {
        let home = TempHome::new("owner");
        assert_eq!(manifest_field("owner"), "rhebok");
        assert_eq!(
            plugin_root(&home.0),
            home.0.join(".lmstudio/extensions/plugins/rhebok/rhebok")
        );
    }

    #[test]
    fn backups_are_kept_outside_the_plugins_tree() {
        let home = TempHome::new("backups");
        assert!(!backups_root(&home.0).starts_with(home.0.join(LM_STUDIO_PLUGINS)));
    }

    #[test]
    fn update_backs_up_a_modified_plugin_and_restores_current() {
        let home = TempHome::new("update");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();
        let original = edit_readme(&plugin_root(&home.0));
        assert_eq!(state(&home.0, &bin, "0.3.0").unwrap(), State::Modified);
        let updated = update(&home.0, &bin, "0.3.0").unwrap();
        assert_eq!(updated.backups.len(), 1);
        assert!(updated.backups[0].join("README.md").exists());
        assert!(updated.backups[0].starts_with(backups_root(&home.0)));
        assert_eq!(state(&home.0, &bin, "0.3.0").unwrap(), State::Current);
        assert_eq!(
            std::fs::read_to_string(plugin_root(&home.0).join("README.md")).unwrap(),
            original
        );
    }

    #[test]
    fn update_replaces_a_plugin_folder_that_holds_an_extra_file() {
        let home = TempHome::new("extra");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();
        std::fs::write(plugin_root(&home.0).join("notes.txt"), "mine").unwrap();
        assert_eq!(state(&home.0, &bin, "0.3.0").unwrap(), State::Modified);

        let updated = update(&home.0, &bin, "0.3.0").unwrap();
        assert!(updated.written);
        assert_eq!(state(&home.0, &bin, "0.3.0").unwrap(), State::Current);
        assert!(!plugin_root(&home.0).join("notes.txt").exists());
        assert_eq!(
            std::fs::read_to_string(updated.backups[0].join("notes.txt")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn a_plugin_from_another_version_is_outdated_not_modified() {
        let home = TempHome::new("outdated");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();
        assert_eq!(state(&home.0, &bin, "0.3.1").unwrap(), State::Outdated);
        assert_eq!(
            state(&home.0, &home.0.join("elsewhere"), "0.3.0").unwrap(),
            State::Outdated
        );

        let updated = update(&home.0, &bin, "0.3.1").unwrap();
        assert!(updated.written);
        assert!(updated.backups.is_empty());
        assert_eq!(state(&home.0, &bin, "0.3.1").unwrap(), State::Current);
    }

    #[test]
    fn uninstall_removes_an_unedited_plugin_from_an_older_version() {
        let home = TempHome::new("uninstall-outdated");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();

        let uninstalled = uninstall(&home.0, &bin, "0.3.1").unwrap();
        assert_eq!(uninstalled.removed, vec![plugin_root(&home.0)]);
        assert!(!plugin_root(&home.0).exists());
    }

    #[test]
    fn uninstall_leaves_a_modified_plugin_for_the_user() {
        let home = TempHome::new("uninstall");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();
        edit_readme(&plugin_root(&home.0));

        let uninstalled = uninstall(&home.0, &bin, "0.3.0").unwrap();
        assert!(uninstalled.removed.is_empty());
        assert_eq!(uninstalled.kept, vec![plugin_root(&home.0)]);
        assert!(plugin_root(&home.0).exists());
        assert_eq!(state(&home.0, &bin, "0.3.0").unwrap(), State::Modified);
    }

    #[test]
    fn files_lm_studio_adds_to_the_plugin_do_not_count_as_edits() {
        let home = TempHome::new("lmstudio-files");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();
        let dir = plugin_root(&home.0);
        std::fs::create_dir_all(dir.join("node_modules/@lmstudio/sdk")).unwrap();
        std::fs::write(dir.join("node_modules/@lmstudio/sdk/index.js"), "x").unwrap();
        std::fs::write(dir.join("install-state.json"), "{}").unwrap();
        assert_eq!(state(&home.0, &bin, "0.3.0").unwrap(), State::Current);
    }

    #[test]
    fn update_clears_a_plugin_left_under_the_old_lmstudio_owner_folder() {
        let home = TempHome::new("legacy");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();
        let legacy = legacy_root(&home.0);
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::rename(plugin_root(&home.0), &legacy).unwrap();

        let updated = update(&home.0, &bin, "0.3.0").unwrap();
        assert_eq!(updated.removed, vec![legacy.clone()]);
        assert!(!legacy.exists());
        assert_eq!(state(&home.0, &bin, "0.3.0").unwrap(), State::Current);
    }

    #[test]
    fn update_backs_up_an_edited_plugin_under_the_old_owner_folder() {
        let home = TempHome::new("legacy-edited");
        let bin = fake_bin(&home);
        install(&home.0, &bin, "0.3.0").unwrap();
        let legacy = legacy_root(&home.0);
        std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
        std::fs::rename(plugin_root(&home.0), &legacy).unwrap();
        edit_readme(&legacy);

        let updated = update(&home.0, &bin, "0.3.0").unwrap();
        assert!(updated.removed.is_empty());
        assert_eq!(updated.backups.len(), 1);
        assert!(!legacy.exists());
        assert!(updated.backups[0].join("README.md").exists());
    }

    #[cfg(unix)]
    #[test]
    fn the_installed_plugin_runs_with_the_baked_binary() {
        use std::os::unix::fs::PermissionsExt;
        use std::process::Command;

        let home = TempHome::new("harness");
        let bin = home.0.join("rhebok");
        std::fs::write(
            &bin,
            "#!/bin/sh\ncat >/dev/null\nprintf '%s' '{\"block\":\"INSTALLED BLOCK\",\"hits\":[]}'\n",
        )
        .unwrap();
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
        install(&home.0, &bin, "0.3.0").unwrap();

        let bundle = plugin_root(&home.0).join("test/preprocessor.bundle.js");
        let harness = format!(
            r#"const {{ preprocess }} = require({bundle_json});
const message = {{
  text: "hello",
  replacedText: null,
  getText() {{ return this.text; }},
  replaceText(text) {{ this.replacedText = text; this.text = text; }},
}};
preprocess({{ getWorkingDirectory: () => {cwd_json} }}, message).then(() => {{
  if (!message.replacedText || !message.replacedText.includes("INSTALLED BLOCK") || !message.replacedText.includes("hello")) {{
    console.error("unexpected", message.replacedText);
    process.exit(1);
  }}
  console.log("ok");
}});"#,
            bundle_json = serde_json::to_string(&bundle).unwrap(),
            cwd_json = serde_json::to_string(&home.0).unwrap(),
        );
        let script = home.0.join("harness.js");
        std::fs::write(&script, harness).unwrap();
        let output = Command::new("node")
            .arg(&script)
            .output()
            .expect("run node harness");
        assert!(
            output.status.success(),
            "harness failed: {} {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

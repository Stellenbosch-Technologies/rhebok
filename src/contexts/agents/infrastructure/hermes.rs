use crate::contexts::agents::{
    self, files, hermes_plugin, program_version, Agent, AgentEnv, AgentError, AgentId,
    AgentMetadata, Capabilities, Change, ConnectOptions, Detected, Status,
};
use anyhow::{anyhow, Context, Result};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub struct Hermes;

pub const ID: &str = "hermes";
const SERVER: &str = "rhebok";
const PLUGIN: &str = "rhebok";
const HERMES_TIMEOUT: Duration = Duration::from_secs(20);
const HERMES_STATUS_TIMEOUT: Duration = Duration::from_secs(5);
const ADD_INPUT: &[u8] = b"\n";

fn plugin_dir(env: &AgentEnv) -> PathBuf {
    env.hermes_home.join("plugins").join(PLUGIN)
}

pub fn plugin_backup_dir(env: &AgentEnv) -> PathBuf {
    env.hermes_home.join("rhebok-plugin-backups")
}

fn plugin_yaml(env: &AgentEnv) -> PathBuf {
    plugin_dir(env).join("plugin.yaml")
}

fn hermes_binary(env: &AgentEnv) -> Option<PathBuf> {
    env.find_program("hermes")
}

fn run_hermes_limited(
    env: &AgentEnv,
    args: &[&str],
    input: &[u8],
    timeout: Duration,
) -> Result<std::process::Output> {
    let bin = hermes_binary(env).ok_or_else(|| {
        AgentError::Unavailable(
            "the `hermes` command was not found; install Hermes Agent (https://hermesagent.com/docs) first"
                .to_string(),
        )
    })?;
    let display = format!("hermes {}", args.join(" "));
    let mut command = Command::new(&bin);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let mut child = command.spawn().with_context(|| format!("run {display}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(input);
    }
    let stdout = read_in_background(child.stdout.take().expect("stdout was piped"));
    let stderr = read_in_background(child.stderr.take().expect("stderr was piped"));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() >= deadline => {
                kill_process_group(&mut child);
                return Err(anyhow!("`{display}` timed out after {timeout:?}"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
            Err(err) => {
                kill_process_group(&mut child);
                return Err(err).with_context(|| format!("run {display}"));
            }
        }
    };
    let remaining = || deadline.saturating_duration_since(Instant::now());
    match (
        stdout.recv_timeout(remaining()),
        stderr.recv_timeout(remaining()),
    ) {
        (Ok(stdout), Ok(stderr)) => Ok(std::process::Output {
            status,
            stdout,
            stderr,
        }),
        _ => {
            kill_process_group(&mut child);
            Err(anyhow!(
                "`{display}` exited, but a process it started kept its output open past {timeout:?}"
            ))
        }
    }
}

fn read_in_background(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    receiver
}

fn kill_process_group(child: &mut std::process::Child) {
    #[cfg(unix)]
    unsafe {
        libc::killpg(child.id() as libc::pid_t, libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

fn run_hermes(env: &AgentEnv, args: &[&str], input: &[u8]) -> Result<std::process::Output> {
    run_hermes_limited(env, args, input, HERMES_TIMEOUT)
}

fn mcp_servers(env: &AgentEnv) -> Result<Vec<serde_json::Value>> {
    let output = run_hermes(env, &["mcp", "list", "--json"], b"")?;
    if !output.status.success() {
        return Err(anyhow!(
            "`hermes mcp list --json` exited {}: {}",
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|err| anyhow!("`hermes mcp list --json` did not print JSON: {err}"))?;
    value
        .as_array()
        .cloned()
        .ok_or_else(|| anyhow!("`hermes mcp list --json` did not print an array"))
}

fn server_named<'a>(servers: &'a [serde_json::Value], name: &str) -> Option<&'a serde_json::Value> {
    servers
        .iter()
        .find(|server| server.get("name").and_then(|value| value.as_str()) == Some(name))
}

fn plugin_list_limited(env: &AgentEnv, timeout: Duration) -> Result<Vec<serde_json::Value>> {
    let output = run_hermes_limited(env, &["plugins", "list", "--json"], b"", timeout)?;
    if !output.status.success() {
        return Err(anyhow!(
            "`hermes plugins list --json` exited {}: {}",
            output.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout)
        .map_err(|err| anyhow!("`hermes plugins list --json` did not print JSON: {err}"))?;
    value
        .as_array()
        .cloned()
        .ok_or_else(|| anyhow!("`hermes plugins list --json` did not print an array"))
}

fn plugin_enabled_limited(env: &AgentEnv, timeout: Duration) -> Result<bool> {
    let plugins = plugin_list_limited(env, timeout)?;
    Ok(plugin_named(&plugins, PLUGIN)
        .and_then(|plugin| plugin.get("status").and_then(|status| status.as_str()))
        .map(|status| status == "enabled")
        .unwrap_or(false))
}

fn plugin_enabled(env: &AgentEnv) -> Result<bool> {
    plugin_enabled_limited(env, HERMES_TIMEOUT)
}

fn plugin_named<'a>(plugins: &'a [serde_json::Value], name: &str) -> Option<&'a serde_json::Value> {
    plugins
        .iter()
        .find(|plugin| plugin.get("name").and_then(|value| value.as_str()) == Some(name))
}

fn plugin_matches(env: &AgentEnv) -> bool {
    let expected: BTreeMap<String, Vec<u8>> =
        hermes_plugin::materialize(env.bin()).into_iter().collect();
    expected.iter().all(|(name, bytes)| {
        std::fs::read(plugin_dir(env).join(name)).ok().as_deref() == Some(&bytes[..])
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PluginState {
    Missing,
    Current,
    RhebokWritten,
    Modified,
}

fn plugin_disk_files(env: &AgentEnv) -> Option<BTreeMap<String, Vec<u8>>> {
    let entries = std::fs::read_dir(plugin_dir(env)).ok()?;
    let mut files = BTreeMap::new();
    for entry in entries {
        let entry = entry.ok()?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name == hermes_plugin::MARKER {
            continue;
        }
        let file_type = entry.file_type().ok()?;
        if file_type.is_dir() {
            if name == "__pycache__" {
                continue;
            }
            return None;
        }
        files.insert(name, std::fs::read(entry.path()).ok()?);
    }
    Some(files)
}

fn plugin_marker_hash(env: &AgentEnv) -> Option<u64> {
    let text = std::fs::read_to_string(plugin_dir(env).join(hermes_plugin::MARKER)).ok()?;
    u64::from_str_radix(text.trim(), 16).ok()
}

fn plugin_written_by_rhebok(env: &AgentEnv) -> bool {
    let Some(files) = plugin_disk_files(env) else {
        return false;
    };
    plugin_marker_hash(env).is_some_and(|hash| hash == hermes_plugin::fingerprint(&files))
}

fn plugin_dir_is_empty(env: &AgentEnv) -> bool {
    std::fs::read_dir(plugin_dir(env)).map_or(true, |mut entries| entries.next().is_none())
}

fn plugin_state(env: &AgentEnv) -> PluginState {
    if !plugin_yaml(env).is_file() || !plugin_dir(env).join("__init__.py").is_file() {
        return if plugin_dir_is_empty(env) {
            PluginState::Missing
        } else {
            PluginState::Modified
        };
    }
    if plugin_matches(env) {
        let Some(files) = plugin_disk_files(env) else {
            return PluginState::Modified;
        };
        let Some(hash) = plugin_marker_hash(env) else {
            let expected: BTreeMap<String, Vec<u8>> =
                hermes_plugin::materialize(env.bin()).into_iter().collect();
            return if files.len() == expected.len()
                && expected.iter().all(|(name, _)| files.contains_key(name))
            {
                PluginState::Current
            } else {
                PluginState::Modified
            };
        };
        if hermes_plugin::fingerprint(&files) == hash {
            PluginState::Current
        } else {
            PluginState::Modified
        }
    } else if plugin_written_by_rhebok(env) {
        PluginState::RhebokWritten
    } else {
        PluginState::Modified
    }
}

fn backup_plugin(env: &AgentEnv, change: &mut Change) -> Result<PathBuf> {
    let backups = plugin_backup_dir(env);
    std::fs::create_dir_all(&backups).with_context(|| format!("create {}", backups.display()))?;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let mut backup = backups.join(format!("rhebok-{nanos}"));
    let mut suffix = 0;
    while backup.exists() {
        suffix += 1;
        backup = backups.join(format!("rhebok-{nanos}-{suffix}"));
    }
    std::fs::rename(plugin_dir(env), &backup).with_context(|| {
        format!(
            "back up {} to {}",
            plugin_dir(env).display(),
            backup.display()
        )
    })?;
    change.backups.push(backup.clone());
    Ok(backup)
}

impl Agent for Hermes {
    fn metadata(&self) -> &'static AgentMetadata {
        static META: AgentMetadata = AgentMetadata {
            id: AgentId::Hermes,
            name: "Hermes Agent",
            capabilities: Capabilities {
                mcp: true,
                prompt_hook: true,
                session_hook: true,
                transcripts: false,
                instructions: false,
            },
            gives: "the rhebok plugin: MCP tools, context on every prompt and at session start",
            homepage: "https://hermesagent.com/docs",
            recommended: false,
            managed_by_install: false,
        };
        &META
    }

    fn detect(&self, env: &AgentEnv) -> Detected {
        let bin = hermes_binary(env);
        let version = bin.as_deref().and_then(program_version);
        Detected {
            installed: bin.is_some() || env.hermes_home.is_dir(),
            version,
            config_path: Some(env.hermes_home.join("config.yaml")),
        }
    }

    fn status(&self, env: &AgentEnv) -> Status {
        if hermes_binary(env).is_none() {
            return Status::NotConnected;
        }

        let output =
            match run_hermes_limited(env, &["mcp", "list", "--json"], b"", HERMES_STATUS_TIMEOUT) {
                Ok(output) => output,
                Err(err) => return Status::Broken(err.to_string()),
            };
        if !output.status.success() {
            return Status::Broken(format!(
                "`hermes mcp list --json` exited {}: {}",
                output.status.code().unwrap_or(-1),
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        let servers: Vec<serde_json::Value> = match serde_json::from_slice(&output.stdout) {
            Ok(serde_json::Value::Array(servers)) => servers,
            Ok(_) => {
                return Status::Broken(
                    "`hermes mcp list --json` did not print an array".to_string(),
                )
            }
            Err(err) => {
                return Status::Broken(format!(
                    "`hermes mcp list --json` did not print JSON: {err}"
                ))
            }
        };

        let Some(server) = server_named(&servers, SERVER) else {
            return Status::NotConnected;
        };
        let target = server
            .get("target")
            .and_then(|value| value.as_str())
            .unwrap_or("");
        if target != env.bin_str() {
            return Status::Stale(format!(
                "the Hermes entry points at {target}, not {}",
                env.bin_str()
            ));
        }
        let plugin_state = plugin_state(env);
        match plugin_state {
            PluginState::Missing => {
                return Status::Stale(
                    "the rhebok Hermes plugin is missing; run `rhebok connect hermes`".to_string(),
                )
            }
            PluginState::RhebokWritten => {
                return Status::Stale(
                    "the rhebok Hermes plugin is out of date; run `rhebok connect hermes`"
                        .to_string(),
                )
            }
            PluginState::Modified => {
                return Status::Stale(
                    "the rhebok Hermes plugin was modified; `rhebok connect hermes` backs it up and replaces it, or `rhebok disconnect hermes` leaves it in place"
                        .to_string(),
                )
            }
            PluginState::Current => {}
        }
        match plugin_enabled_limited(env, HERMES_STATUS_TIMEOUT) {
            Ok(true) => agents::with_binary_check(Status::Connected, env),
            Ok(false) => Status::Stale(
                "the rhebok Hermes plugin is disabled; run `rhebok connect hermes`".to_string(),
            ),
            Err(err) => Status::Broken(format!("could not read Hermes plugin state: {err}")),
        }
    }

    fn connect(&self, env: &AgentEnv, _opts: &ConnectOptions) -> Result<Change> {
        if hermes_binary(env).is_none() {
            return Err(AgentError::Unavailable(
                "the `hermes` command was not found; install Hermes Agent (https://hermesagent.com/docs) first"
                    .to_string(),
            )
            .into());
        }
        if !env.bin().is_file() {
            return Err(AgentError::Unavailable(format!(
                "the rhebok binary is missing at {}; run `rhebok install`",
                env.bin().display()
            ))
            .into());
        }

        let mut change = Change::default();
        let servers = mcp_servers(env)?;
        let entry = server_named(&servers, SERVER);
        let target_ok = entry
            .and_then(|server| server.get("target").and_then(|value| value.as_str()))
            .map(|target| target == env.bin_str())
            .unwrap_or(false);
        let plugin_state = plugin_state(env);
        let plugin_ok = plugin_state == PluginState::Current;
        let enabled = plugin_enabled(env)?;

        if target_ok && plugin_ok && enabled {
            return Ok(change);
        }

        match plugin_state {
            PluginState::Modified => {
                let backup = backup_plugin(env, &mut change)?;
                change.notes.push(format!(
                    "backed up the modified plugin to {}",
                    backup.display()
                ));
            }
            PluginState::RhebokWritten => {
                std::fs::remove_dir_all(plugin_dir(env))
                    .with_context(|| format!("remove {}", plugin_dir(env).display()))?;
            }
            PluginState::Missing | PluginState::Current => {}
        }

        if target_ok {
            if !plugin_ok {
                hermes_plugin::write(&plugin_dir(env), env.bin()).with_context(|| {
                    format!("write the Hermes plugin to {}", plugin_dir(env).display())
                })?;
                change.files.push(plugin_dir(env));
            }
            if !enabled {
                match run_hermes(env, &["plugins", "enable", "rhebok"], b"") {
                    Ok(output) if output.status.success() => {}
                    Ok(output) => {
                        let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
                        if plugin_enabled(env).unwrap_or(false) {
                            return Ok(change);
                        }
                        return Err(anyhow!("`hermes plugins enable rhebok` failed: {reason}"));
                    }
                    Err(err) => return Err(err),
                }
            }
            change
                .notes
                .push("restart Hermes so the plugin changes load".to_string());
            return Ok(change);
        }

        let config = env.hermes_home.join("config.yaml");
        let backup = files::backup_path(&config);
        if config.is_file() && !backup.exists() {
            std::fs::copy(&config, &backup)
                .with_context(|| format!("back up {} to {}", config.display(), backup.display()))?;
            change.backups.push(backup);
        }

        if entry.is_some() {
            run_hermes(env, &["mcp", "remove", "rhebok"], b"")
                .context("remove the old rhebok MCP server from Hermes")?;
        }

        if !plugin_ok {
            hermes_plugin::write(&plugin_dir(env), env.bin()).with_context(|| {
                format!("write the Hermes plugin to {}", plugin_dir(env).display())
            })?;
            change.files.push(plugin_dir(env));
        }

        let bin = env.bin_str();
        let add = ["mcp", "add", "rhebok", "--", bin.as_str(), "mcp"];
        let mut added = false;
        let mut failure = String::new();
        for _ in 0..2 {
            match run_hermes(env, &add, ADD_INPUT) {
                Ok(output) if output.status.success() => {
                    added = true;
                    break;
                }
                Ok(output) => {
                    failure = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    let _ = run_hermes(env, &["mcp", "remove", "rhebok"], b"");
                }
                Err(err) => return Err(err),
            }
        }
        if !added {
            return Err(anyhow!("`hermes mcp add rhebok` failed: {failure}"));
        }

        let saved = mcp_servers(env)
            .ok()
            .map(|servers| {
                server_named(&servers, SERVER)
                    .and_then(|server| server.get("target").and_then(|value| value.as_str()))
                    .map(|target| target == bin)
                    .unwrap_or(false)
            })
            .unwrap_or(false);
        if !saved {
            return Err(anyhow!(
                "`hermes mcp add rhebok` did not save the server; rerun it manually and check Hermes' prompt"
            ));
        }

        match run_hermes(env, &["plugins", "enable", "rhebok"], b"") {
            Ok(output) if output.status.success() => {}
            Ok(output) => {
                let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
                if plugin_enabled(env).unwrap_or(false) {
                    return Ok(change);
                }
                return Err(anyhow!("`hermes plugins enable rhebok` failed: {reason}"));
            }
            Err(err) => return Err(err),
        }

        change
            .notes
            .push("restart Hermes so the MCP tools and plugin load".to_string());
        Ok(change)
    }

    fn disconnect(&self, env: &AgentEnv) -> Result<Change> {
        let mut change = Change::default();
        let servers = mcp_servers(env).context("list the Hermes MCP servers")?;
        let entry = server_named(&servers, SERVER).cloned();
        let had_plugin = plugin_yaml(env).is_file();
        let plugin_state = if had_plugin {
            plugin_state(env)
        } else {
            PluginState::Missing
        };
        if entry.is_none() && !had_plugin {
            return Ok(change);
        }

        if had_plugin {
            match run_hermes(env, &["plugins", "disable", "rhebok"], b"") {
                Ok(output) if output.status.success() => {}
                Ok(_) if matches!(plugin_enabled(env), Ok(false)) => {}
                Ok(output) => {
                    let reason = String::from_utf8_lossy(&output.stderr).trim().to_string();
                    return Err(anyhow!("`hermes plugins disable rhebok` failed: {reason}"));
                }
                Err(err) => return Err(err),
            }
        }

        if entry.is_some() {
            run_hermes(env, &["mcp", "remove", "rhebok"], b"")
                .context("remove the rhebok MCP server from Hermes")?;
        }

        if had_plugin {
            match plugin_state {
                PluginState::Missing | PluginState::Current | PluginState::RhebokWritten => {
                    std::fs::remove_dir_all(plugin_dir(env))
                        .with_context(|| format!("remove {}", plugin_dir(env).display()))?;
                    change.files.push(plugin_dir(env));
                }
                PluginState::Modified => {
                    change.notes.push(format!(
                        "left the modified rhebok Hermes plugin in place at {}",
                        plugin_dir(env).display()
                    ));
                }
            }
        }

        let config = env.hermes_home.join("config.yaml");
        let backup = files::backup_path(&config);
        if backup.is_file() && config.is_file() {
            let same = std::fs::read(&config).ok() == std::fs::read(&backup).ok();
            if same {
                std::fs::remove_file(&backup)
                    .with_context(|| format!("remove {}", backup.display()))?;
            } else {
                change.notes.push(format!(
                    "kept the original Hermes config at {}",
                    backup.display()
                ));
            }
        }

        change
            .notes
            .push("restart Hermes so the MCP tools and plugin are gone".to_string());
        Ok(change)
    }

    fn snippet(&self, env: &AgentEnv) -> Option<String> {
        let bin = env.bin_str();
        Some(format!(
            "hermes mcp add rhebok -- {bin} mcp\nhermes plugins enable rhebok\n\nThen restart Hermes."
        ))
    }
}

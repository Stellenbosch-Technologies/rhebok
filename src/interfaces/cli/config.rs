use crate::contexts::settings::change_settings;
use crate::contexts::settings::{edit, schema, view};
use crate::shared::domain::config::Config;
use crate::shared::domain::config_patch;
use anyhow::Result;
use clap::Subcommand;

#[derive(Subcommand)]
pub enum ConfigCmd {
    /// Report every problem in config.toml; exit non-zero if there are any
    Check,
    /// Print the effective value of a dotted key, e.g. `hook.threshold`
    Get { key: String },
    /// Set a dotted key; the value is read as TOML, or as a string if it is not TOML
    Set { key: String, value: String },
    /// Remove a dotted key from config.toml so its default applies again
    Unset { key: String },
    /// Print the path of config.toml
    Path,
}

pub fn run(what: ConfigCmd) -> Result<()> {
    if !apply(what)? {
        std::process::exit(1);
    }
    Ok(())
}

fn apply(what: ConfigCmd) -> Result<bool> {
    use crate::contexts::settings::{check, edit};
    let path = Config::config_path();
    match what {
        ConfigCmd::Path => println!("{}", path.display()),
        ConfigCmd::Check => {
            let Some(text) = edit::read_document(&path)? else {
                println!(
                    "no config at {}; every setting is at its default",
                    path.display()
                );
                return Ok(true);
            };
            let errors = check::check(&text);
            if errors.is_empty() {
                println!("{}: ok", path.display());
                return Ok(true);
            }
            for e in &errors {
                println!("{}: {e}", path.display());
            }
            println!("{} problem(s)", errors.len());
            return Ok(false);
        }
        ConfigCmd::Get { key } => {
            let segments: Vec<&str> = key.split('.').collect();
            if schema::config_schema().at(&segments).is_none() {
                eprintln!("rhebok: `{key}` is not a config key");
                return Ok(false);
            }
            let effective = view::config_json(&Config::load_from(&path))?;
            let value = segments
                .iter()
                .try_fold(&effective, |v, k| v.get(*k))
                .unwrap_or(&serde_json::Value::Null);
            match value {
                serde_json::Value::Null => eprintln!("{key} is not set"),
                serde_json::Value::String(s) => println!("{s}"),
                serde_json::Value::Object(_) => {
                    print!("{}", toml::to_string(&view::without_nulls(value))?)
                }
                other => println!("{other}"),
            }
        }
        ConfigCmd::Set { key, value } => {
            let patch = config_patch::Patch {
                set: vec![(key.clone(), edit::value_from_cli(&value))],
                unset: Vec::new(),
            };
            return report_config_update(&path, &key, change_settings(&path, None, &patch)?);
        }
        ConfigCmd::Unset { key } => {
            let patch = config_patch::Patch {
                set: Vec::new(),
                unset: vec![key.clone()],
            };
            return report_config_update(&path, &key, change_settings(&path, None, &patch)?);
        }
    }
    Ok(true)
}

fn report_config_update(path: &std::path::Path, key: &str, outcome: edit::Outcome) -> Result<bool> {
    use crate::contexts::settings::edit::Outcome;
    match outcome {
        Outcome::Written { .. } => {
            println!("updated {key} in {}", path.display());
            Ok(true)
        }
        Outcome::Invalid(errors) => {
            for e in &errors {
                eprintln!("rhebok: {e}");
            }
            eprintln!("rhebok: {} was not changed", path.display());
            Ok(false)
        }
        Outcome::Conflict { .. } => {
            eprintln!(
                "rhebok: {} changed while it was being edited; try again",
                path.display()
            );
            Ok(false)
        }
    }
}

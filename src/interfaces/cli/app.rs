use crate::contexts::installation::app;
use crate::shared::infrastructure::install_paths;
use anyhow::Result;

#[derive(clap::Args)]
pub struct AppArgs {
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<std::ffi::OsString>,
}

pub fn run(args: AppArgs) -> Result<()> {
    let AppArgs { args } = args;
    use std::os::unix::process::CommandExt;
    let paths = install_paths::Paths::from_env();
    let beside_cli = std::env::current_exe()
        .ok()
        .map(|exe| exe.with_file_name("rhebok-app"));
    let bundle = paths.app_bundle();
    let ours = app::existing(&bundle) == app::Existing::Ours;
    let app = [
        ours.then(|| bundle.join(app::APP_EXECUTABLE)),
        Some(paths.root.join("bin/rhebok-app")),
        beside_cli,
    ]
    .into_iter()
    .flatten()
    .find(|candidate| candidate.exists());
    let Some(app) = app else {
        eprintln!(
            "{}",
            app::not_installed_message(cfg!(target_os = "macos"), app::RELEASE_BUILD)
        );
        std::process::exit(1);
    };
    let err = std::process::Command::new(&app).args(&args).exec();
    anyhow::bail!("could not start {}: {err}", app.display())
}

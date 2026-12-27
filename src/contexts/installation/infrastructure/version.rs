use crate::contexts::installation::{release, update, update_runs};
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::infrastructure::install_paths;
use crate::shared::infrastructure::processes::pid_is_alive;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Version {
    pub pid: u32,
    pub installed: String,
    pub latest: Option<String>,
    pub url: Option<String>,
    pub checked_at: Option<u64>,
    pub error: Option<String>,
    pub no_release: bool,
    pub update_available: Option<String>,
    pub update: Option<update::Status>,
}

pub fn version(refresh: bool) -> Result<Version, DashboardError> {
    let paths = install_paths::Paths::from_env();
    let installed = env!("CARGO_PKG_VERSION");
    if refresh {
        let opts = update::UpdateOpts {
            paths: paths.clone(),
            installed: installed.to_string(),
            api: release::api_base(),
            token: release::token(),
            target: env!("RHEBOK_TARGET").to_string(),
            check_only: true,
        };
        let _ = update::check(&opts);
    }
    let check = update::UpdateCheck::read(&paths.update_json);
    let running = update_runs::status_now(&paths)
        .filter(|s| s.done || pid_is_alive(s.pid))
        .filter(|s| !(s.ok == Some(true) && s.to.as_deref() == Some(installed)));
    Ok(Version {
        pid: std::process::id(),
        installed: installed.to_string(),
        latest: check.as_ref().and_then(|c| c.latest.clone()),
        url: check.as_ref().and_then(|c| c.url.clone()),
        checked_at: check.as_ref().map(|c| c.checked_at),
        error: check.as_ref().and_then(|c| c.error.clone()),
        no_release: check.as_ref().is_some_and(|c| c.no_release_published()),
        update_available: check.as_ref().and_then(|c| c.available_against(installed)),
        update: running,
    })
}

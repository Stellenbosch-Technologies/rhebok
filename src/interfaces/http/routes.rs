use crate::contexts::agents::{self, AgentEnv};
use crate::contexts::corpus::{ignore_preview, index_runs};
use crate::contexts::diagnostics::{show_graph, show_installation, show_stats};
use crate::contexts::installation::{
    check_version, show_local_setup, start_local_setup, start_restart, start_update, test_embedding,
};
use crate::contexts::memory::{view_memories, write_requests};
use crate::contexts::retrieval::{explain_search, reach_of_memory, show_document};
use crate::contexts::settings::{
    check_config, save_config, set_embed_endpoint, show_config, ConfigCheck, ConfigSave,
    EmbedEndpoint,
};
use crate::interfaces::http::reply::{
    accepted, body_not_json, core_result, json_status, ok_json, respond,
};
use crate::interfaces::http::request::{
    first_param, min_docs, query_param, raw_tier, receive, Request,
};
use crate::interfaces::http::ConfigSource;
use crate::shared::domain::config::Config;
use crate::shared::domain::dashboard_error::DashboardError;
use crate::shared::infrastructure::install_paths;
use anyhow::Result;
use std::net::TcpStream;

#[derive(rust_embed::RustEmbed)]
#[folder = "dashboard/dist/"]
struct Assets;

fn agent_env(fixed: Option<&AgentEnv>) -> AgentEnv {
    fixed.cloned().unwrap_or_else(AgentEnv::from_env)
}

const READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

pub(super) fn handle(mut stream: TcpStream, source: &ConfigSource, agents: Option<&AgentEnv>) {
    let _ = stream.set_read_timeout(Some(READ_TIMEOUT));
    let Some(request) = receive(&mut stream) else {
        return;
    };
    match request.method.as_str() {
        "POST" => post(&mut stream, &request, source, agents),
        "GET" => get(&mut stream, &request, source, agents),
        _ => respond(
            &mut stream,
            "405 Method Not Allowed",
            "application/json",
            br#"{"error":"GET only"}"#,
        ),
    }
}

fn post(
    stream: &mut TcpStream,
    request: &Request,
    source: &ConfigSource,
    agents: Option<&AgentEnv>,
) {
    match request.path.as_str() {
        "/api/update" => {
            let paths = install_paths::Paths::from_env();
            let started = running_cli().and_then(|cli| start_update(&paths, &cli));
            accepted(stream, started);
        }
        "/api/restart" => {
            let paths = install_paths::Paths::from_env();
            accepted(stream, start_restart(&paths));
        }
        "/api/memory/save" => {
            match serde_json::from_slice::<write_requests::SaveRequest>(&request.body) {
                Ok(req) => core_result(stream, write_requests::save(&source.current(), req)),
                Err(_) => body_not_json(stream),
            };
        }
        "/api/agents/connect" => {
            agent_write(stream, &request.body, |req| {
                agents::connect_agent(&agent_env(agents), req)
            });
        }
        "/api/agents/disconnect" => {
            agent_write(stream, &request.body, |req| {
                agents::disconnect_agent(&agent_env(agents), req)
            });
        }
        "/api/memory/delete" => {
            match serde_json::from_slice::<write_requests::DeleteRequest>(&request.body) {
                Ok(req) => core_result(stream, write_requests::delete(&source.current(), req)),
                Err(_) => body_not_json(stream),
            };
        }
        "/api/config" => {
            match serde_json::from_slice::<ConfigSave>(&request.body) {
                Ok(req) => core_result(stream, save_config(&source.path(), req)),
                Err(_) => body_not_json(stream),
            };
        }
        "/api/config/check" => {
            match serde_json::from_slice::<ConfigCheck>(&request.body) {
                Ok(req) => core_result(stream, check_config(&source.path(), req)),
                Err(_) => body_not_json(stream),
            };
        }
        "/api/config/embed" => {
            match serde_json::from_slice::<EmbedEndpoint>(&request.body) {
                Ok(req) => core_result(stream, set_embed_endpoint(&source.path(), req)),
                Err(_) => body_not_json(stream),
            };
        }
        "/api/index" => {
            let index_body = if request.body.iter().all(u8::is_ascii_whitespace) {
                Ok(IndexBody::default())
            } else {
                serde_json::from_slice::<IndexBody>(&request.body)
            };
            match index_body {
                Ok(request) => accepted(
                    stream,
                    running_cli().and_then(|cli| {
                        index_runs::start(&Config::db_path(), &cli, request.reindex)
                    }),
                ),
                Err(_) => body_not_json(stream),
            };
        }
        "/api/embed/local" => {
            accepted(
                stream,
                running_cli()
                    .and_then(|cli| start_local_setup(&Config::db_path(), &source.path(), &cli)),
            );
        }
        "/api/embed/test" => {
            json_status(stream, "200 OK", ok_json(&test_embedding(&source.path())));
        }
        _ => {
            respond(
                stream,
                "405 Method Not Allowed",
                "application/json",
                br#"{"error":"GET only"}"#,
            );
        }
    }
}

fn get(
    stream: &mut TcpStream,
    request: &Request,
    source: &ConfigSource,
    agents: Option<&AgentEnv>,
) {
    let path = request.path.as_str();
    let query = request.query.as_str();
    match path {
        "/api/stats" => core_result(stream, show_stats(&source.current())),
        "/api/progress" => core_result(stream, index_runs::progress()),
        "/api/version" => core_result(
            stream,
            check_version(query.split('&').any(|p| p == "refresh=1")),
        ),
        "/api/graph" => core_result(stream, show_graph(&source.current(), min_docs(query))),
        "/api/document" => core_result(
            stream,
            show_document::show_document(&source.current(), &query_param(query, "id")),
        ),
        "/api/search" => core_result(
            stream,
            explain_search::explain_search(
                &source.current(),
                &explain_search::SearchQuery {
                    q: query_param(query, "q"),
                    tier: raw_tier(query),
                },
            ),
        ),
        "/api/memories" => json_status(
            stream,
            "200 OK",
            ok_json(&view_memories::list(&source.current())),
        ),
        "/api/memory/reach" => core_result(
            stream,
            reach_of_memory::reach_of_memory(&source.current(), &query_param(query, "id")),
        ),
        "/api/ignore/preview" => core_result(
            stream,
            ignore_preview::preview(&source.current(), &first_param(query, "pattern")),
        ),
        "/api/config" => core_result(stream, show_config(&source.path())),
        "/api/index" => json_status(
            stream,
            "200 OK",
            ok_json(&index_runs::run_status(&Config::db_path())),
        ),
        "/api/embed/local" => {
            json_status(stream, "200 OK", ok_json(&show_local_setup(&source.path())))
        }
        "/api/install" => core_result(
            stream,
            running_cli().map(|cli| show_installation(&source.path(), &agent_env(agents), &cli)),
        ),
        "/api/agents" => json_status(
            stream,
            "200 OK",
            ok_json(&agents::list_agents(&agent_env(agents))),
        ),
        p if p.starts_with("/api/") => respond(
            stream,
            "404 Not Found",
            "application/json",
            br#"{"error":"unknown endpoint"}"#,
        ),
        _ => {
            let _ = query;
            // The SPA owns routing: any non-API path gets the shell.
            let asset = path.trim_start_matches('/');
            let (file, ctype) = match Assets::get(asset) {
                Some(file) => (file, content_type_for(asset)),
                None => (
                    Assets::get("index.html").expect("index.html is embedded"),
                    "text/html",
                ),
            };
            respond(stream, "200 OK", ctype, &file.data);
        }
    }
}

fn content_type_for(path: &str) -> &'static str {
    match path.rsplit('.').next() {
        Some("js") => "text/javascript",
        Some("css") => "text/css",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("txt") => "text/plain; charset=utf-8",
        _ => "text/html",
    }
}

fn agent_write(
    stream: &mut TcpStream,
    body: &[u8],
    act: impl FnOnce(agents::AgentRequest) -> Result<agents::AgentChanged, DashboardError>,
) {
    match serde_json::from_slice::<agents::AgentRequest>(body) {
        Ok(req) => core_result(stream, act(req)),
        Err(e) => core_result::<()>(
            stream,
            Err(DashboardError::BadRequest(format!("bad request body: {e}"))),
        ),
    }
}

#[derive(serde::Deserialize, Default)]
struct IndexBody {
    #[serde(default)]
    reindex: bool,
}

fn running_cli() -> Result<std::path::PathBuf, DashboardError> {
    std::env::current_exe().map_err(|e| DashboardError::Internal(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_content_types_map_extensions_accurately() {
        assert_eq!(content_type_for("bundle.js"), "text/javascript");
        assert_eq!(content_type_for("style.css"), "text/css");
        assert_eq!(content_type_for("icon.svg"), "image/svg+xml");
        assert_eq!(content_type_for("icon.png"), "image/png");
        assert_eq!(content_type_for("icon.webp"), "image/webp");
        assert_eq!(content_type_for("font.woff2"), "font/woff2");
        assert_eq!(content_type_for("font.woff"), "font/woff");
        assert_eq!(content_type_for("license.txt"), "text/plain; charset=utf-8");
        assert_eq!(content_type_for("index.html"), "text/html");
        assert_eq!(content_type_for("settings"), "text/html");
    }
}

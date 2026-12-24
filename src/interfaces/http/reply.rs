use crate::shared::domain::agent_refusal::AgentRefusal;
use crate::shared::domain::dashboard_error::DashboardError;
use anyhow::Result;
use std::io::Write;
use std::net::TcpStream;

fn agent_refusal(kind: AgentRefusal, message: &str) -> (&'static str, serde_json::Value) {
    let status = match kind {
        AgentRefusal::UnknownAgent => "404 Not Found",
        AgentRefusal::BadOption => "400 Bad Request",
        AgentRefusal::Unavailable | AgentRefusal::Unparseable => "409 Conflict",
        AgentRefusal::Failed => "500 Internal Server Error",
    };
    (
        status,
        serde_json::json!({ "error": message, "unparseable": kind == AgentRefusal::Unparseable }),
    )
}

pub(super) fn core_result<T: serde::Serialize>(
    stream: &mut TcpStream,
    r: Result<T, DashboardError>,
) {
    match r {
        Ok(v) => json_status(stream, "200 OK", ok_json(&v)),
        Err(e) => {
            let (status, body) = error_response(&e);
            json_status(stream, status, body);
        }
    }
}

pub(super) fn accepted<T: serde::Serialize>(stream: &mut TcpStream, r: Result<T, DashboardError>) {
    match r {
        Ok(v) => json_status(stream, "202 Accepted", ok_json(&v)),
        Err(e) => {
            let (status, body) = error_response(&e);
            json_status(stream, status, body)
        }
    }
}

pub(super) fn body_not_json(stream: &mut TcpStream) {
    core_result::<()>(
        stream,
        Err(DashboardError::BadRequest(
            "body is not the expected JSON".to_string(),
        )),
    )
}

pub(super) fn json_status(stream: &mut TcpStream, status: &str, v: serde_json::Value) {
    respond(stream, status, "application/json", v.to_string().as_bytes());
}

pub(super) fn respond(stream: &mut TcpStream, status: &str, ctype: &str, body: &[u8]) {
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {ctype}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

pub(super) fn ok_json<T: serde::Serialize>(v: &T) -> serde_json::Value {
    serde_json::to_value(v).expect("a dashboard payload serialises")
}

pub(super) fn error_response(e: &DashboardError) -> (&'static str, serde_json::Value) {
    let error = e.to_string();
    match e {
        DashboardError::BadRequest(_) => ("400 Bad Request", serde_json::json!({ "error": error })),
        DashboardError::NotFound(_) => ("404 Not Found", serde_json::json!({ "error": error })),
        DashboardError::Conflict(_) => ("409 Conflict", serde_json::json!({ "error": error })),
        DashboardError::ConfigChanged { etag, .. } => (
            "409 Conflict",
            serde_json::json!({ "error": error, "etag": etag }),
        ),
        DashboardError::AgentRefused { kind, .. } => agent_refusal(*kind, &error),
        DashboardError::Unprocessable(errors) => (
            "422 Unprocessable Entity",
            serde_json::json!({ "error": error, "errors": errors }),
        ),
        DashboardError::Unavailable(_) => (
            "503 Service Unavailable",
            serde_json::json!({ "error": error }),
        ),
        DashboardError::CliMissing { fix } => (
            "503 Service Unavailable",
            serde_json::json!({ "error": error, "fix": fix }),
        ),
        DashboardError::Internal(_) => (
            "500 Internal Server Error",
            serde_json::json!({ "error": error }),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serialisation_goes_through_a_value_so_keys_stay_sorted() {
        #[derive(serde::Serialize)]
        struct Sample {
            zeta: u8,
            alpha: Option<u8>,
        }
        let s = Sample {
            zeta: 1,
            alpha: None,
        };
        assert_eq!(ok_json(&s).to_string(), r#"{"alpha":null,"zeta":1}"#);
    }

    #[test]
    fn a_store_that_cannot_be_read_right_now_is_a_503_to_retry() {
        let (status, body) =
            error_response(&DashboardError::from(anyhow::anyhow!("database is locked")));
        assert_eq!(status, "503 Service Unavailable");
        assert_eq!(body["error"], "database is locked");
    }
}

use crate::contexts::diagnostics::graph;
use crate::interfaces::http::reply::json_status;
use std::io::Read;
use std::net::TcpStream;

const MAX_BODY: usize = 64 * 1024;

const DRAIN_LIMIT: usize = MAX_BODY * 2;

fn read_retrying(stream: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    loop {
        match stream.read(buf) {
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            done => return done,
        }
    }
}

pub(super) struct Request {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) query: String,
    pub(super) body: Vec<u8>,
}

pub(super) fn receive(stream: &mut TcpStream) -> Option<Request> {
    let mut buf = [0u8; 8192];
    let mut req = Vec::new();
    loop {
        match read_retrying(stream, &mut buf) {
            Ok(0) => break,
            Ok(n) => {
                req.extend_from_slice(&buf[..n]);
                if req.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
                if req.len() > 64 * 1024 {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    let line = String::from_utf8_lossy(&req);
    let head = line.split("\r\n\r\n").next().unwrap_or("").to_string();
    let mut parts = head.split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return None;
    };
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    if !stream
        .local_addr()
        .map(|l| host_allowed(&head, l))
        .unwrap_or(false)
    {
        json_status(
            stream,
            "421 Misdirected Request",
            serde_json::json!({ "error": "refused: the Host header does not name this dashboard" }),
        );
        return None;
    }
    let mut body = Vec::new();
    if method == "POST" {
        let header_end = req
            .windows(4)
            .position(|w| w == b"\r\n\r\n")
            .map(|i| i + 4)
            .unwrap_or(req.len());
        let content_length: usize = head
            .lines()
            .find_map(|l| {
                l.split_once(':')
                    .filter(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, v)| v.trim().parse().ok())
            })
            .unwrap_or(0);
        if content_length > MAX_BODY {
            let mut seen = req.len() - header_end;
            while seen < content_length && seen < DRAIN_LIMIT {
                match read_retrying(stream, &mut buf) {
                    Ok(0) => break,
                    Ok(n) => seen += n,
                    Err(_) => break,
                }
            }
            json_status(
                stream,
                "413 Payload Too Large",
                serde_json::json!({ "error": "request body too large" }),
            );
            return None;
        }
        body = req[header_end..].to_vec();
        while body.len() < content_length {
            match read_retrying(stream, &mut buf) {
                Ok(0) => break,
                Ok(n) => body.extend_from_slice(&buf[..n]),
                Err(_) => return None,
            }
        }
        body.truncate(content_length);

        let local = stream.local_addr().ok();
        if !local.map(|l| origin_allowed(&head, l)).unwrap_or(false) {
            json_status(
                stream,
                "409 Conflict",
                serde_json::json!({ "error": "refused: request origin is not this dashboard" }),
            );
            return None;
        }
    }
    Some(Request {
        method: method.to_string(),
        path: path.to_string(),
        query: query.to_string(),
        body,
    })
}

pub(super) fn query_param(query: &str, name: &str) -> String {
    let mut found = String::new();
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == name {
            found = url_decode(v);
        }
    }
    found
}

pub(super) fn first_param(query: &str, name: &str) -> String {
    query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(k, _)| *k == name)
        .map(|(_, v)| url_decode(v))
        .unwrap_or_default()
}

pub(super) fn min_docs(query: &str) -> u32 {
    query_param(query, "min_docs")
        .parse()
        .unwrap_or(graph::DEFAULT_MIN_DOCS)
}

pub(super) fn raw_tier(query: &str) -> Option<u8> {
    let mut tier = None;
    for pair in query.split('&') {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        if k == "tier" {
            tier = v.parse().ok();
        }
    }
    tier
}

fn host_allowed(head: &str, local: std::net::SocketAddr) -> bool {
    let mut hosts = head.lines().skip(1).filter_map(|l| {
        l.split_once(':')
            .filter(|(k, _)| k.trim().eq_ignore_ascii_case("host"))
            .map(|(_, v)| v.trim())
    });
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return false;
    };
    let port = local.port();
    let named = |name: &str| {
        host.eq_ignore_ascii_case(&format!("{name}:{port}"))
            || (port == 80 && host.eq_ignore_ascii_case(name))
    };
    ["127.0.0.1", "localhost", "[::1]"].into_iter().any(named)
}

fn origin_allowed(head: &str, local: std::net::SocketAddr) -> bool {
    let origin = head.lines().find_map(|l| {
        l.split_once(':')
            .filter(|(k, _)| k.trim().eq_ignore_ascii_case("origin"))
            .map(|(_, v)| v.trim().to_string())
    });
    match origin {
        None => true,
        Some(o) => {
            let port = local.port();
            o == format!("http://127.0.0.1:{port}") || o == format!("http://localhost:{port}")
        }
    }
}

/// Percent-decoding for the one query parameter we accept. `+` is a space.
pub(super) fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            // `i` is always a char boundary here — `b[i] == b'%'` is an ASCII
            // byte value, which cannot occur as a continuation byte of a
            // multi-byte UTF-8 sequence, so this position always starts a
            // character. `i + 1` is therefore also always a boundary (a
            // one-byte char's only boundary is right after it). `i + 3` is
            // NOT guaranteed: the request is read with
            // `String::from_utf8_lossy`, so a literal (non-percent-encoded)
            // multi-byte character can sit immediately after the `%`, e.g.
            // `%€` — 0x25 then a 3-byte UTF-8 sequence — and `i + 3` then
            // lands one byte inside that character. Slicing `s[i+1..i+3]`
            // across a non-boundary panics the connection thread; skipping
            // the escape and treating it as a literal `%`, exactly like the
            // existing not-valid-hex arm below, keeps this a dropped escape
            // rather than a dropped connection.
            b'%' if i + 3 <= b.len() && s.is_char_boundary(i + 3) => {
                if let Ok(v) = u8::from_str_radix(&s[i + 1..i + 3], 16) {
                    out.push(v);
                    i += 3;
                } else {
                    out.push(b[i]);
                    i += 1;
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interfaces::http::reply::error_response;
    use crate::shared::domain::agent_refusal::AgentRefusal;
    use crate::shared::domain::dashboard_error::DashboardError;

    struct InterruptedBeforeEveryChunk {
        chunks: std::collections::VecDeque<&'static [u8]>,
        interrupt: bool,
    }

    impl Read for InterruptedBeforeEveryChunk {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            self.interrupt = !self.interrupt;
            if self.interrupt {
                return Err(std::io::ErrorKind::Interrupted.into());
            }
            let Some(chunk) = self.chunks.pop_front() else {
                return Ok(0);
            };
            buf[..chunk.len()].copy_from_slice(chunk);
            Ok(chunk.len())
        }
    }

    #[test]
    fn a_read_interrupted_by_a_signal_is_retried_and_the_request_arrives_whole() {
        let mut stream = InterruptedBeforeEveryChunk {
            chunks: [
                &b"GET /api/progress HTTP/1.1\r\n"[..],
                b"Host: 127.0.0.1\r\n\r\n",
            ]
            .into(),
            interrupt: false,
        };
        let mut buf = [0u8; 64];
        let mut request = Vec::new();
        loop {
            let n = read_retrying(&mut stream, &mut buf).expect("an interrupted read is retried");
            if n == 0 {
                break;
            }
            request.extend_from_slice(&buf[..n]);
        }
        assert_eq!(
            request,
            b"GET /api/progress HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"
        );
    }

    #[test]
    fn every_error_variant_keeps_todays_status_line() {
        let status = |e: DashboardError| error_response(&e);
        assert_eq!(
            status(DashboardError::BadRequest("x".into())).0,
            "400 Bad Request"
        );
        assert_eq!(
            status(DashboardError::NotFound("x".into())).0,
            "404 Not Found"
        );
        assert_eq!(
            status(DashboardError::Conflict("x".into())).0,
            "409 Conflict"
        );
        let (line, body) = status(DashboardError::ConfigChanged {
            message: "changed".into(),
            etag: "abc".into(),
        });
        assert_eq!(line, "409 Conflict");
        assert_eq!(
            body,
            serde_json::json!({ "error": "changed", "etag": "abc" })
        );
        let (line, body) = status(DashboardError::Unprocessable(Vec::new()));
        assert_eq!(line, "422 Unprocessable Entity");
        assert_eq!(body["error"], "not saved: ");
        assert_eq!(
            status(DashboardError::Unavailable("busy".into())),
            (
                "503 Service Unavailable",
                serde_json::json!({ "error": "busy" })
            )
        );
        let (line, body) = status(DashboardError::CliMissing {
            fix: "install it".into(),
        });
        assert_eq!(line, "503 Service Unavailable");
        assert_eq!(body["fix"], "install it");
        for (kind, line, unparseable) in [
            (AgentRefusal::UnknownAgent, "404 Not Found", false),
            (AgentRefusal::BadOption, "400 Bad Request", false),
            (AgentRefusal::Unavailable, "409 Conflict", false),
            (AgentRefusal::Unparseable, "409 Conflict", true),
            (AgentRefusal::Failed, "500 Internal Server Error", false),
        ] {
            let (got, body) = status(DashboardError::AgentRefused {
                kind,
                message: "m".into(),
            });
            assert_eq!(got, line);
            assert_eq!(
                body,
                serde_json::json!({ "error": "m", "unparseable": unparseable })
            );
        }
        let (line, body) = status(DashboardError::Internal("boom".into()));
        assert_eq!(line, "500 Internal Server Error");
        assert_eq!(body, serde_json::json!({ "error": "boom" }));
    }

    /// A `%` immediately followed by a literal (not percent-encoded)
    /// multi-byte UTF-8 character must not panic.
    ///
    /// The request is read with `String::from_utf8_lossy`, so a query target
    /// like `/api/document?id=%€` reaches `url_decode` as `%€` — `%` (one
    /// byte) then `€` (three bytes: 0xE2 0x82 0xAC). `i + 3` then lands one
    /// byte inside `€`, which is not a char boundary, and slicing across it
    /// panicked the connection thread before the char-boundary guard was
    /// added. A bad escape is treated as a literal `%`, exactly like the
    /// existing not-valid-hex case, so the euro sign itself must survive
    /// intact in the output.
    #[test]
    fn url_decode_does_not_panic_on_a_percent_before_a_multibyte_char() {
        assert_eq!(url_decode("%€"), "%€");
        // The panicking byte offset sits one further in when there is a
        // normal percent-escape ahead of it too.
        assert_eq!(url_decode("a%20%€b"), "a %€b");
    }

    #[test]
    fn the_graph_query_defaults_min_docs_to_two_and_reads_an_explicit_value() {
        assert_eq!(min_docs(""), 2);
        assert_eq!(min_docs("min_docs=x"), 2);
        assert_eq!(min_docs("min_docs=1"), 1);
        assert_eq!(min_docs("a=b&min_docs=5"), 5);
    }
}

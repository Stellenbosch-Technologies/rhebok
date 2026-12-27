# The dashboard server

**The dashboard answers only requests whose `Host` names it.** `receive()` in
`src/interfaces/http/request.rs` calls `host_allowed` on every request, before routing and
before a POST body is read. It serves exactly one `Host` header naming
`127.0.0.1`, `localhost` or `[::1]` with the port the listener is bound to,
in any case (a bare name only on port 80). Anything else, a missing `Host`
included, gets `421 Misdirected Request`. This is the DNS-rebinding defence.
The `Origin` check covers POSTs only and lets a request with no `Origin`
through, so without the `Host` check a rebinding page could read every GET
route: search excerpts, memories, the graph and the config. An SSH tunnel
cannot change headers, so it must use the dashboard's own port at both ends;
a different local port gets 421 on every request. A reverse proxy must
rewrite `Host` to `127.0.0.1:<port>`, and must also rewrite `Origin` to
`http://127.0.0.1:<port>` or drop it, because `origin_allowed` answers 409
to every POST whose `Origin` is not the dashboard's own. The Vite dev
proxy targets `127.0.0.1:7331` and its `changeOrigin` rewrites `Host` only,
so through `npm run dev`, with the dashboard on `--port 7331`, the GET routes
work and every POST gets 409, since the browser sends
`Origin: http://localhost:5173`.
`a_request_naming_another_host_is_refused_on_every_route_and_this_dashboards_names_are_served`
and `a_post_naming_another_host_is_refused_without_waiting_for_its_body`
(`tests/dashboard.rs`) pin it, and every raw-HTTP helper in that file sends
`Host: {addr}`.

**Every read in the dashboard's request handler retries `EINTR`.** `receive()`
sets a read timeout on each connection, and on Linux a `recv` on a socket with
`SO_RCVTIMEO` is never restarted after a signal handler runs: it fails with
`EINTR` even under `SA_RESTART` (signal(7)). `/api/install` starts child
processes, and while it does, a handled signal reaches the dashboard. It used
to treat any read error as the end of the request, so a request whose handler
thread was waiting in `read` at that moment was closed with no response. This
was the flaky Health-tab e2e test: about 1 run in 20 to 40 on Linux CI, never on
macOS. In a container, 300 to 1,500 Health bursts against the real binary failed
3 or 4 times in 10,500 requests, every one a read failing with `EINTR`; with
`read_retrying` it failed 0 times, and without `/api/install` in the burst no
read was interrupted at all. Which signal it is was not pinned: the dashboard's
only handlers are glibc's signal 33 and Rust's SIGSEGV and SIGBUS ones. Any new
read in `receive()` goes through `read_retrying`.
`a_read_interrupted_by_a_signal_is_retried_and_the_request_arrives_whole`
(`src/interfaces/http/request.rs`) pins it.

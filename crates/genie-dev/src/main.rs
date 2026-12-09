//! Development-only bridge. Serves `genie-core` commands over HTTP on 127.0.0.1 so the UI can be
//! opened in a browser (`npm run dev`) and driven by automated checks. It is a separate binary and
//! is never part of the installed app, which talks to the core through Tauri instead.
//!
//! POST /api/<command> with a JSON body of arguments returns `{"ok": ...}` or `{"error": "..."}`.

use genie_core::Genie;
use serde_json::{Value, json};
use tiny_http::{Header, Method, Response, Server};

fn main() {
    let address = "127.0.0.1:1430";
    let export_dir = std::env::temp_dir().join("pcgenesisgenie-dev-exports");
    // Starts empty, as the installed app does. `--fixture` (or GENIE_DEV_FIXTURE=1) starts on the invented test
    // district instead, to look at the screens with something in them.
    let genie = if std::env::var("GENIE_DEV_FIXTURE").is_ok() || std::env::args().any(|a| a == "--fixture") { Genie::sample() } else { Genie::new() }.with_export_dir(&export_dir);
    let server = Server::http(address).expect("bind 127.0.0.1:1430");
    println!("genie-dev listening on http://{address} (import files go to {})", export_dir.display());

    for mut request in server.incoming_requests() {
        let reply = match (request.method(), request.url().strip_prefix("/api/")) {
            (Method::Post, Some(command)) => {
                let command = command.to_string();
                let mut body = String::new();
                let _ = request.as_reader().read_to_string(&mut body);
                let args: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
                match genie.dispatch(&command, args) {
                    Ok(value) => json!({ "ok": value }),
                    Err(message) => json!({ "error": message }),
                }
            }
            _ => json!({ "error": "POST /api/<command>" }),
        };
        let header = Header::from_bytes(&b"Content-Type"[..], &b"application/json"[..]).unwrap();
        let _ = request.respond(Response::from_string(reply.to_string()).with_header(header));
    }
}

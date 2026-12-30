//! The app's end of the pipe: one JSON request line per connection, one JSON
//! response line back.

use super::{gitworkflow, pipe, tools, Request, Response};
use std::io::{Error, Result};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};

const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// A tool makes a handful of Graph calls at most. The bridge waits for the
/// answer without a limit of its own, so there always has to be one.
const TOOL_TIMEOUT: Duration = Duration::from_secs(90);
const MAX_REQUEST: usize = 1024 * 1024;

pub fn start() {
    tauri::async_runtime::spawn(serve());
}

async fn serve() {
    let name = pipe::name();
    // `first` makes a name that is already taken fail here, instead of joining
    // someone else's pipe. That is also a second copy of this app: keep
    // trying, so it takes over once the first one closes.
    let mut server = open(&name, true).await;
    loop {
        let connected = server.connect().await.is_ok();
        let next = open(&name, false).await;
        let client = std::mem::replace(&mut server, next);
        if connected {
            tauri::async_runtime::spawn(handle(client));
        }
    }
}

async fn open(name: &str, first: bool) -> NamedPipeServer {
    let mut wait = Duration::from_millis(200);
    loop {
        match create(name, first) {
            Ok(server) => return server,
            Err(e) => {
                eprintln!("[be-mail] could not open the MCP pipe: {e}");
                tokio::time::sleep(wait).await;
                wait = (wait * 2).min(Duration::from_secs(30));
            }
        }
    }
}

fn create(name: &str, first: bool) -> Result<NamedPipeServer> {
    // Without the DACL every account on the PC could open the pipe, so then
    // there is no pipe at all.
    let mut security = pipe::PipeSecurity::for_this_user()
        .ok_or_else(|| Error::other("no security descriptor for this user"))?;
    // SAFETY: the pointer is to a valid SECURITY_ATTRIBUTES that outlives the
    // call; Windows copies the descriptor into the pipe.
    unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .create_with_security_attributes_raw(name, security.as_ptr())
    }
}

async fn handle(mut pipe: NamedPipeServer) {
    let request = match tokio::time::timeout(READ_TIMEOUT, read_line(&mut pipe)).await {
        Ok(Some(line)) => serde_json::from_slice::<Request>(&line).ok(),
        _ => None,
    };
    let Some(request) = request else {
        let _ = pipe.disconnect();
        return;
    };
    let response = match request.app.as_deref() {
        None => for_ai(request).await,
        Some(gitworkflow::APP) => tokio::select! {
            response = for_gitworkflow(request) => response,
            // It waits for a mail most of the time. Once it hung up, one that
            // is sent now must not disappear into this pipe.
            () = hung_up(&mut pipe) => {
                let _ = pipe.disconnect();
                return;
            }
        },
        Some(other) => Response { ok: false, text: format!("Unknown app: {other}"), code: Some("unknown".into()) },
    };
    let mut line = serde_json::to_vec(&response).unwrap_or_default();
    line.push(b'\n');
    if pipe.write_all(&line).await.is_ok() {
        let _ = pipe.flush().await;
        // Disconnecting drops what the client has not read yet, so wait until
        // it hangs up.
        let _ = tokio::time::timeout(READ_TIMEOUT, hung_up(&mut pipe)).await;
    }
    let _ = pipe.disconnect();
}

/// Ends when the other side does. It has nothing more to say by now, so
/// whatever still comes in is dropped.
async fn hung_up(pipe: &mut NamedPipeServer) {
    let mut sink = [0u8; 64];
    while matches!(pipe.read(&mut sink).await, Ok(n) if n > 0) {}
}

const TOO_LONG: &str = "BE-Mail took too long to answer. Try again.";

async fn for_ai(request: Request) -> Response {
    let result = tokio::time::timeout(TOOL_TIMEOUT, tools::call(&request.tool, request.args))
        .await
        .unwrap_or_else(|_| Err(TOO_LONG.into()));
    match result {
        Ok(text) => Response { ok: true, text, code: None },
        Err(text) => Response { ok: false, text, code: None },
    }
}

async fn for_gitworkflow(request: Request) -> Response {
    let result = tokio::time::timeout(TOOL_TIMEOUT, gitworkflow::call(&request.tool, request.args))
        .await
        .unwrap_or_else(|_| Err(gitworkflow::Refusal { code: "failed", text: TOO_LONG.into() }));
    match result {
        Ok(value) => Response { ok: true, text: value.to_string(), code: None },
        Err(e) => Response { ok: false, text: e.text, code: Some(e.code.into()) },
    }
}

async fn read_line(pipe: &mut NamedPipeServer) -> Option<Vec<u8>> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 8192];
    loop {
        let n = pipe.read(&mut chunk).await.ok().filter(|n| *n > 0)?;
        buffer.extend_from_slice(&chunk[..n]);
        if let Some(end) = buffer.iter().position(|b| *b == b'\n') {
            buffer.truncate(end);
            return Some(buffer);
        }
        if buffer.len() > MAX_REQUEST {
            return None;
        }
    }
}

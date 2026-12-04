use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::Duration;

use serde_json::Value;

const HOOK_FILE_NAME: &str = "fun-copilot-mobile-approval.json";
const HOOK_DECISION_TIMEOUT: Duration = Duration::from_secs(280);

/// Decision returned to Copilot CLI's `permissionRequest` hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PermissionDecision {
    Allow,
    Deny(String),
    /// Fall through to Copilot CLI's own rules / terminal prompt (`{}`).
    Passthrough,
}

impl PermissionDecision {
    pub fn to_hook_json(&self) -> String {
        match self {
            Self::Allow => r#"{"permissionDecision":"allow"}"#.to_string(),
            Self::Deny(reason) => serde_json::json!({
                "permissionDecision": "deny",
                "permissionDecisionReason": reason,
            })
            .to_string(),
            Self::Passthrough => "{}".to_string(),
        }
    }
}

/// UI-friendly snapshot of a pending `permissionRequest` hook event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HookApprovalSnapshot {
    pub id: u64,
    pub tool_name: String,
    pub headline: String,
    pub details: String,
    pub cwd: String,
}

struct PendingHookApproval {
    snapshot: HookApprovalSnapshot,
    responder: mpsc::Sender<PermissionDecision>,
}

/// Local loopback HTTP bridge that receives structured `permissionRequest` hook events
/// from Copilot CLI sessions launched inside `fun-copilot-cli`.
pub struct HookBridge {
    addr: String,
    mobile_mode: Arc<AtomicBool>,
    pending: Arc<Mutex<VecDeque<PendingHookApproval>>>,
}

impl HookBridge {
    pub fn start(egui_ctx: Option<egui::Context>, initial_mobile_mode: bool) -> Option<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").ok()?;
        let addr = listener.local_addr().ok()?.to_string();
        let mobile_mode = Arc::new(AtomicBool::new(initial_mobile_mode));
        let pending: Arc<Mutex<VecDeque<PendingHookApproval>>> =
            Arc::new(Mutex::new(VecDeque::new()));
        let next_id = Arc::new(AtomicU64::new(1));

        let mobile_clone = Arc::clone(&mobile_mode);
        let pending_clone = Arc::clone(&pending);
        let next_id_clone = Arc::clone(&next_id);

        let _ = thread::Builder::new()
            .name("fun-copilot-hook-bridge".to_string())
            .spawn(move || {
                for stream in listener.incoming().flatten() {
                    let mobile = Arc::clone(&mobile_clone);
                    let queue = Arc::clone(&pending_clone);
                    let id_gen = Arc::clone(&next_id_clone);
                    let ctx = egui_ctx.clone();
                    let _ = thread::Builder::new()
                        .name("fun-copilot-hook-req".to_string())
                        .spawn(move || {
                            handle_http_connection(stream, &mobile, &queue, &id_gen, ctx.as_ref());
                        });
                }
            });

        Some(Self {
            addr,
            mobile_mode,
            pending,
        })
    }

    pub fn addr(&self) -> &str {
        &self.addr
    }

    pub fn set_mobile_mode(&self, enabled: bool) {
        self.mobile_mode.store(enabled, Ordering::Relaxed);
        if !enabled {
            // Never leave a blocked hook hanging when switching back to Desktop Mode
            if let Ok(mut guard) = self.pending.lock() {
                while let Some(item) = guard.pop_front() {
                    let _ = item.responder.send(PermissionDecision::Passthrough);
                }
            }
        }
    }

    pub fn front_snapshot(&self) -> Option<(HookApprovalSnapshot, usize)> {
        let guard = self.pending.lock().ok()?;
        let front = guard.front()?;
        Some((front.snapshot.clone(), guard.len()))
    }

    pub fn resolve(&self, id: u64, decision: PermissionDecision) {
        if let Ok(mut guard) = self.pending.lock()
            && let Some(pos) = guard.iter().position(|item| item.snapshot.id == id)
            && let Some(item) = guard.remove(pos)
        {
            let _ = item.responder.send(decision);
        }
    }
}

/// Installs (or refreshes) `~/.copilot/hooks/fun-copilot-mobile-approval.json` so Copilot CLI
/// sessions launched inside `fun-copilot-cli` forward `permissionRequest` events to our local bridge.
/// Outside `fun-copilot-cli` (`FUN_COPILOT_HOOK_ADDR` unset), the hook immediately prints `{}` in <1ms.
pub fn ensure_copilot_hook_installed() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or_else(|| "无法获取 HOME 目录".to_string())?;
    let hooks_dir = PathBuf::from(home).join(".copilot").join("hooks");
    std::fs::create_dir_all(&hooks_dir).map_err(|e| format!("创建 hooks 目录失败：{e}"))?;
    let hook_path = hooks_dir.join(HOOK_FILE_NAME);
    let desired = hook_config_json();
    if std::fs::read_to_string(&hook_path).ok().as_deref() != Some(desired.as_str()) {
        std::fs::write(&hook_path, desired).map_err(|e| format!("写入 hook 配置失败：{e}"))?;
    }
    Ok(hook_path)
}

fn hook_config_json() -> String {
    let bash_cmd = concat!(
        "if [ -n \"$FUN_COPILOT_HOOK_ADDR\" ]; then ",
        "curl -sS --max-time 290 -X POST -H 'Content-Type: application/json' ",
        "--data-binary @- \"http://$FUN_COPILOT_HOOK_ADDR/permission-request\" ",
        "2>/dev/null || printf '{}'; ",
        "else printf '{}'; fi"
    );
    serde_json::to_string_pretty(&serde_json::json!({
        "version": 1,
        "hooks": {
            "permissionRequest": [
                {
                    "type": "command",
                    "bash": bash_cmd,
                    "timeoutSec": 300
                }
            ]
        }
    }))
    .unwrap_or_else(|_| "{}".to_string())
}

fn handle_http_connection(
    mut stream: TcpStream,
    mobile_mode: &AtomicBool,
    pending: &Mutex<VecDeque<PendingHookApproval>>,
    next_id: &AtomicU64,
    egui_ctx: Option<&egui::Context>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));

    let Some((path, body)) = read_http_request(&stream) else {
        let _ = write_http_json(&mut stream, "{}");
        return;
    };

    if path != "/permission-request" || !mobile_mode.load(Ordering::Relaxed) {
        let _ = write_http_json(&mut stream, "{}");
        return;
    }

    let id = next_id.fetch_add(1, Ordering::Relaxed);
    let Some(snapshot) = parse_permission_payload(id, &body) else {
        let _ = write_http_json(&mut stream, "{}");
        return;
    };

    let (tx, rx) = mpsc::channel();
    if let Ok(mut guard) = pending.lock() {
        guard.push_back(PendingHookApproval {
            snapshot,
            responder: tx,
        });
    } else {
        let _ = write_http_json(&mut stream, "{}");
        return;
    }

    if let Some(ctx) = egui_ctx {
        ctx.request_repaint();
    }

    let decision = rx
        .recv_timeout(HOOK_DECISION_TIMEOUT)
        .unwrap_or(PermissionDecision::Passthrough);

    // Clean up if timed out while still queued
    if let Ok(mut guard) = pending.lock()
        && let Some(pos) = guard.iter().position(|item| item.snapshot.id == id)
    {
        guard.remove(pos);
    }

    let _ = write_http_json(&mut stream, &decision.to_hook_json());
}

fn read_http_request(stream: &TcpStream) -> Option<(String, Vec<u8>)> {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).ok()? == 0 {
        return None;
    }
    let path = request_line.split_whitespace().nth(1)?.to_string();

    let mut content_length = 0usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).ok()? == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            break;
        }
        if let Some((name, val)) = trimmed.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
            && let Ok(n) = val.trim().parse::<usize>()
        {
            content_length = n.min(256 * 1024);
        }
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader.read_exact(&mut body).ok()?;
    }
    Some((path, body))
}

fn write_http_json(stream: &mut TcpStream, json_body: &str) -> std::io::Result<()> {
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
        json_body.len(),
        json_body
    );
    stream.write_all(response.as_bytes())?;
    stream.flush()
}

/// Parses Copilot CLI's `permissionRequest` hook JSON payload into a clean mobile display card.
pub fn parse_permission_payload(id: u64, body: &[u8]) -> Option<HookApprovalSnapshot> {
    let val: Value = serde_json::from_slice(body).ok()?;
    let tool_name = val
        .get("toolName")
        .or_else(|| val.get("tool_name"))
        .and_then(Value::as_str)
        .unwrap_or("tool")
        .to_string();
    let cwd = val
        .get("cwd")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();

    let raw_args = val.get("toolArgs").or_else(|| val.get("tool_input"));
    let parsed_args: Option<Value> = match raw_args {
        Some(Value::String(s)) => serde_json::from_str::<Value>(s).ok().or_else(|| Some(Value::String(s.clone()))),
        Some(other) => Some(other.clone()),
        None => None,
    };

    let (headline, details) = summarize_tool_args(&tool_name, parsed_args.as_ref());

    Some(HookApprovalSnapshot {
        id,
        tool_name,
        headline,
        details,
        cwd,
    })
}

fn summarize_tool_args(tool_name: &str, args: Option<&Value>) -> (String, String) {
    let Some(args) = args else {
        return (format!("请求调用 {tool_name}"), String::new());
    };

    if let Some(obj) = args.as_object() {
        // Shell / bash command
        if let Some(cmd) = obj.get("command").and_then(Value::as_str) {
            let desc = obj
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or("执行终端命令");
            return (desc.to_string(), cmd.to_string());
        }
        // File edit / create / view
        if let Some(path) = obj.get("path").and_then(Value::as_str) {
            return (format!("{tool_name}: {path}"), pretty_args_preview(args));
        }
        // URL fetch
        if let Some(url) = obj.get("url").and_then(Value::as_str) {
            return (format!("访问链接: {url}"), pretty_args_preview(args));
        }
    }

    (format!("请求调用 {tool_name}"), pretty_args_preview(args))
}

fn pretty_args_preview(args: &Value) -> String {
    let text = match args {
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    };
    const MAX_CHARS: usize = 1200;
    if text.chars().count() > MAX_CHARS {
        let truncated: String = text.chars().take(MAX_CHARS).collect();
        format!("{truncated}\n…")
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_permission_payload_extracts_bash_command_and_description() {
        let payload = serde_json::json!({
            "sessionId": "abc-123",
            "cwd": "/Users/sm4884/AIProjects/wave-native",
            "toolName": "bash",
            "toolArgs": "{\"command\":\"git status\",\"description\":\"Check repo status\"}"
        });
        let snap = parse_permission_payload(1, payload.to_string().as_bytes())
            .expect("should parse bash payload");
        assert_eq!(snap.tool_name, "bash");
        assert_eq!(snap.headline, "Check repo status");
        assert_eq!(snap.details, "git status");
        assert_eq!(snap.cwd, "/Users/sm4884/AIProjects/wave-native");
    }

    #[test]
    fn hook_bridge_queues_in_mobile_mode_and_passes_through_in_desktop_mode() {
        let bridge = HookBridge::start(None, true).expect("bridge should bind loopback");
        let addr = bridge.addr().to_string();

        // 1. Mobile mode: POST blocks until UI calls resolve()
        let client_addr = addr.clone();
        let client = thread::spawn(move || {
            let body = r#"{"toolName":"bash","toolArgs":{"command":"cargo test","description":"Run tests"},"cwd":"/tmp"}"#;
            let mut stream = TcpStream::connect(&client_addr).expect("connect");
            let req = format!(
                "POST /permission-request HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
                body.len(),
                body
            );
            stream.write_all(req.as_bytes()).expect("write");
            let mut resp = String::new();
            stream.read_to_string(&mut resp).expect("read");
            resp
        });

        // Wait briefly for the request to enter the queue
        let mut seen = None;
        for _ in 0..40 {
            if let Some((snap, count)) = bridge.front_snapshot() {
                seen = Some((snap, count));
                break;
            }
            thread::sleep(Duration::from_millis(15));
        }
        let (snap, count) = seen.expect("mobile mode should queue hook approval");
        assert_eq!(count, 1);
        assert_eq!(snap.tool_name, "bash");
        assert_eq!(snap.details, "cargo test");

        bridge.resolve(snap.id, PermissionDecision::Allow);
        let resp = client.join().expect("client thread");
        assert!(resp.contains(r#"{"permissionDecision":"allow"}"#));

        // 2. Desktop mode: immediately returns {} without queuing
        bridge.set_mobile_mode(false);
        let body = r#"{"toolName":"bash","toolArgs":{"command":"ls"}}"#;
        let mut stream = TcpStream::connect(&addr).expect("connect");
        let req = format!(
            "POST /permission-request HTTP/1.1\r\nHost: localhost\r\nContent-Length: {}\r\n\r\n{}",
            body.len(),
            body
        );
        stream.write_all(req.as_bytes()).expect("write");
        let mut resp = String::new();
        stream.read_to_string(&mut resp).expect("read");
        assert!(resp.ends_with("\r\n\r\n{}"));
        assert!(bridge.front_snapshot().is_none());
    }
}

//! H-016: testes do servidor MCP (`litegif mcp`) com adaptadores simulados e ponta a ponta via stdio.

use std::env;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use litegif_app::mcp::{McpServer, SUPPORTED_PROTOCOL_VERSIONS};
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::models::CaptureRect;
use litegif_core::session::SessionManager;
use litegif_core::RgbaImage;
use litegif_platform::{
    ClipboardAdapter, MonitorInfo, PermissionChecker, RecordingController, ScreenCapturer,
    WindowInfo, WindowProvider,
};
use serde_json::{json, Value};

static SEQ: AtomicU64 = AtomicU64::new(1);

struct Sandbox(PathBuf);

impl Sandbox {
    fn new(tag: &str) -> Self {
        let root = env::temp_dir().join(format!(
            "litegif-mcp-test-{tag}-{}-{}",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self(root)
    }
    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct FakeCapturer;

impl ScreenCapturer for FakeCapturer {
    fn list_monitors(&self) -> Result<Vec<MonitorInfo>> {
        Ok(vec![
            MonitorInfo {
                id: 1,
                name: "Primary".into(),
                rect: CaptureRect {
                    x: 0,
                    y: 0,
                    width: 1600,
                    height: 900,
                },
                is_primary: true,
                scale_factor_milli: 1250,
            },
            MonitorInfo {
                id: 2,
                name: "Side".into(),
                rect: CaptureRect {
                    x: 1600,
                    y: 0,
                    width: 800,
                    height: 600,
                },
                is_primary: false,
                scale_factor_milli: 1000,
            },
        ])
    }

    fn capture_rect(&mut self, rect: CaptureRect) -> Result<RgbaImage> {
        let mut img = RgbaImage::new(rect.width.max(16), rect.height.max(16));
        for (x, y, px) in img.enumerate_pixels_mut() {
            *px = [(x % 251) as u8, (y % 241) as u8, 90, 255].into();
        }
        Ok(img)
    }
}

struct FakeWindows;

impl WindowProvider for FakeWindows {
    fn list_windows(&self) -> Result<Vec<WindowInfo>> {
        Ok(vec![WindowInfo {
            id: 42,
            title: "Browser".into(),
            rect: CaptureRect {
                x: 100,
                y: 80,
                width: 320,
                height: 200,
            },
        }])
    }

    fn window_rect(&self, window_id: u64) -> Result<CaptureRect> {
        if window_id == 42 {
            Ok(CaptureRect {
                x: 100,
                y: 80,
                width: 320,
                height: 200,
            })
        } else {
            Err(LiteGifError::new("error.capture.failed", "window gone"))
        }
    }
}

struct Allow(bool);

impl PermissionChecker for Allow {
    fn has_screen_recording_permission(&self) -> bool {
        self.0
    }
}

#[derive(Clone, Default)]
struct SpyClipboard(Arc<Mutex<Vec<PathBuf>>>);

impl ClipboardAdapter for SpyClipboard {
    fn copy_gif_file(&self, gif_path: &Path) -> Result<()> {
        assert!(gif_path.is_file());
        self.0.lock().unwrap().push(gif_path.to_path_buf());
        Ok(())
    }
}

fn server(sandbox: &Sandbox, permission: bool) -> (McpServer, SpyClipboard) {
    let manager = SessionManager::new(sandbox.path().join("sessions")).unwrap();
    let controller = RecordingController::new(
        Box::new(FakeCapturer),
        Box::new(FakeWindows),
        Box::new(Allow(permission)),
        manager,
    );
    let spy = SpyClipboard::default();
    (McpServer::new(controller, Box::new(spy.clone())), spy)
}

fn rpc(server: &mut McpServer, id: u64, method: &str, params: Value) -> Value {
    let msg = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    let reply = server
        .handle_message(&msg.to_string())
        .expect("request needs a reply");
    assert!(!reply.contains('\n'), "replies must be single-line JSON");
    let value: Value = serde_json::from_str(&reply).unwrap();
    assert_eq!(value["jsonrpc"], "2.0");
    assert_eq!(value["id"], json!(id));
    value
}

fn call(server: &mut McpServer, name: &str, args: Value) -> Value {
    let reply = rpc(
        server,
        99,
        "tools/call",
        json!({"name": name, "arguments": args}),
    );
    assert!(
        reply.get("error").is_none(),
        "unexpected protocol error: {reply}"
    );
    reply["result"].clone()
}

fn assert_tool_ok(result: &Value) {
    assert_eq!(result["isError"], json!(false), "tool failed: {result}");
}

fn assert_tool_error(result: &Value, needle: &str) {
    assert_eq!(
        result["isError"],
        json!(true),
        "expected tool error: {result}"
    );
    let text = result["content"][0]["text"].as_str().unwrap();
    assert!(text.contains(needle), "{text:?} should mention {needle:?}");
}

#[test]
fn handshake_negotiates_version_and_follows_json_rpc_rules() {
    let sb = Sandbox::new("handshake");
    let (mut srv, _) = server(&sb, true);

    let init = rpc(
        &mut srv,
        1,
        "initialize",
        json!({
            "protocolVersion": "2025-03-26",
            "capabilities": {},
            "clientInfo": {"name": "test", "version": "1"}
        }),
    );
    assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(init["result"]["serverInfo"]["name"], "litegif");
    assert_eq!(
        init["result"]["serverInfo"]["version"],
        litegif_core::VERSION
    );
    assert!(init["result"]["capabilities"]["tools"].is_object());
    assert!(init["result"]["instructions"]
        .as_str()
        .unwrap()
        .contains("record"));

    let future = rpc(
        &mut srv,
        2,
        "initialize",
        json!({"protocolVersion": "2099-01-01"}),
    );
    assert_eq!(
        future["result"]["protocolVersion"],
        SUPPORTED_PROTOCOL_VERSIONS[0]
    );

    assert!(srv
        .handle_message(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#)
        .is_none());
    assert!(srv
        .handle_message(r#"{"jsonrpc":"2.0","id":7,"result":{}}"#)
        .is_none());
    assert_eq!(rpc(&mut srv, 3, "ping", json!({}))["result"], json!({}));
    assert_eq!(
        rpc(&mut srv, 4, "resources/list", json!({}))["error"]["code"],
        -32601
    );

    let parse: Value = serde_json::from_str(&srv.handle_message("{not json").unwrap()).unwrap();
    assert_eq!(parse["error"]["code"], -32700);
    assert_eq!(parse["id"], Value::Null);
    let batch: Value = serde_json::from_str(&srv.handle_message("[]").unwrap()).unwrap();
    assert_eq!(batch["error"]["code"], -32600);

    let unknown = rpc(&mut srv, 5, "tools/call", json!({"name": "format_disk"}));
    assert_eq!(unknown["error"]["code"], -32602);
}

#[test]
fn tools_list_describes_every_tool_with_an_object_schema() {
    let sb = Sandbox::new("list");
    let (mut srv, _) = server(&sb, true);
    let tools = rpc(&mut srv, 1, "tools/list", json!({}))["result"]["tools"].clone();
    let names: Vec<&str> = tools
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "list_capture_targets",
            "screenshot",
            "record",
            "export_gif",
            "copy_gif_to_clipboard",
            "list_sessions",
            "discard_session"
        ]
    );
    for tool in tools.as_array().unwrap() {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
        assert!(!tool["description"].as_str().unwrap().is_empty());
    }
    let export = &tools[3]["inputSchema"];
    assert_eq!(export["required"], json!(["session_id", "output_path"]));
}

#[test]
fn list_targets_and_screenshot_expose_physical_coordinates() {
    let sb = Sandbox::new("targets");
    let (mut srv, _) = server(&sb, true);

    let targets = call(&mut srv, "list_capture_targets", json!({}));
    assert_tool_ok(&targets);
    let data = &targets["structuredContent"];
    assert_eq!(data["monitors"].as_array().unwrap().len(), 2);
    assert_eq!(data["monitors"][0]["scale_factor"], 1.25);
    assert_eq!(data["windows"][0]["id"], 42);
    assert_eq!(data["windows"][0]["rect"]["width"], 320);

    let shot = call(&mut srv, "screenshot", json!({"max_width": 400}));
    assert_tool_ok(&shot);
    assert_eq!(shot["content"][0]["type"], "image");
    assert_eq!(shot["content"][0]["mimeType"], "image/png");
    let b64 = shot["content"][0]["data"].as_str().unwrap();
    assert!(b64.starts_with("iVBORw0KGgo"), "PNG signature in base64");
    assert_eq!(
        shot["structuredContent"]["image_size"],
        json!({"width": 400, "height": 225})
    );
    assert_eq!(shot["structuredContent"]["image_to_screen_scale"], 4.0);

    let win = call(
        &mut srv,
        "screenshot",
        json!({"target": "window", "window_id": 42}),
    );
    assert_tool_ok(&win);
    assert_eq!(win["structuredContent"]["rect"]["x"], 100);

    let side = call(
        &mut srv,
        "screenshot",
        json!({"target": "screen", "monitor_id": 2}),
    );
    assert_eq!(side["structuredContent"]["rect"]["x"], 1600);

    assert_tool_error(
        &call(
            &mut srv,
            "screenshot",
            json!({"target": "window", "window_id": 7}),
        ),
        "window not found",
    );
    assert_tool_error(
        &call(
            &mut srv,
            "screenshot",
            json!({"target": "area", "x": 0, "y": 0, "width": 4, "height": 4}),
        ),
        "16x16",
    );
}

#[test]
fn record_export_with_cuts_and_annotations_then_copy_and_discard() {
    let sb = Sandbox::new("flow");
    let (mut srv, spy) = server(&sb, true);

    let rec = call(
        &mut srv,
        "record",
        json!({
            "target": "area", "x": 10, "y": 20, "width": 160, "height": 120,
            "duration_seconds": 1.0, "fps": 20
        }),
    );
    assert_tool_ok(&rec);
    let session_id = rec["structuredContent"]["session_id"]
        .as_str()
        .unwrap()
        .to_owned();
    let frames = rec["structuredContent"]["frames"].as_u64().unwrap();
    assert!(frames >= 5, "expected several frames, got {frames}");
    assert_eq!(rec["structuredContent"]["width"], 160);
    let duration = rec["structuredContent"]["duration_ms"].as_u64().unwrap();

    let dest = sb.path().join("out").join("demo.v1");
    let export = call(
        &mut srv,
        "export_gif",
        json!({
            "session_id": session_id,
            "output_path": dest.to_string_lossy(),
            "quality": "light",
            "fps": 10,
            "trim_start_ms": 0,
            "trim_end_ms": duration,
            "cuts": [{"start_ms": duration / 4, "end_ms": duration / 2}],
            "annotations": [
                {"type": "text", "text": "Clique aqui", "color": "yellow", "x1": 10, "y1": 10, "x2": 120, "y2": 40},
                {"type": "arrow", "color": "red", "x1": 150, "y1": 110, "x2": 80, "y2": 60, "start_ms": 0, "end_ms": duration / 3},
                {"type": "rect", "color": "blue", "x1": 20, "y1": 50, "x2": 140, "y2": 100}
            ]
        }),
    );
    assert_tool_ok(&export);
    let saved = PathBuf::from(export["structuredContent"]["path"].as_str().unwrap());
    assert_eq!(saved, sb.path().join("out").join("demo.v1.gif"));
    let bytes = fs::read(&saved).unwrap();
    assert!(bytes.starts_with(b"GIF89a"));
    assert_eq!(export["structuredContent"]["bytes"], json!(bytes.len()));
    assert_eq!(export["structuredContent"]["annotations"], 3);
    assert!(export["structuredContent"]["duration_ms"].as_u64().unwrap() < duration);

    let copied = call(
        &mut srv,
        "copy_gif_to_clipboard",
        json!({"session_id": session_id}),
    );
    assert_tool_ok(&copied);
    assert_eq!(spy.0.lock().unwrap().len(), 1);

    let sessions = call(&mut srv, "list_sessions", json!({}));
    assert_eq!(
        sessions["structuredContent"]["sessions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    let session_dir = sb.path().join("sessions");
    assert!(fs::read_dir(&session_dir).unwrap().next().is_some());
    assert_tool_ok(&call(
        &mut srv,
        "discard_session",
        json!({"session_id": session_id}),
    ));
    assert_eq!(srv.session_count(), 0);
    assert!(
        fs::read_dir(&session_dir).unwrap().next().is_none(),
        "frames removed"
    );
    assert_tool_error(
        &call(
            &mut srv,
            "export_gif",
            json!({"session_id": session_id, "output_path": saved.to_string_lossy()}),
        ),
        "unknown session_id",
    );
}

#[test]
fn invalid_arguments_and_denied_permission_become_tool_errors() {
    let sb = Sandbox::new("errors");
    let (mut srv, _) = server(&sb, true);
    let rec = call(
        &mut srv,
        "record",
        json!({"duration_seconds": 0.5, "fps": 10, "target": "window", "window_id": 42}),
    );
    assert_tool_ok(&rec);
    let id = rec["structuredContent"]["session_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let cases = [
        (
            "record",
            json!({"duration_seconds": 120}),
            "duration_seconds",
        ),
        ("record", json!({"fps": 0}), "fps"),
        ("record", json!({"target": "galaxy"}), "target must be"),
        (
            "export_gif",
            json!({"session_id": id, "output_path": "relative.gif"}),
            "absolute",
        ),
        (
            "export_gif",
            json!({"session_id": id, "output_path": abs("q.gif"), "quality": "ultra"}),
            "quality",
        ),
        (
            "export_gif",
            json!({"session_id": id, "output_path": abs("q.gif"), "fps": 7}),
            "fps must be one of",
        ),
        (
            "export_gif",
            json!({"session_id": id, "output_path": abs("q.gif"),
            "annotations": [{"type": "text", "x1": 0, "y1": 0, "x2": 10, "y2": 10}]}),
            "text",
        ),
        (
            "export_gif",
            json!({"session_id": id, "output_path": abs("q.gif"),
            "annotations": [{"type": "rect", "color": "purple", "x1": 0, "y1": 0, "x2": 10, "y2": 10}]}),
            "color",
        ),
        (
            "export_gif",
            json!({"session_id": id, "output_path": abs("q.gif"), "cuts": "all"}),
            "cuts",
        ),
        ("discard_session", json!({}), "session_id"),
    ];
    for (tool, args, needle) in cases {
        assert_tool_error(&call(&mut srv, tool, args), needle);
    }
    let bad_args = rpc(
        &mut srv,
        1,
        "tools/call",
        json!({"name": "record", "arguments": [1]}),
    );
    assert_eq!(bad_args["error"]["code"], -32602);

    let sb2 = Sandbox::new("denied");
    let (mut denied, _) = server(&sb2, false);
    assert_tool_error(
        &call(&mut denied, "record", json!({"duration_seconds": 0.5})),
        "error.permission.screen_recording",
    );
}

fn abs(name: &str) -> String {
    env::temp_dir()
        .join("litegif-mcp-never-written")
        .join(name)
        .to_string_lossy()
        .into_owned()
}

#[test]
fn serve_answers_line_by_line_and_cleans_sessions_on_eof() {
    let sb = Sandbox::new("serve");
    let (mut srv, _) = server(&sb, true);
    let input = [
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-06-18"}}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/call",
               "params": {"name": "record", "arguments": {"duration_seconds": 0.5, "fps": 10}}}),
    ]
    .iter()
    .map(Value::to_string)
    .collect::<Vec<_>>()
    .join("\n")
        + "\n\n";
    let mut out = Vec::new();
    srv.serve(input.as_bytes(), &mut out).unwrap();
    let lines: Vec<Value> = String::from_utf8(out)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(
        lines.len(),
        2,
        "one reply per request, none for notifications"
    );
    assert_eq!(lines[1]["result"]["isError"], false);
    assert_eq!(srv.session_count(), 0, "sessions discarded at EOF");
    let leftovers = fs::read_dir(sb.path().join("sessions")).unwrap().count();
    assert_eq!(leftovers, 0);
}

#[test]
fn binary_speaks_mcp_over_stdio_without_extra_stdout_output() {
    let mut child = Command::new(env!("CARGO_BIN_EXE_litegif"))
        .arg("mcp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn litegif mcp");
    {
        let stdin = child.stdin.as_mut().unwrap();
        for msg in [
            json!({"jsonrpc": "2.0", "id": 1, "method": "initialize",
                   "params": {"protocolVersion": "2025-06-18", "capabilities": {},
                              "clientInfo": {"name": "e2e", "version": "1"}}}),
            json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
            json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            json!({"jsonrpc": "2.0", "id": 3, "method": "ping"}),
        ] {
            writeln!(stdin, "{msg}").unwrap();
        }
    }
    drop(child.stdin.take());
    let stdout = BufReader::new(child.stdout.take().unwrap());
    let replies: Vec<Value> = stdout
        .lines()
        .map(|l| serde_json::from_str(&l.unwrap()).expect("stdout must only carry JSON-RPC"))
        .collect();
    let status = child.wait().unwrap();
    assert!(status.success());
    assert_eq!(replies.len(), 3);
    assert_eq!(replies[0]["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(replies[1]["result"]["tools"].as_array().unwrap().len(), 7);
    assert_eq!(replies[2]["id"], 3);
}

/// H-022: configuracao pronta com o caminho real (sem placeholder), JSON valido e escapado.
#[test]
fn client_config_uses_the_real_executable_path() {
    let exe =
        std::path::Path::new(r"C:\Users\Ana Maria\AppData\Local\Programs\LiteGif\litegif.exe");
    let desktop = litegif_app::mcp::claude_desktop_config(exe);
    let parsed: serde_json::Value = serde_json::from_str(&desktop).expect("valid JSON");
    assert_eq!(
        parsed["mcpServers"]["litegif"]["command"],
        r"C:\Users\Ana Maria\AppData\Local\Programs\LiteGif\litegif.exe"
    );
    assert_eq!(parsed["mcpServers"]["litegif"]["args"][0], "mcp");
    assert!(
        desktop.contains(r"C:\\Users\\Ana Maria"),
        "barras escapadas no JSON"
    );

    let code = litegif_app::mcp::claude_code_command(exe);
    assert_eq!(
        code,
        r#"claude mcp add litegif -- "C:\Users\Ana Maria\AppData\Local\Programs\LiteGif\litegif.exe" mcp"#
    );
    let all = litegif_app::mcp::client_config_text(exe);
    assert!(all.contains("Claude Desktop") && all.contains("claude mcp add"));
    assert!(!all.contains("VOCE") && !all.contains("YOU"));
}

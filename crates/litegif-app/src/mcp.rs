//! H-016: servidor MCP (Model Context Protocol) embutido no binario: `litegif mcp`.
//!
//! Transporte stdio: JSON-RPC 2.0, uma mensagem por linha em UTF-8. Somente mensagens JSON-RPC
//! sao escritas no stdout; diagnosticos vao para o stderr. O servidor expoe ferramentas para
//! assistentes de IA listarem alvos de captura, verem a tela, gravarem e exportarem GIFs
//! usando os mesmos servicos da interface grafica (sem dependencias novas).

use std::collections::BTreeMap;
use std::io::{self, BufRead, Cursor, Write};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use image::imageops::{self, FilterType};
use image::{ImageFormat, RgbaImage};
use litegif_core::annotations::{AnnotationColor, AnnotationKind, AnnotationStore};
use litegif_core::errors::{LiteGifError, Result};
use litegif_core::export_service::ExportService;
use litegif_core::models::{CaptureRect, QualityProfileId};
use litegif_core::profiles::{ExportOptions, ALLOWED_FPS_OVERRIDES, ALLOWED_SCALE_OVERRIDES_PCT};
use litegif_core::session::{RecordingSession, SessionManager};
use litegif_core::timeline::TimelineState;
use litegif_platform::{
    create_platform_bundle, CaptureTarget, ClipboardAdapter, RecordingConfig, RecordingController,
    RecordingState,
};
use serde_json::{json, Map, Value};

/// Versoes do protocolo MCP aceitas (a primeira e a preferida).
pub const SUPPORTED_PROTOCOL_VERSIONS: [&str; 3] = ["2025-06-18", "2025-03-26", "2024-11-05"];
pub const SERVER_NAME: &str = "litegif";

pub const MIN_RECORD_SECONDS: f64 = 0.5;
pub const MAX_RECORD_SECONDS: f64 = 60.0;
pub const DEFAULT_RECORD_SECONDS: f64 = 5.0;
pub const MIN_CAPTURE_FPS: u64 = 1;
pub const MAX_CAPTURE_FPS: u64 = 30;
pub const DEFAULT_CAPTURE_FPS: u64 = 10;
pub const DEFAULT_SCREENSHOT_MAX_WIDTH: u32 = 1280;
pub const MAX_SESSIONS: usize = 16;

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;
const INVALID_PARAMS: i64 = -32602;

const INSTRUCTIONS: &str =
    "LiteGif records the screen and exports lightweight GIFs, fully offline. \
Typical flow: list_capture_targets (or screenshot to see the screen) -> record -> export_gif \
(optionally with trims, cuts and annotations) or copy_gif_to_clipboard -> discard_session. \
All coordinates are physical screen pixels; annotation coordinates are pixels of the recorded \
frame (origin at its top-left) and annotation times are milliseconds of the original recording.";

/// Erro de protocolo JSON-RPC (diferente de falha de ferramenta, que vira `isError`).
#[derive(Debug, Clone, PartialEq)]
struct RpcError {
    code: i64,
    message: String,
}

impl RpcError {
    fn new(code: i64, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }
}

/// Resultado de uma ferramenta: conteudo MCP + dados estruturados opcionais.
struct ToolOutput {
    content: Vec<Value>,
    structured: Option<Value>,
}

impl ToolOutput {
    fn json(summary: &str, data: Value) -> Self {
        let text = format!(
            "{summary}\n{}",
            serde_json::to_string_pretty(&data).unwrap_or_default()
        );
        Self {
            content: vec![json!({"type": "text", "text": text})],
            structured: Some(data),
        }
    }
}

/// Servidor MCP com estado: controlador de gravacao, sessoes gravadas e servico de exportacao.
pub struct McpServer {
    controller: RecordingController,
    clipboard: Box<dyn ClipboardAdapter>,
    export: ExportService,
    sessions: BTreeMap<String, RecordingSession>,
    protocol_version: Option<String>,
}

impl McpServer {
    pub fn new(controller: RecordingController, clipboard: Box<dyn ClipboardAdapter>) -> Self {
        Self {
            controller,
            clipboard,
            export: ExportService::new(),
            sessions: BTreeMap::new(),
            protocol_version: None,
        }
    }

    /// Servidor ligado aos adaptadores nativos do sistema operacional.
    pub fn native() -> Result<Self> {
        let (capturer, windows, permissions, clipboard) = create_platform_bundle();
        let manager = SessionManager::with_system_temp()?;
        let _ = manager.cleanup_orphans_older_than(Duration::from_secs(3600), None);
        let controller = RecordingController::new(capturer, windows, permissions, manager);
        Ok(Self::new(controller, clipboard))
    }

    /// Versao do protocolo negociada no `initialize` (se ja houve).
    pub fn protocol_version(&self) -> Option<&str> {
        self.protocol_version.as_deref()
    }

    /// Quantidade de sessoes gravadas mantidas em memoria/disco.
    pub fn session_count(&self) -> usize {
        self.sessions.len()
    }

    /// Le mensagens linha a linha ate o fim do `reader`, respondendo no `writer`.
    /// Ao terminar, descarta todas as sessoes temporarias.
    pub fn serve<R: BufRead, W: Write>(&mut self, reader: R, mut writer: W) -> io::Result<()> {
        for line in reader.lines() {
            let line = line?;
            if line.trim().is_empty() {
                continue;
            }
            if let Some(reply) = self.handle_message(&line) {
                writer.write_all(reply.as_bytes())?;
                writer.write_all(b"\n")?;
                writer.flush()?;
            }
        }
        self.shutdown();
        Ok(())
    }

    /// Processa uma mensagem JSON-RPC e devolve a resposta serializada (sem quebra de linha),
    /// ou `None` para notificacoes e respostas recebidas.
    pub fn handle_message(&mut self, line: &str) -> Option<String> {
        let msg: Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(err) => {
                return Some(error_response(
                    Value::Null,
                    &RpcError::new(PARSE_ERROR, format!("parse error: {err}")),
                ))
            }
        };
        let Some(obj) = msg.as_object() else {
            return Some(error_response(
                Value::Null,
                &RpcError::new(INVALID_REQUEST, "expected a single JSON-RPC object"),
            ));
        };
        let id = obj.get("id").cloned();
        let Some(method) = obj.get("method").and_then(Value::as_str) else {
            // Respostas do cliente (result/error) nao exigem retorno.
            if obj.contains_key("result") || obj.contains_key("error") {
                return None;
            }
            return Some(error_response(
                id.unwrap_or(Value::Null),
                &RpcError::new(INVALID_REQUEST, "missing method"),
            ));
        };
        let params = obj.get("params").cloned().unwrap_or(Value::Null);

        let Some(id) = id else {
            // Notificacoes (initialized, cancelled, ...) nunca recebem resposta.
            return None;
        };

        let outcome = match method {
            "initialize" => Ok(self.initialize(&params)),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({ "tools": tool_definitions() })),
            "tools/call" => self.call_tool(&params),
            other => Err(RpcError::new(
                METHOD_NOT_FOUND,
                format!("method not found: {other}"),
            )),
        };
        Some(match outcome {
            Ok(result) => json!({"jsonrpc": "2.0", "id": id, "result": result}).to_string(),
            Err(err) => error_response(id, &err),
        })
    }

    /// Cancela gravacao em andamento e apaga as sessoes temporarias.
    pub fn shutdown(&mut self) {
        if self.controller.is_active() {
            let _ = self.controller.cancel();
        }
        let sessions = std::mem::take(&mut self.sessions);
        for session in sessions.values() {
            let _ = self.controller.session_manager().discard_session(session);
        }
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let requested = params
            .get("protocolVersion")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let version = SUPPORTED_PROTOCOL_VERSIONS
            .iter()
            .find(|v| **v == requested)
            .copied()
            .unwrap_or(SUPPORTED_PROTOCOL_VERSIONS[0]);
        self.protocol_version = Some(version.to_owned());
        json!({
            "protocolVersion": version,
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": {
                "name": SERVER_NAME,
                "title": "LiteGif",
                "version": litegif_core::VERSION,
            },
            "instructions": INSTRUCTIONS,
        })
    }

    fn call_tool(&mut self, params: &Value) -> std::result::Result<Value, RpcError> {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| RpcError::new(INVALID_PARAMS, "tools/call requires `name`"))?;
        let empty = Map::new();
        let args = match params.get("arguments") {
            None | Some(Value::Null) => &empty,
            Some(Value::Object(map)) => map,
            Some(_) => {
                return Err(RpcError::new(
                    INVALID_PARAMS,
                    "`arguments` must be an object",
                ))
            }
        };
        let outcome = match name {
            "list_capture_targets" => self.tool_list_targets(),
            "screenshot" => self.tool_screenshot(args),
            "record" => self.tool_record(args),
            "export_gif" => self.tool_export_gif(args),
            "copy_gif_to_clipboard" => self.tool_copy_gif(args),
            "list_sessions" => Ok(self.tool_list_sessions()),
            "discard_session" => self.tool_discard_session(args),
            other => {
                return Err(RpcError::new(
                    INVALID_PARAMS,
                    format!("unknown tool: {other}"),
                ))
            }
        };
        Ok(match outcome {
            Ok(out) => {
                let mut result = json!({ "content": out.content, "isError": false });
                if let Some(data) = out.structured {
                    result["structuredContent"] = data;
                }
                result
            }
            Err(err) => json!({
                "content": [{"type": "text", "text": format!("{}: {}", err.code, err.details)}],
                "isError": true,
            }),
        })
    }

    // ------------------------------------------------------------------------- ferramentas

    fn tool_list_targets(&self) -> Result<ToolOutput> {
        let monitors = self.controller.list_monitors()?;
        let windows = self.controller.list_windows().unwrap_or_default();
        let data = json!({
            "monitors": monitors.iter().map(|m| json!({
                "id": m.id,
                "name": m.name,
                "primary": m.is_primary,
                "rect": rect_json(m.rect),
                "scale_factor": f64::from(m.scale_factor_milli) / 1000.0,
            })).collect::<Vec<_>>(),
            "windows": windows.iter().map(|w| json!({
                "id": w.id,
                "title": w.title,
                "rect": rect_json(w.rect),
            })).collect::<Vec<_>>(),
        });
        Ok(ToolOutput::json(
            &format!(
                "{} monitor(s), {} window(s). Coordinates are physical pixels.",
                monitors.len(),
                windows.len()
            ),
            data,
        ))
    }

    fn tool_screenshot(&self, args: &Map<String, Value>) -> Result<ToolOutput> {
        let target = self.resolve_target(args)?;
        let rect = target.initial_rect();
        let max_width = opt_u64(args, "max_width")?
            .map(|w| w.clamp(64, 3840) as u32)
            .unwrap_or(DEFAULT_SCREENSHOT_MAX_WIDTH);
        let image = self.controller.capture_still(rect)?;
        let (full_w, full_h) = image.dimensions();
        let scaled = downscale_to_width(image, max_width);
        let png = encode_png(&scaled)?;
        let (w, h) = scaled.dimensions();
        let info = json!({
            "target": target.label(),
            "rect": rect_json(rect),
            "captured_size": {"width": full_w, "height": full_h},
            "image_size": {"width": w, "height": h},
            "image_to_screen_scale": f64::from(full_w) / f64::from(w.max(1)),
        });
        let text = format!(
            "Screenshot of {} at {}x{} (shown at {w}x{h}). Screen x = rect.x + image_x * \
             image_to_screen_scale (same for y).\n{}",
            target.label(),
            full_w,
            full_h,
            serde_json::to_string_pretty(&info).unwrap_or_default()
        );
        Ok(ToolOutput {
            content: vec![
                json!({"type": "image", "data": base64_encode(&png), "mimeType": "image/png"}),
                json!({"type": "text", "text": text}),
            ],
            structured: Some(info),
        })
    }

    fn tool_record(&mut self, args: &Map<String, Value>) -> Result<ToolOutput> {
        if self.sessions.len() >= MAX_SESSIONS {
            return Err(invalid(format!(
                "too many recorded sessions ({MAX_SESSIONS}); discard some with discard_session"
            )));
        }
        let target = self.resolve_target(args)?;
        let seconds = opt_f64(args, "duration_seconds")?.unwrap_or(DEFAULT_RECORD_SECONDS);
        if !(MIN_RECORD_SECONDS..=MAX_RECORD_SECONDS).contains(&seconds) {
            return Err(invalid(format!(
                "duration_seconds must be between {MIN_RECORD_SECONDS} and {MAX_RECORD_SECONDS}"
            )));
        }
        let fps = opt_u64(args, "fps")?.unwrap_or(DEFAULT_CAPTURE_FPS);
        if !(MIN_CAPTURE_FPS..=MAX_CAPTURE_FPS).contains(&fps) {
            return Err(invalid(format!(
                "fps must be between {MIN_CAPTURE_FPS} and {MAX_CAPTURE_FPS}"
            )));
        }

        let config = RecordingConfig::default()
            .with_countdown(0, Duration::ZERO)
            .with_frame_interval(Duration::from_millis(1000 / fps));
        self.controller.set_config(config);
        self.controller.start_target(target.clone())?;

        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        while Instant::now() < deadline {
            let snap = self.controller.snapshot();
            if let Some(err) = snap.last_error {
                let _ = self.controller.cancel();
                return Err(err);
            }
            if matches!(snap.state, RecordingState::Idle) {
                break;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            thread::sleep(Duration::from_millis(20).min(remaining));
        }
        let session = self.controller.stop()?;
        if session.frame_count() == 0 {
            let _ = self.controller.session_manager().discard_session(&session);
            return Err(LiteGifError::new(
                "error.capture.failed",
                "no frames were captured",
            ));
        }
        let id = session.session_id().to_owned();
        let data = json!({
            "session_id": id,
            "target": target.label(),
            "frames": session.frame_count(),
            "width": session.width(),
            "height": session.height(),
            "duration_ms": session.total_duration_ms(),
        });
        self.sessions.insert(id.clone(), session);
        Ok(ToolOutput::json(
            &format!("Recorded session {id}. Use export_gif or copy_gif_to_clipboard next."),
            data,
        ))
    }

    fn tool_export_gif(&mut self, args: &Map<String, Value>) -> Result<ToolOutput> {
        let raw_path = req_str(args, "output_path")?;
        let path = PathBuf::from(raw_path);
        if !path.is_absolute() {
            return Err(invalid("output_path must be an absolute path"));
        }
        let plan = self.export_plan(args)?;
        let session = &self.sessions[&plan.session_id];
        let artifact = self.export.save_gif(
            session,
            &plan.timeline,
            plan.annotations.items(),
            &plan.options,
            &path,
            None,
            None,
            |_| {},
        )?;
        let data = plan.describe(session, &artifact.path, artifact.byte_size)?;
        Ok(ToolOutput::json(
            &format!(
                "Saved {} ({}).",
                artifact.path.display(),
                litegif_core::profiles::format_file_size(artifact.byte_size)
            ),
            data,
        ))
    }

    fn tool_copy_gif(&mut self, args: &Map<String, Value>) -> Result<ToolOutput> {
        let plan = self.export_plan(args)?;
        let session = &self.sessions[&plan.session_id];
        let artifact = self.export.stage_clipboard_gif(
            session,
            &plan.timeline,
            plan.annotations.items(),
            &plan.options,
            None,
            |_| {},
        )?;
        self.clipboard.copy_gif_file(&artifact.path)?;
        let data = plan.describe(session, &artifact.path, artifact.byte_size)?;
        Ok(ToolOutput::json(
            "GIF file copied to the clipboard; paste it into a chat, document or e-mail.",
            data,
        ))
    }

    fn tool_list_sessions(&self) -> ToolOutput {
        let list: Vec<Value> = self
            .sessions
            .values()
            .map(|s| {
                json!({
                    "session_id": s.session_id(),
                    "frames": s.frame_count(),
                    "width": s.width(),
                    "height": s.height(),
                    "duration_ms": s.total_duration_ms(),
                })
            })
            .collect();
        ToolOutput::json(
            &format!("{} session(s).", list.len()),
            json!({ "sessions": list }),
        )
    }

    fn tool_discard_session(&mut self, args: &Map<String, Value>) -> Result<ToolOutput> {
        let id = req_str(args, "session_id")?;
        let session = self
            .sessions
            .remove(id)
            .ok_or_else(|| unknown_session(id))?;
        self.controller
            .session_manager()
            .discard_session(&session)?;
        Ok(ToolOutput::json(
            &format!("Session {id} discarded."),
            json!({"session_id": id, "discarded": true}),
        ))
    }

    // --------------------------------------------------------------------------- auxiliares

    fn resolve_target(&self, args: &Map<String, Value>) -> Result<CaptureTarget> {
        let kind = opt_str(args, "target")?.unwrap_or("screen");
        match kind {
            "screen" => {
                let monitors = self.controller.list_monitors()?;
                let wanted = opt_u64(args, "monitor_id")?;
                let monitor = match wanted {
                    Some(id) => monitors.iter().find(|m| u64::from(m.id) == id),
                    None => monitors
                        .iter()
                        .find(|m| m.is_primary)
                        .or_else(|| monitors.first()),
                }
                .ok_or_else(|| invalid("monitor not found; call list_capture_targets"))?;
                Ok(CaptureTarget::Screen {
                    monitor_id: monitor.id,
                    label: monitor.name.clone(),
                    rect: monitor.rect,
                })
            }
            "window" => {
                let id = opt_u64(args, "window_id")?
                    .ok_or_else(|| invalid("target=window requires window_id"))?;
                let window = self
                    .controller
                    .list_windows()?
                    .into_iter()
                    .find(|w| w.id == id)
                    .ok_or_else(|| invalid("window not found; call list_capture_targets"))?;
                Ok(CaptureTarget::Window {
                    id: window.id,
                    title: window.title,
                    fallback_rect: window.rect,
                })
            }
            "area" => {
                let rect = CaptureRect {
                    x: req_i32(args, "x")?,
                    y: req_i32(args, "y")?,
                    width: req_u32(args, "width")?,
                    height: req_u32(args, "height")?,
                };
                if !rect.is_valid() || rect.width < 16 || rect.height < 16 {
                    return Err(invalid("area must be at least 16x16 pixels"));
                }
                Ok(CaptureTarget::Area(rect))
            }
            other => Err(invalid(format!(
                "target must be screen, window or area (got {other})"
            ))),
        }
    }

    fn export_plan(&self, args: &Map<String, Value>) -> Result<ExportPlan> {
        let session_id = req_str(args, "session_id")?;
        let session = self
            .sessions
            .get(session_id)
            .ok_or_else(|| unknown_session(session_id))?;

        let profile = match opt_str(args, "quality")?.unwrap_or("balanced") {
            "light" => QualityProfileId::Light,
            "balanced" => QualityProfileId::Balanced,
            "high" => QualityProfileId::High,
            other => {
                return Err(invalid(format!(
                    "quality must be light, balanced or high (got {other})"
                )))
            }
        };
        let fps = opt_u64(args, "fps")?
            .map(|v| u16::try_from(v).map_err(|_| invalid("fps out of range")))
            .transpose()?;
        let scale = opt_u64(args, "scale_percent")?
            .map(|v| u8::try_from(v).map_err(|_| invalid("scale_percent out of range")))
            .transpose()?;
        let options = ExportOptions::with_overrides(profile, fps, scale).map_err(|_| {
            invalid(format!(
                "fps must be one of {ALLOWED_FPS_OVERRIDES:?} and scale_percent one of \
                 {ALLOWED_SCALE_OVERRIDES_PCT:?}"
            ))
        })?;

        let mut timeline = TimelineState::new(session.frames());
        let raw_ms = timeline.raw_duration_ms();
        let trim_start = opt_u64(args, "trim_start_ms")?.unwrap_or(0);
        let trim_end = opt_u64(args, "trim_end_ms")?.unwrap_or(raw_ms);
        if trim_start != 0 || trim_end != raw_ms {
            timeline.set_trim(trim_start, trim_end.min(raw_ms))?;
        }
        if let Some(cuts) = args.get("cuts") {
            let cuts = cuts
                .as_array()
                .ok_or_else(|| invalid("cuts must be an array"))?;
            for cut in cuts {
                let obj = cut
                    .as_object()
                    .ok_or_else(|| invalid("each cut must be an object"))?;
                timeline.add_cut_range(req_u64(obj, "start_ms")?, req_u64(obj, "end_ms")?)?;
            }
        }

        let (w, h) = (session.width(), session.height());
        let mut annotations = AnnotationStore::new();
        if let Some(list) = args.get("annotations") {
            let list = list
                .as_array()
                .ok_or_else(|| invalid("annotations must be an array"))?;
            for spec in list {
                let obj = spec
                    .as_object()
                    .ok_or_else(|| invalid("each annotation must be an object"))?;
                add_annotation(&mut annotations, obj, w, h)?;
            }
        }

        Ok(ExportPlan {
            session_id: session_id.to_owned(),
            timeline,
            annotations,
            options,
        })
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct ExportPlan {
    session_id: String,
    timeline: TimelineState,
    annotations: AnnotationStore,
    options: ExportOptions,
}

impl ExportPlan {
    fn describe(
        &self,
        session: &RecordingSession,
        path: &std::path::Path,
        bytes: u64,
    ) -> Result<Value> {
        let resolved = self.options.resolve(session.width(), session.height())?;
        Ok(json!({
            "session_id": self.session_id,
            "path": path.to_string_lossy(),
            "bytes": bytes,
            "size": litegif_core::profiles::format_file_size(bytes),
            "width": resolved.out_width,
            "height": resolved.out_height,
            "fps": resolved.target_fps,
            "duration_ms": self.timeline.effective_duration_ms(),
            "annotations": self.annotations.len(),
        }))
    }
}

fn add_annotation(
    store: &mut AnnotationStore,
    obj: &Map<String, Value>,
    frame_w: u32,
    frame_h: u32,
) -> Result<()> {
    let kind = match req_str(obj, "type")? {
        "text" => AnnotationKind::Text,
        "arrow" => AnnotationKind::Arrow,
        "rect" | "rectangle" => AnnotationKind::Rect,
        other => {
            return Err(invalid(format!(
                "annotation type must be text, arrow or rect (got {other})"
            )))
        }
    };
    let color = color_hex(opt_str(obj, "color")?.unwrap_or("red"))?;
    let ann = match kind {
        AnnotationKind::Text => store.add_text(req_str(obj, "text")?, &color, frame_w, frame_h)?,
        AnnotationKind::Arrow => store.add_arrow(&color, frame_w, frame_h)?,
        AnnotationKind::Rect => store.add_rect(&color, frame_w, frame_h)?,
    };
    let coords = (
        req_i32(obj, "x1")?,
        req_i32(obj, "y1")?,
        req_i32(obj, "x2")?,
        req_i32(obj, "y2")?,
    );
    store.resize(ann.id, coords, (frame_w, frame_h))?;
    let start = opt_u64(obj, "start_ms")?;
    let end = opt_u64(obj, "end_ms")?;
    if start.is_some() || end.is_some() {
        store.set_time_range(ann.id, false, start.unwrap_or(0), end.unwrap_or(u64::MAX))?;
    }
    Ok(())
}

/// Aceita nomes da paleta (red, yellow, green, blue, white, black) ou o hex correspondente.
fn color_hex(name: &str) -> Result<String> {
    let lower = name.trim().to_ascii_lowercase();
    let by_name = match lower.as_str() {
        "red" => Some(AnnotationColor::Red),
        "yellow" => Some(AnnotationColor::Yellow),
        "green" => Some(AnnotationColor::Green),
        "blue" => Some(AnnotationColor::Blue),
        "white" => Some(AnnotationColor::White),
        "black" => Some(AnnotationColor::Black),
        _ => None,
    };
    match by_name {
        Some(c) => Ok(c.hex().to_owned()),
        None => litegif_core::annotations::validate_palette_color(&lower).map_err(|_| {
            invalid(format!(
                "color must be red, yellow, green, blue, white or black (got {name})"
            ))
        }),
    }
}

fn tool_definitions() -> Value {
    let target_props = json!({
        "target": {"type": "string", "enum": ["screen", "window", "area"], "default": "screen",
                   "description": "What to capture. screen = a monitor (primary by default)."},
        "monitor_id": {"type": "integer", "description": "Monitor id from list_capture_targets (target=screen)."},
        "window_id": {"type": "integer", "description": "Window id from list_capture_targets (target=window)."},
        "x": {"type": "integer", "description": "Area left edge in physical screen pixels (target=area)."},
        "y": {"type": "integer", "description": "Area top edge in physical screen pixels (target=area)."},
        "width": {"type": "integer", "minimum": 16, "description": "Area width in pixels (target=area)."},
        "height": {"type": "integer", "minimum": 16, "description": "Area height in pixels (target=area)."}
    });
    let export_props = json!({
        "session_id": {"type": "string", "description": "Session id returned by record."},
        "quality": {"type": "string", "enum": ["light", "balanced", "high"], "default": "balanced",
                    "description": "light = smallest file, high = sharpest."},
        "fps": {"type": "integer", "enum": ALLOWED_FPS_OVERRIDES, "description": "Optional GIF frame rate override."},
        "scale_percent": {"type": "integer", "enum": ALLOWED_SCALE_OVERRIDES_PCT, "description": "Optional output scale override."},
        "trim_start_ms": {"type": "integer", "minimum": 0, "description": "Keep the recording from this millisecond."},
        "trim_end_ms": {"type": "integer", "minimum": 0, "description": "Keep the recording up to this millisecond."},
        "cuts": {"type": "array", "description": "Segments of the original recording to remove.",
                 "items": {"type": "object", "required": ["start_ms", "end_ms"],
                           "properties": {"start_ms": {"type": "integer", "minimum": 0},
                                          "end_ms": {"type": "integer", "minimum": 0}}}},
        "annotations": {"type": "array", "description": "Overlays drawn on the GIF. Coordinates are pixels of the recorded frame.",
            "items": {"type": "object", "required": ["type", "x1", "y1", "x2", "y2"],
                "properties": {
                    "type": {"type": "string", "enum": ["text", "arrow", "rect"]},
                    "text": {"type": "string", "description": "Required for type=text."},
                    "color": {"type": "string", "enum": ["red", "yellow", "green", "blue", "white", "black"], "default": "red"},
                    "x1": {"type": "integer"}, "y1": {"type": "integer"},
                    "x2": {"type": "integer", "description": "For arrows, (x2, y2) is the arrow head."},
                    "y2": {"type": "integer"},
                    "start_ms": {"type": "integer", "minimum": 0, "description": "Show from this millisecond of the original recording (default: whole GIF)."},
                    "end_ms": {"type": "integer", "minimum": 0, "description": "Show until this millisecond of the original recording."}
                }}}
    });
    let mut screenshot_props = target_props.clone();
    screenshot_props["max_width"] = json!({"type": "integer", "minimum": 64, "maximum": 3840,
        "default": DEFAULT_SCREENSHOT_MAX_WIDTH, "description": "Downscale the returned PNG to this width."});
    let mut record_props = target_props;
    record_props["duration_seconds"] = json!({"type": "number", "minimum": MIN_RECORD_SECONDS,
        "maximum": MAX_RECORD_SECONDS, "default": DEFAULT_RECORD_SECONDS,
        "description": "Recording length. Recording starts immediately (no countdown)."});
    record_props["fps"] = json!({"type": "integer", "minimum": MIN_CAPTURE_FPS, "maximum": MAX_CAPTURE_FPS,
        "default": DEFAULT_CAPTURE_FPS, "description": "Capture rate in frames per second."});
    let mut save_props = export_props.clone();
    save_props["output_path"] = json!({"type": "string",
        "description": "Absolute destination path; .gif is appended when missing."});

    json!([
        {
            "name": "list_capture_targets",
            "title": "List monitors and windows",
            "description": "Lists monitors and visible windows that can be captured, with ids and rectangles in physical pixels.",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        },
        {
            "name": "screenshot",
            "title": "Take a screenshot",
            "description": "Captures a monitor, window or area and returns a (downscaled) PNG so you can see the screen and pick coordinates.",
            "inputSchema": {"type": "object", "properties": screenshot_props},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        },
        {
            "name": "record",
            "title": "Record the screen",
            "description": "Records a monitor, window or area for duration_seconds and returns a session_id for export_gif or copy_gif_to_clipboard.",
            "inputSchema": {"type": "object", "properties": record_props},
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "openWorldHint": false}
        },
        {
            "name": "export_gif",
            "title": "Export GIF to a file",
            "description": "Encodes a recorded session as an optimized GIF (optional trims, cuts and annotations) and saves it atomically to output_path.",
            "inputSchema": {"type": "object", "required": ["session_id", "output_path"], "properties": save_props},
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": true, "openWorldHint": false}
        },
        {
            "name": "copy_gif_to_clipboard",
            "title": "Copy GIF to the clipboard",
            "description": "Encodes a recorded session like export_gif and places the .gif file on the system clipboard, ready to paste.",
            "inputSchema": {"type": "object", "required": ["session_id"], "properties": export_props},
            "annotations": {"readOnlyHint": false, "destructiveHint": false, "idempotentHint": true, "openWorldHint": false}
        },
        {
            "name": "list_sessions",
            "title": "List recorded sessions",
            "description": "Lists recordings kept by this server (they are deleted when the server stops or via discard_session).",
            "inputSchema": {"type": "object", "properties": {}},
            "annotations": {"readOnlyHint": true, "openWorldHint": false}
        },
        {
            "name": "discard_session",
            "title": "Discard a recording",
            "description": "Deletes the temporary frames of a recorded session.",
            "inputSchema": {"type": "object", "required": ["session_id"],
                            "properties": {"session_id": {"type": "string"}}},
            "annotations": {"readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false}
        }
    ])
}

/// H-022: trecho pronto do `claude_desktop_config.json` com o caminho real do executavel
/// (barras invertidas escapadas pelo `serde_json`), sem placeholder de usuario.
pub fn claude_desktop_config(exe: &std::path::Path) -> String {
    let config = json!({
        "mcpServers": {
            "litegif": {
                "command": exe.to_string_lossy(),
                "args": ["mcp"]
            }
        }
    });
    serde_json::to_string_pretty(&config).unwrap_or_default()
}

/// H-022: comando pronto do Claude Code com o caminho real do executavel entre aspas.
pub fn claude_code_command(exe: &std::path::Path) -> String {
    format!("claude mcp add litegif -- \"{}\" mcp", exe.display())
}

/// H-022: texto de `litegif --mcp-config` (as duas configuracoes, com o caminho deste executavel).
pub fn client_config_text(exe: &std::path::Path) -> String {
    format!(
        "Claude Desktop (claude_desktop_config.json):
{}

Claude Code:
{}
",
        claude_desktop_config(exe),
        claude_code_command(exe)
    )
}

/// Ponto de entrada de `litegif mcp`: serve stdin/stdout ate o cliente fechar o stdin.
pub fn run_stdio() -> std::process::ExitCode {
    litegif_platform::enable_dpi_awareness();
    let mut server = match McpServer::native() {
        Ok(s) => s,
        Err(err) => {
            eprintln!("LiteGif MCP startup error: {err}");
            return std::process::ExitCode::FAILURE;
        }
    };
    eprintln!("LiteGif {} MCP server ready (stdio)", litegif_core::VERSION);
    let stdin = io::stdin();
    let stdout = io::stdout();
    match server.serve(stdin.lock(), stdout.lock()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("LiteGif MCP I/O error: {err}");
            std::process::ExitCode::FAILURE
        }
    }
}

// ------------------------------------------------------------------- utilitarios

fn error_response(id: Value, err: &RpcError) -> String {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": err.code, "message": err.message}})
        .to_string()
}

fn invalid(details: impl Into<String>) -> LiteGifError {
    LiteGifError::new("error.mcp.invalid_argument", details)
}

fn unknown_session(id: &str) -> LiteGifError {
    LiteGifError::new(
        "error.mcp.unknown_session",
        format!("unknown session_id {id}; call record first or list_sessions"),
    )
}

fn rect_json(r: CaptureRect) -> Value {
    json!({"x": r.x, "y": r.y, "width": r.width, "height": r.height})
}

fn opt_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(Some(s.as_str())),
        Some(_) => Err(invalid(format!("{key} must be a string"))),
    }
}

fn req_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<&'a str> {
    opt_str(args, key)?.ok_or_else(|| invalid(format!("missing required argument {key}")))
}

fn opt_f64(args: &Map<String, Value>, key: &str) -> Result<Option<f64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|f| f.is_finite())
            .map(Some)
            .ok_or_else(|| invalid(format!("{key} must be a finite number"))),
    }
}

fn opt_u64(args: &Map<String, Value>, key: &str) -> Result<Option<u64>> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_u64()
            .or_else(|| {
                v.as_f64()
                    .filter(|f| *f >= 0.0 && f.fract() == 0.0 && *f <= 9.0e15)
                    .map(|f| f as u64)
            })
            .map(Some)
            .ok_or_else(|| invalid(format!("{key} must be a non-negative integer"))),
    }
}

fn req_u64(args: &Map<String, Value>, key: &str) -> Result<u64> {
    opt_u64(args, key)?.ok_or_else(|| invalid(format!("missing required argument {key}")))
}

fn req_u32(args: &Map<String, Value>, key: &str) -> Result<u32> {
    u32::try_from(req_u64(args, key)?).map_err(|_| invalid(format!("{key} is too large")))
}

fn req_i32(args: &Map<String, Value>, key: &str) -> Result<i32> {
    let value = args
        .get(key)
        .ok_or_else(|| invalid(format!("missing required argument {key}")))?;
    value
        .as_i64()
        .or_else(|| {
            value
                .as_f64()
                .filter(|f| f.fract() == 0.0)
                .map(|f| f as i64)
        })
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| invalid(format!("{key} must be an integer")))
}

fn downscale_to_width(image: RgbaImage, max_width: u32) -> RgbaImage {
    let (w, h) = image.dimensions();
    if w <= max_width {
        return image;
    }
    let nh = ((u64::from(h) * u64::from(max_width)) / u64::from(w)).max(1) as u32;
    imageops::resize(&image, max_width, nh, FilterType::Triangle)
}

fn encode_png(image: &RgbaImage) -> Result<Vec<u8>> {
    let mut out = Cursor::new(Vec::new());
    image
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|e| LiteGifError::new("error.capture.failed", format!("png encode: {e}")))?;
    Ok(out.into_inner())
}

/// Base64 padrao (RFC 4648, com `=`), suficiente para imagens MCP sem dependencia extra.
pub fn base64_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(ALPHABET[(n >> 18) as usize & 63] as char);
        out.push(ALPHABET[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[(n >> 6) as usize & 63] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[n as usize & 63] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_matches_rfc4648_vectors() {
        let cases = [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("fooba", "Zm9vYmE="),
            ("foobar", "Zm9vYmFy"),
        ];
        for (input, expected) in cases {
            assert_eq!(base64_encode(input.as_bytes()), expected);
        }
    }

    #[test]
    fn palette_names_and_hex_are_accepted_and_others_rejected() {
        assert_eq!(color_hex("Red").unwrap(), "#ef4444");
        assert_eq!(color_hex("#2563EB").unwrap(), "#2563eb");
        assert!(color_hex("purple").is_err());
    }

    #[test]
    fn downscale_keeps_aspect_ratio() {
        let img = RgbaImage::new(4000, 1000);
        let out = downscale_to_width(img, 1000);
        assert_eq!(out.dimensions(), (1000, 250));
        let small = downscale_to_width(RgbaImage::new(300, 200), 1000);
        assert_eq!(small.dimensions(), (300, 200));
    }
}

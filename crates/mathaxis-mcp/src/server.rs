//! Servidor Streamable HTTP, limitado a la interfaz de bucle local.

use crate::{
    host::Host,
    hub::{Hub, ServerState},
    tools::{self, Ctx, Effect, Out},
    McpConfig,
};
use axum::{
    body::{to_bytes, Body},
    extract::{Request, State},
    http::{header, HeaderMap, HeaderValue, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
};
use base64::Engine as _;
use mathaxis_numeric::Control;
use parking_lot::Mutex;
use rmcp::{
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, DiscoverResult,
        Implementation, InitializeRequestParams, ListToolsResult, PaginatedRequestParams,
        ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
    },
    service::{RequestContext, RoleServer},
    transport::streamable_http_server::{
        session::never::NeverSessionManager, StreamableHttpServerConfig, StreamableHttpService,
    },
    ErrorData, ServerHandler,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};
use tokio_util::sync::CancellationToken;

/// Tamaño máximo de una petición.
pub const MAX_BODY: usize = 4 << 20;
/// Llamadas que se ejecutan a la vez; las demás esperan su turno.
const MAX_CALLS: usize = 4;

const INSTRUCTIONS: &str =
    "MathAxis is a 2D and 3D graphing calculator open on the user's screen. \
    Every change is drawn live and the user can undo it. Start with get_scene to learn the ids. \
    Add functions, curves, surfaces, vector fields, matrices and differential equations with \
    add_expression, calculate with evaluate, integrate, find_features or linear_algebra, and look \
    at the result with capture_view. Angles are in radians unless set_angle_unit says otherwise, and names such as x_1 are \
    single variables.";

/// Cálculos en marcha, para poder cancelarlos: cliente e identificador.
type Running = Mutex<HashMap<(String, String), Control>>;

struct Shared {
    hub: Arc<Hub>,
    host: Arc<dyn Host>,
    folders: Vec<PathBuf>,
    token: String,
    running: Running,
    turn: tokio::sync::Semaphore,
}

/// Atiende el protocolo. Sin estado solo describe el servidor.
#[derive(Clone)]
struct Handler(Option<Arc<Shared>>);

fn announced() -> Vec<Tool> {
    tools::catalog()
        .iter()
        .map(|t| {
            let notes = ToolAnnotations::with_title(t.title)
                .read_only(t.effect == Effect::Read)
                .destructive(t.effect == Effect::Files)
                .open_world(false);
            Tool::new(t.name, t.description, t.schema.clone())
                .with_title(t.title)
                .with_annotations(notes)
        })
        .collect()
}

/// Quien llama: su agente y, si lo envía, su identificador de proceso.
fn caller(h: &HeaderMap) -> String {
    let get = |k: &str| h.get(k).and_then(|v| v.to_str().ok()).unwrap_or_default();
    format!("{} {}", get("user-agent"), get("x-mathaxis-bridge"))
}

fn id_text(id: &Value) -> String {
    id.to_string()
}

/// Cancela el cálculo si se abandona la petición.
struct Guard {
    shared: Arc<Shared>,
    key: (String, String),
    ctl: Control,
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.ctl.cancel();
        self.shared.running.lock().remove(&self.key);
    }
}

impl ServerHandler for Handler {
    fn get_info(&self) -> ServerConfig {
        let me = Implementation::new("mathaxis", env!("CARGO_PKG_VERSION")).with_title("MathAxis");
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(me)
            .with_instructions(INSTRUCTIONS)
    }

    fn get_tool(&self, name: &str) -> Option<Tool> {
        announced().into_iter().find(|t| t.name == name)
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(announced()))
    }

    async fn call_tool(
        &self,
        r: CallToolRequestParams,
        cx: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let Some(shared) = self.0.clone() else {
            return Err(ErrorData::internal_error("MathAxis is not open.", None));
        };
        let Some(tool) = tools::catalog().iter().find(|t| t.name == r.name) else {
            let m = format!("Unknown tool: {}", r.name);
            return Err(ErrorData::invalid_params(m, None));
        };
        let who = cx
            .extensions
            .get::<axum::http::request::Parts>()
            .map(|p| caller(&p.headers))
            .unwrap_or_default();
        let ctl = Control::default();
        let key = (who, id_text(&cx.id.clone().into_json_value()));
        shared.running.lock().insert(key.clone(), ctl.clone());
        let guard = Guard {
            shared: shared.clone(),
            key,
            ctl: ctl.clone(),
        };
        let args = Value::Object(r.arguments.unwrap_or_default());
        let work = async {
            let _turn = shared.turn.acquire().await;
            let c = Ctx {
                hub: shared.hub.clone(),
                host: shared.host.clone(),
                folders: shared.folders.clone(),
                ctl: ctl.clone(),
            };
            tokio::task::spawn_blocking(move || tools::call(&c, tool, args)).await
        };
        let done = tokio::select! {
            r = work => r,
            () = cx.ct.cancelled() => {
                return Err(ErrorData::internal_error("The request was cancelled.", None));
            }
        };
        drop(guard);
        let result = match done {
            Ok(Ok(o)) => success(o),
            Ok(Err(e)) => CallToolResult::error(vec![ContentBlock::text(e)]),
            Err(_) => return Err(ErrorData::internal_error("Internal error", None)),
        };
        Ok(result.into())
    }
}

fn success(o: Out) -> CallToolResult {
    let mut r = CallToolResult::structured(o.value);
    if let Some(png) = o.image {
        let data = base64::engine::general_purpose::STANDARD.encode(png);
        r.content.insert(0, ContentBlock::image(data, "image/png"));
    }
    r
}

/// Lo que se puede responder con la ventana cerrada.
pub fn offline(method: &str, params: &Value) -> Option<Result<Value, String>> {
    let h = Handler(None);
    let v = match method {
        "ping" => Ok(serde_json::json!({})),
        "initialize" => match serde_json::from_value::<InitializeRequestParams>(params.clone()) {
            Ok(p) => match h.negotiate_initialize(&p) {
                Ok(r) => serde_json::to_value(r),
                Err(e) => return Some(Err(e.message.into_owned())),
            },
            Err(e) => return Some(Err(e.to_string())),
        },
        "server/discover" => {
            let v = h.supported_protocol_versions().into_owned();
            serde_json::to_value(DiscoverResult::from_server_info(v, h.get_info()))
        }
        "tools/list" => {
            let mut l = ListToolsResult::with_all_items(announced());
            if params["_meta"].get(META_VERSION).is_none() {
                // Las versiones anteriores del protocolo no lo conocen.
                l.result_type = None;
            }
            serde_json::to_value(l)
        }
        _ => return None,
    };
    Some(v.map_err(|e| e.to_string()))
}

/// Clave con la que cada petición declara su versión del protocolo.
pub const META_VERSION: &str = "io.modelcontextprotocol/protocolVersion";

/// Servidor en ejecución. Se detiene al soltarlo.
pub struct McpServer {
    addr: SocketAddr,
    stop: CancellationToken,
    shared: Arc<Shared>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl McpServer {
    /// Escucha solo en `127.0.0.1`. El puerto 0 elige uno libre.
    pub fn start(cfg: &McpConfig, hub: Arc<Hub>, host: Arc<dyn Host>) -> Result<Self, ServerState> {
        let failed = |e: std::io::Error| ServerState::Failed(e.to_string());
        let listener =
            std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, cfg.port)).map_err(|e| {
                match e.kind() {
                    std::io::ErrorKind::AddrInUse => ServerState::PortTaken(cfg.port),
                    _ => failed(e),
                }
            })?;
        listener.set_nonblocking(true).map_err(failed)?;
        let addr = listener.local_addr().map_err(failed)?;
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(MAX_CALLS)
            .thread_name("mathaxis-mcp")
            // Las pilas por defecto de Windows no bastan para expresiones muy anidadas.
            .thread_stack_size(8 << 20)
            .enable_all()
            .build()
            .map_err(failed)?;
        let shared = Arc::new(Shared {
            hub,
            host,
            folders: cfg.folders.clone(),
            token: cfg.token.clone(),
            running: Mutex::default(),
            turn: tokio::sync::Semaphore::new(MAX_CALLS),
        });
        let stop = CancellationToken::new();
        let config = StreamableHttpServerConfig::default()
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_max_request_body_bytes(MAX_BODY)
            .with_cancellation_token(stop.clone());
        let handler = Handler(Some(shared.clone()));
        let service = StreamableHttpService::new(
            move || Ok(handler.clone()),
            Arc::new(NeverSessionManager::default()),
            config,
        );
        let app = Router::new()
            .route_service("/mcp", service)
            .layer(middleware::from_fn_with_state(shared.clone(), gate));
        let stopped = stop.clone();
        let thread = std::thread::Builder::new()
            .name("mathaxis-mcp".into())
            .spawn(move || {
                rt.block_on(async move {
                    let Ok(listener) = tokio::net::TcpListener::from_std(listener) else {
                        return;
                    };
                    tokio::select! {
                        _ = axum::serve(listener, app) => {}
                        () = stopped.cancelled() => {}
                    }
                });
                // No espera a cálculos en curso al cerrar o reiniciar.
                rt.shutdown_background();
            })
            .map_err(failed)?;
        Ok(Self {
            addr,
            stop,
            shared,
            thread: Some(thread),
        })
    }

    pub fn addr(&self) -> SocketAddr {
        self.addr
    }
}

impl Drop for McpServer {
    fn drop(&mut self) {
        self.stop.cancel();
        for c in self.shared.running.lock().values() {
            c.cancel();
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Comparación en tiempo constante respecto al contenido.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// `host[:puerto]` de bucle local.
fn is_local(host: &str) -> bool {
    let h = match host.rsplit_once(':') {
        Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h,
        _ => host,
    };
    ["127.0.0.1", "localhost", "[::1]"]
        .iter()
        .any(|l| h.eq_ignore_ascii_case(l))
}

/// Impide que una página web alcance el servidor mediante DNS rebinding y
/// comprueba el token cuando está configurado.
fn authorize(token: &str, h: &HeaderMap) -> Result<(), StatusCode> {
    let get = |k| h.get(k).and_then(|v| v.to_str().ok());
    if !get(header::HOST).is_some_and(is_local) {
        return Err(StatusCode::FORBIDDEN);
    }
    if h.contains_key(header::ORIGIN) {
        let local = get(header::ORIGIN)
            .and_then(|o| o.split_once("://"))
            .is_some_and(|(_, host)| is_local(host));
        if !local {
            return Err(StatusCode::FORBIDDEN);
        }
    }
    if !token.is_empty() {
        let given = get(header::AUTHORIZATION)
            .and_then(|a| a.strip_prefix("Bearer "))
            .unwrap_or_default();
        if !same(given.as_bytes(), token.as_bytes()) {
            return Err(StatusCode::UNAUTHORIZED);
        }
    }
    Ok(())
}

/// Rechazo sin leer el cuerpo. La conexión se cierra después y hay que decirlo:
/// si no, el cliente la reutiliza y pierde la petición siguiente.
fn refuse(code: StatusCode) -> Response {
    let mut r = code.into_response();
    r.headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("close"));
    r
}

/// Autoriza cada petición y atiende las cancelaciones, que sin sesiones no
/// llegarían al cálculo que deben detener.
async fn gate(State(s): State<Arc<Shared>>, req: Request, next: Next) -> Response {
    if let Err(code) = authorize(&s.token, req.headers()) {
        let mut r = refuse(code);
        if code == StatusCode::UNAUTHORIZED {
            r.headers_mut()
                .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
        }
        return r;
    }
    let (parts, body) = req.into_parts();
    let Ok(body) = to_bytes(body, MAX_BODY).await else {
        return refuse(StatusCode::PAYLOAD_TOO_LARGE);
    };
    const CANCEL: &[u8] = b"notifications/cancelled";
    if body.len() < 4096 && body.windows(CANCEL.len()).any(|w| w == CANCEL) {
        if let Ok(v) = serde_json::from_slice::<Value>(&body) {
            if v["method"] == "notifications/cancelled" {
                let key = (caller(&parts.headers), id_text(&v["params"]["requestId"]));
                if let Some(c) = s.running.lock().get(&key) {
                    c.cancel();
                }
            }
        }
    }
    next.run(Request::from_parts(parts, Body::from(body))).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_loopback_hosts() {
        for ok in ["127.0.0.1:47851", "localhost", "LocalHost:1", "[::1]:80"] {
            assert!(is_local(ok), "{ok}");
        }
        for bad in [
            "evil.com",
            "127.0.0.1.evil.com:80",
            "localhost.evil.com",
            "",
        ] {
            assert!(!is_local(bad), "{bad}");
        }
        assert!(same(b"abc", b"abc") && !same(b"abc", b"abd") && !same(b"abc", b"ab"));
    }

    #[test]
    fn every_tool_is_described() {
        let all = announced();
        assert_eq!(all.len(), 44);
        for t in &all {
            assert!(
                t.description.as_ref().is_some_and(|d| d.len() > 20),
                "{}",
                t.name
            );
            assert_eq!(t.input_schema["type"], "object", "{}", t.name);
            let text = serde_json::to_string(&t.input_schema).unwrap();
            assert!(!text.contains("$ref"), "{}", t.name);
        }
    }
}

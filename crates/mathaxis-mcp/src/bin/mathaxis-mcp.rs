//! Puente stdio: reenvía JSON-RPC a la ventana abierta de MathAxis.

use mathaxis_mcp::{
    server::{offline, META_VERSION},
    McpConfig,
};
use serde_json::{json, Value};
use std::{
    collections::HashSet,
    io::{BufRead, Write},
    sync::{mpsc, Arc, Mutex, PoisonError},
};

const HELP: &str = "mathaxis-mcp — puente stdio para el servidor MCP de MathAxis

Uso: mathaxis-mcp [--port PUERTO] [--token TOKEN]

Sin opciones usa el puerto y el token configurados en MathAxis. También admite
las variables MATHAXIS_MCP_PORT y MATHAXIS_MCP_TOKEN.";

fn configure() -> Result<Option<McpConfig>, String> {
    let mut cfg = McpConfig::load();
    let port = |v: String| v.parse().map_err(|_| format!("Invalid port: {v}"));
    if let Ok(p) = std::env::var("MATHAXIS_MCP_PORT") {
        cfg.port = port(p)?;
    }
    if let Ok(t) = std::env::var("MATHAXIS_MCP_TOKEN") {
        cfg.token = t;
    }
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("Missing value for {a}"));
        match a.as_str() {
            "--port" => cfg.port = port(value()?)?,
            "--token" => cfg.token = value()?,
            "--version" => {
                println!("mathaxis-mcp {}", env!("CARGO_PKG_VERSION"));
                return Ok(None);
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(None);
            }
            _ => return Err(format!("Unknown option: {a}")),
        }
    }
    Ok(Some(cfg))
}

#[derive(Clone)]
struct Link {
    agent: ureq::Agent,
    cfg: McpConfig,
}

impl Link {
    fn new(cfg: McpConfig) -> Link {
        // Conexión directa: un proxy del sistema no debe ver tráfico local.
        let agent = ureq::Agent::config_builder()
            .proxy(None)
            .http_status_as_error(false)
            .build()
            .into();
        Link { agent, cfg }
    }

    /// Envía un mensaje a la ventana; `None` cuando no hay cuerpo que devolver.
    fn send(&self, msg: &Value) -> Result<Option<String>, String> {
        let url = self.cfg.url();
        let mut req = self
            .agent
            .post(&url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .header(
                "User-Agent",
                concat!("mathaxis-mcp/", env!("CARGO_PKG_VERSION")),
            )
            // Distingue a dos puentes que usen los mismos identificadores.
            .header("X-MathAxis-Bridge", std::process::id().to_string());
        if !self.cfg.token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.cfg.token));
        }
        // Las versiones recientes del protocolo repiten estos datos en cabeceras.
        let params = &msg["params"];
        if let Some(v) = params["_meta"][META_VERSION].as_str() {
            req = req.header("MCP-Protocol-Version", v);
            if let Some(m) = msg["method"].as_str() {
                req = req.header("Mcp-Method", m);
            }
            if let Some(n) = params["name"].as_str().filter(|n| n.is_ascii()) {
                req = req.header("Mcp-Name", n);
            }
        }
        let mut res = req.send(msg.to_string()).map_err(|e| match e {
            ureq::Error::Io(_) | ureq::Error::ConnectionFailed => format!(
                "MathAxis is not reachable at {url}. Open the MathAxis window and check that its \
                 MCP server is enabled."
            ),
            e => e.to_string(),
        })?;
        let status = res.status().as_u16();
        let body = res
            .body_mut()
            .with_config()
            .limit(64 << 20)
            .read_to_string()
            .map_err(|e| e.to_string())?;
        match status {
            202 => Ok(None),
            401 => Err("MathAxis rejected the token. Check the token in its MCP settings.".into()),
            // Los errores del protocolo también son respuestas JSON-RPC.
            _ if body.trim_start().starts_with('{') => Ok(Some(body)),
            s => Err(format!("MathAxis answered HTTP {s} {}", body.trim())),
        }
    }
}

fn error(id: &Value, code: i32, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

/// Respuesta local cuando la ventana no está disponible.
fn fallback(msg: &Value, reason: &str) -> Option<String> {
    let id = msg.get("id")?;
    let method = msg.get("method")?.as_str()?;
    let result = match offline(method, &msg["params"]) {
        Some(Ok(r)) => r,
        Some(Err(e)) => return Some(error(id, -32602, &e)),
        // Un error de la herramienta sí llega a quien la usa.
        None if method == "tools/call" => {
            json!({ "content": [{ "type": "text", "text": reason }], "isError": true })
        }
        None => return Some(error(id, -32603, reason)),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
}

fn print(line: &str) -> bool {
    let mut out = std::io::stdout().lock();
    writeln!(out, "{}", line.trim_end())
        .and_then(|()| out.flush())
        .is_ok()
}

fn main() {
    let cfg = match configure() {
        Ok(Some(c)) => c,
        Ok(None) => return,
        Err(e) => {
            eprintln!("{e}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    let link = Link::new(cfg);
    let cancelled: Arc<Mutex<HashSet<String>>> = Arc::default();
    let (tx, rx) = mpsc::channel::<Value>();
    // Las llamadas van en orden: una puede depender de la anterior.
    let worker = {
        let (link, cancelled) = (link.clone(), cancelled.clone());
        std::thread::spawn(move || {
            let dropped = |id: Option<&Value>| {
                let mut c = cancelled.lock().unwrap_or_else(PoisonError::into_inner);
                id.is_some_and(|id| c.remove(&id.to_string()))
            };
            for msg in rx {
                let id = msg.get("id");
                if dropped(id) {
                    continue;
                }
                let reply = match link.send(&msg) {
                    Ok(r) => r,
                    Err(e) => fallback(&msg, &e),
                };
                // Quien canceló ya no espera respuesta.
                if dropped(id) || id.is_none() {
                    continue;
                }
                if reply.is_some_and(|r| !print(&r)) {
                    break;
                }
            }
        })
    };
    for line in std::io::stdin().lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let msg = match serde_json::from_str::<Value>(&line) {
            Ok(m) if m.is_object() => m,
            Ok(_) => {
                print(&error(&Value::Null, -32600, "Expected a JSON-RPC message"));
                continue;
            }
            Err(e) => {
                print(&error(&Value::Null, -32700, &e.to_string()));
                continue;
            }
        };
        if msg["method"] == "notifications/cancelled" {
            // No espera su turno: debe detener el cálculo que está en marcha.
            cancelled
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(msg["params"]["requestId"].to_string());
            let _ = link.send(&msg);
            continue;
        }
        if tx.send(msg).is_err() {
            break;
        }
    }
    drop(tx);
    let _ = worker.join();
}

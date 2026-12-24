//! Protocolo de extremo a extremo: HTTP, puente stdio, seguridad y límites.

use mathaxis_core::{document::View, table::Table, Command, Document};
use mathaxis_mcp::{
    host::{ExportFile, ExportRequest, MeshFile, MeshRequest, Shot, TableRequest},
    Host, Hub, McpConfig, McpServer, Request,
};
use mathaxis_numeric::Control;
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, Stdio},
    sync::{mpsc, Arc},
    time::{Duration, Instant},
};

/// Aplicación mínima: no dibuja, pero deja probar todo lo demás.
struct Plain;

impl Host for Plain {
    fn capture(&self, _: &Document, s: &Shot) -> Result<(Vec<u8>, [u32; 2]), String> {
        Ok((b"png".to_vec(), s.size))
    }
    fn export(
        &self,
        _: &Document,
        r: &ExportRequest,
        p: &std::path::Path,
        _: &Control,
    ) -> Result<ExportFile, String> {
        std::fs::write(p, format!("{r:?}")).unwrap();
        Ok(ExportFile {
            path: p.to_owned(),
            bytes: 1,
            pixels: None,
            frames: None,
        })
    }
    fn fit(&self, _: &Document, _: Option<&[usize]>) -> Option<View> {
        None
    }
    fn mesh(
        &self,
        _: &Document,
        _: Option<usize>,
        _: &MeshRequest,
        _: &Control,
    ) -> Result<MeshFile, String> {
        Ok(MeshFile {
            bytes: b"solid".to_vec(),
            objects: 1,
            triangles: 1,
            size: [1.0; 3],
            watertight: false,
            region: None,
        })
    }
    fn table(&self, _: &Document, _: &TableRequest, _: &Control) -> Result<Table, String> {
        Ok(Table::new("a", &["x"]))
    }
    fn latex(
        &self,
        _: &mathaxis_core::Model,
        input: &str,
        _: Option<&mathaxis_numeric::answer::Answer>,
    ) -> (String, Vec<String>) {
        (input.to_owned(), Vec::new())
    }
}

struct Rig {
    hub: Arc<Hub>,
    server: McpServer,
    agent: ureq::Agent,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .proxy(None)
        .http_status_as_error(false)
        .build()
        .into()
}

fn start(cfg: McpConfig) -> Rig {
    let hub = Arc::new(Hub::new(Arc::new(|| {})));
    let cfg = McpConfig { port: 0, ..cfg };
    let server = McpServer::start(&cfg, hub.clone(), Arc::new(Plain)).unwrap();
    Rig {
        hub,
        server,
        agent: agent(),
    }
}

impl Rig {
    fn post(&self, body: &str, headers: &[(&str, &str)]) -> (u16, String) {
        let mut r = self
            .agent
            .post(format!("http://{}/mcp", self.server.addr()))
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream");
        for (k, v) in headers {
            r = r.header(*k, *v);
        }
        let mut r = r.send(body).unwrap();
        let text = r.body_mut().read_to_string().unwrap_or_default();
        (r.status().as_u16(), text)
    }

    fn rpc(&self, method: &str, params: Value) -> Value {
        let body = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let (code, text) = self.post(&body.to_string(), &[]);
        assert_eq!(code, 200, "{text}");
        serde_json::from_str(&text).unwrap()
    }

    fn call(&self, tool: &str, args: Value) -> Result<Value, String> {
        let v = self.rpc("tools/call", json!({ "name": tool, "arguments": args }));
        let r = &v["result"];
        assert!(r.is_object(), "{v}");
        if r["isError"] == true {
            return Err(r["content"][0]["text"].as_str().unwrap().to_owned());
        }
        Ok(r["structuredContent"].clone())
    }

    fn ok(&self, tool: &str, args: Value) -> Value {
        self.call(tool, args)
            .unwrap_or_else(|e| panic!("{tool}: {e}"))
    }

    fn bad(&self, tool: &str, args: Value) -> String {
        match self.call(tool, args) {
            Err(e) => e,
            Ok(v) => panic!("{tool}: {v}"),
        }
    }
}

const PING: &str = r#"{"jsonrpc":"2.0","id":1,"method":"ping"}"#;

fn hello() -> Value {
    json!({
        "protocolVersion": "2025-06-18",
        "capabilities": {},
        "clientInfo": { "name": "test", "version": "1" },
    })
}

#[test]
fn handshake_and_catalog() {
    let r = start(McpConfig::default());
    let v = r.rpc("initialize", hello());
    assert_eq!(v["result"]["serverInfo"]["name"], "mathaxis");
    assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
    let note = r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#;
    assert_eq!(r.post(note, &[]).0, 202);
    let v = r.rpc("tools/list", json!({}));
    let tools = v["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 59);
    let get = tools.iter().find(|t| t["name"] == "get_scene").unwrap();
    assert_eq!(get["annotations"]["readOnlyHint"], true);
    // Los clientes leen los esquemas en inglés.
    let spanish = |c: char| "áéíóúñÁÉÍÓÚÑ¿¡".contains(c);
    let text = v["result"].to_string().replace("Poincaré", "");
    assert!(!text.contains(spanish), "{text}");
    let v = r.rpc("tools/call", json!({ "name": "nope", "arguments": {} }));
    assert!(v["error"]["message"].as_str().unwrap().contains("nope"));
    assert_ne!(r.post("{", &[]).0, 200);
}

#[test]
fn only_local_and_authorized_requests() {
    let r = start(McpConfig {
        token: "secreto".into(),
        ..Default::default()
    });
    let key = ("Authorization", "Bearer secreto");
    assert_eq!(r.post(PING, &[]).0, 401);
    assert_eq!(r.post(PING, &[("Authorization", "Bearer otro")]).0, 401);
    assert_eq!(r.post(PING, &[key]).0, 200);
    assert_eq!(
        r.post(PING, &[key, ("Origin", "https://evil.example")]).0,
        403
    );
    assert_eq!(r.post(PING, &[key, ("Origin", "null")]).0, 403);
    assert_eq!(
        r.post(PING, &[key, ("Origin", "http://localhost:3000")]).0,
        200
    );
    assert_eq!(r.post(PING, &[key, ("Host", "evil.example")]).0, 403);
    let big = format!("{{\"x\":\"{}\"}}", "a".repeat(5 << 20));
    // El servidor puede cortar la conexión antes de recibirlo entero.
    let sent = r
        .agent
        .post(format!("http://{}/mcp", r.server.addr()))
        .header("Authorization", "Bearer secreto")
        .send(&big);
    assert!(sent.map_or(true, |s| s.status().as_u16() == 413));
    assert_eq!(r.post(PING, &[key]).0, 200);
}

#[test]
fn scene_changes_are_single_undo_steps() {
    let r = start(McpConfig::default());
    let v = r.ok(
        "add_expression",
        json!({ "inputs": ["z = a sin(x) cos(y)", "k = 2"] }),
    );
    assert_eq!(v["created_parameters"], json!(["a"]));
    let id = v["added"][0]["id"].as_str().unwrap().to_owned();
    assert_eq!(v["added"][0]["kind"], "explicit_surface");
    let steps: Vec<(&str, Value)> = vec![
        (
            "update_expression",
            json!({ "id": id, "input": "z = b x", "color": "#112233" }),
        ),
        ("set_visibility", json!({ "ids": [id], "visible": false })),
        ("set_parameter", json!({ "name": "a", "value": 1.5 })),
        (
            "animate_parameter",
            json!({ "name": "a", "playing": false, "speed": 2 }),
        ),
        ("set_view", json!({ "mode": "split", "x": [-3, 3] })),
        ("set_camera", json!({ "preset": "top" })),
        (
            "set_clip_plane",
            json!({ "normal": [1, 0, 0], "offset": 1 }),
        ),
        ("set_section", json!({ "normal": [0, 1, 0], "offset": 0.5 })),
        ("remove_expression", json!({ "ids": [id] })),
        (
            "load_example",
            json!({ "id": "atractor-de-lorenz", "discard_unsaved": true }),
        ),
        (
            "simulate_ode",
            json!({ "equations": ["x' = -x", "x(0) = 1"] }),
        ),
        (
            "poincare_section",
            json!({ "equations": ["u'' = -u + cos(2t) - u'"], "section": "sin(t)", "keep": 9 }),
        ),
        (
            "add_expression",
            json!({ "inputs": ["note"], "kind": "note" }),
        ),
    ];
    let doc = || r.hub.session.lock().doc().clone();
    for (tool, args) in steps {
        let before = doc();
        r.ok(tool, args);
        let after = doc();
        assert_ne!(before, after, "{tool}");
        let u = r.ok("undo", json!({}));
        assert_eq!(u["steps"], json!([format!("MCP: {tool}")]));
        assert_eq!(before, doc(), "{tool}");
        r.ok("redo", json!({}));
        assert_eq!(after, doc(), "{tool}");
    }
    assert!(r.bad("redo", json!({})).contains("nothing"));
    let log = r.hub.log.lock();
    assert!(log.iter().any(|e| e.tool == "set_camera" && e.ok));
    assert!(log.iter().any(|e| e.tool == "redo" && !e.ok));
}

#[test]
fn mistakes_change_nothing_and_are_explained() {
    let r = start(McpConfig::default());
    let doc = r.hub.session.lock().doc().clone();
    let e = r.bad("add_expression", json!({ "inputs": ["y = x", "y = sin("] }));
    assert!(e.contains("sin("), "{e}");
    assert!(r
        .bad("add_expression", json!({ "input": "y = x" }))
        .contains("\"input\""));
    assert!(r
        .bad("update_expression", json!({ "id": "zz", "input": "1" }))
        .contains("zz"));
    assert!(r.bad("set_view", json!({ "x": [3, 1] })).len() > 5);
    assert!(r.bad("set_view", json!({ "mode": "4d" })).contains("4d"));
    assert!(
        r.bad("set_parameter", json!({ "name": "a", "min": 3, "max": 1 }))
            .len()
            > 5
    );
    assert!(r
        .bad("load_example", json!({ "id": "x" }))
        .contains("silla-de-montar"));
    assert!(r
        .bad("evaluate", json!({ "expression": "x + q" }))
        .contains('q'));
    assert!(r
        .bad("simulate_ode", json!({ "equations": ["y = x"] }))
        .contains("x'"));
    assert!(r
        .bad("capture_view", json!({ "width": 90000 }))
        .contains("2000"));
    assert_eq!(doc, *r.hub.session.lock().doc());
}

fn close(v: &Value, x: f64, tol: f64) {
    let y = v.as_f64().unwrap_or(f64::NAN);
    assert!((y - x).abs() <= tol, "{v} != {x}");
}

#[test]
fn calculations() {
    let r = start(McpConfig::default());
    r.hub
        .session
        .lock()
        .execute(Command::add("f(x) = x^3 - 3x"), "")
        .unwrap();
    let last = |v: &Value| v["lines"].as_array().unwrap().last().unwrap().clone();
    let v = r.ok("evaluate", json!({ "expression": "f(2) + 1/3" }));
    assert_eq!(v["lines"][0]["exact"], true);
    close(&last(&v)["value"], 7.0 / 3.0, 1e-12);
    let v = r.ok(
        "evaluate",
        json!({ "expression": "x^2 + y", "at": { "x": 1e-7, "y": "pi" } }),
    );
    close(&last(&v)["value"], std::f64::consts::PI, 1e-12);
    let v = r.ok(
        "evaluate",
        json!({ "expression": "(x, 2x)", "at": { "x": 3 } }),
    );
    close(&last(&v["components"][1])["value"], 6.0, 0.0);
    let v = r.ok(
        "differentiate",
        json!({ "expression": "x^2 sin(x)", "at": { "x": 1 } }),
    );
    let want = 2.0 * 1f64.sin() + 1f64.cos();
    close(&last(&v["value_at_point"])["value"], want, 1e-12);
    let v = r.ok(
        "differentiate",
        json!({ "expression": "x y^2", "kind": "gradient" }),
    );
    assert!(v["text"].as_str().unwrap().contains("2x y"), "{v}");
    let v = r.ok("simplify", json!({ "expression": "(x^2 - 1)/(x - 1)" }));
    assert_eq!(v["expression"], "x + 1");
    assert_eq!(v["conditions"].as_array().unwrap().len(), 1);
    let v = r.ok(
        "taylor_series",
        json!({ "expression": "exp(x)", "order": 2 }),
    );
    assert!(v["text"].as_str().unwrap().contains("x^2"), "{v}");
    let l = |a: &str, x: Value, y: Value| json!({ "variable": a, "from": x, "to": y });
    let v = r.ok(
        "integrate",
        json!({ "expression": "exp(-x^2)", "limits": [l("x", json!(0), json!("inf"))] }),
    );
    close(&last(&v)["value"], 0.886226925452758, 1e-9);
    let v = r.ok(
        "integrate",
        json!({ "expression": "1", "limits": [
            l("x", json!(-1), json!(1)),
            l("y", json!("-sqrt(1-x^2)"), json!("sqrt(1-x^2)")),
        ] }),
    );
    close(&last(&v)["value"], std::f64::consts::PI, 1e-6);
    let v = r.ok(
        "find_features",
        json!({ "expression": "f(x)", "find": "extrema", "from": -3, "to": 3 }),
    );
    let p = v["points"].as_array().unwrap();
    assert_eq!(
        (&p[0]["kind"], &p[1]["kind"]),
        (&json!("maximum"), &json!("minimum"))
    );
    let v = r.ok(
        "linear_algebra",
        json!({ "operation": "eigen", "matrix": [[0, -1], [1, 0]] }),
    );
    assert!(v.to_string().contains("\"im\":1.0"), "{v}");
    let v = r.ok(
        "linear_algebra",
        json!({ "operation": "solve", "matrix": [[2, 1], [1, 3]], "b": [3, 5] }),
    );
    let x = &v["lines"][1]["value"];
    close(&x[0][0], 0.8, 1e-12);
    close(&x[1][0], 1.4, 1e-12);
}

#[test]
fn dynamics() {
    let r = start(McpConfig::default());
    let doc = r.hub.session.lock().doc().clone();
    let eq = json!([
        "x' = sigma (y - x)",
        "y' = x (rho - z) - y",
        "z' = x y - beta z",
        "x(0) = 1",
        "y(0) = 1",
        "z(0) = 1",
    ]);
    let set = json!({ "sigma": 10, "rho": 28, "beta": "8/3" });
    let v = r.ok(
        "simulate_ode",
        json!({ "equations": eq, "parameters": set, "duration": 1, "show": false }),
    );
    assert_eq!(doc, *r.hub.session.lock().doc());
    let end = &v["trajectories"][0]["final_state"];
    for (k, x) in [-9.378570, -8.357034, 29.362325].into_iter().enumerate() {
        close(&end[k], x, 1e-5);
    }
    // Rígido: el automático pasa a Radau y lo dice.
    let stiff = json!(["y' = -1000000 (y - cos(t))", "y(0) = 0"]);
    let v = r.ok(
        "simulate_ode",
        json!({ "equations": stiff, "duration": 3, "show": false }),
    );
    let t = &v["trajectories"][0];
    assert_eq!(t["stop"], "completed");
    assert!(t["stiff_from"].as_f64().is_some_and(|x| x < 1.0), "{t}");
    close(&t["final_state"][0], 3f64.cos(), 1e-6);
    // Un proyectil que se detiene al llegar al suelo.
    let fall = json!(["y'' = -9.8", "y(0) = 20", "y'(0) = 0"]);
    let v = r.ok(
        "simulate_ode",
        json!({ "equations": fall, "show": false, "method": "radau",
                "events": [{ "expression": "y = 0", "direction": "down", "stop": true }] }),
    );
    let t = &v["trajectories"][0];
    assert_eq!(t["stop"], "event");
    close(&t["final_time"], (40.0f64 / 9.8).sqrt(), 1e-7);
    assert_eq!(t["events"][0]["direction"], "down");
    let bad = json!({ "equations": fall, "show": false, "events": [{ "expression": "q" }] });
    assert!(r.bad("simulate_ode", bad).contains("q"));
    let v = r.ok(
        "poincare_section",
        json!({ "equations": eq, "parameters": set, "section": "z = 27", "keep": 200,
                "max_points": 20, "show": false }),
    );
    let t = &v["trajectories"][0];
    assert_eq!(
        (&t["points"], t["rows"].as_array().unwrap().len()),
        (&json!(200), 20)
    );
    close(&t["rows"][3][3], 27.0, 1e-6);
    let bad = json!({ "equations": eq, "parameters": set, "section": "z +" });
    r.bad("poincare_section", bad);
    let map = json!({ "equations": ["map: x -> x/2"], "section": "x" });
    assert!(r.bad("poincare_section", map).contains("differential"));
    assert_eq!(doc, *r.hub.session.lock().doc());

    let osc = json!(["x' = y", "y' = -x - c y"]);
    let v = r.ok(
        "phase_portrait",
        json!({ "equations": osc, "parameters": { "c": 0.2 }, "initial_states": [[2, 0]] }),
    );
    assert_eq!(v["equilibria"][0]["stability"], "stable_focus");
    assert_eq!(v["ids"].as_array().unwrap().len(), 2);
    // Las mismas variables sustituyen al sistema anterior.
    r.ok(
        "simulate_ode",
        json!({ "equations": ["x' = -x", "x(0) = 1"] }),
    );
    let rows = r.hub.session.lock().doc().expressions.len();
    assert_eq!(rows, 2);
    let map = json!(["map: x -> r x (1 - x)", "x(0) = 0.2"]);
    let v = r.ok(
        "simulate_ode",
        json!({ "equations": map, "parameters": { "r": 3.2 }, "show": false }),
    );
    assert_eq!(v["period"], 2);
    let v = r.ok(
        "bifurcation",
        json!({ "equations": map, "parameter": "r", "from": 2.8, "to": 3.5, "max_points": 8,
                "transient": 2000 }),
    );
    let s = v["samples"].as_array().unwrap();
    assert_eq!(s[0]["distinct_values"], 1);
    assert_eq!(s[7]["distinct_values"], 4);
}

#[test]
fn chaos_and_basins() {
    let r = start(McpConfig::default());
    let map = json!(["map: x -> r x (1 - x)", "x(0) = 0.3"]);
    let v = r.ok(
        "lyapunov",
        json!({ "equations": map, "parameters": { "r": 4 }, "show": false }),
    );
    close(&v["exponents"][0], 2f64.ln(), 0.01);
    assert_eq!(v["motion"], "chaotic");
    let v = r.ok(
        "lyapunov",
        json!({ "equations": map, "parameter": "r", "from": 2.5, "to": 4, "max_points": 4 }),
    );
    assert_eq!(v["rows"].as_array().unwrap().len(), 4);
    close(&v["rows"][0][1], 0.5f64.ln(), 1e-6);
    assert!(r
        .bad("lyapunov", json!({ "equations": map, "parameter": "r" }))
        .contains("from"));
    let well = json!(["x' = y", "y' = x - x^3 - c y"]);
    let args = json!({ "equations": well, "parameters": { "c": 0.3 }, "x": [-3, 3], "y": [-3, 3] });
    let v = r.ok("basins", args);
    let list = v["attractors"].as_array().unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0]["type"], "fixed_point");
    close(&list[0]["at"][0], -1.0, 1e-9);
    close(&list[0]["share"], 0.5, 0.01);
    r.bad(
        "basins",
        json!({ "equations": map, "x": [0, 1], "y": [0, 1] }),
    );
    let v = r.ok(
        "add_expression",
        json!({ "inputs": ["complex: julia(z^2 - 0.8 + 0.156i)"] }),
    );
    assert_eq!(v["added"][0]["kind"], "fractal");
    let id = &v["added"][0]["id"];
    let style = json!({ "colormap": "viridis" });
    r.ok("update_expression", json!({ "id": id, "style": style }));
}

#[test]
fn partial_differential_equations() {
    let r = start(McpConfig::default());
    // Calor en una barra con un valor conocido.
    let heat = json!([
        "pde: u_t = u_xx, x = 0..1, t = 0..0.2",
        "u(x, 0) = sin(pi x)",
        "u(0, t) = 0",
        "u(1, t) = 0"
    ]);
    let v = r.ok(
        "solve_pde",
        json!({ "equations": heat, "at": [{ "x": 0.5, "t": 0.1 }], "max_points": 3 }),
    );
    close(&v["values"][0]["u"], 0.372707838853438, 1e-6);
    assert!(v["error_estimate"].as_f64().unwrap() < 1e-5);
    assert_eq!(
        (&v["stable"], &v["stop"]),
        (&json!(true), &json!("completed"))
    );
    assert_eq!(v["final_profile"].as_array().unwrap().len(), 3);
    assert_eq!(v["ids"].as_array().unwrap().len(), 4);
    // Un paso fijo demasiado grande se señala.
    let v = r.ok(
        "solve_pde",
        json!({ "step": 0.001, "nodes": 100, "show": false }),
    );
    assert_eq!(v["stable"], false);
    // Un equilibrio no tiene tiempo.
    let plate = json!([
        "pde: laplacian(u) = 0",
        "u(0, y) = y",
        "u(1, y) = y",
        "u(x, 0) = 0",
        "u(x, 1) = 1"
    ]);
    let v = r.ok(
        "solve_pde",
        json!({ "equations": plate, "nodes": 32, "at": [{ "x": 0.3, "y": 0.25 }],
            "drawing": "surface" }),
    );
    close(&v["values"][0]["u"], 0.25, 1e-9);
    assert_eq!(v["scheme"], "newton_equilibrium");
    // Lo que no se puede resolver se explica.
    let back = json!(["pde: w_t = -w_xx", "w(x, 0) = x"]);
    assert!(r
        .bad("solve_pde", json!({ "equations": back }))
        .contains("well posed"));
    let none = json!(["pde: w_t = w_xx"]);
    assert!(r
        .bad("solve_pde", json!({ "equations": none }))
        .contains("w(x, 0)"));
    r.bad(
        "solve_pde",
        json!({ "equations": ["x' = x"], "show": false }),
    );
    r.bad("simulate_ode", json!({ "equations": heat }));
    r.ok("undo", json!({}));
}

#[test]
fn files_are_protected() {
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir_all(&a).unwrap();
    std::fs::create_dir_all(&b).unwrap();
    let r = start(McpConfig {
        folders: vec![a.clone()],
        ..Default::default()
    });
    let text = |p: &Path, n: &str| p.join(n).to_str().unwrap().to_owned();
    r.ok("add_expression", json!({ "inputs": ["y = x"] }));
    let p = text(&a, "uno.mathaxis");
    assert!(r.bad("save_project", json!({})).contains("path"));
    r.ok("save_project", json!({ "path": p }));
    r.ok("save_project", json!({}));
    assert!(!r.hub.session.lock().is_dirty());
    r.ok("add_expression", json!({ "inputs": ["y = 2x"] }));
    assert!(r
        .bad("open_project", json!({ "path": p }))
        .contains("unsaved"));
    let v = r.ok(
        "open_project",
        json!({ "path": p, "discard_unsaved": true }),
    );
    assert_eq!(v["expressions"].as_array().unwrap().len(), 1);
    r.ok("undo", json!({}));
    assert_eq!(r.hub.session.lock().doc().expressions.len(), 2);
    let out = |p: &Path, n: &str| json!({ "id": "e1", "path": text(p, n) });
    r.ok("export_mesh", out(&a, "m.stl"));
    assert!(r.bad("export_mesh", out(&a, "m.stl")).contains("overwrite"));
    assert!(r.bad("export_mesh", out(&b, "m.stl")).contains("outside"));
    assert!(r.bad("export_mesh", out(&a, "m.exe")).contains(".stl"));
    assert!(r
        .bad(
            "export_mesh",
            json!({ "id": "e1", "path": "//srv/x/m.stl" })
        )
        .contains("etwork"));
    assert!(r
        .bad("export_data", json!({ "path": text(&a, "../b/m.csv") }))
        .contains(".."));
    r.ok("export_data", out(&a, "m.csv"));
    // Las exportaciones largas siguen las mismas reglas.
    let to = |n: &str| json!({ "path": text(&a, n) });
    r.ok("export_image", to("m2.png"));
    assert!(r.bad("export_image", to("m2.png")).contains("overwrite"));
    r.ok("export_image", to("m.svg"));
    assert!(std::fs::read_to_string(a.join("m.svg"))
        .unwrap()
        .starts_with("Svg("));
    r.ok("export_report", to("m.html"));
    assert!(r.bad("export_report", to("m.pdf")).contains(".html"));
    let film = |n: &str, more: Value| {
        let mut v = json!({ "path": text(&a, n), "motion": "camera" });
        v.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        v
    };
    r.ok("export_animation", film("g.gif", json!({})));
    let told = std::fs::read_to_string(a.join("g.gif")).unwrap();
    assert!(told.contains("Turn(360.0)") && told.contains("film: Gif"));
    let bad = |v: Value| r.bad("export_animation", v);
    assert!(bad(film("h.gif", json!({ "transparent": true }))).contains("GIF"));
    assert!(bad(film("h.gif", json!({ "png_sequence": true }))).contains(".png"));
    assert!(bad(film("h.gif", json!({ "motion": "parameter" }))).contains("parameter"));
    let q = json!({ "motion": "parameter", "parameter": "q" });
    assert!(bad(film("h.gif", q)).contains("no parameter"));
    std::fs::write(a.join("h-0001.png"), "x").unwrap();
    let many = film("h.png", json!({ "png_sequence": true }));
    assert!(bad(many).contains("h-0001.png"));
    let v = r.ok(
        "export_mesh",
        json!({ "all_visible": true, "path": text(&a, "m.3mf") }),
    );
    assert_eq!(v["objects"], 1);
    assert!(r
        .bad("export_mesh", json!({ "path": text(&a, "m.glb") }))
        .contains("all_visible"));
    r.ok("capture_view", json!({ "path": text(&a, "m.png") }));
    assert!(a.join("m.png").exists() && !b.join("m.stl").exists());
}

/// Cálculo que tardaría minutos.
fn heavy(ms: u64) -> Value {
    let l = |v: &str| json!({ "variable": v, "from": 0, "to": 1 });
    json!({
        "expression": "sin(1/(x y z + 1e-9)) / sqrt(abs(x - y) + 1e-12)",
        "limits": [l("x"), l("y"), l("z")], "timeout_ms": ms,
    })
}

#[test]
fn long_calculations_stop() {
    let r = start(McpConfig::default());
    let t = Instant::now();
    assert!(r.bad("integrate", heavy(300)).contains("time limit"));
    assert!(t.elapsed() < Duration::from_secs(5));
    // Un aviso de cancelación detiene el cálculo del mismo cliente.
    let t = Instant::now();
    std::thread::scope(|s| {
        let job = s.spawn(|| r.bad("integrate", heavy(60_000)));
        std::thread::sleep(Duration::from_millis(400));
        let note = json!({
            "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 1 },
        });
        assert_eq!(r.post(&note.to_string(), &[]).0, 202);
        assert!(job.join().unwrap().contains("cancelled"));
    });
    assert!(t.elapsed() < Duration::from_secs(10));
}

#[test]
fn stopping_releases_the_port() {
    let r = start(McpConfig::default());
    let port = r.server.addr().port();
    assert_eq!(r.post(PING, &[]).0, 200);
    let hub = r.hub.clone();
    drop(r);
    let cfg = McpConfig {
        port,
        ..Default::default()
    };
    let again = McpServer::start(&cfg, hub.clone(), Arc::new(Plain)).unwrap();
    assert!(McpServer::start(&cfg, hub, Arc::new(Plain)).is_err());
    drop(again);
}

struct Bridge {
    child: Child,
    input: Option<ChildStdin>,
    lines: mpsc::Receiver<Value>,
}

fn bridge(port: u16, token: &str) -> Bridge {
    let dir = std::env::temp_dir().join("mathaxis-sin-ajustes");
    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_mathaxis-mcp"))
        .args(["--port", &port.to_string(), "--token", token])
        .env("MATHAXIS_CONFIG_DIR", dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let out = child.stdout.take().unwrap();
    let (tx, lines) = mpsc::channel();
    std::thread::spawn(move || {
        for l in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(serde_json::from_str(&l).unwrap());
        }
    });
    Bridge {
        input: child.stdin.take(),
        child,
        lines,
    }
}

impl Bridge {
    fn send(&mut self, v: Value) {
        writeln!(self.input.as_mut().unwrap(), "{v}").unwrap();
    }
    fn ask(&mut self, id: i32, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
    }
    fn read(&self) -> Value {
        self.lines.recv_timeout(Duration::from_secs(30)).unwrap()
    }
    fn finish(mut self) {
        drop(self.input.take());
        assert!(self.child.wait().unwrap().success());
        assert!(self.lines.recv_timeout(Duration::from_millis(200)).is_err());
    }
}

#[test]
fn stdio_bridge() {
    let r = start(McpConfig {
        token: "s".into(),
        ..Default::default()
    });
    let mut b = bridge(r.server.addr().port(), "s");
    b.ask(1, "initialize", hello());
    b.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }));
    b.ask(2, "tools/list", json!({}));
    b.ask(
        3,
        "tools/call",
        json!({ "name": "add_expression", "arguments": { "inputs": ["y = x"] } }),
    );
    assert_eq!(b.read()["result"]["serverInfo"]["name"], "mathaxis");
    assert_eq!(b.read()["result"]["tools"].as_array().unwrap().len(), 59);
    assert_eq!(b.read()["result"]["isError"], false);
    assert!(r
        .hub
        .session
        .lock()
        .doc()
        .expressions
        .iter()
        .any(|e| e.input == "y = x"));
    // Una versión reciente del protocolo declara sus datos en cada petición.
    let meta = json!({
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "t", "version": "1" },
    });
    b.ask(
        4,
        "tools/call",
        json!({ "name": "get_scene", "arguments": {}, "_meta": meta }),
    );
    let v = b.read();
    assert_eq!(v["result"]["isError"], false, "{v}");
    // Cancelar deja pasar la siguiente petición y no contesta a la anulada.
    let t = Instant::now();
    b.ask(
        5,
        "tools/call",
        json!({ "name": "integrate", "arguments": heavy(60_000) }),
    );
    b.ask(6, "ping", json!({}));
    std::thread::sleep(Duration::from_millis(400));
    b.send(json!({
        "jsonrpc": "2.0", "method": "notifications/cancelled", "params": { "requestId": 5 },
    }));
    assert_eq!(b.read()["id"], 6);
    assert!(t.elapsed() < Duration::from_secs(10));
    b.finish();
}

#[test]
fn bridge_works_with_the_window_closed() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let mut b = bridge(port, "");
    b.ask(1, "initialize", hello());
    b.ask(2, "tools/list", json!({}));
    b.ask(
        3,
        "tools/call",
        json!({ "name": "get_scene", "arguments": {} }),
    );
    b.ask(4, "resources/list", json!({}));
    assert_eq!(b.read()["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(b.read()["result"]["tools"].as_array().unwrap().len(), 59);
    let v = b.read();
    assert_eq!(v["result"]["isError"], true);
    let text = v["result"]["content"][0]["text"].as_str().unwrap();
    assert!(text.contains("Open the MathAxis window"), "{text}");
    assert!(b.read()["error"].is_object());
    writeln!(b.input.as_mut().unwrap(), "no es json").unwrap();
    assert_eq!(b.read()["error"]["code"], -32700);
    b.finish();
    let v = std::process::Command::new(env!("CARGO_BIN_EXE_mathaxis-mcp"))
        .arg("--version")
        .output()
        .unwrap();
    let want = concat!("mathaxis-mcp ", env!("CARGO_PKG_VERSION"));
    assert_eq!(String::from_utf8(v.stdout).unwrap().trim(), want);
}

#[test]
fn geometry_is_constructed_and_moved() {
    let r = start(McpConfig::default());
    let v = r.ok(
        "construct",
        json!({ "steps": [
            { "object": "polygon", "from": ["(0, 0)", "(4, 0)", "(1, 3)"], "name": "T" },
            { "object": "area", "from": ["T"] },
            { "object": "circle", "from": ["A", 2] },
            { "object": "pointon", "from": ["c", 0.25], "name": "P" },
            { "object": "locus", "from": ["midpoint(P, B)", "P"] },
        ] }),
    );
    let rows: Vec<&str> = v["added"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["input"].as_str().unwrap())
        .collect();
    assert_eq!(
        rows,
        [
            "A = (0, 0)",
            "B = (4, 0)",
            "C = (1, 3)",
            "T = polygon(A, B, C)",
            "d = area(T)",
            "c = circle(A, 2)",
            "P = pointon(c, 0.25)",
            "l = locus(midpoint(P, B), P)",
        ]
    );
    let v = r.ok("move_point", json!({ "point": "C", "to": [1, 5] }));
    assert_eq!(v["point"]["input"], "C = (1, 5)");
    assert_eq!(v["reached"], true);
    // Un punto sobre un objeto no se separa de él.
    let v = r.ok("move_point", json!({ "point": "P", "to": [-9, 0] }));
    assert_eq!(v["reached"], false);
    assert!(
        (v["position"][0].as_f64().unwrap() + 2.0).abs() < 1e-6,
        "{v}"
    );
    let area = |r: &Rig| {
        let v = r.ok("get_scene", json!({}));
        let rows = v["expressions"].as_array().unwrap().clone();
        let d = rows.iter().find(|r| r["input"] == "d = area(T)").cloned();
        d.map(|d| d["result"].to_string())
    };
    assert!(area(&r).unwrap().contains("10"));
    // Cada llamada es un paso de deshacer.
    r.ok("undo", json!({}));
    r.ok("undo", json!({}));
    assert!(area(&r).unwrap().contains('6'));
    r.ok("undo", json!({}));
    assert!(area(&r).is_none());
    let e = r.bad(
        "construct",
        json!({ "steps": [
            { "object": "point", "from": ["(1, 2)"], "name": "A" },
            { "object": "segment", "from": ["A", "Z"] },
        ] }),
    );
    assert!(e.contains("Step 2"), "{e}");
    let n = r.ok("get_scene", json!({}))["expressions"]
        .as_array()
        .unwrap()
        .len();
    assert!(n <= 1, "no se añade nada");
    r.ok(
        "construct",
        json!({ "steps": [{ "object": "midpoint", "from": ["(0, 0)", "(2, 2)"], "name": "M" }] }),
    );
    let e = r.bad("move_point", json!({ "point": "M", "to": [1, 1] }));
    assert!(e.contains("computed"), "{e}");
}

#[test]
fn symbolic_calculus_tools() {
    let r = start(McpConfig::default());
    let v = r.ok(
        "integrate_symbolic",
        json!({ "expression": "x e^x", "steps": true }),
    );
    assert_eq!(v["found"], true);
    assert!(v["text"].as_str().unwrap().contains("(x - 1) e^x"), "{v}");
    assert!(v["steps"][0].as_str().unwrap().starts_with("By parts"));
    let v = r.ok("integrate_symbolic", json!({ "expression": "x^x" }));
    assert_eq!(v["found"], false, "{v}");
    let v = r.ok("limit", json!({ "expression": "sin(x)/x", "to": 0 }));
    assert_eq!(v["lines"][0]["value"], 1.0);
    let v = r.ok(
        "limit",
        json!({ "expression": "(1 + 1/n)^n", "variable": "n", "to": "inf" }),
    );
    assert_eq!(v["lines"][0]["expression"], "e", "{v}");
    let v = r.ok(
        "limit",
        json!({ "expression": "abs(x)/x", "to": 0, "side": "left" }),
    );
    assert_eq!(v["lines"][0]["value"], -1.0);
    let v = r.ok("series", json!({ "expression": "1/n^2" }));
    let last = v["lines"][1]["value"].as_f64().unwrap();
    assert!((last - 1.644934066848226).abs() < 1e-12, "{v}");
    let v = r.ok(
        "series",
        json!({ "expression": "x", "kind": "fourier", "terms": 2 }),
    );
    assert!(v["text"].as_str().unwrap().contains("b_{2}"), "{v}");
    assert!(r
        .bad("series", json!({ "expression": "1/n", "terms": 3 }))
        .contains("fourier"));
    let v = r.ok(
        "solve",
        json!({ "equations": ["u^2 + v^2 = 25", "u v = 12"], "region": { "u": [0, 9], "v": [0, 9] } }),
    );
    assert_eq!(v["points"].as_array().unwrap().len(), 2, "{v}");
    let v = r.ok(
        "solve",
        json!({ "equations": ["x^2 + 1 = 0"], "complex": true }),
    );
    assert_eq!(v["points"].as_array().unwrap().len(), 2, "{v}");
    let v = r.ok(
        "linear_algebra",
        json!({ "operation": "rref", "matrix": [[1, 2], [3, 4]], "steps": true }),
    );
    assert!(v["steps"].as_array().unwrap().len() > 2);
    r.ok(
        "linear_algebra",
        json!({ "operation": "change_of_basis", "matrix": [[1, 1], [0, 1]], "b": [2, 3] }),
    );
    let v = r.ok(
        "differentiate",
        json!({ "expression": "(x y, y z, z x)", "kind": "curl", "steps": true }),
    );
    assert!(v["text"].as_str().unwrap().contains("-y"), "{v}");
}

#[test]
fn a_batch_is_one_undo_step() {
    let r = start(McpConfig::default());
    let rows = || r.hub.session.lock().doc().expressions.len();
    let before = rows();
    let v = r.ok(
        "batch",
        json!({ "calls": [
            { "tool": "add_expression", "arguments": { "inputs": ["y = sin(x)"] } },
            { "tool": "set_visibility", "arguments": { "ids": ["$1"], "visible": false } },
            { "tool": "add_expression", "arguments": { "inputs": ["y = x"] } },
            { "tool": "evaluate", "arguments": { "expression": "2 + 2" } },
        ] }),
    );
    assert_eq!(v["results"].as_array().unwrap().len(), 4);
    let doc = r.hub.session.lock().doc().clone();
    let row = |s: &str| doc.expressions.iter().find(|e| e.input == s).unwrap();
    assert!(!row("y = sin(x)").visible && row("y = x").visible);
    r.ok("undo", json!({}));
    assert_eq!(rows(), before);
    // Un fallo a mitad no deja nada hecho.
    let e = r.bad(
        "batch",
        json!({ "calls": [
            { "tool": "add_expression", "arguments": { "inputs": ["y = 1"] } },
            { "tool": "add_expression", "arguments": { "inputs": ["y = ("] } },
        ] }),
    );
    assert!(
        e.starts_with("Call 2") && e.contains("Nothing was changed"),
        "{e}"
    );
    assert_eq!(rows(), before);
    for t in ["batch", "undo", "save_project", "nope"] {
        let e = r.bad("batch", json!({ "calls": [{ "tool": t }] }));
        assert!(e.starts_with("Call 1"), "{e}");
    }
}

#[test]
fn data_tables_and_fits() {
    let r = start(McpConfig::default());
    let csv = "t [s],y\n1,2.1\n2,3.9\n3,6.2\n4,7.8\n5,10.1";
    let v = r.ok("import_data", json!({ "text": csv, "connect": true }));
    let id = v["added"]["id"].as_str().unwrap().to_owned();
    assert_eq!(v["added"]["kind"], "table", "{v}");
    let table = &v["added"]["table"];
    assert_eq!(table["rows"], 5);
    let names: Vec<&str> = table["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names.len(), 2, "{v}");

    // Un ajuste con nombre y el mismo escrito a mano.
    let v = r.ok("fit_model", json!({ "shape": "line" }));
    let near = |v: &Value, want: f64| (v.as_f64().unwrap() - want).abs() < 1e-9;
    assert!(near(&v["parameters"]["m"]["value"], 1.99), "{v}");
    assert!(near(&v["parameters"]["b"]["value"], 0.05), "{v}");
    assert!((v["r_squared"].as_f64().unwrap() - 0.997305).abs() < 1e-6);
    assert_eq!(v["converged"], true);
    assert_eq!(v["points"], 5);
    assert!(v["parameters"]["m"]["standard_error"].as_f64().unwrap() > 0.0);
    // Otras filas y herramientas usan sus parámetros.
    let e = r.ok("evaluate", json!({ "expression": "10 m + b" }));
    assert!(e.to_string().contains("19.95"), "{e}");
    let other = format!("{} ~ p {}^2 + q", names[1], names[0]);
    let v = r.ok("fit_model", json!({ "model": other, "add": false }));
    assert!(v["id"].is_null() && v["parameters"]["p"].is_object());
    let n = r.hub.session.lock().doc().expressions.len();
    assert_eq!(n, 2);

    // Sustituir los datos conserva la fila y rehace el ajuste.
    let v = r.ok(
        "import_data",
        json!({ "id": id, "rows": [[0, 1], [1, 3], [2, null], [3, 7]] }),
    );
    assert_eq!(v["added"]["table"]["columns"][0]["name"], names[0]);
    let e = r.ok("evaluate", json!({ "expression": "m + b" }));
    assert!(e.to_string().contains('3'), "{e}");
    let v = r.ok(
        "import_data",
        json!({
            "rows": [[1, 2, 3], [4, 5, 7]],
            "columns": ["u_1", "v_1", "z_1"],
            "formulas": { "w_1": "ln(u_1)" },
        }),
    );
    assert_eq!(v["added"]["table"]["columns"][3]["formula"], "ln(u_1)");

    // Archivos: solo datos y con ruta absoluta.
    let dir = std::env::temp_dir().join(format!("mathaxis-datos-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("datos.tsv");
    std::fs::write(&f, "a\tc\n1,5\t2\n2,5\t4\n").unwrap();
    let v = r.ok("import_data", json!({ "path": f }));
    let first = &v["added"]["table"]["columns"][0];
    assert_eq!(first["first_values"], json!([1.5, 2.5]), "{v}");
    std::fs::remove_file(&f).unwrap();
    std::fs::remove_dir(&dir).unwrap();

    for (args, want) in [
        (json!({}), "exactly one"),
        (json!({ "text": "" }), ""),
        (json!({ "path": "/etc/passwd" }), ""),
        (json!({ "rows": [[1]], "columns": ["a", "b"] }), "names"),
        (json!({ "rows": [[1]], "columns": ["u_1"] }), "already"),
        (json!({ "rows": [[1]], "columns": ["sin"] }), ""),
        (
            json!({ "rows": [[1]], "columns": ["k_1"], "formulas": { "k_2": "1 +" } }),
            "",
        ),
        (json!({ "rows": [[1]], "id": "no" }), "no"),
    ] {
        let e = r.bad("import_data", args.clone());
        assert!(e.contains(want), "{args}: {e}");
    }
    for (args, want) in [
        (json!({}), "model or shape"),
        (json!({ "model": "y = 3x" }), "~"),
        (json!({ "shape": "line" }), "several tables"),
        (json!({ "shape": "plane", "id": id }), "3 columns"),
        (json!({ "model": "u_1 ~ p v_1^2 + g v_1 + h" }), "points"),
    ] {
        let e = r.bad("fit_model", args.clone());
        assert!(e.contains(want), "{args}: {e}");
    }
    // Todo se deshace.
    let before = r.hub.session.lock().doc().expressions.len();
    r.ok("undo", json!({}));
    assert!(r.hub.session.lock().doc().expressions.len() < before);
}

#[test]
fn lists_complex_numbers_and_project_units() {
    let r = start(McpConfig::default());
    let add = |t: &str| r.ok("add_expression", json!({ "inputs": [t] }))["added"][0].clone();
    let v = add("y = k x for k = 1...3");
    assert!(v["error"].is_null(), "{v}");
    let v = add("complex: w = (z^2 - 1)/(z^2 + 1)");
    assert_eq!(v["kind"], "complex_function", "{v}");
    let v = add("complex: (1 + i)^2");
    let lines = v["result"]["lines"].as_array().unwrap().clone();
    assert_eq!(lines[0]["expression"], "2i", "{v}");
    assert!(lines.iter().any(|l| l["label"] == "Modulus"), "{v}");
    let v = add("a_{n+1} = 0.5 a_n + 1");
    assert_eq!(v["kind"], "discrete_map", "{v}");
    let v = add("F_{n+1} = F_n + F_{n-1}");
    assert_eq!(v["kind"], "sequence", "{v}");

    // Grados y radianes.
    let sin = || r.ok("evaluate", json!({ "expression": "sin(30)" }));
    let before = sin();
    r.ok("set_angle_unit", json!({ "unit": "degrees" }));
    let after = sin();
    assert_ne!(before, after);
    assert_eq!(after["lines"][0]["expression"], "1/2", "{after}");
    assert_eq!(r.ok("get_scene", json!({}))["angle_unit"], "degrees");
    r.ok("undo", json!({}));
    assert_eq!(sin(), before);

    // El reloj avanza sin fin.
    let v = r.ok(
        "set_clock",
        json!({ "playing": true, "speed": 2.0, "time": 5.0 }),
    );
    assert_eq!(v["playing"], true, "{v}");
    for _ in 0..20 {
        r.hub.animate(0.5);
    }
    let t = r.hub.session.lock().doc().value("t").unwrap();
    assert!((t - 25.0).abs() < 1e-9, "{t}");
    let v = r.ok("set_clock", json!({ "playing": false }));
    assert_eq!(v["clock"]["value"], 25.0, "{v}");
    r.bad("set_clock", json!({}));
    r.bad("set_clock", json!({ "speed": -1.0 }));

    // Otra muestra.
    let v = r.ok("resample", json!({}));
    assert!(v["note"].is_string(), "{v}");
    let v = add("randn(5)");
    let id = v["id"].clone();
    let read = || {
        let s = r.ok("get_scene", json!({}));
        let l = s["expressions"].as_array().unwrap().clone();
        l.iter().find(|e| e["id"] == id).unwrap()["result"].clone()
    };
    let one = read();
    r.ok("resample", json!({ "seed": 99 }));
    let two = read();
    assert_ne!(one, two);
    r.ok("resample", json!({ "seed": 1 }));
    r.ok("resample", json!({ "seed": 99 }));
    assert_eq!(read(), two);

    // Las filas se pueden escribir en LaTeX.
    let v = add("\\int_0^1 x^2\\,dx");
    assert_eq!(v["input"], "integral(x^2, x, 0, 1)", "{v}");
    r.ok(
        "update_expression",
        json!({ "id": v["id"], "input": "\\frac{1}{2}" }),
    );
    let v = r.ok("to_latex", json!({ "ids": [v["id"]] }));
    assert_eq!(v["rows"].as_array().unwrap().len(), 1, "{v}");
}

#[test]
fn sequences_as_systems() {
    let r = start(McpConfig::default());
    let fib = json!(["F_0 = 0", "F_1 = 1", "F_{n+1} = F_n + F_{n-1}"]);
    let v = r.ok(
        "simulate_ode",
        json!({ "equations": fib, "duration": 10, "show": false }),
    );
    assert!(v.to_string().contains("55"), "{v}");
    let e = r.bad(
        "bifurcation",
        json!({ "equations": fib, "parameter": "F_0", "from": 0, "to": 1 }),
    );
    assert!(e.contains("previous"), "{e}");
    r.bad("phase_portrait", json!({ "equations": fib }));
    let v = r.ok(
        "bifurcation",
        json!({ "equations": ["a_0 = 0.4", "a_{n+1} = r a_n (1 - a_n)"],
                "parameter": "r", "from": 2.8, "to": 3.8, "show": false }),
    );
    assert!(
        v["points"].as_u64().is_some_and(|n| n > 100) || v["points"].is_array(),
        "{v}"
    );
}

#[test]
fn surfaces_are_cut_by_a_section_and_by_each_other() {
    let r = start(McpConfig::default());
    let v = r.ok(
        "add_expression",
        json!({ "inputs": ["x^2 + y^2 + z^2 = 9", "z = x y / 3"] }),
    );
    let id = |k: usize| v["added"][k]["id"].as_str().unwrap().to_owned();
    let e = r.bad("set_section", json!({ "offset": 1 }));
    assert!(e.contains("normal"), "{e}");
    let s = r.ok(
        "set_section",
        json!({ "normal": [1, 0, 0], "offset": 1.5, "hide_side": true }),
    );
    assert_eq!(s["mode"], "split");
    let s = r.ok("set_section", json!({ "offset": 0.5 }));
    assert_eq!(s["section"]["normal"], json!([1.0, 0.0, 0.0]));
    assert_eq!(s["section"]["hide_side"], true);
    assert!(r.ok("set_section", json!({ "remove": true }))["section"].is_null());
    let c = r.ok(
        "construct",
        json!({ "steps": [{ "object": "intersect", "from": [id(0), id(1)], "name": "C" }] }),
    );
    assert!(!c.to_string().contains("error"), "{c}");
}

#[test]
fn saved_views_and_projects_in_tabs() {
    let r = start(McpConfig::default());
    let v = r.ok("add_expression", json!({ "inputs": ["y = x", "y = 2x"] }));
    let b = v["added"][1]["id"].clone();
    r.ok(
        "set_view",
        json!({ "mode": "2d", "center": [1, 2], "width": 8 }),
    );
    r.ok("save_view", json!({ "name": "Las dos" }));
    r.ok("set_visibility", json!({ "ids": [b], "visible": false }));
    r.ok("set_view", json!({ "center": [0, 0], "width": 30 }));
    let v = r.ok("save_view", json!({ "name": "Una", "index": 0 }));
    assert_eq!(v["views"], json!(["Una", "Las dos"]));
    let v = r.ok("show_view", json!({ "name": "Las dos" }));
    assert_eq!(v["view"]["plane"]["width"], 8.0);
    let doc = r.hub.session.lock().doc().clone();
    assert!(doc.expressions.iter().all(|x| x.visible));
    r.ok("show_view", json!({ "name": "Una" }));
    let shown = |r: &Rig| {
        let s = r.hub.session.lock();
        s.doc().expressions.iter().filter(|x| x.visible).count()
    };
    assert_eq!(shown(&r), 1);
    r.ok("undo", json!({}));
    assert_eq!(shown(&r), 2);
    assert!(r
        .bad("show_view", json!({ "name": "x" }))
        .contains("Una, Las dos"));
    assert!(r.bad("save_view", json!({ "name": " " })).contains("120"));
    r.ok("present", json!({ "action": "start" }));
    assert!(r
        .hub
        .requests
        .lock()
        .contains(&Request::Present(mathaxis_mcp::Present::Start)));
    let v = r.ok("remove_view", json!({ "name": "Una" }));
    assert_eq!(v["views"], json!(["Las dos"]));

    // Cada proyecto en su pestaña, con su propio historial.
    r.ok("new_project", json!({}));
    assert!(r.hub.session.lock().doc().expressions.is_empty());
    r.ok("add_expression", json!({ "inputs": ["z = x y"] }));
    assert!(r
        .bad("load_example", json!({ "id": "helice" }))
        .contains("new_tab"));
    r.ok("load_example", json!({ "id": "helice", "new_tab": true }));
    let v = r.ok("list_projects", json!({}));
    let list = v["projects"].as_array().unwrap();
    assert_eq!(list.len(), 3);
    assert_eq!(
        (&list[2]["active"], &list[2]["name"]),
        (&json!(true), &json!("Helix"))
    );
    r.ok("switch_project", json!({ "index": 0 }));
    assert_eq!(r.hub.session.lock().doc().expressions.len(), 2);
    r.ok("undo", json!({}));
    assert!(r.bad("switch_project", json!({ "index": 9 })).contains("3"));
    assert!(r
        .bad("close_project", json!({ "index": 1 }))
        .contains("unsaved"));
    r.ok(
        "close_project",
        json!({ "index": 1, "discard_unsaved": true }),
    );
    r.ok("switch_project", json!({ "index": 1 }));
    let v = r.ok("close_project", json!({}));
    assert_eq!(v["projects"].as_array().unwrap().len(), 1);
    assert_eq!(v["projects"][0]["active"], true);
    let v = r.ok("close_project", json!({ "discard_unsaved": true }));
    assert_eq!(v["projects"].as_array().unwrap().len(), 1);
    assert!(r.hub.session.lock().doc().expressions.is_empty());
}

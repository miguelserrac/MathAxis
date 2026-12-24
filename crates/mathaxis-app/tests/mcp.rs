//! Un cliente externo trabaja sobre la ventana abierta.

mod common;

use base64::Engine as _;
use common::Window;
use egui::{Key, Modifiers};
use mathaxis_app::actions::BottomTab;
use mathaxis_core::document::ViewMode;
use mathaxis_mcp::{McpConfig, ServerState};
use serde_json::{json, Value};

struct Client {
    agent: ureq::Agent,
    url: String,
}

impl Client {
    fn new(w: &mut Window) -> Client {
        let a = w.app();
        a.mcp = McpConfig {
            port: 0,
            ..Default::default()
        };
        a.restart_server();
        let ServerState::Running(addr) = a.hub.server.lock().clone() else {
            panic!("el servidor no arranca");
        };
        let agent = ureq::Agent::config_builder().proxy(None).build().into();
        Client {
            agent,
            url: format!("http://{addr}/mcp"),
        }
    }

    fn raw(&self, tool: &str, args: Value) -> Value {
        let m = json!({
            "jsonrpc": "2.0", "id": 1, "method": "tools/call",
            "params": { "name": tool, "arguments": args },
        });
        let mut r = self
            .agent
            .post(&self.url)
            .header("Content-Type", "application/json")
            .header("Accept", "application/json, text/event-stream")
            .send(m.to_string())
            .unwrap();
        let text = r.body_mut().with_config().limit(64 << 20).read_to_string();
        serde_json::from_str(&text.unwrap()).unwrap()
    }

    fn call(&self, tool: &str, args: Value) -> Value {
        let v = self.raw(tool, args);
        assert_eq!(v["result"]["isError"], false, "{tool}: {v}");
        v["result"]["structuredContent"].clone()
    }

    /// Imagen de la vista: ancho, alto y colores distintos.
    fn image(&self, args: Value) -> (u32, u32, usize) {
        let v = self.raw("capture_view", args);
        let part = &v["result"]["content"][0];
        assert_eq!(part["mimeType"], "image/png", "{v}");
        let png = base64::engine::general_purpose::STANDARD
            .decode(part["data"].as_str().unwrap())
            .unwrap();
        let mut r = png::Decoder::new(std::io::Cursor::new(png))
            .read_info()
            .unwrap();
        let mut px = vec![0; r.output_buffer_size().unwrap()];
        let i = r.next_frame(&mut px).unwrap();
        let n = i.color_type.samples();
        let set: std::collections::HashSet<&[u8]> = px.chunks_exact(n).collect();
        (i.width, i.height, set.len())
    }
}

#[test]
fn a_client_works_on_the_open_window() {
    let mut w = Window::open([1440.0, 900.0]);
    w.settle();
    let c = Client::new(&mut w);
    let v = c.call(
        "add_expression",
        json!({ "inputs": ["z = 1.5 sin(x) cos(y)"] }),
    );
    let id = v["added"][0]["id"].as_str().unwrap().to_owned();
    w.settle();
    let a = w.app();
    assert_eq!(a.doc.view.mode, ViewMode::D3);
    assert!(a.doc.expressions.iter().any(|r| r.id == id));
    assert!(a.notices.last().is_some_and(|n| n.mcp && !n.error));
    let (x, y, colors) = c.image(json!({ "width": 640, "height": 400 }));
    assert_eq!((x, y), (640, 400));
    assert!(colors > 500, "{colors}");
    c.call("set_view", json!({ "mode": "split", "fit": true }));
    c.call("set_camera", json!({ "preset": "front" }));
    w.settle();
    let p = w.app().doc.view.plane;
    c.call("set_view", json!({ "fit": true }));
    w.settle();
    let q = w.app().doc.view.plane;
    assert!(
        (p.width - q.width).abs() < 1e-9 && q.width < 30.0,
        "{p:?} {q:?}"
    );
    let a = w.app();
    a.bottom = BottomTab::Log;
    a.settings.bottom = true;
    w.settle();
    w.settle();
    w.shot("mcp-registro");
    assert_eq!(w.app().doc.view.camera.pitch, 0.0);
    let used = w.app().hub.log.lock().len();
    assert_eq!(used, 5);

    let dir = tempfile::tempdir().unwrap();
    let file = |n: &str| dir.path().join(n).to_str().unwrap().to_owned();
    let v = c.call(
        "export_mesh",
        json!({ "id": id, "path": file("a.stl"), "solid": "base", "resolution": 32 }),
    );
    assert_eq!(v["watertight"], true);
    let size = std::fs::metadata(file("a.stl")).unwrap().len();
    assert_eq!(size, 84 + 50 * v["triangles"].as_u64().unwrap());
    let v = c.call("export_data", json!({ "id": id, "path": file("a.csv") }));
    assert_eq!(v["columns"], json!(["x", "y", "z"]));
    let v = c.call(
        "export_mesh",
        json!({ "all_visible": true, "path": file("a.3mf"), "resolution": 32 }),
    );
    assert!(v["objects"].as_u64().unwrap() >= 1);
    assert!(std::fs::read(file("a.3mf")).unwrap().starts_with(b"PK"));
    let v = c.call(
        "export_image",
        json!({ "path": file("a.png"), "width": 3840, "height": 2160 }),
    );
    assert_eq!((&v["width"], &v["height"]), (&json!(3840), &json!(2160)));
    let before = w.app().doc.clone();
    let v = c.call(
        "export_animation",
        json!({ "path": file("a.gif"), "motion": "camera", "seconds": 0.4, "fps": 10,
                "width": 320, "height": 200 }),
    );
    assert_eq!((&v["frames"], &v["width"]), (&json!(4), &json!(320)));
    c.call("export_report", json!({ "path": file("a.html") }));
    let page = std::fs::read_to_string(file("a.html")).unwrap();
    assert!(page.contains("lang=\"en\"") && !page.contains("<script"));
    assert_eq!(w.app().doc, before);

    // Los cambios se deshacen desde la ventana.
    c.call("remove_expression", json!({ "ids": [id] }));
    w.settle();
    assert!(w.app().doc.row(&id).is_err());
    w.key(Modifiers::COMMAND, Key::Z);
    assert!(w.app().doc.row(&id).is_ok());

    c.call("save_project", json!({ "path": file("a.mathaxis") }));
    c.call("load_example", json!({ "id": "pendulo-doble" }));
    w.settle();
    assert!(w.app().path().is_none());
    w.key(Modifiers::COMMAND, Key::Z);
    assert_eq!(
        w.app().path().unwrap().to_str().unwrap(),
        file("a.mathaxis")
    );
    assert!(!w.app().is_dirty());
}

#[test]
fn a_client_studies_systems() {
    let mut w = Window::open([1440.0, 900.0]);
    w.settle();
    let c = Client::new(&mut w);
    let set = json!({ "sigma": 10, "rho": 28, "beta": "8/3" });
    let eq = json!([
        "x' = sigma (y - x)",
        "y' = x (rho - z) - y",
        "z' = x y - beta z",
        "x(0) = 1",
        "y(0) = 1",
        "z(0) = 1"
    ]);
    c.call(
        "simulate_ode",
        json!({ "equations": eq, "parameters": set, "duration": 30 }),
    );
    w.settle();
    let a = w.app();
    assert_eq!(a.doc.view.mode, ViewMode::D3);
    // Se mira al centro del atractor, que va de z = 1 a z = 48.
    let eye = mathaxis_app::engine::eye_of(&a.doc.view, [800.0, 600.0]);
    assert!((15.0..35.0).contains(&eye.center[2]), "{:?}", eye.center);
    assert!(a.engine.play["x,y,z"].time > 0.0);
    w.shot("mcp-lorenz");
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("l.json");
    let v = c.call("export_data", json!({ "path": p }));
    assert_eq!(v["columns"], json!(["t", "x", "y", "z"]));

    c.call(
        "load_example",
        json!({ "id": "helice", "discard_unsaved": true }),
    );
    let eq = json!(["u' = u - u v", "v' = u v - v"]);
    let v = c.call(
        "phase_portrait",
        json!({ "equations": eq, "ranges": [[0, 4], [0, 4]], "initial_states": [[2, 1]] }),
    );
    assert_eq!(v["equilibria"].as_array().unwrap().len(), 2);
    w.settle();
    assert_eq!(w.app().doc.view.mode, ViewMode::D2);
    w.shot("mcp-fases");

    c.call(
        "load_example",
        json!({ "id": "bifurcacion-logistica", "discard_unsaved": true }),
    );
    c.call(
        "bifurcation",
        json!({ "parameter": "r", "from": 3, "to": 4, "count": 300 }),
    );
    w.settle();
    w.shot("mcp-bifurcacion");
    let p = &w.app().doc.view.plane;
    assert!((p.center[0] - 3.5).abs() < 0.2, "{p:?}");
}

#[test]
fn fitting_implicit_curves() {
    let mut w = Window::open([1200.0, 800.0]);
    w.settle();
    let c = Client::new(&mut w);
    // Acotada: cabe entera aunque empiece fuera de la vista.
    let v = c.call("add_expression", json!({ "inputs": ["x^2 + y^2 = 144"] }));
    let v2 = c.call("set_view", json!({ "fit": true }));
    let k = v2["view"]["plane"]["width"].as_f64().unwrap();
    assert!((24.0..60.0).contains(&k), "{k}");
    // Sin acotar: encuadrar otra vez no se aleja más.
    let id = &v["added"][0]["id"];
    c.call(
        "update_expression",
        json!({ "id": id, "input": "x^2 - y^2 = 1" }),
    );
    let width = |v: Value| v["view"]["plane"]["width"].as_f64().unwrap();
    let a = width(c.call("set_view", json!({ "fit": true })));
    let b = width(c.call("set_view", json!({ "fit": true })));
    assert!(b < 1.3 * a, "{a} {b}");
}

/// La segunda ventana dice por qué no puede atender a clientes.
#[test]
fn a_taken_port_is_explained() {
    let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = other.local_addr().unwrap().port();
    let mut w = Window::open([1280.0, 720.0]);
    let a = w.app();
    a.mcp = McpConfig {
        port,
        ..Default::default()
    };
    a.restart_server();
    let taken = matches!(&*a.hub.server.lock(), ServerState::PortTaken(p) if *p == port);
    assert!(taken);
    w.exec(mathaxis_app::actions::Cmd::Mcp);
    w.shot("mcp-ocupado");
}

#[test]
fn a_client_frames_the_space() {
    let mut w = Window::open([1280.0, 800.0]);
    w.exec(mathaxis_app::actions::Cmd::New);
    let c = Client::new(&mut w);
    let ids = c.call(
        "add_expression",
        json!({ "inputs": ["x^2+y^2+z^2=400", "(x-100)^2+y^2+z^2=1", "z=x*y"] }),
    );
    let id = |k: usize| ids["added"][k]["id"].as_str().unwrap().to_owned();
    c.call(
        "set_visibility",
        json!({ "ids": [id(2)], "visible": false }),
    );
    let v = c.call("fit_view", json!({}));
    let target = v["view"]["camera"]["target"][0].as_f64().unwrap();
    assert!(target > 1.0, "{v}");
    let v = c.call("fit_view", json!({ "ids": [id(1)] }));
    assert!(
        v["view"]["camera"]["target"][0].as_f64().unwrap() > 15.0,
        "{v}"
    );
    let v = c.call("set_space_mode", json!({ "mode": "box", "fit": true }));
    assert_eq!(v["view"]["space"], "box");
    assert!(
        v["view"]["bounds"]["x"][1].as_f64().unwrap() >= 101.0,
        "{v}"
    );
    c.call("set_space_mode", json!({ "mode": "open" }));
    c.call(
        "set_camera",
        json!({ "target": [1, 2, 3], "distance": 0.01 }),
    );
    w.settle();
    let eye = mathaxis_app::engine::eye_of(&w.app().doc.view, [800.0, 600.0]);
    assert!(
        (eye.center[2] - 3.0).abs() < 1e-9 && eye.unit[0] < 1.0,
        "{:?}",
        eye.center
    );
    c.call(
        "update_expression",
        json!({ "id": id(2), "style": { "domain": { "x": [-1, 1], "y": [-2, 2] } } }),
    );
    let dir = tempfile::tempdir().unwrap();
    let p = dir.path().join("m.obj");
    let v = c.call("export_mesh", json!({ "id": id(2), "path": p }));
    assert!(v.get("region").is_none(), "{v}");
    // Una familia se exporta entera: tres esferas separadas.
    let v = c.call(
        "add_expression",
        json!({ "inputs": ["sphere((5k, 0, 0), 1) for k = 1...3"] }),
    );
    let v = c.call(
        "export_mesh",
        json!({ "id": v["added"][0]["id"], "path": p, "overwrite": true }),
    );
    assert_eq!(v["watertight"], true, "{v}");
    assert_eq!(v["size_mm"], json!([120.0, 20.0, 20.0]), "{v}");
    w.settle();
    let s = &w.app().doc.expressions[2].style;
    assert_eq!(s.domain["y"], [-2.0, 2.0]);
}

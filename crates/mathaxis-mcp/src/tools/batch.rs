//! Varias llamadas en un solo paso de deshacer.

use super::*;
use crate::hub::Motion;
use serde_json::json;
use std::collections::HashMap;

pub fn tools() -> Vec<Tool> {
    vec![tool(
        "batch",
        "Run several tools",
        Effect::Edit,
        "Run several tools in order as a single undo step. If one fails nothing changes. A later \
         call can use the id created by an earlier one by writing \"$1\", \"$2\"... in place of an \
         id: the first row added by that call. Not allowed inside: batch, undo, redo, capture_view \
         and the tools that open, save or export files. Example: [{\"tool\": \"add_expression\", \
         \"arguments\": {\"inputs\": [\"y = sin(x)\"]}}, {\"tool\": \"set_visibility\", \
         \"arguments\": {\"ids\": [\"$1\"], \"visible\": false}}].",
        batch,
    )]
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Call {
    /// Name of the tool.
    tool: String,
    /// Its arguments, as when it is called on its own.
    #[serde(default)]
    #[schemars(schema_with = "any_object")]
    arguments: Map<String, Value>,
}

fn any_object(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({ "type": "object" })
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct BatchArgs {
    /// One to fifty calls.
    #[schemars(length(min = 1, max = 50))]
    calls: Vec<Call>,
}

/// Identificador de la primera fila que creó una llamada.
fn made(v: &Value) -> Option<&str> {
    [&v["ids"][0], &v["added"][0]["id"], &v["id"]]
        .into_iter()
        .find_map(Value::as_str)
}

/// Cambia `"$2"` por el identificador de la fila creada en la segunda llamada.
fn refer(v: &mut Value, done: &[Value]) -> Result<(), String> {
    match v {
        Value::String(s) => {
            let Some(n) = s.strip_prefix('$').and_then(|n| n.parse::<usize>().ok()) else {
                return Ok(());
            };
            *s = n
                .checked_sub(1)
                .and_then(|i| done.get(i))
                .and_then(made)
                .ok_or_else(|| format!("${n} is not an earlier call that added a row."))?
                .to_owned();
            Ok(())
        }
        Value::Array(a) => a.iter_mut().try_for_each(|x| refer(x, done)),
        Value::Object(m) => m.values_mut().try_for_each(|x| refer(x, done)),
        _ => Ok(()),
    }
}

/// Detiene las animaciones mientras dura el lote, para que no cambien el
/// documento a medias, y las repone al terminar.
struct Pause<'a> {
    hub: &'a Hub,
    held: HashMap<String, Motion>,
}

impl Drop for Pause<'_> {
    fn drop(&mut self) {
        self.hub.animated.lock().extend(self.held.drain());
    }
}

fn batch(c: &Ctx, a: BatchArgs) -> Res {
    if !(1..=50).contains(&a.calls.len()) {
        return Err("calls must have 1 to 50 entries.".into());
    }
    let mut tools = Vec::new();
    for (k, call) in a.calls.iter().enumerate() {
        let t = catalog()
            .iter()
            .find(|t| t.name == call.tool)
            .ok_or_else(|| format!("Call {}: unknown tool \"{}\".", k + 1, call.tool))?;
        let banned = ["batch", "undo", "redo", "capture_view"].contains(&t.name);
        if banned || t.effect == Effect::Files {
            return Err(format!(
                "Call {}: {} cannot run inside a batch.",
                k + 1,
                t.name
            ));
        }
        tools.push(t);
    }
    let mut pause = Pause {
        held: std::mem::take(&mut *c.hub.animated.lock()),
        hub: &c.hub,
    };
    // Trabaja sobre una copia. Si el usuario toca algo mientras tanto, empieza
    // de nuevo con lo que haya en pantalla.
    for _ in 0..3 {
        let (base, revision) = {
            let s = c.hub.session.lock();
            (s.doc().clone(), s.revision())
        };
        let hub = Hub::new(Arc::new(|| {}));
        *hub.session.lock() = Session::new((*base).clone());
        *hub.animated.lock() = pause.held.clone();
        let inner = Ctx {
            hub: Arc::new(hub),
            host: c.host.clone(),
            folders: c.folders.clone(),
            ctl: c.ctl.clone(),
        };
        let mut results: Vec<Value> = Vec::new();
        for (k, (t, call)) in tools.iter().zip(&a.calls).enumerate() {
            if c.ctl.is_cancelled() {
                return Err(calc::stopped());
            }
            let mut args = Value::Object(call.arguments.clone());
            let r = refer(&mut args, &results).and_then(|()| (t.run)(&inner, args));
            match r {
                Ok(o) => results.push(o.value),
                Err(e) => {
                    return Err(format!(
                        "Call {} ({}): {e} Nothing was changed.",
                        k + 1,
                        t.name
                    ))
                }
            }
        }
        let doc = (**inner.hub.session.lock().doc()).clone();
        let mut s = c.hub.session.lock();
        if s.revision() != revision {
            continue;
        }
        s.seal();
        s.replace(doc, label("batch")).map_err(fail)?;
        drop(s);
        pause.held = std::mem::take(&mut *inner.hub.animated.lock());
        for r in inner.hub.requests.lock().drain(..) {
            c.hub.ask(r);
        }
        let names: Vec<&str> = tools.iter().map(|t| t.name).collect();
        let n = results.len();
        return Ok(Out::new(
            json!({ "results": results }),
            format!("{n}: {}", names.join(", ")),
        ));
    }
    Err(
        "The scene kept changing while the batch was running. Nothing was changed; try again."
            .into(),
    )
}

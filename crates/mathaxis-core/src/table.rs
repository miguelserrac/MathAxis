//! Tablas de datos y su escritura en CSV y JSON tipado.

use serde_json::{json, Value};

pub const SCHEMA: &str = "mathaxis.table";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Table {
    /// Fila o sistema del que proceden los datos.
    pub source: String,
    pub columns: Vec<String>,
    pub rows: Vec<Vec<f64>>,
}

impl Table {
    pub fn new(source: impl Into<String>, columns: &[&str]) -> Table {
        Table {
            source: source.into(),
            columns: columns.iter().map(|c| (*c).to_owned()).collect(),
            rows: Vec::new(),
        }
    }

    /// UTF-8, coma como separador y punto decimal; lo indefinido queda vacío.
    pub fn to_csv(&self) -> String {
        self.delimited(',')
    }

    /// Separada por tabuladores, para pegar en una hoja de cálculo.
    pub fn to_tsv(&self) -> String {
        self.delimited('\t')
    }

    fn delimited(&self, sep: char) -> String {
        let quote = |s: &String| {
            if s.contains([sep, '"', '\n', '\r']) {
                format!("\"{}\"", s.replace('"', "\"\""))
            } else {
                s.clone()
            }
        };
        let mut out = String::new();
        let head: Vec<String> = self.columns.iter().map(quote).collect();
        out.push_str(&head.join(&sep.to_string()));
        out.push('\n');
        for r in &self.rows {
            for (k, x) in r.iter().enumerate() {
                if k > 0 {
                    out.push(sep);
                }
                if x.is_finite() {
                    out.push_str(&x.to_string());
                }
            }
            out.push('\n');
        }
        out
    }

    pub fn to_json(&self) -> String {
        let columns: Vec<Value> = self
            .columns
            .iter()
            .map(|c| json!({ "name": c, "type": "float64" }))
            .collect();
        // Un número no finito se convierte en `null`.
        let v = json!({
            "schema": SCHEMA,
            "schema_version": 1,
            "columns": columns,
            "rows": self.rows,
            "meta": { "source": self.source },
        });
        serde_json::to_string(&v).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_and_json_mark_what_is_undefined() {
        let mut t = Table::new("e3", &["t", "f(x, y)"]);
        t.rows = vec![
            vec![0.0, 1.5],
            vec![0.1, f64::NAN],
            vec![1e-9, f64::INFINITY],
        ];
        assert_eq!(t.to_csv(), "t,\"f(x, y)\"\n0,1.5\n0.1,\n0.000000001,\n");
        let v: Value = serde_json::from_str(&t.to_json()).unwrap();
        assert_eq!(v["schema"], "mathaxis.table");
        assert_eq!(v["columns"][0]["type"], "float64");
        assert_eq!(v["rows"][1], json!([0.1, null]));
        assert_eq!(v["meta"]["source"], "e3");
    }
}

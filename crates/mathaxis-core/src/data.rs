//! Tablas de datos del documento: columnas de números que las fórmulas usan
//! por su nombre, y su lectura desde CSV, TSV y JSON.

use crate::{
    expr::Expr,
    num::fmt_sig,
    parser::{parse_row, RowAst, RESERVED},
    strings::{Msg, S},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;
use std::{
    borrow::Cow,
    collections::HashSet,
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
};

pub const MAX_COLUMNS: usize = 32;
pub const MAX_CELLS: usize = 500_000;

/// Columna de una tabla: datos escritos o una fórmula sobre otras columnas.
#[derive(Clone, Debug, Default)]
pub struct Column {
    pub name: String,
    /// Encabezado original, si no servía como nombre.
    pub label: String,
    pub formula: String,
    /// Una celda vacía es NaN.
    pub values: Arc<[f64]>,
}

impl PartialEq for Column {
    fn eq(&self, o: &Column) -> bool {
        self.name == o.name
            && self.label == o.label
            && self.formula == o.formula
            && (Arc::ptr_eq(&self.values, &o.values)
                || self.values.len() == o.values.len()
                    && self
                        .values
                        .iter()
                        .zip(&*o.values)
                        .all(|(a, b)| a.to_bits() == b.to_bits()))
    }
}

impl Column {
    pub fn new(name: impl Into<String>, values: Vec<f64>) -> Column {
        Column {
            name: name.into(),
            values: values.into(),
            ..Default::default()
        }
    }
    pub fn is_formula(&self) -> bool {
        !self.formula.trim().is_empty()
    }
}

/// Tabla inmutable: cada cambio da otra, con su propio número.
#[derive(Clone, Debug)]
pub struct DataTable {
    columns: Vec<Column>,
    stamp: u64,
}

impl PartialEq for DataTable {
    fn eq(&self, o: &DataTable) -> bool {
        self.stamp == o.stamp || self.columns == o.columns
    }
}

impl Default for DataTable {
    fn default() -> Self {
        DataTable {
            columns: vec![Column::new("x_1", vec![]), Column::new("y_1", vec![])],
            stamp: fresh(),
        }
    }
}

fn fresh() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// Nombre tal como lo lee el analizador: `x_1` y `x_{1}` son el mismo.
pub fn canonical_name(name: &str) -> Option<String> {
    match parse_row(name, &Default::default()) {
        Ok(RowAst::Expr(Expr::Var(n), _))
            if !RESERVED.contains(&&*n) && !n.contains(['\'', '+', '-']) =>
        {
            Some(n.to_string())
        }
        _ => None,
    }
}

impl DataTable {
    pub fn new(columns: Vec<Column>) -> Result<DataTable, Msg> {
        let mut t = DataTable {
            columns,
            stamp: fresh(),
        };
        t.check()?;
        Ok(t)
    }

    pub fn columns(&self) -> &[Column] {
        &self.columns
    }

    /// Filas escritas.
    pub fn rows(&self) -> usize {
        self.columns
            .iter()
            .filter(|c| !c.is_formula())
            .map(|c| c.values.len())
            .max()
            .unwrap_or(0)
    }

    /// Cambia con el contenido.
    pub fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Copia con otro contenido.
    pub fn with(&self, f: impl FnOnce(&mut Vec<Column>)) -> Result<DataTable, Msg> {
        let mut columns = self.columns.clone();
        f(&mut columns);
        DataTable::new(columns)
    }

    /// Escribe un bloque de celdas a partir de una; crea las filas y columnas
    /// que falten. `names` da los nombres de las columnas nuevas.
    pub fn write(
        &self,
        row: usize,
        column: usize,
        cells: &[Vec<f64>],
        names: &mut dyn FnMut(usize) -> String,
    ) -> Result<DataTable, Msg> {
        self.with(|cols| {
            let wide = cells.iter().map(Vec::len).max().unwrap_or(0);
            let high = row + cells.len();
            while cols.len() < (column + wide).min(MAX_COLUMNS + 1) {
                let n = names(cols.len());
                cols.push(Column::new(n, Vec::new()));
            }
            for (k, c) in cols.iter_mut().enumerate().skip(column).take(wide) {
                if c.is_formula() {
                    continue;
                }
                let mut v = c.values.to_vec();
                if v.len() < high {
                    v.resize(high, f64::NAN);
                }
                for (r, line) in cells.iter().enumerate() {
                    if let Some(x) = line.get(k - column) {
                        v[row + r] = *x;
                    }
                }
                c.values = v.into();
            }
        })
    }

    pub fn insert_row(&self, at: usize) -> Result<DataTable, Msg> {
        self.with(|cols| {
            for c in cols.iter_mut().filter(|c| !c.is_formula()) {
                let mut v = c.values.to_vec();
                v.insert(at.min(v.len()), f64::NAN);
                c.values = v.into();
            }
        })
    }

    pub fn remove_rows(&self, at: std::ops::Range<usize>) -> Result<DataTable, Msg> {
        self.with(|cols| {
            for c in cols.iter_mut().filter(|c| !c.is_formula()) {
                let v = c.values.iter().enumerate();
                c.values = v
                    .filter(|(i, _)| !at.contains(i))
                    .map(|(_, x)| *x)
                    .collect();
            }
        })
    }

    /// Los datos escritos como CSV, sin encabezado.
    fn body(&self) -> String {
        let mut out = String::new();
        let cols: Vec<&Column> = self.columns.iter().filter(|c| !c.is_formula()).collect();
        for r in 0..self.rows() {
            if r > 0 {
                out.push('\n');
            }
            for (k, c) in cols.iter().enumerate() {
                if k > 0 {
                    out.push(',');
                }
                if let Some(x) = c.values.get(r).filter(|x| x.is_finite()) {
                    out.push_str(&x.to_string());
                }
            }
        }
        out
    }

    /// Nombres válidos y distintos, y columnas de la misma altura, sin filas
    /// vacías al final.
    fn check(&mut self) -> Result<(), Msg> {
        if self.columns.is_empty() {
            return Err(S::TableEmpty.into());
        }
        if self.columns.len() > MAX_COLUMNS {
            return Err(Msg::with(S::TooManyColumns, [MAX_COLUMNS.to_string()]));
        }
        let mut seen = HashSet::new();
        for c in &mut self.columns {
            let n = canonical_name(&c.name)
                .ok_or_else(|| Msg::with(S::BadColumnName, [c.name.clone()]))?;
            if !seen.insert(n) {
                return Err(Msg::with(S::Repeated, [c.name.clone()]));
            }
            if c.is_formula() {
                c.values = Arc::from([]);
            } else if c.values.iter().any(|x| x.is_infinite()) {
                c.values = c
                    .values
                    .iter()
                    .map(|x| if x.is_finite() { *x } else { f64::NAN })
                    .collect();
            }
        }
        let used = |c: &Column| {
            c.values
                .iter()
                .rposition(|x| !x.is_nan())
                .map_or(0, |i| i + 1)
        };
        let n = self.columns.iter().map(used).max().unwrap_or(0);
        if n * self.columns.len() > MAX_CELLS {
            return Err(Msg::with(S::TableTooBig, [MAX_CELLS.to_string()]));
        }
        for c in self.columns.iter_mut().filter(|c| !c.is_formula()) {
            if c.values.len() != n {
                let mut v = c.values.to_vec();
                v.resize(n, f64::NAN);
                c.values = v.into();
            }
        }
        Ok(())
    }
}

#[derive(Serialize, Deserialize)]
struct Head {
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    label: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    formula: String,
}

#[derive(Serialize, Deserialize)]
struct Stored {
    columns: Vec<Head>,
    /// Filas separadas por saltos de línea y celdas, por comas.
    #[serde(default)]
    data: String,
}

impl Serialize for DataTable {
    fn serialize<Z: Serializer>(&self, s: Z) -> Result<Z::Ok, Z::Error> {
        let columns = self.columns.iter().map(|c| Head {
            name: c.name.clone(),
            label: c.label.clone(),
            formula: c.formula.clone(),
        });
        Stored {
            columns: columns.collect(),
            data: self.body(),
        }
        .serialize(s)
    }
}

impl<'de> Deserialize<'de> for DataTable {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = Stored::deserialize(d)?;
        let plain = s
            .columns
            .iter()
            .filter(|c| c.formula.trim().is_empty())
            .count();
        let mut data: Vec<Vec<f64>> = vec![Vec::new(); plain];
        if !s.data.is_empty() && plain > 0 {
            for line in s.data.split('\n') {
                let mut it = line.split(',');
                for c in &mut data {
                    let x = it.next().and_then(|t| t.trim().parse().ok());
                    c.push(x.unwrap_or(f64::NAN));
                }
            }
        }
        let mut data = data.into_iter();
        let columns = s.columns.into_iter().map(|h| {
            let v = if h.formula.trim().is_empty() {
                data.next().unwrap_or_default()
            } else {
                Vec::new()
            };
            Column {
                name: h.name,
                label: h.label,
                formula: h.formula,
                values: v.into(),
            }
        });
        DataTable::new(columns.collect())
            .map_err(|m| serde::de::Error::custom(m.text(crate::Lang::En)))
    }
}

// ----------------------------------------------------------------- lectura

/// Datos leídos de un texto, aún sin nombres válidos.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Import {
    /// Vacíos si el texto no los tenía.
    pub headers: Vec<String>,
    pub columns: Vec<Vec<f64>>,
    /// Celdas con texto que no es un número, que quedan vacías.
    pub skipped: usize,
}

/// Lee CSV, TSV o JSON según su contenido.
pub fn read(text: &str) -> Result<Import, Msg> {
    let text = text.trim_start_matches('\u{feff}');
    let i = match text.trim_start().chars().next() {
        None => return Err(S::NoData.into()),
        Some('{' | '[') => from_json(text)?,
        _ => delimited(text)?,
    };
    if i.columns.iter().all(|c| c.iter().all(|x| x.is_nan())) {
        return Err(S::NoData.into());
    }
    if i.columns.len() > MAX_COLUMNS {
        return Err(Msg::with(S::TooManyColumns, [MAX_COLUMNS.to_string()]));
    }
    if i.columns.iter().map(Vec::len).sum::<usize>() > MAX_CELLS {
        return Err(Msg::with(S::TableTooBig, [MAX_CELLS.to_string()]));
    }
    Ok(i)
}

/// Texto de un archivo: UTF-8, UTF-16 con marca o Windows-1252.
pub fn decode(bytes: &[u8]) -> Cow<'_, str> {
    let wide = |b: &[u8], f: fn([u8; 2]) -> u16| {
        let u: Vec<u16> = b.as_chunks::<2>().0.iter().map(|p| f(*p)).collect();
        Cow::Owned(String::from_utf16_lossy(&u))
    };
    match bytes {
        [0xFF, 0xFE, b @ ..] => wide(b, u16::from_le_bytes),
        [0xFE, 0xFF, b @ ..] => wide(b, u16::from_be_bytes),
        b => match std::str::from_utf8(b) {
            Ok(s) => Cow::Borrowed(s),
            Err(_) => Cow::Owned(b.iter().map(|c| *c as char).collect()),
        },
    }
}

/// Celdas de un texto separado, con comillas al estilo de CSV.
fn cells(text: &str, sep: char) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut quoted = false;
    let mut it = text.chars().peekable();
    while let Some(c) = it.next() {
        match c {
            '"' if quoted && it.peek() == Some(&'"') => {
                it.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.trim().is_empty() => {
                cell.clear();
                quoted = true;
            }
            c if quoted => cell.push(c),
            '\r' => {}
            '\n' => {
                row.push(std::mem::take(&mut cell));
                rows.push(std::mem::take(&mut row));
            }
            c if c == sep => row.push(std::mem::take(&mut cell)),
            c => cell.push(c),
        }
    }
    if !cell.is_empty() || !row.is_empty() {
        row.push(cell);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|c| !c.trim().is_empty()));
    rows
}

/// Separador: el que da más columnas de forma constante.
fn separator(text: &str) -> char {
    let head: Vec<&str> = text
        .lines()
        .filter(|l| !l.trim().is_empty())
        .take(20)
        .collect();
    for sep in ['\t', ';'] {
        if !head.is_empty() && head.iter().all(|l| l.contains(sep)) {
            return sep;
        }
    }
    // `1,5` en una sola columna con coma decimal se lee como dos columnas: es
    // la lectura habitual de un CSV.
    if head.iter().any(|l| l.contains(',')) {
        return ',';
    }
    for sep in ['\t', ';'] {
        if head.iter().any(|l| l.contains(sep)) {
            return sep;
        }
    }
    if head.iter().all(|l| l.trim().contains(' ')) {
        ' '
    } else {
        ','
    }
}

/// Número de una celda. Con `comma`, la coma es el signo decimal.
pub fn number(s: &str, comma: bool) -> Option<f64> {
    let t: String = s
        .trim()
        .trim_end_matches('%')
        .chars()
        .filter(|c| !matches!(c, ' ' | '\u{a0}' | '\u{202f}' | '\''))
        .map(|c| if c == '−' { '-' } else { c })
        .collect();
    let t = if comma {
        t.replace('.', "").replace(',', ".")
    } else if t.contains('.') || t.matches(',').count() > 1 {
        // `1,234.5` lleva comas de millares.
        t.replace(',', "")
    } else {
        t.replace(',', ".")
    };
    // Rust también leería `inf` y `nan`.
    if !t.chars().any(|c| c.is_ascii_digit()) {
        return None;
    }
    let x: f64 = t.parse().ok().filter(|x: &f64| x.is_finite())?;
    Some(if s.trim_end().ends_with('%') {
        x / 100.0
    } else {
        x
    })
}

/// La coma es el signo decimal de la columna: nunca hay un punto como tal.
fn comma_decimal<'a>(cells: impl Iterator<Item = &'a str> + Clone) -> bool {
    let point = |s: &str| {
        s.contains('.') && !s.contains(',') && s.matches('.').count() == 1 || {
            matches!((s.rfind('.'), s.rfind(',')), (Some(p), Some(c)) if p > c)
        }
    };
    cells.clone().any(|s| s.contains(',')) && !cells.clone().any(point)
}

fn delimited(text: &str) -> Result<Import, Msg> {
    let sep = separator(text);
    let mut rows = if sep == ' ' {
        text.lines()
            .map(|l| l.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
            .filter(|r| !r.is_empty())
            .collect()
    } else {
        cells(text, sep)
    };
    if rows.is_empty() {
        return Err(S::NoData.into());
    }
    // Un encabezado es sobre todo texto; un dato suelto que falta, como `NA`, no.
    let filled = rows[0].iter().filter(|c| !c.trim().is_empty()).count();
    let words = rows[0]
        .iter()
        .filter(|c| !c.trim().is_empty() && number(c, false).is_none())
        .count();
    let head = 2 * words > filled;
    let headers = if head {
        rows.remove(0).iter().map(|c| c.trim().to_owned()).collect()
    } else {
        Vec::new()
    };
    let wide = rows
        .iter()
        .map(Vec::len)
        .max()
        .unwrap_or(0)
        .max(headers.len());
    if wide > MAX_COLUMNS {
        return Err(Msg::with(S::TooManyColumns, [MAX_COLUMNS.to_string()]));
    }
    let mut out = Import {
        headers,
        ..Default::default()
    };
    for k in 0..wide {
        let column = rows.iter().map(|r| r.get(k).map_or("", |c| c.trim()));
        let comma = comma_decimal(column.clone());
        let mut skipped = 0;
        let v: Vec<f64> = column
            .map(|c| {
                number(c, comma).unwrap_or_else(|| {
                    skipped += usize::from(!c.is_empty());
                    f64::NAN
                })
            })
            .collect();
        out.skipped += skipped;
        out.columns.push(v);
    }
    out.drop_blank();
    Ok(out)
}

fn cell(v: &Value, skipped: &mut usize) -> f64 {
    let x = match v {
        Value::Null => return f64::NAN,
        Value::Bool(b) => Some(f64::from(u8::from(*b))),
        Value::Number(n) => n.as_f64(),
        Value::String(s) if s.trim().is_empty() => return f64::NAN,
        Value::String(s) => number(s, false),
        _ => None,
    };
    x.filter(|x| x.is_finite()).unwrap_or_else(|| {
        *skipped += 1;
        f64::NAN
    })
}

/// Tabla de la serie (`columns` y `rows`), lista de registros, lista de filas
/// o un objeto con una lista por columna.
fn from_json(text: &str) -> Result<Import, Msg> {
    let bad = || Msg::from(S::BadTableJson);
    let v: Value = serde_json::from_str(text)
        .map_err(|e| Msg::with(S::BadTableJsonAt, [e.line().to_string(), e.to_string()]))?;
    let mut out = Import::default();
    let place = |out: &mut Import, r: usize, k: usize, x: f64| {
        while out.columns.len() <= k {
            out.columns.push(Vec::new());
        }
        let c = &mut out.columns[k];
        if c.len() <= r {
            c.resize(r + 1, f64::NAN);
        }
        c[r] = x;
    };
    let rows = match &v {
        Value::Object(o) if o.contains_key("rows") => {
            for c in o
                .get("columns")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let name = match c {
                    Value::String(s) => Some(s.as_str()),
                    c => c.get("name").and_then(Value::as_str),
                };
                out.headers.push(name.unwrap_or_default().to_owned());
            }
            o["rows"].as_array().ok_or_else(bad)?
        }
        Value::Object(o) => {
            for (k, (name, list)) in o.iter().enumerate().take(MAX_COLUMNS + 1) {
                out.headers.push(name.clone());
                for (r, x) in list.as_array().ok_or_else(bad)?.iter().enumerate() {
                    let x = cell(x, &mut out.skipped);
                    place(&mut out, r, k, x);
                }
            }
            return Ok(out);
        }
        Value::Array(rows) => rows,
        _ => return Err(bad()),
    };
    if rows.len() > MAX_CELLS {
        return Err(Msg::with(S::TableTooBig, [MAX_CELLS.to_string()]));
    }
    for (r, row) in rows.iter().enumerate() {
        match row {
            Value::Array(row) => {
                if row.len() > MAX_COLUMNS {
                    return Err(Msg::with(S::TooManyColumns, [MAX_COLUMNS.to_string()]));
                }
                for (k, x) in row.iter().enumerate() {
                    let x = cell(x, &mut out.skipped);
                    place(&mut out, r, k, x);
                }
            }
            Value::Object(row) => {
                for (name, x) in row {
                    let k = match out.headers.iter().position(|h| h == name) {
                        Some(k) => k,
                        None if out.headers.len() >= MAX_COLUMNS => {
                            return Err(Msg::with(S::TooManyColumns, [MAX_COLUMNS.to_string()]))
                        }
                        None => {
                            out.headers.push(name.clone());
                            out.headers.len() - 1
                        }
                    };
                    let x = cell(x, &mut out.skipped);
                    place(&mut out, r, k, x);
                }
            }
            x => {
                let x = cell(x, &mut out.skipped);
                place(&mut out, r, 0, x);
            }
        }
    }
    out.drop_blank();
    Ok(out)
}

impl Import {
    /// Quita las columnas sin encabezado ni datos, como las que dejan los
    /// separadores del final de cada línea.
    fn drop_blank(&mut self) {
        let mut k = 0;
        while k < self.columns.len() {
            let named = self.headers.get(k).is_some_and(|h| !h.is_empty());
            if !named && self.columns[k].iter().all(|x| x.is_nan()) {
                self.columns.remove(k);
                if k < self.headers.len() {
                    self.headers.remove(k);
                }
            } else {
                k += 1;
            }
        }
    }

    /// Tabla con nombres válidos que no estén en `taken`.
    pub fn table(self, taken: &dyn Fn(&str) -> bool) -> Result<DataTable, Msg> {
        let n = self.columns.len();
        let plain = default_names(n, taken);
        let mut used: HashSet<String> = HashSet::new();
        let columns = self.columns.into_iter().enumerate().map(|(k, v)| {
            let head = self.headers.get(k).map_or("", |h| h.as_str());
            let free = |s: &str, used: &HashSet<String>| {
                canonical_name(s).is_some_and(|c| !taken(&c) && !used.contains(&c))
            };
            let base = name_from(head).unwrap_or_else(|| plain[k].clone());
            let mut name = base.clone();
            let mut i = 1;
            while !free(&name, &used) {
                i += 1;
                name = numbered(&base, i);
            }
            used.extend(canonical_name(&name));
            Column {
                label: if head == name { "" } else { head }.to_owned(),
                name,
                formula: String::new(),
                values: v.into(),
            }
        });
        DataTable::new(columns.collect())
    }
}

/// `x_1, y_1, y_2…` con el primer número libre.
pub fn default_names(n: usize, taken: &dyn Fn(&str) -> bool) -> Vec<String> {
    let sub = |b: char, i: usize| format!("{b}_{{{i}}}");
    let mut k = 1;
    loop {
        let names: Vec<String> = (0..n)
            .map(|c| {
                if c == 0 {
                    sub('x', k)
                } else {
                    sub('y', k + c - 1)
                }
            })
            .collect();
        if !names.iter().any(|n| taken(n)) {
            return names.iter().map(|n| short(n)).collect();
        }
        k += 1;
    }
}

/// `x_{1}` se escribe `x_1`.
fn short(n: &str) -> String {
    match n.split_once("_{") {
        Some((b, s)) if s.chars().count() == 2 => format!("{b}_{}", &s[..s.len() - 1]),
        _ => n.to_owned(),
    }
}

/// `T_{emp}` y 2 dan `T_{emp2}`.
fn numbered(base: &str, i: usize) -> String {
    match base.split_once('_') {
        Some((b, s)) => {
            let s = s.trim_start_matches('{').trim_end_matches('}');
            format!("{b}_{{{s}{i}}}")
        }
        None => format!("{base}_{{{i}}}"),
    }
}

/// Nombre de variable a partir de un encabezado: `Temp (°C)` da `T_{emp}`.
fn name_from(head: &str) -> Option<String> {
    let clean = head.split(['(', '[', ',']).next().unwrap_or("").trim();
    if clean.is_empty() {
        return None;
    }
    if canonical_name(clean).is_some() {
        return Some(clean.to_owned());
    }
    let c: Vec<char> = clean.chars().filter(|c| c.is_alphanumeric()).collect();
    let (first, rest) = c.split_first()?;
    if first.is_numeric() {
        let all: String = c.iter().take(12).collect();
        return Some(format!("c_{{{all}}}"));
    }
    let rest: String = if rest.is_empty() {
        "1".into()
    } else {
        rest.iter().take(12).collect()
    };
    let name = short(&format!("{first}_{{{rest}}}"));
    canonical_name(&name).map(|_| name)
}

/// Valor de una celda en la tabla.
pub fn cell_text(x: f64) -> String {
    if x.is_nan() {
        String::new()
    } else {
        fmt_sig(x, 7)
    }
}

// ---------------------------------------------------------- modelos de ajuste

/// Modelos habituales, que se escriben como una fila `y ~ f(x)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FitShape {
    Line,
    Quadratic,
    Cubic,
    Exponential,
    Logarithmic,
    Power,
    Sine,
    Logistic,
    /// Dos predictores.
    Plane,
}

impl FitShape {
    /// Fila que ajusta el modelo. `x` son los predictores; los parámetros llevan
    /// nombres libres: uno ya definido quedaría fijo.
    pub fn row(self, y: &str, x: &[&str], taken: &dyn Fn(&str) -> bool) -> Option<String> {
        use FitShape::*;
        let (text, letters) = match self {
            Line => ("m x + b", "mb"),
            Quadratic => ("a x^2 + b x + c", "abc"),
            Cubic => ("a x^3 + b x^2 + c x + d", "abcd"),
            Exponential => ("a e^(b x)", "ab"),
            Logarithmic => ("a + b ln(x)", "ab"),
            Power => ("a x^b", "ab"),
            Sine => ("a sin(b x + c) + d", "abcd"),
            Logistic => ("c/(1 + a e^(-b x))", "abc"),
            Plane => ("a x + b y + c", "abc"),
        };
        let mut used: Vec<String> = Vec::new();
        let mut names = Vec::new();
        for l in letters.chars() {
            let n = std::iter::once(l.to_string())
                .chain((1..).map(|k| format!("{l}_{{{k}}}")))
                .find(|n| !taken(n) && !used.contains(n))?;
            used.push(n.clone());
            names.push((l, short(&n)));
        }
        let mut out = format!("{y} ~ ");
        let mut word = String::new();
        for c in text.chars().chain([' ']) {
            if c.is_alphabetic() {
                word.push(c);
                continue;
            }
            match word.as_str() {
                "x" => out.push_str(x.first()?),
                "y" => out.push_str(x.get(1)?),
                w => match names.iter().find(|(l, _)| w == l.to_string()) {
                    Some((_, n)) => out.push_str(n),
                    None => out.push_str(w),
                },
            }
            word.clear();
            out.push(c);
        }
        Some(out.trim_end().to_owned())
    }
}

// ------------------------------------------------------------ interpolación

/// Puntos completos en orden creciente; los repetidos se promedian.
pub fn sorted(x: &[f64], y: &[f64]) -> Vec<[f64; 2]> {
    let mut p: Vec<[f64; 2]> = x
        .iter()
        .zip(y)
        .filter(|(a, b)| a.is_finite() && b.is_finite())
        .map(|(a, b)| [*a, *b])
        .collect();
    p.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut out: Vec<[f64; 2]> = Vec::with_capacity(p.len());
    let mut count = 1.0;
    for q in p {
        match out.last_mut() {
            Some(l) if l[0] == q[0] => {
                count += 1.0;
                l[1] += (q[1] - l[1]) / count;
            }
            _ => {
                count = 1.0;
                out.push(q);
            }
        }
    }
    out
}

/// Coeficientes de cada tramo en potencias de `x - xᵢ`: recta o spline cúbica
/// natural.
pub fn segments(p: &[[f64; 2]], cubic: bool) -> Vec<[f64; 4]> {
    let n = p.len();
    if n < 2 {
        return Vec::new();
    }
    let h: Vec<f64> = p.windows(2).map(|w| w[1][0] - w[0][0]).collect();
    let d: Vec<f64> = p
        .windows(2)
        .zip(&h)
        .map(|(w, h)| (w[1][1] - w[0][1]) / h)
        .collect();
    // Segundas derivadas en los nudos, cero en los extremos.
    let mut m = vec![0.0; n];
    if cubic && n > 2 {
        let (mut c, mut g) = (vec![0.0; n], vec![0.0; n]);
        for i in 1..n - 1 {
            let b = 2.0 * (h[i - 1] + h[i]) - h[i - 1] * c[i - 1];
            c[i] = h[i] / b;
            g[i] = (6.0 * (d[i] - d[i - 1]) - h[i - 1] * g[i - 1]) / b;
        }
        for i in (1..n - 1).rev() {
            m[i] = g[i] - c[i] * m[i + 1];
        }
    }
    (0..n - 1)
        .map(|i| {
            [
                p[i][1],
                d[i] - h[i] * (2.0 * m[i] + m[i + 1]) / 6.0,
                m[i] / 2.0,
                (m[i + 1] - m[i]) / (6.0 * h[i]),
            ]
        })
        .collect()
}

/// Valor de la interpolación; NaN fuera de los datos.
pub fn interpolate(p: &[[f64; 2]], s: &[[f64; 4]], x: f64) -> f64 {
    if s.is_empty() || !(x >= p[0][0] && x <= p[p.len() - 1][0]) {
        return f64::NAN;
    }
    let i = p.partition_point(|q| q[0] <= x).clamp(1, s.len()) - 1;
    let (t, c) = (x - p[i][0], &s[i]);
    c[0] + t * (c[1] + t * (c[2] + t * c[3]))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn free(_: &str) -> bool {
        false
    }

    fn table(t: &str) -> DataTable {
        read(t).unwrap().table(&free).unwrap()
    }

    fn values(t: &DataTable) -> Vec<Vec<f64>> {
        t.columns().iter().map(|c| c.values.to_vec()).collect()
    }

    #[test]
    fn reads_every_format() {
        let want = vec![vec![1.0, 2.0], vec![2.5, -3.0]];
        for t in [
            "a,b\n1,2.5\n2,-3\n",
            "1\t2,5\n2\t-3",
            "x;y\r\n1;2,5\r\n2;-3\r\n",
            "1 2.5\n2   -3",
            "\u{feff}\"a, uno\",\"b\"\n\"1\",2.5\n2,−3",
            r#"{"schema":"mathaxis.table","schema_version":1,"columns":[{"name":"t","type":"float64"},{"name":"v"}],"rows":[[1,2.5],[2,-3]]}"#,
            r#"[{"a":1,"b":2.5},{"a":2,"b":-3}]"#,
            r#"[[1,2.5],[2,"-3"]]"#,
            r#"{"a":[1,2],"b":[2.5,-3]}"#,
        ] {
            assert_eq!(values(&table(t)), want, "{t}");
        }
        assert_eq!(values(&table("n\n1,234.5\n"))[0][0], 1.0);
        assert_eq!(number("1,234.5", false), Some(1234.5));
        assert_eq!(number("1.234,5", true), Some(1234.5));
        assert_eq!(number("12,5 %", true), Some(0.125));
        assert_eq!(number("nan", false), None);
        for t in ["", "a,b", "{}", "{\"rows\":3}", "[", "hola"] {
            assert!(read(t).is_err(), "{t}");
        }
        let i = read("a,b\n1,uno\n2,\n").unwrap();
        assert_eq!(i.skipped, 1);
        let latin = decode(b"a\xF1o;y\n1;2");
        assert!(latin.starts_with("año"));
    }

    #[test]
    fn headers_become_names() {
        let t = read("x,Temp (°C),2020,Temp (°F),e,masa\n1,2,3,4,5,6")
            .unwrap()
            .table(&|n| n == "x_{1}")
            .unwrap();
        let names: Vec<&str> = t.columns().iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            ["x_{12}", "T_{emp}", "c_{2020}", "T_{emp2}", "e_1", "m_{asa}"]
        );
        assert_eq!(t.columns()[1].label, "Temp (°C)");
        let taken = |n: &str| n == "y_{2}";
        assert_eq!(default_names(2, &taken), ["x_1", "y_1"]);
        assert_eq!(default_names(3, &taken), ["x_3", "y_3", "y_4"]);
    }

    #[test]
    fn edits_give_a_new_table() {
        let t = DataTable::default();
        let mut names = |k: usize| format!("y_{k}");
        let u = t
            .write(1, 1, &[vec![5.0, 6.0], vec![7.0]], &mut names)
            .unwrap();
        assert_ne!(t, u);
        assert_eq!((u.rows(), u.columns().len()), (3, 3));
        assert!(u.columns()[1].values[0].is_nan());
        assert_eq!(u.columns()[2].values[1], 6.0);
        // Las filas vacías del final desaparecen.
        let v = u.write(2, 1, &[vec![f64::NAN]], &mut names).unwrap();
        assert_eq!(v.rows(), 2);
        assert_eq!(u.insert_row(0).unwrap().rows(), 4);
        assert_eq!(u.remove_rows(0..2).unwrap().columns()[1].values[0], 7.0);
        assert!(t.with(|c| c[1].name = "x_1".into()).is_err());
        assert!(t.with(|c| c[1].name = "x".into()).is_err());
        assert!(t.with(|c| c[1].name = "2a".into()).is_err());
        let s = serde_json::to_string(&u).unwrap();
        assert_eq!(serde_json::from_str::<DataTable>(&s).unwrap(), u);
    }

    #[test]
    fn splines_are_natural_and_smooth() {
        let p = sorted(&[2.0, 0.0, 1.0, 3.0, 3.0], &[4.0, 0.0, 1.0, 8.0, 10.0]);
        assert_eq!(p[3], [3.0, 9.0]);
        let s = segments(&p, true);
        for q in &p {
            assert!((interpolate(&p, &s, q[0]) - q[1]).abs() < 1e-12);
        }
        assert_eq!(s[0][2], 0.0);
        // Primera y segunda derivadas iguales a ambos lados de cada nudo.
        for i in 0..2 {
            let h = p[i + 1][0] - p[i][0];
            let c = s[i];
            assert!((c[1] + 2.0 * c[2] * h + 3.0 * c[3] * h * h - s[i + 1][1]).abs() < 1e-12);
            assert!((c[2] + 3.0 * c[3] * h - s[i + 1][2]).abs() < 1e-12);
        }
        assert!(interpolate(&p, &s, 3.1).is_nan());
        assert_eq!(interpolate(&p, &segments(&p, false), 1.5), 2.5);
    }
}

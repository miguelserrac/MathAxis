//! Informe del proyecto en una sola página HTML: imágenes, fórmulas maquetadas,
//! resultados, datos y parámetros. No lleva guiones ni pide nada fuera.

use crate::{
    bottom::system_lines,
    capture::{Plays, Shot, Studio},
    engine::Trails,
    formula::{self, layout::Layout, widget},
    list::Shown,
    svg::{self, escape, Drawing},
    theme,
};
use base64::Engine as _;
use egui::{pos2, vec2, Color32, Rect};
use mathaxis_core::{
    document::{Document, RowType, ViewMode},
    num::fmt_sig,
    strings::fill,
    Lang, Msg, S,
};
use mathaxis_numeric::Control;
use std::fmt::Write;

/// Filas de una tabla de datos que se escriben.
const ROWS: usize = 200;
const SIZE: f32 = 18.0;
const INK: Color32 = Color32::from_rgb(0x1B, 0x1E, 0x24);

pub struct Look {
    pub lang: Lang,
    /// Nombre del proyecto.
    pub name: String,
    /// Tamaño de las imágenes, en puntos.
    pub size: [u32; 2],
}

const STYLE: &str = "\
:root{color-scheme:light}\
body{margin:0 auto;max-width:60rem;padding:2.5rem 1.5rem;background:#fff;color:#1b1e24;\
font:15px/1.5 'Segoe UI',system-ui,sans-serif}\
h1{font-size:1.7rem;font-weight:600;margin:0 0 .25rem}\
h2{font-size:.8rem;font-weight:600;letter-spacing:.06em;text-transform:uppercase;color:#b45309;\
margin:2.25rem 0 .75rem;padding-bottom:.35rem;border-bottom:1px solid #e3e5ea}\
figure{margin:0 0 1rem}\
figure>svg,figure>img{display:block;width:100%;height:auto;border:1px solid #e3e5ea;border-radius:6px}\
figcaption,.muted,footer{color:#667085;font-size:.85rem}\
ol{list-style:none;margin:0;padding:0}\
li{padding:.7rem 0 .7rem 1rem;border-left:4px solid var(--c,#e3e5ea);margin-bottom:.6rem;\
break-inside:avoid;overflow-x:auto}\
.line{margin:.45rem 0 0 1rem}\
.bad{color:#b42318}\
.sum{font:13px/1.6 Consolas,monospace}\
table{border-collapse:collapse;font-variant-numeric:tabular-nums}\
th,td{padding:.25rem .8rem;border-bottom:1px solid #e3e5ea;text-align:right}\
th:first-child,td:first-child{text-align:left}\
th{font-weight:600;color:#667085}\
footer{margin-top:3rem}\
@media print{body{padding:0}}";

/// Fórmulas como SVG, con la línea base alineada a la del texto.
struct Formulas {
    ctx: egui::Context,
    count: usize,
}

impl Formulas {
    fn new() -> Formulas {
        let ctx = egui::Context::default();
        theme::install(&ctx);
        let mut f = Formulas { ctx, count: 0 };
        // El primer pase carga las fuentes.
        f.svg(&Layout::default(), "");
        f.count = 0;
        f
    }

    fn svg(&mut self, l: &Layout, text: &str) -> String {
        let pad = 2.0;
        let size = vec2(l.width + 2.0 * pad, l.height() + 2.0 * pad);
        let page = Rect::from_min_size(pos2(0.0, 0.0), size);
        let input = egui::RawInput {
            screen_rect: Some(page.expand(4.0)),
            ..Default::default()
        };
        let mut out = self.ctx.run_ui(input, |ui| {
            let p = ui.ctx().layer_painter(egui::LayerId::background());
            widget::paint(&p, l, pos2(pad, pad + l.ascent), INK);
        });
        // Las texturas no hacen falta: todo son contornos.
        out.textures_delta.clear();
        let mark = format!("f{}", self.count);
        self.count += 1;
        let mut d = Drawing::new(page, &mark, |_, _| None);
        for s in &out.shapes {
            d.add(s);
        }
        let more = format!(
            "role=\"img\" style=\"vertical-align:{:.2}px\"",
            -(l.descent + pad)
        );
        d.finish_with(text, &more)
    }
}

pub fn html(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    doc: &Document,
    play: &Plays,
    trails: &Trails,
    look: &Look,
    ctl: &Control,
) -> Result<String, Msg> {
    let wrong = |e: String| Msg::with(S::DrawFailed, [e]);
    let l = look.lang;
    let t = |s: S| s.text(l);
    let shot = Shot {
        size: look.size,
        scale: svg::DETAIL,
        dark: false,
        transparent: false,
        fit: false,
    };
    let mut studio = Studio::new(device, queue, &shot).map_err(wrong)?;
    studio.engine.trails.clone_from(trails);
    studio.engine.bare = true;
    let mut b = String::new();
    // Escribir en una cadena no falla.
    let _ = write!(b, "<h1>{}</h1>", escape(&look.name));

    if doc.view.mode != ViewMode::D3 {
        let s = svg::from_studio(&mut studio, doc, play, "v")?;
        let s = s.replacen("<svg ", "<svg role=\"img\" ", 1);
        let name = t(S::ReportPlane);
        let _ = write!(b, "<figure>{s}<figcaption>{name}</figcaption></figure>");
    }
    ctl.set_progress(0.3);
    if doc.view.mode != ViewMode::D2 {
        let mut d = doc.clone();
        d.view.mode = ViewMode::D3;
        let png = studio
            .image(&d, play)
            .and_then(|i| i.png())
            .map_err(wrong)?;
        let data = base64::engine::general_purpose::STANDARD.encode(png);
        let name = t(S::ReportSpace);
        let _ = write!(
            b,
            "<figure><img alt=\"{name}\" src=\"data:image/png;base64,{data}\">\
             <figcaption>{name}</figcaption></figure>"
        );
    }
    ctl.set_progress(0.5);

    let e = &mut studio.engine;
    e.update(doc);
    let mut f = Formulas::new();
    let _ = write!(b, "<h2>{}</h2><ol>", t(S::ReportObjects));
    let mut told: Vec<String> = Vec::new();
    for (i, row) in doc.expressions.iter().enumerate() {
        if ctl.is_cancelled() {
            return Err(S::Cancelled.into());
        }
        let color = mathaxis_core::document::parse_color(&row.color);
        let [r, g, k] = color.unwrap_or([0xE3, 0xE5, 0xEA]);
        match row.kind {
            RowType::Note => {
                let text = escape(&row.input).replace('\n', "<br>");
                let _ = write!(b, "<li>{text}</li>");
                continue;
            }
            RowType::Folder => {
                let _ = write!(b, "<li><strong>{}</strong></li>", escape(&row.input));
                continue;
            }
            RowType::Table => {
                let _ = write!(b, "<li style=\"--c:#{r:02x}{g:02x}{k:02x}\">");
                table(&mut b, e, doc, i, l);
                b.push_str("</li>");
                continue;
            }
            RowType::Expression if row.input.trim().is_empty() => continue,
            RowType::Expression => {}
        }
        let _ = write!(b, "<li style=\"--c:#{r:02x}{g:02x}{k:02x}\">");
        let mut tree = formula::parse(&row.input, &e.model.ctx);
        widget::bare_fractions(&mut tree);
        b.push_str(&f.svg(&formula::layout(&tree, SIZE), &row.input));
        if !row.visible {
            let _ = write!(b, " <span class=\"muted\">({})</span>", t(S::ReportHidden));
        }
        if let Some(x) = &e.model.rows[i].error {
            let _ = write!(
                b,
                "<div class=\"line bad\">{}</div>",
                escape(&x.msg.text(l))
            );
        }
        match e.answer(i, &row.id).as_deref() {
            Some(Some(Ok(a))) => answer(&mut b, &mut f, &Shown::new(0, a, l, 7, SIZE - 2.0)),
            Some(Some(Err(m))) => {
                let _ = write!(b, "<div class=\"line bad\">{}</div>", escape(&m.text(l)));
            }
            _ => {}
        }
        if let Some(src) = e.source(i) {
            let key = src.key();
            if !told.contains(&key) {
                for s in system_lines(e, &src, l).unwrap_or_default() {
                    let _ = write!(b, "<div class=\"line sum\">{}</div>", escape(&s));
                }
                told.push(key);
            }
        }
        b.push_str("</li>");
        ctl.set_progress(0.5 + 0.5 * (i + 1) as f64 / doc.expressions.len() as f64);
    }
    b.push_str("</ol>");

    if !doc.parameters.is_empty() {
        let _ = write!(
            b,
            "<h2>{}</h2><table><tr><th>{}</th><th>{}</th><th>{}</th></tr>",
            t(S::Parameters),
            t(S::ReportName),
            t(S::ReportValue),
            t(S::ReportRange)
        );
        for p in &doc.parameters {
            let tree = formula::parse(&p.name, &e.model.ctx);
            let name = f.svg(&formula::layout(&tree, SIZE - 2.0), &p.name);
            let x = |v: f64| fmt_sig(v, 8);
            let _ = write!(
                b,
                "<tr><td>{name}</td><td>{}</td><td>{} … {}</td></tr>",
                x(e.values.get(&p.name).copied().unwrap_or(p.value)),
                x(p.min),
                x(p.max)
            );
        }
        b.push_str("</table>");
    }
    let made = fill(t(S::ReportMade), &[env!("CARGO_PKG_VERSION").to_owned()]);
    let code = if l == Lang::Es { "es" } else { "en" };
    Ok(format!(
        "<!DOCTYPE html>\n<html lang=\"{code}\"><head><meta charset=\"utf-8\">\
         <meta http-equiv=\"Content-Security-Policy\" \
         content=\"default-src 'none'; style-src 'unsafe-inline'; img-src data:\">\
         <meta name=\"viewport\" content=\"width=device-width\">\
         <title>{}</title><style>{STYLE}</style></head>\n<body>{b}<footer>{made}</footer></body></html>\n",
        escape(&look.name)
    ))
}

fn answer(b: &mut String, f: &mut Formulas, a: &Shown) {
    for x in &a.lines {
        b.push_str("<div class=\"line\">");
        if !x.label.is_empty() {
            let _ = write!(b, "<span class=\"muted\">{}</span> ", escape(&x.label));
        }
        match &x.body {
            Ok(y) => {
                if let Some(n) = &x.name {
                    b.push_str(&f.svg(n, ""));
                }
                let _ = write!(b, " {} {}", x.rel, f.svg(y, &x.text));
            }
            Err(s) => b.push_str(&escape(s)),
        }
        if !x.error.is_empty() {
            let _ = write!(b, " <span class=\"muted\">{}</span>", escape(&x.error));
        }
        b.push_str("</div>");
    }
    for n in &a.notes {
        let _ = write!(b, "<div class=\"line muted\">{}</div>", escape(n));
    }
}

/// Una tabla de datos, con sus columnas calculadas.
fn table(b: &mut String, e: &crate::engine::Engine, doc: &Document, i: usize, l: Lang) {
    let Some(data) = &doc.expressions[i].data else {
        return;
    };
    let made = crate::sheet::computed(&e.model, i, data, &e.values);
    let total = data.rows();
    b.push_str("<table><tr>");
    for c in data.columns() {
        let name = if c.label.is_empty() {
            &c.name
        } else {
            &c.label
        };
        let _ = write!(b, "<th>{}</th>", escape(name));
    }
    b.push_str("</tr>");
    for r in 0..total.min(ROWS) {
        b.push_str("<tr>");
        for (k, c) in data.columns().iter().enumerate() {
            let list: &[f64] = if c.is_formula() {
                made.get(k).map_or(&[], Vec::as_slice)
            } else {
                &c.values
            };
            let x = list.get(r).filter(|x| x.is_finite());
            let x = x.map_or(String::new(), |x| fmt_sig(*x, 8));
            let _ = write!(b, "<td>{x}</td>");
        }
        b.push_str("</tr>");
    }
    b.push_str("</table>");
    if total > ROWS {
        let n = [ROWS.to_string(), total.to_string()];
        let text = fill(S::ReportRows.text(l), &n);
        let _ = write!(b, "<div class=\"line muted\">{text}</div>");
    }
}

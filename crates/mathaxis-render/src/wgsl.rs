//! Generación de WGSL a partir del mismo bytecode que ejecuta la CPU.
//!
//! Cada valor lleva aparte si está definido: en la GPU no se puede confiar en
//! los `NaN`. Fuera del dominio se emite una prolongación continua, de modo
//! que la malla llega hasta el borde y el fragmento lo recorta con exactitud.

use mathaxis_core::{
    expr::{CmpOp, Func},
    program::{operands, Op, Program},
    strings::{Msg, S},
};
use std::fmt::Write;

/// Parámetros que caben en el bloque de uniformes de un objeto.
pub const MAX_PARAMS: usize = 64;

/// Funciones que faltan en WGSL o que no fijan su resultado en los límites.
pub const HELPERS: &str = r#"
fn m_pow(a: f32, b: f32) -> f32 {
    if (b == 0.0) { return 1.0; }
    let m = pow(max(abs(a), 1e-37), b);
    if (a == 0.0) { return 0.0; }
    if (a < 0.0 && abs(b - 2.0 * floor(b * 0.5)) == 1.0) { return -m; }
    return m;
}
fn k_pow(a: f32, b: f32) -> bool {
    return !(a < 0.0 && floor(b) != b) && !(a == 0.0 && b < 0.0);
}
fn m_powi(x: f32, n: i32) -> f32 {
    var r = 1.0;
    var b = x;
    var k = abs(n);
    loop {
        if (k == 0) { break; }
        if ((k & 1) == 1) { r = r * b; }
        b = b * b;
        k = k >> 1u;
    }
    if (n < 0) { return 1.0 / select(r, 1e-37, r == 0.0); }
    return r;
}
fn m_powr(x: f32, e: f32, odd: bool) -> f32 {
    let m = select(pow(max(abs(x), 1e-37), e), 0.0, x == 0.0);
    return select(m, -m, odd && x < 0.0);
}
fn m_cbrt(x: f32) -> f32 {
    return sign(x) * pow(max(abs(x), 1e-37), 0.33333334);
}
fn m_atan2(y: f32, x: f32) -> f32 {
    if (x == 0.0 && y == 0.0) { return 0.0; }
    return atan2(y, x);
}
fn m_round(x: f32) -> f32 {
    return sign(x) * floor(abs(x) + 0.5);
}
fn m_mod(a: f32, b: f32) -> f32 {
    let d = select(b, 1.0, b == 0.0);
    return a - d * floor(a / d);
}
fn m_nthroot(n: f32, x: f32) -> f32 {
    let odd = floor(n) == n && abs(n - 2.0 * floor(n * 0.5)) == 1.0;
    let m = select(pow(max(abs(x), 1e-37), 1.0 / select(n, 1.0, n == 0.0)), 0.0, x == 0.0);
    return select(m, -m, odd && x < 0.0);
}
fn k_nthroot(n: f32, x: f32) -> bool {
    let odd = floor(n) == n && abs(n - 2.0 * floor(n * 0.5)) == 1.0;
    return n != 0.0 && (x >= 0.0 || odd) && !(x == 0.0 && n < 0.0);
}
fn m_gamma_pos(z: f32) -> f32 {
    let x = z - 1.0;
    var a = 1.0;
    a += 676.52037 / (x + 1.0);
    a += -1259.1392 / (x + 2.0);
    a += 771.32343 / (x + 3.0);
    a += -176.61503 / (x + 4.0);
    a += 12.507343 / (x + 5.0);
    a += -0.1385711 / (x + 6.0);
    let t = x + 7.5;
    let p = pow(t, (x + 0.5) * 0.5);
    return 2.5066283 * p * exp(-t) * p * a;
}
fn m_gamma(x: f32) -> f32 {
    if (x < 0.5) {
        let s = sin(3.14159265 * (x - 2.0 * floor(x * 0.5)));
        let g = m_gamma_pos(min(1.0 - x, 35.0));
        return 3.14159265 / (select(s, 1e-30, s == 0.0) * g);
    }
    return m_gamma_pos(min(x, 35.0));
}
fn m_erf(x: f32) -> f32 {
    let a = abs(x);
    if (a > 4.0) { return sign(x); }
    if (a < 2.0) {
        var t = x;
        var s = x;
        for (var n = 1; n < 24; n++) {
            t *= 2.0 * x * x / f32(2 * n + 1);
            s += t;
        }
        return s * exp(-x * x) * 1.1283792;
    }
    var f = 0.0;
    for (var k = 24; k > 0; k--) { f = f32(k) * 0.5 / (a + f); }
    return sign(x) * (1.0 - exp(-a * a) / (1.7724539 * (a + f)));
}
"#;

fn lit(x: f64) -> String {
    if x.is_nan() {
        return "0.0".into();
    }
    let f = (x as f32).clamp(-3.4e38, 3.4e38);
    let f = if f.abs() < 1.2e-38 { 0.0 } else { f };
    format!("({f:?}f)")
}

/// Validez de un valor: siempre definido o según una variable booleana.
#[derive(Clone, PartialEq)]
enum Ok3 {
    Yes,
    No,
    Var(u32),
}

struct Gen<'a> {
    p: &'a Program,
    out: String,
    ok: Vec<Ok3>,
}

impl Gen<'_> {
    fn and(&self, of: &[u32], extra: Option<String>) -> String {
        let mut v: Vec<String> = Vec::new();
        for i in of {
            match self.ok[*i as usize] {
                Ok3::Yes => {}
                Ok3::No => return "false".into(),
                Ok3::Var(k) => {
                    let s = format!("k{k}");
                    if !v.contains(&s) {
                        v.push(s);
                    }
                }
            }
        }
        v.extend(extra);
        v.join(" && ")
    }

    fn valid(&mut self, i: u32, test: String) {
        self.ok[i as usize] = match test.as_str() {
            "" => Ok3::Yes,
            "false" => Ok3::No,
            t => {
                // Una copia exacta reutiliza la variable anterior.
                if let Some(k) = t.strip_prefix('k').and_then(|k| k.parse().ok()) {
                    Ok3::Var(k)
                } else {
                    let _ = writeln!(self.out, "    let k{i} = {t};");
                    Ok3::Var(i)
                }
            }
        };
    }

    fn op(&mut self, i: u32, op: &Op) -> Result<(), Msg> {
        let n = self.p.coords.len() as u32;
        let bad = || Err(S::TooComplex.into());
        let (mut deps, mut extra) = (Vec::new(), None);
        operands(op, &mut |j| deps.push(j));
        let v = |i: u32| format!("v{i}");
        let mut boolean = false;
        let e = match *op {
            Op::Const(x) => {
                if x.is_nan() {
                    extra = Some("false".to_string());
                }
                lit(x)
            }
            Op::Input(k) if k < n => format!("c.{}", ["x", "y", "z", "w"][k as usize]),
            Op::Input(k) => {
                let k = k - n;
                format!(
                    "item.params[{}].{}",
                    k / 4,
                    ["x", "y", "z", "w"][k as usize % 4]
                )
            }
            Op::Add(a, b) => format!("v{a} + v{b}"),
            Op::Sub(a, b) => format!("v{a} - v{b}"),
            Op::Mul(a, b) => format!("v{a} * v{b}"),
            Op::Div(a, b) => {
                extra = Some(format!("v{b} != 0.0"));
                format!("v{a} / select(v{b}, 1e-37, v{b} == 0.0)")
            }
            Op::Neg(a) => format!("-v{a}"),
            Op::Pow(a, b) => {
                extra = Some(format!("k_pow(v{a}, v{b})"));
                format!("m_pow(v{a}, v{b})")
            }
            Op::PowI(a, n) => {
                if n < 0 {
                    extra = Some(format!("v{a} != 0.0"));
                }
                match n {
                    3 => format!("v{a} * v{a} * v{a}"),
                    n => format!("m_powi(v{a}, {n})"),
                }
            }
            Op::PowR(a, p, q) => {
                let mut c = Vec::new();
                if q % 2 == 0 {
                    c.push(format!("v{a} >= 0.0"));
                }
                if p < 0 {
                    c.push(format!("v{a} != 0.0"));
                }
                extra = (!c.is_empty()).then(|| c.join(" && "));
                let odd = q % 2 != 0 && p % 2 != 0;
                format!("m_powr(v{a}, {}, {odd})", lit(p as f64 / q as f64))
            }
            Op::F1(f, a) => {
                let x = v(a);
                let mut need = |s: &str| extra = Some(s.replace('$', &x));
                let t = match f {
                    Func::Sin => "sin($)",
                    Func::Cos => "cos($)",
                    Func::Tan => "tan($)",
                    Func::Asin => {
                        need("abs($) <= 1.0");
                        "asin(clamp($, -1.0, 1.0))"
                    }
                    Func::Acos => {
                        need("abs($) <= 1.0");
                        "acos(clamp($, -1.0, 1.0))"
                    }
                    Func::Atan => "atan($)",
                    // Las hiperbólicas propias de algunos controladores pierden
                    // casi toda la precisión; la exponencial es fiable en todos.
                    Func::Sinh => {
                        "(0.5 * (exp(clamp($, -87.0, 87.0)) - exp(-clamp($, -87.0, 87.0))))"
                    }
                    Func::Cosh => {
                        "(0.5 * (exp(clamp($, -87.0, 87.0)) + exp(-clamp($, -87.0, 87.0))))"
                    }
                    Func::Tanh => "(1.0 - 2.0 / (exp(2.0 * clamp($, -20.0, 20.0)) + 1.0))",
                    Func::Asinh => "(sign($) * log(abs($) + sqrt($ * $ + 1.0)))",
                    Func::Acosh => {
                        need("$ >= 1.0");
                        "log(max($, 1.0) + sqrt(max($ * $ - 1.0, 0.0)))"
                    }
                    Func::Atanh => {
                        need("abs($) < 1.0");
                        "(0.5 * log((1.0 + clamp($, -0.9999999, 0.9999999)) / (1.0 - clamp($, -0.9999999, 0.9999999))))"
                    }
                    Func::Exp => "exp(min($, 88.0))",
                    Func::Ln => {
                        need("$ > 0.0");
                        "log(max($, 1e-37))"
                    }
                    Func::Log => {
                        need("$ > 0.0");
                        "(log(max($, 1e-37)) * 0.43429448)"
                    }
                    Func::Log2 => {
                        need("$ > 0.0");
                        "log2(max($, 1e-37))"
                    }
                    Func::Sqrt => {
                        need("$ >= 0.0");
                        "sqrt(max($, 0.0))"
                    }
                    Func::Cbrt => "m_cbrt($)",
                    Func::Abs => "abs($)",
                    Func::Sign => "sign($)",
                    Func::Floor => "floor($)",
                    Func::Ceil => "ceil($)",
                    Func::Round => "m_round($)",
                    Func::Gamma => {
                        need("!($ <= 0.0 && floor($) == $)");
                        "m_gamma($)"
                    }
                    Func::Factorial => {
                        need("!($ <= -1.0 && floor($) == $)");
                        "m_gamma($ + 1.0)"
                    }
                    Func::Erf => "m_erf($)",
                    Func::Min | Func::Max => "$",
                    _ => return bad(),
                };
                t.replace('$', &x)
            }
            Op::F2(f, a, b) => match f {
                Func::Atan2 => format!("m_atan2(v{a}, v{b})"),
                Func::Min => format!("min(v{a}, v{b})"),
                Func::Max => format!("max(v{a}, v{b})"),
                Func::Mod => {
                    extra = Some(format!("v{b} != 0.0"));
                    format!("m_mod(v{a}, v{b})")
                }
                Func::NthRoot => {
                    extra = Some(format!("k_nthroot(v{a}, v{b})"));
                    format!("m_nthroot(v{a}, v{b})")
                }
                // La derivada de Γ se dibuja con la malla calculada en la CPU.
                _ => return bad(),
            },
            Op::Cmp(op, a, b) => {
                boolean = true;
                let s = match op {
                    CmpOp::Lt => "<",
                    CmpOp::Le => "<=",
                    CmpOp::Gt => ">",
                    CmpOp::Ge => ">=",
                    CmpOp::Eq => "==",
                    CmpOp::Ne => "!=",
                };
                format!("v{a} {s} v{b}")
            }
            Op::And(a, b) => {
                boolean = true;
                format!("v{a} && v{b}")
            }
            Op::Select(c, a, b) => {
                let nan = |i: u32| matches!(self.p.ops[i as usize], Op::Const(x) if x.is_nan());
                let _ = writeln!(
                    self.out,
                    "    let v{i} = {};",
                    if nan(b) {
                        v(a)
                    } else if nan(a) {
                        v(b)
                    } else {
                        format!("select(v{b}, v{a}, v{c})")
                    }
                );
                let k = |i: u32| match self.ok[i as usize] {
                    Ok3::Yes => "true".to_string(),
                    Ok3::No => "false".to_string(),
                    Ok3::Var(k) => format!("k{k}"),
                };
                let (ka, kb) = (k(a), k(b));
                let t = if ka == "true" && kb == "true" {
                    String::new()
                } else {
                    format!("select({kb}, {ka}, v{c})")
                };
                self.valid(i, t);
                return Ok(());
            }
        };
        if boolean {
            // Una comparación con un operando sin definir es falsa.
            let k = self.and(&deps, None);
            let e = if k.is_empty() {
                e
            } else {
                format!("{k} && {e}")
            };
            let _ = writeln!(self.out, "    let v{i} = {e};");
            return Ok(());
        }
        let _ = writeln!(self.out, "    let v{i} = {e};");
        let t = self.and(&deps, extra);
        self.valid(
            i,
            if t.contains("false") {
                "false".into()
            } else {
                t
            },
        );
        Ok(())
    }
}

/// Función WGSL `name(c: vec4f)` que deja las salidas `outs` del programa en
/// `o` y devuelve si todas están definidas.
pub fn function(p: &Program, name: &str, outs: usize) -> Result<String, Msg> {
    function_of(p, name, 0..outs)
}

/// Como [`function`], con las salidas de un intervalo.
pub fn function_of(p: &Program, name: &str, outs: std::ops::Range<usize>) -> Result<String, Msg> {
    if p.params.len() > MAX_PARAMS || p.coords.len() > 4 {
        return Err(S::TooComplex.into());
    }
    let outs = &p.outs[outs];
    let mut used = vec![false; p.ops.len()];
    let mut stack = outs.to_vec();
    while let Some(i) = stack.pop() {
        if !std::mem::replace(&mut used[i as usize], true) {
            operands(&p.ops[i as usize], &mut |j| stack.push(j));
        }
    }
    let mut g = Gen {
        p,
        out: format!("fn {name}(c: vec4f) -> bool {{\n"),
        ok: vec![Ok3::Yes; p.ops.len()],
    };
    for (i, op) in p.ops.iter().enumerate() {
        if used[i] {
            g.op(i as u32, op)?;
        }
    }
    for (k, o) in outs.iter().enumerate() {
        let _ = writeln!(g.out, "    o[{k}] = v{o};");
    }
    let mut test = g.and(outs, None);
    if test.is_empty() {
        test = "true".into();
    }
    let _ = writeln!(g.out, "    return {test};\n}}");
    Ok(g.out)
}

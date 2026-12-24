//! Filas de números complejos: `complex: w = (z^2 - 1)/(z^2 + 1)`.

use super::*;
use crate::complex::{self, UNIT};

/// Iteraciones de un fractal.
const MAX_COUNT: u32 = 5000;
/// Términos de una suma escrita con `sum`.
const MAX_SUM: i64 = 200;

fn own() -> Vec<Sym> {
    ["z", "x", "y", UNIT].into_iter().map(sym).collect()
}

impl Resolver<'_> {
    /// Sustituye los nombres definidos en otras filas `complex:`.
    fn nested(&mut self, e: &Expr) -> Res<Expr> {
        let env = self.env;
        let out = match e {
            Expr::Var(v) => match env.complex.get(v) {
                Some(r) if r.arg.is_none() => self.complex_body(v)?,
                _ => e.clone(),
            },
            Expr::Call(f, a) if env.complex.contains_key(f) => {
                let a = self.nested_args(a)?;
                let r = &env.complex[f];
                let var = r.arg.clone().unwrap_or_else(|| sym("z"));
                self.check_args(f, 1, a.len())?;
                self.complex_body(f)?.subst1(&var, &a[0])
            }
            Expr::Prime(f, n, a) if env.complex.contains_key(f) => {
                let a = self.nested_args(a)?;
                let r = &env.complex[f];
                let var = r.arg.clone().unwrap_or_else(|| sym("z"));
                self.check_args(f, 1, a.len())?;
                let body = self.complex_body(f)?;
                let mut bound = own();
                bound.push(var.clone());
                let body = self.resolve(&body, &bound)?;
                if body.any(&|e| matches!(e, Expr::Op(..) | Expr::Fn(Func::Abs, _))) {
                    return Err(S::ComplexDerivative.into());
                }
                calculus::diff(&body, &var, *n)?.subst1(&var, &a[0])
            }
            Expr::Op(o @ (OpKind::Sum | OpKind::Product), a) if a.len() == 4 => {
                let f = self.nested(&a[0])?;
                let v = self.variable(&a[1])?;
                let end = |s: &mut Self, e: &Expr| {
                    s.resolve(e, &[]).map(|e| {
                        let e = canonical(&e);
                        e.as_int()
                    })
                };
                let (Some(from), Some(to)) = (end(self, &a[2])?, end(self, &a[3])?) else {
                    return Err(Msg::with(S::ComplexSum, [MAX_SUM.to_string()]));
                };
                if to < from || to - from >= MAX_SUM {
                    return Err(Msg::with(S::ComplexSum, [MAX_SUM.to_string()]));
                }
                let all = (from..=to).map(|k| f.subst1(&v, &Expr::int(k))).collect();
                if *o == OpKind::Sum {
                    Expr::Add(all)
                } else {
                    Expr::Mul(all)
                }
            }
            e => e.try_map(&mut |c| self.nested(c))?,
        };
        if out.size() > MAX_SIZE {
            return Err(S::TooComplex.into());
        }
        Ok(out)
    }

    fn complex_body(&mut self, name: &Sym) -> Res<Expr> {
        let mark = sym(&format!("complex {name}"));
        if self.stack.contains(&mark) {
            return Err(Msg::with(S::Cycle, [name.to_string()]));
        }
        self.stack.push(mark);
        let env = self.env;
        let r = self.nested(&env.complex[name].body);
        self.stack.pop();
        r
    }

    fn nested_args(&mut self, a: &[Expr]) -> Res<Vec<Expr>> {
        a.iter().map(|e| self.nested(e)).collect()
    }
}

/// Un fractal dentro de otra fórmula.
fn inside(e: &Expr) -> Option<OpKind> {
    let mut found = None;
    let is = |e: &Expr| match e {
        Expr::Op(o @ (OpKind::Mandelbrot | OpKind::Julia), _) => Some(*o),
        _ => None,
    };
    for o in [OpKind::Mandelbrot, OpKind::Julia] {
        if e.any(&|e| is(e) == Some(o)) {
            found = Some(o);
        }
    }
    found
}

impl Classifier<'_> {
    fn fractal(&mut self, o: OpKind, a: &[Expr]) -> Res<Kind> {
        let count = match a.get(1) {
            Some(n) => canonical(&self.r.resolve(n, &[])?)
                .as_int()
                .filter(|n| (1..=i64::from(MAX_COUNT)).contains(n))
                .ok_or_else(|| Msg::with(S::FractalCount, [MAX_COUNT.to_string()]))?
                as u32,
            None if o == OpKind::Newton => 60,
            None => 400,
        };
        let mut bound = own();
        let set = match o {
            OpKind::Mandelbrot => {
                bound.push(sym("c"));
                FractalSet::Mandelbrot
            }
            OpKind::Julia => FractalSet::Julia,
            _ => FractalSet::Newton,
        };
        let f = self.r.resolve(&a[0], &bound)?;
        scalar(&f)?;
        if self.r.has_list(&f) {
            return Err(S::ComplexFamily.into());
        }
        if set == FractalSet::Mandelbrot && !(f.has_var("c") && f.has_var("z")) {
            return Err(S::FractalC.into());
        }
        if !has(&f, &["z", "x", "y"]) {
            return Err(S::FractalZ.into());
        }
        let step = if set == FractalSet::Newton {
            let odd = |e: &Expr| matches!(e, Expr::Op(..) | Expr::Fn(Func::Abs, _));
            if f.any(&odd) || has(&f, &["x", "y"]) {
                return Err(S::ComplexDerivative.into());
            }
            let d = calculus::diff(&f, "z", 1)?;
            Expr::var("z").sub(Expr::Mul(vec![f.clone(), d.recip()]))
        } else {
            f.clone()
        };
        // Comprueba ya que se puede calcular.
        crate::program::Program::iteration(&step)?;
        Ok(Kind::Fractal(Box::new(Fractal {
            set,
            f,
            step,
            count,
        })))
    }

    pub(super) fn complex(&mut self, row: &ComplexRow) -> Res<Kind> {
        let mut body = self.r.nested(&row.body)?;
        if let Some(v) = &row.arg {
            body = body.subst1(v, &Expr::var("z"));
        }
        if let Expr::Op(o @ (OpKind::Mandelbrot | OpKind::Julia | OpKind::Newton), a) = &body {
            if !row.ranges.is_empty() {
                return Err(S::RangeMisplaced.into());
            }
            return self.fractal(*o, a);
        }
        if let Some(o) = inside(&body) {
            return Err(Msg::with(S::FractalAlone, [o.name().to_owned()]));
        }
        let mut bound = own();
        bound.extend(row.ranges.iter().map(|r| r.var.clone()));
        let e = self.r.resolve(&body, &bound)?;
        if has(&e, &["z", "x", "y"]) {
            if !row.ranges.is_empty() {
                return Err(S::RangeMisplaced.into());
            }
            scalar(&e)?;
            if self.r.has_list(&e) {
                return Err(S::ComplexFamily.into());
            }
            // Comprueba ya que se puede calcular.
            crate::program::Program::complex(&e)?;
            return Ok(Kind::Complex(Box::new(e)));
        }
        let (re, im) = match &e {
            // `[1 + i, 2 - i]`: una lista de números.
            Expr::Matrix(m) if m.iter().all(|r| r.len() == 1) => {
                let v: Vec<(Expr, Expr)> = m
                    .iter()
                    .map(|r| complex::split(&r[0]))
                    .collect::<Res<_>>()?;
                let (re, im): (Vec<Expr>, Vec<Expr>) = v.into_iter().unzip();
                (self.r.listed(&re)?, self.r.listed(&im)?)
            }
            e => {
                scalar(e)?;
                complex::split(e)?
            }
        };
        let e = Expr::Tuple(vec![re, im]);
        Ok(match self.expression(&e, &row.ranges)? {
            Kind::Point(v) if v.len() == 2 && !v.iter().any(|e| self.r.has_list(e)) => {
                let [re, im] = [v[0].clone(), v[1].clone()];
                Kind::Calc(Box::new(Calc::Complex { re, im }))
            }
            k => k,
        })
    }
}

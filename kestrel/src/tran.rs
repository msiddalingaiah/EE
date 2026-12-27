//! Time response: trapezoidal integration, with steps sized from the local error.
use crate::circuit::{Circuit, Ev, GMIN};
use crate::op;
use crate::Res;

pub struct Opts {
    pub stop: f64,
    /// Results before this time aren't kept.
    pub start: f64,
    pub max_step: f64,
    pub reltol: f64,
    /// Starting point; the operating point at t = 0 when absent.
    pub x0: Option<Vec<f64>>,
}
impl Opts {
    pub fn new(stop: f64) -> Opts {
        Opts { stop, start: 0.0, max_step: stop / 50.0, reltol: 1e-4, x0: None }
    }
}
#[derive(Default)]
pub struct Trace {
    pub t: Vec<f64>,
    pub x: Vec<Vec<f64>>,
    pub steps: usize,
    pub rejected: usize,
}

pub fn run(c: &Circuit, o: &Opts) -> Res<Trace> {
    let n = c.n;
    let mut x = match &o.x0 { Some(x) => x.clone(), None => op::solve(c)? };
    let mut e = Ev::new(n);
    c.eval(&x, None, GMIN, &mut e);
    let mut q0 = e.q.clone();
    // rate of change of charge: what the currents at the start call for
    let mut qd = vec![0.0; n];
    if o.x0.is_some() {
        c.add_sources(0.0, 1.0, &mut e.f);
        for i in 0..n { if e.c.a[i * n..(i + 1) * n].iter().any(|v| *v != 0.0) { qd[i] = -e.f[i]; } }
    }
    let mut out = Trace::default();
    let mut t = 0.0;
    let first = (o.max_step * 0.01).min(o.stop * 1e-4);
    let mut h = first;
    // earlier points for the predictor, newest last
    let mut hist: Vec<(f64, Vec<f64>)> = vec![(0.0, x.clone())];
    if o.start <= 0.0 { out.t.push(0.0); out.x.push(x.clone()); }
    // after a corner: a couple of backward Euler steps, which settle instead of ringing
    let mut euler = if o.x0.is_some() { 0 } else { 2 };
    let mut peak = vec![0.0f64; n];
    while t < o.stop * (1.0 - 1e-12) {
        let corner = c.sources.iter().map(|s| s.wave.corner(t)).fold(f64::INFINITY, f64::min);
        h = h.min(o.max_step).min(o.stop - t);
        let hits = t + h * 1.0001 >= corner;
        if hits { h = corner - t; } else if t + 2.0 * h > corner { h = (corner - t) / 2.0; }
        if h < 1e-15 * t.max(1e-9) {
            return Err(format!("stuck at t = {t:.6e} s: the step shrank to nothing. The fastest-changing unknown is {}.", fastest(c, &hist)));
        }
        let t1 = t + h;
        let pred = predict(&hist, t1);
        let mut y = pred.clone().unwrap_or_else(|| x.clone());
        let a = if euler > 0 { 1.0 / h } else { 2.0 / h };
        let mut ok = false;
        for it in 0..12 {
            c.eval(&y, None, GMIN, &mut e);
            c.add_sources(t1, 1.0, &mut e.f);
            let mut d = vec![0.0; n];
            for i in 0..n {
                let r = e.f[i] + a * (e.q[i] - q0[i]) - if euler > 0 { 0.0 } else { qd[i] };
                d[i] = -r;
            }
            for (g, cc) in e.g.a.iter_mut().zip(&e.c.a) { *g += a * cc; }
            if e.g.solve(&mut d).is_err() { break; }
            // a junction may move only so far in one Newton step
            let big = (0..n).filter(|&i| c.names[i].starts_with('V')).map(|i| d[i].abs()).fold(0.0, f64::max);
            let damp = if it < 8 && big > 5.0 { 5.0 / big } else { 1.0 };
            let mut conv = damp == 1.0;
            for i in 0..n {
                y[i] += damp * d[i];
                if d[i].abs() > 0.01 * o.reltol * y[i].abs().max(peak[i]) + 0.1 * c.abstol(i) { conv = false; }
            }
            if y.iter().any(|v| !v.is_finite()) { break; }
            if conv { ok = true; break; }
        }
        if !ok { h /= 8.0; out.rejected += 1; euler = euler.max(1); continue; }
        let mut grow: f64 = 2.0;
        if let (Some(p), 0) = (&pred, euler) {
            let k = hist.len();
            let (h1, h2) = (t - hist[k - 2].0, hist[k - 2].0 - hist[k - 3].0);
            // trapezoid error h^3/12 against the predictor's h(h+h1)(h+h1+h2)/6, both times x'''
            let w = (h * h / 12.0) / ((h + h1) * (h + h1 + h2) / 6.0 + h * h / 12.0);
            let mut err = 0.0f64;
            for i in 0..n {
                let tol = o.reltol * peak[i].max(y[i].abs()) + c.abstol(i);
                err = err.max(w * (y[i] - p[i]).abs() / tol);
            }
            if err > 2.0 && h > first * 1e-6 { h *= (0.8 / err.cbrt()).max(0.1); out.rejected += 1; continue; }
            grow = (0.85 / err.max(1e-9).cbrt()).clamp(0.2, 2.0);
        }
        c.eval(&y, None, GMIN, &mut e);
        for i in 0..n {
            qd[i] = a * (e.q[i] - q0[i]) - if euler > 0 { 0.0 } else { qd[i] };
            q0[i] = e.q[i];
            peak[i] = peak[i].max(y[i].abs());
        }
        t = if hits { corner } else { t1 };
        x = y;
        out.steps += 1;
        euler = if euler > 0 { euler - 1 } else { 0 };
        if t >= o.start { out.t.push(t); out.x.push(x.clone()); }
        if hits {
            hist.clear();
            euler = 2;
            h = first.min(h);
        } else {
            h *= grow;
        }
        hist.push((t, x.clone()));
        if hist.len() > 3 { hist.remove(0); }
    }
    Ok(out)
}

/// Quadratic through the last three points, carried on to t.
fn predict(h: &[(f64, Vec<f64>)], t: f64) -> Option<Vec<f64>> {
    let [a, b, c] = h else { return None };
    let la = (t - b.0) * (t - c.0) / ((a.0 - b.0) * (a.0 - c.0));
    let lb = (t - a.0) * (t - c.0) / ((b.0 - a.0) * (b.0 - c.0));
    let lc = (t - a.0) * (t - b.0) / ((c.0 - a.0) * (c.0 - b.0));
    Some((0..a.1.len()).map(|i| la * a.1[i] + lb * b.1[i] + lc * c.1[i]).collect())
}

fn fastest(c: &Circuit, h: &[(f64, Vec<f64>)]) -> String {
    let [.., a, b] = h else { return c.names[0].clone() };
    let k = (0..c.n).max_by(|&i, &j| (b.1[i] - a.1[i]).abs().total_cmp(&(b.1[j] - a.1[j]).abs())).unwrap();
    c.names[k].clone()
}

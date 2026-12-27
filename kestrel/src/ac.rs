//! Small-signal frequency response about the operating point.
use crate::circuit::{Circuit, Ev, GMIN};
use crate::linalg::{c, Mat, C64};
use crate::Res;
use std::f64::consts::PI;

pub fn frequencies(kind: &str, n: usize, from: f64, to: f64) -> Res<Vec<f64>> {
    if !(from > 0.0 && to >= from && n > 0) { return Err("an AC sweep needs points > 0 and 0 < start <= stop".into()); }
    let per = |base: f64| {
        let k = ((to / from).ln() / base.ln() * n as f64).ceil().max(1.0) as usize;
        (0..=k).map(|i| from * (to / from).powf(i as f64 / k as f64)).collect()
    };
    match kind.to_lowercase().as_str() {
        "lin" => Ok((0..n).map(|i| from + (to - from) * i as f64 / (n.max(2) - 1) as f64).collect()),
        "dec" => Ok(per(10.0)),
        "oct" => Ok(per(2.0)),
        k => Err(format!("AC sweep type {k}: use lin, dec or oct")),
    }
}

/// G + s C as one complex matrix.
pub fn combine(e: &Ev, s: C64) -> Mat<C64> {
    let mut m = Mat::zeros(e.g.n);
    for (o, (g, q)) in m.a.iter_mut().zip(e.g.a.iter().zip(&e.c.a)) { *o = c(g + s.re * q, s.im * q); }
    m
}

pub fn run(ck: &Circuit, x: &[f64], freqs: &[f64]) -> Res<Vec<Vec<C64>>> {
    let mut e = Ev::new(ck.n);
    ck.eval(x, None, GMIN, &mut e);
    let mut rhs = vec![c(0.0, 0.0); ck.n];
    let mut any = false;
    for s in &ck.sources {
        if s.ac.0 == 0.0 { continue; }
        any = true;
        let v = c(s.ac.0 * (s.ac.1 * PI / 180.0).cos(), s.ac.0 * (s.ac.1 * PI / 180.0).sin());
        match s.row {
            Some(m) => rhs[m] = rhs[m] + v,
            None => {
                if s.p < ck.n { rhs[s.p] = rhs[s.p] - v; }
                if s.n < ck.n { rhs[s.n] = rhs[s.n] + v; }
            }
        }
    }
    if !any { return Err("no source has an AC value (for example V1 in 0 AC 1)".into()); }
    freqs.iter().map(|f| {
        let mut b = rhs.clone();
        combine(&e, c(0.0, 2.0 * PI * f)).solve(&mut b).map_err(|k| format!("no AC solution for {} at {f} Hz", ck.names[k]))?;
        Ok(b)
    }).collect()
}

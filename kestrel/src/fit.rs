//! Crystal values from a network analyzer sweep: through the crystal (in series between the two
//! ports, .s2p), or reflected from it (port 1 to ground, .s1p). Over so narrow a sweep a few degrees
//! of cable look exactly like C0, so a reflection sweep must be calibrated at the crystal itself.
use crate::linalg::{c, Mat, C64};
use crate::Res;
use std::f64::consts::PI;

pub struct Sweep {
    pub f: Vec<f64>,
    pub s: Vec<C64>,
    pub z0: f64,
    /// Reflection from a crystal to ground, rather than transmission through it.
    pub reflect: bool,
}

pub fn touchstone(text: &str) -> Res<Sweep> {
    let (mut unit, mut fmt, mut z0) = (1e9, "MA".to_string(), 50.0);
    let mut rows: Vec<Vec<f64>> = vec![];
    for (i, l) in text.lines().enumerate() {
        let l = l.split('!').next().unwrap().trim();
        if l.is_empty() { continue; }
        if let Some(o) = l.strip_prefix('#') {
            let w: Vec<String> = o.split_whitespace().map(|x| x.to_uppercase()).collect();
            for (k, x) in w.iter().enumerate() {
                match x.as_str() {
                    "HZ" => unit = 1.0, "KHZ" => unit = 1e3, "MHZ" => unit = 1e6, "GHZ" => unit = 1e9,
                    "RI" | "MA" | "DB" => fmt = x.clone(),
                    "Y" | "Z" | "H" | "G" => return Err(format!("holds {x} parameters; save S parameters")),
                    "R" => z0 = w.get(k + 1).and_then(|v| v.parse().ok()).ok_or("can't read the reference resistance on the # line")?,
                    _ => {}
                }
            }
            continue;
        }
        let v: Vec<f64> = l.split_whitespace().map(|x| x.parse().map_err(|_| format!("line {}: \"{x}\" isn't a number", i + 1))).collect::<Res<_>>()?;
        rows.push(v);
    }
    let n = rows.first().ok_or("no data")?.len();
    if (n != 3 && n != 9) || rows.iter().any(|r| r.len() != n) { return Err("expected 3 numbers a line (.s1p) or 9 (.s2p)".into()); }
    let reflect = n == 3;
    let k = if reflect { 1 } else { 3 };
    let val = |a: f64, b: f64| match fmt.as_str() {
        "RI" => c(a, b),
        f => { let m = if f == "DB" { 10f64.powf(a / 20.0) } else { a }; let r = b * PI / 180.0; c(m * r.cos(), m * r.sin()) }
    };
    Ok(Sweep { f: rows.iter().map(|r| r[0] * unit).collect(), s: rows.iter().map(|r| val(r[k], r[k + 1])).collect(), z0, reflect })
}

#[derive(Debug, Clone)]
pub struct Fit {
    pub fs: f64,
    pub rm: f64,
    pub cm: f64,
    pub lm: f64,
    pub c0: f64,
    /// Phase left over, in degrees: near zero when the analyzer was calibrated at the fixture.
    pub phase: f64,
    /// Typical and largest distance between the sweep and the fit (1 = full transmission).
    pub rms: f64,
    pub worst: (f64, f64),
    pub warnings: Vec<String>,
}
impl Fit {
    pub fn q(&self) -> f64 { 2.0 * PI * self.fs * self.lm / self.rm }
    /// Load capacitance that would bring this crystal to the marked frequency.
    pub fn load_for(&self, f: f64) -> Option<f64> {
        let k = (f / self.fs).powi(2) - 1.0;
        Some(self.cm / k - self.c0).filter(|v| k > 0.0 && *v > 0.0)
    }
}

/// p: ln Rm, series resonance in units of the span, ln Cm, ln C0, phase.
fn model(sw: &Sweep, p: &[f64; 5], base: f64, span: f64, f: f64) -> C64 {
    let (rm, fs, cm, c0) = (p[0].exp(), base + p[1] * span, p[2].exp(), p[3].exp());
    let w = 2.0 * PI * f;
    // w Lm - 1/(w Cm), written so nothing cancels
    let x = (f - fs) * (f + fs) / (fs * fs) / (w * cm);
    let one = c(1.0, 0.0);
    let y = one / c(rm, x) + c(0.0, w * c0);
    if sw.reflect {
        let g = y * c(sw.z0, 0.0);
        return (one - g) / (one + g);
    }
    let g = y * c(2.0 * sw.z0, 0.0);
    g / (one + g) * c(p[4].cos(), p[4].sin())
}

pub fn fit(sw: &Sweep) -> Res<Fit> {
    let n = sw.f.len();
    if n < 20 { return Err("too few points".into()); }
    let (lo, hi) = (sw.f[0], sw.f[n - 1]);
    if !(hi > lo) { return Err("the frequencies don't increase".into()); }
    let span = hi - lo;
    // Series resonance: where the crystal conducts best.
    let one = c(1.0, 0.0);
    let adm = |s: C64| if sw.reflect { (one - s) / (one + s) * c(1.0 / sw.z0, 0.0) } else { s / (one - s) * c(0.5 / sw.z0, 0.0) };
    let y: Vec<f64> = sw.s.iter().map(|s| adm(*s).re).collect();
    let k = (0..n).filter(|&i| y[i].is_finite()).max_by(|&a, &b| y[a].total_cmp(&y[b])).ok_or("no usable points")?;
    if k < 2 || k + 3 > n { return Err(format!("the crystal's resonance isn't inside the sweep ({:.4} to {:.4} MHz)", lo / 1e6, hi / 1e6)); }
    let base = sw.f[k];
    let sum = |p: &[f64; 5]| sw.f.iter().zip(&sw.s).map(|(f, s)| { let d = model(sw, p, base, span, *f) - *s; d.re * d.re + d.im * d.im }).sum::<f64>();
    // Several starting widths: the peak can be narrower than the points are apart.
    let mut best: Option<([f64; 5], f64)> = None;
    for cm0 in [2e-15f64, 6e-15, 15e-15, 40e-15] { for r0 in [10.0f64, 40.0, 150.0] {
        let mut p = [r0.ln(), 0.0, cm0.ln(), 4e-12f64.ln(), 0.0];
        let (mut e, mut lam) = (sum(&p), 1e-2);
        for _ in 0..200 {
            let mut a = Mat::<f64>::zeros(5);
            let mut b = [0.0; 5];
            let step = [1e-6, 1e-8, 1e-6, 1e-6, 1e-6];
            for (f, s) in sw.f.iter().zip(&sw.s) {
                let m = model(sw, &p, base, span, *f);
                let d = *s - m;
                let g: [C64; 5] = std::array::from_fn(|i| {
                    let (mut u, mut v) = (p, p);
                    u[i] += step[i];
                    v[i] -= step[i];
                    (model(sw, &u, base, span, *f) - model(sw, &v, base, span, *f)) * c(0.5 / step[i], 0.0)
                });
                for i in 0..5 {
                    b[i] += g[i].re * d.re + g[i].im * d.im;
                    for j in 0..5 { a.add(i, j, g[i].re * g[j].re + g[i].im * g[j].im); }
                }
            }
            let mut better = false;
            for _ in 0..12 {
                let mut m = a.clone();
                for i in 0..5 { m.a[i * 6] = m.a[i * 6] * (1.0 + lam) + 1e-30; }
                let mut d = b;
                if m.solve(&mut d).is_ok() {
                    let q: [f64; 5] = std::array::from_fn(|i| p[i] + d[i].clamp(-1.0, 1.0));
                    let eq = sum(&q);
                    if eq < e {
                        better = (e - eq) > 1e-13 * e;
                        (p, e) = (q, eq);
                        lam *= 0.2;
                        break;
                    }
                }
                lam *= 5.0;
            }
            if !better { break; }
        }
        if e.is_finite() && best.is_none_or(|b| e < b.1) { best = Some((p, e)); }
    } }
    let (p, e) = best.ok_or("no fit found")?;
    let (rm, fs, cm, c0) = (p[0].exp(), base + p[1] * span, p[2].exp(), p[3].exp());
    let lm = 1.0 / ((2.0 * PI * fs).powi(2) * cm);
    let worst = sw.f.iter().zip(&sw.s).map(|(f, s)| (*f, (model(sw, &p, base, span, *f) - *s).abs())).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap();
    let phase = (p[4].to_degrees() + 180.0).rem_euclid(360.0) - 180.0;
    let mut r = Fit { fs, rm, cm, lm, c0, phase, rms: (e / n as f64).sqrt(), worst, warnings: vec![] };
    if !(fs > lo && fs < hi) || !(1e-17..1e-12).contains(&cm) || !(1e-13..1e-10).contains(&c0) || !(0.1..1e5).contains(&rm) || r.rms > 0.15 {
        return Err("this doesn't look like a crystal: check the calibration, the connections and the sweep range".into());
    }
    let load = if sw.reflect { sw.z0 } else { 2.0 * sw.z0 };
    let width = (load + rm) / (2.0 * PI * lm);
    let step = span / (n - 1) as f64;
    if step > width / 4.0 { r.warnings.push(format!("points are {:.0} Hz apart and the peak is {:.0} Hz wide: narrow the sweep", step, width)); }
    if sw.reflect { r.warnings.push("reflection sweep: C0 includes any cable or board not calibrated out".into()); }
    let fp = fs * (1.0 + cm / c0).sqrt();
    if fp > hi { r.warnings.push(format!("the parallel resonance ({:.4} MHz) is outside the sweep: C0 is less certain", fp / 1e6)); }
    if phase.abs() > 10.0 { r.warnings.push(format!("{phase:.0} degrees of leftover phase: calibrate with a through at the fixture")); }
    if r.rms > 0.02 || worst.1 > 0.08 { r.warnings.push(format!("the fit misses by up to {:.2} at {:.4} MHz: a second resonance there, or a poor connection", worst.1, worst.0 / 1e6)); }
    Ok(r)
}

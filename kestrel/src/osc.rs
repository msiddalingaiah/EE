//! Oscillators, solved directly instead of waited for.
//!
//! The resonator is one branch: an inductor, or a crystal's motional arm. Everything is asked in
//! terms of how much extra resistance r that branch could carry and still oscillate:
//!   - at small signal, r + ESR is the negative resistance, and (r + ESR)/ESR the start margin;
//!   - r falls as the amplitude grows, and the oscillation settles where r = 0.
//! The settled waveform comes from harmonic balance, with the frequency as an unknown. It takes
//! the same time for a crystal with a Q of 100,000 as for a coil.
use crate::ac::combine;
use crate::circuit::{Circuit, Ev, Resonator, GMIN};
use crate::linalg::{c, Mat, C64};
use crate::op;
use crate::Res;
use std::f64::consts::PI;

pub struct Osc {
    pub at: String,
    pub res: Resonator,
    pub bias: Vec<f64>,
    /// Small signal: frequency, spare resistance (negative means it won't start), growth rate.
    pub f_start: f64,
    pub spare: f64,
    pub growth: f64,
    pub steady: Option<Steady>,
}
pub struct Steady {
    pub f: f64,
    /// Peak current in the resonator at the fundamental.
    pub current: f64,
    /// For each unknown: dc, then cosine and sine parts of each harmonic.
    pub coef: Vec<Vec<f64>>,
    pub harmonics: usize,
    /// Size of the last harmonic against the largest, over all nodes: how complete the series is.
    pub tail: f64,
    pub solves: usize,
}
impl Osc {
    pub fn negative_r(&self) -> f64 { self.spare + self.res.r }
    pub fn margin(&self) -> f64 { self.negative_r() / self.res.r }
    /// Time to grow from thermal noise to 90%: an upper limit, as switching on kicks it harder.
    pub fn start_time(&self) -> Option<f64> {
        let s = self.steady.as_ref()?;
        let noise = (1.380649e-23 * 300.15 / self.res.l).sqrt();
        Some((0.9 * s.current / noise).ln() / self.growth)
    }
    /// Power in the resonator's own resistance (a crystal's drive level).
    pub fn drive(&self) -> Option<f64> {
        self.steady.as_ref().map(|s| 0.5 * s.current * s.current * self.res.r)
    }
}
impl Steady {
    /// One period of unknown i.
    pub fn wave(&self, i: usize, n: usize) -> Vec<f64> {
        (0..n).map(|k| {
            let th = 2.0 * PI * k as f64 / n as f64;
            let a = &self.coef[i];
            a[0] + (1..=self.harmonics).map(|h| a[2 * h - 1] * (h as f64 * th).cos() + a[2 * h] * (h as f64 * th).sin()).sum::<f64>()
        }).collect()
    }
    pub fn swing(&self, i: usize) -> (f64, f64) {
        self.wave(i, 512).iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), v| (a.min(*v), b.max(*v)))
    }
}

/// Loop equation at complex frequency s: with 1 A in the branch, the voltage left over. Its real
/// part is the spare resistance. Also returns the whole circuit's response.
fn residual(e: &Ev, row: usize, s: C64) -> Option<(C64, Vec<C64>)> {
    let m = combine(e, s);
    let keep: Vec<C64> = m.a[row * m.n..(row + 1) * m.n].to_vec();
    let mut a = m;
    for j in 0..a.n { a.set(row, j, c(if j == row { 1.0 } else { 0.0 }, 0.0)); }
    let mut b = vec![c(0.0, 0.0); a.n];
    b[row] = c(1.0, 0.0);
    a.solve(&mut b).ok()?;
    Some((keep.iter().zip(&b).fold(c(0.0, 0.0), |t, (k, v)| t + *k * *v), b))
}

pub struct Opts {
    pub harmonics: usize,
    /// Search band for a coil, in Hz.
    pub band: (f64, f64),
    pub steady: bool,
}
impl Default for Opts {
    fn default() -> Self { Opts { harmonics: 15, band: (1e3, 3e9), steady: true } }
}

pub fn run(ck: &Circuit, at: &str, o: &Opts) -> Res<Osc> {
    let at = at.to_uppercase();
    let res = ck.resonators.get(&at).ok_or_else(|| format!("{at} isn't a crystal or an inductor here; there are {}",
        ck.resonators.keys().cloned().collect::<Vec<_>>().join(", ")))?.clone();
    if res.r <= 0.0 {
        return Err(format!("{at} has no series resistance, so there is no loss to compare with. Give it one (for example Rser=1)."));
    }
    // sources settled, long after any switch-on edge
    for s in &ck.sources {
        if matches!(s.wave, crate::circuit::Wave::Sine { .. }) { return Err(format!("{} is a sine source: oscillator analysis needs steady supplies", s.name)); }
    }
    const LATE: f64 = 1e30;
    let ck = &settle(ck);
    let bias = op::solve_at(ck, LATE)?;
    let mut e = Ev::new(ck.n);
    ck.eval(&bias, None, GMIN, &mut e);
    let row = res.row;
    let x_at = |f: f64| residual(&e, row, c(0.0, 2.0 * PI * f)).map(|r| r.0).ok_or("the circuit has no solution with the resonator open");
    // Frequency where the loop's reactance cancels.
    let f0 = if let Some(x) = &res.xtal {
        let (mut a, mut b) = (x.fs, x.fs * (1.0 + x.cm / (2.0 * (x.c0 + x.cl.max(x.c0)))));
        let (mut ya, mut yb) = (x_at(a)?.im, x_at(b)?.im);
        for _ in 0..60 {
            if yb == ya { break; }
            let n = b - yb * (b - a) / (yb - ya);
            (a, ya) = (b, yb);
            b = n;
            yb = x_at(b)?.im;
            if (b - a).abs() < 1e-13 * b { break; }
        }
        if !((b / x.fs - 1.0).abs() < 0.02) { return Err(format!("no resonance near {:.6} MHz", x.fs / 1e6)); }
        b
    } else {
        // scan for sign changes and keep the one with the most spare resistance
        let k = 4000;
        let fr = |i: usize| o.band.0 * (o.band.1 / o.band.0).powf(i as f64 / k as f64);
        let mut best: Option<(f64, f64)> = None;
        let mut prev = x_at(fr(0))?;
        for i in 1..=k {
            let now = x_at(fr(i))?;
            if prev.im > 0.0 && now.im <= 0.0 {
                let (mut lo, mut hi) = (fr(i - 1), fr(i));
                for _ in 0..80 { let m = 0.5 * (lo + hi); if x_at(m)?.im > 0.0 { lo = m } else { hi = m } }
                let r = x_at(lo)?.re;
                if best.is_none_or(|b| r > b.1) { best = Some((lo, r)); }
            }
            prev = now;
        }
        best.ok_or_else(|| format!("{at} doesn't resonate with the circuit between {:.3e} and {:.3e} Hz", o.band.0, o.band.1))?.0
    };
    let (r0, unit) = residual(&e, row, c(0.0, 2.0 * PI * f0)).unwrap();
    let spare = r0.re;
    // exact growth rate: follow the root off the frequency axis
    let (mut a, mut b) = (c(0.0, 2.0 * PI * f0), c(spare / (2.0 * res.l), 2.0 * PI * f0));
    let mut ya = r0;
    for _ in 0..60 {
        let Some((yb, _)) = residual(&e, row, b) else { break };
        let dy = yb - ya;
        if dy.abs() == 0.0 { break; }
        let n = b - yb * (b - a) / dy;
        (a, ya) = (b, yb);
        b = n;
        if (b - a).abs() < 1e-13 * b.abs() { break; }
    }
    let growth = if b.re.is_finite() && (b.im / a.im - 1.0).abs() < 0.5 { b.re } else { spare / (2.0 * res.l) };
    let mut out = Osc { at, res, bias, f_start: f0, spare, growth, steady: None };
    if spare > 0.0 && o.steady { out.steady = Some(balance(ck, &out, &unit, o.harmonics)?); }
    Ok(out)
}

/// The circuit with every source at its long-term value.
fn settle(ck: &Circuit) -> Circuit {
    let mut c = ck.clone();
    for s in &mut c.sources {
        let v = match s.wave { crate::circuit::Wave::Pulse { v2, pw, .. } if pw >= 0.09 => v2, ref w => w.at(0.0) };
        s.wave = crate::circuit::Wave::Dc(v);
    }
    c
}

struct Hb<'a> {
    ck: &'a Circuit,
    k: usize,
    m: usize,
    nt: usize,
    /// Series to samples, and samples to series.
    to_t: Vec<f64>,
    to_k: Vec<f64>,
    row: usize,
    l: f64,
    w0: f64,
    ev: Vec<Ev>,
}

/// What is held fixed while solving.
enum Hold { Current(f64), Settled }

impl<'a> Hb<'a> {
    fn new(ck: &'a Circuit, k: usize, row: usize, l: f64, w0: f64) -> Hb<'a> {
        let (m, nt) = (2 * k + 1, 4 * (k + 1));
        let (mut to_t, mut to_k) = (vec![0.0; nt * m], vec![0.0; m * nt]);
        for t in 0..nt { for j in 0..m {
            let h = j.div_ceil(2);
            let th = 2.0 * PI * (h * t % nt) as f64 / nt as f64;
            let v = if j == 0 { 1.0 } else if j % 2 == 1 { th.cos() } else { th.sin() };
            to_t[t * m + j] = v;
            to_k[j * nt + t] = v * if j == 0 { 1.0 } else { 2.0 } / nt as f64;
        } }
        Hb { ck, k, m, nt, to_t, to_k, row, l, w0, ev: (0..nt).map(|_| Ev::new(ck.n)).collect() }
    }
    /// Newton. z = series of every unknown, then w/w0, then r. Returns steps taken.
    fn solve(&mut self, z: &mut Vec<f64>, hold: Hold) -> Result<usize, String> {
        let (n, m, nt) = (self.ck.n, self.m, self.nt);
        let size = n * m + 2;
        let mut last = f64::INFINITY;
        for it in 0..60 {
            let (w, r) = (z[n * m] * self.w0, z[n * m + 1]);
            for t in 0..nt {
                let x: Vec<f64> = (0..n).map(|i| (0..m).map(|j| self.to_t[t * m + j] * z[i * m + j]).sum()).collect();
                self.ck.eval(&x, None, GMIN, &mut self.ev[t]);
                let e = &mut self.ev[t];
                self.ck.add_sources(0.0, 1.0, &mut e.f);
            }
            let mut a = Mat::<f64>::zeros(size);
            let mut b = vec![0.0; size];
            for i in 0..n {
                let mut fk = vec![0.0; m];
                let mut qk = vec![0.0; m];
                for j in 0..m { for t in 0..nt {
                    fk[j] += self.to_k[j * nt + t] * self.ev[t].f[i];
                    qk[j] += self.to_k[j * nt + t] * self.ev[t].q[i];
                } }
                b[i * m] = -fk[0];
                for h in 1..=self.k {
                    let (co, si, hw) = (2 * h - 1, 2 * h, h as f64 * w);
                    b[i * m + co] = -(fk[co] + hw * qk[si]);
                    b[i * m + si] = -(fk[si] - hw * qk[co]);
                    a.add(i * m + co, n * m, h as f64 * self.w0 * qk[si]);
                    a.add(i * m + si, n * m, -(h as f64) * self.w0 * qk[co]);
                }
            }
            // linear parts couple each harmonic only to itself
            for i in 0..n { for j in 0..n {
                let (g, cc) = (self.ck.g0.at(i, j), self.ck.c0.at(i, j));
                if g != 0.0 { for p in 0..m { a.add(i * m + p, j * m + p, g); } }
                if cc != 0.0 { for h in 1..=self.k {
                    let hw = h as f64 * w * cc;
                    a.add(i * m + 2 * h - 1, j * m + 2 * h, hw);
                    a.add(i * m + 2 * h, j * m + 2 * h - 1, -hw);
                } }
            } }
            let mut bg = vec![0.0; m * m];
            let mut bc = vec![0.0; m * m];
            for &(i, j) in &self.ck.nonlinear {
                bg.fill(0.0);
                bc.fill(0.0);
                for t in 0..nt {
                    let g = self.ev[t].g.at(i, j) - self.ck.g0.at(i, j);
                    let q = self.ev[t].c.at(i, j) - self.ck.c0.at(i, j);
                    if g == 0.0 && q == 0.0 { continue; }
                    let row = &self.to_t[t * m..(t + 1) * m];
                    for p in 0..m {
                        let s = self.to_k[p * nt + t];
                        let (gs, qs) = (g * s, q * s);
                        for ((x, y), v) in bg[p * m..(p + 1) * m].iter_mut().zip(&mut bc[p * m..(p + 1) * m]).zip(row) {
                            *x += gs * v;
                            *y += qs * v;
                        }
                    }
                }
                for p in 0..m { for s in 0..m {
                    let h = p.div_ceil(2) as f64 * w;
                    let d = if p == 0 { 0.0 } else if p % 2 == 1 { h * bc[(p + 1) * m + s] } else { -h * bc[(p - 1) * m + s] };
                    a.add(i * m + p, j * m + s, bg[p * m + s] + d);
                } }
            }
            // the extra resistance in the resonator's branch
            for p in 0..m {
                let v = z[self.row * m + p];
                b[self.row * m + p] += r * v;
                a.add(self.row * m + p, self.row * m + p, -r);
                a.add(self.row * m + p, n * m + 1, -v);
            }
            // phase: the resonator's current is a pure cosine; then amplitude, or r = 0
            a.set(n * m, self.row * m + 2, 1.0);
            b[n * m] = -z[self.row * m + 2];
            match hold {
                Hold::Current(i) => { a.set(n * m + 1, self.row * m + 1, 1.0); b[n * m + 1] = i - z[self.row * m + 1]; }
                Hold::Settled => { a.set(n * m + 1, n * m + 1, 1.0); b[n * m + 1] = -r; }
            }
            a.solve(&mut b).map_err(|k| format!("equations for {} are singular", self.ck.names.get(k / m).map(|s| s.as_str()).unwrap_or("the frequency")))?;
            let big = (0..n).filter(|&i| self.ck.names[i].starts_with('V') && !self.ck.names[i].contains("#m"))
                .flat_map(|i| (0..m).map(move |p| i * m + p)).map(|i| b[i].abs()).fold(0.0, f64::max);
            let damp = if big > 0.3 { 0.3 / big } else { 1.0 };
            for (z, d) in z.iter_mut().zip(&b) { *z += damp * d; }
            if z.iter().any(|v| !v.is_finite()) { return Err("ran away".into()); }
            // r and the frequency settle together: r in ohms against w L in ohms
            let dr = b[n * m + 1].abs().max(b[n * m].abs() * self.w0 * self.l * 2.0);
            if damp == 1.0 && big < 1e-8 && dr < 1e-5 * (1.0 + r.abs()) { return Ok(it + 1); }
            if damp == 1.0 && big < 1e-6 && big >= last { return Ok(it + 1); }
            last = big;
        }
        Err("didn't settle in 60 steps".into())
    }
}

fn balance(ck: &Circuit, o: &Osc, unit: &[C64], k: usize) -> Res<Steady> {
    let n = ck.n;
    let w0 = 2.0 * PI * o.f_start;
    let mut hb = Hb::new(ck, k, o.res.row, o.res.l, w0);
    let m = hb.m;
    // start small: 2 mV at the busiest ordinary node, where the circuit is still linear
    let big = (0..n).filter(|&i| ck.names[i].starts_with('V') && !ck.names[i].contains("#m")).map(|i| unit[i].abs()).fold(0.0, f64::max);
    let mut amp = 2e-3 / big;
    let mut z = vec![0.0; n * m + 2];
    for i in 0..n {
        z[i * m] = o.bias[i];
        z[i * m + 1] = amp * unit[i].re;
        z[i * m + 2] = -amp * unit[i].im;
    }
    z[n * m] = 1.0;
    z[n * m + 1] = o.spare;
    let mut solves = hb.solve(&mut z, Hold::Current(amp)).map_err(|e| format!("small-amplitude start failed: {e}"))?;
    let (mut za, mut aa) = (z.clone(), amp);
    let mut ratio: f64 = 2.0;
    loop {
        let to = amp * ratio;
        // carry on the trend of the last two amplitudes
        let mut y: Vec<f64> = if aa < amp { let s = (to - amp) / (amp - aa); z.iter().zip(&za).map(|(b, a)| b + s * (b - a)).collect() } else {
            let mut y = z.clone();
            for i in 0..n { for p in 1..m { y[i * m + p] *= ratio; } }
            y
        };
        match hb.solve(&mut y, Hold::Current(to)) {
            Ok(s) if s < 40 => {
                solves += s;
                (za, aa) = (std::mem::replace(&mut z, y), amp);
                amp = to;
                if s < 8 { ratio = (1.0 + (ratio - 1.0) * 1.5).min(2.0); }
                if z[n * m + 1] <= 0.0 { break; }
            }
            _ => {
                ratio = 1.0 + (ratio - 1.0) / 3.0;
                if ratio < 1.0005 { return Err(format!("the amplitude couldn't be followed beyond {:.3e} A in {}", amp, o.at)); }
            }
        }
        if solves > 3000 { return Err("the amplitude keeps growing: nothing in the circuit limits it".into()); }
    }
    // between the last two, r crosses zero
    let (r1, r0) = (z[n * m + 1], za[n * m + 1]);
    let s = r0 / (r0 - r1);
    let mut y: Vec<f64> = z.iter().zip(&za).map(|(b, a)| a + s * (b - a)).collect();
    solves += hb.solve(&mut y, Hold::Settled).map_err(|e| format!("steady state not found: {e}"))?;
    let i1 = y[o.res.row * m + 1];
    if !(i1 > 0.5 * aa && i1 < 2.0 * amp) { return Err("the steady state found isn't the one being followed".into()); }
    let coef: Vec<Vec<f64>> = (0..n).map(|i| y[i * m..(i + 1) * m].to_vec()).collect();
    let volts: Vec<usize> = (0..n).filter(|&i| ck.names[i].starts_with('V')).collect();
    let mag = |i: usize, h: usize| coef[i][2 * h - 1].hypot(coef[i][2 * h]);
    let all = volts.iter().filter(|&&i| !ck.names[i].contains('#')).map(|&i| mag(i, 1)).fold(0.0, f64::max);
    let tail = volts.iter().map(|&i| mag(i, k)).fold(0.0, f64::max) / all;
    Ok(Steady { f: y[n * m] * w0 / (2.0 * PI), current: i1, coef, harmonics: k, tail, solves })
}

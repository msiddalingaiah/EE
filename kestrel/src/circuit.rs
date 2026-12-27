//! The circuit as equations: f(x) + d/dt q(x) + s(t) = 0. Linear parts are stamped once into
//! constant matrices; the diodes and transistors are added at each evaluation.
use crate::devices::{pnjlim, Bjt, Diode, Dual, VT};
use crate::linalg::Mat;
use crate::netlist::Netlist;
use crate::xtal::Crystal;
use crate::Res;
use std::collections::BTreeMap;
use std::f64::consts::PI;

/// Index used for ground.
pub const GND: usize = usize::MAX;
/// Conductance across every junction, as in SPICE.
pub const GMIN: f64 = 1e-12;

#[derive(Clone, Debug)]
pub enum Wave {
    Dc(f64),
    Pulse { v1: f64, v2: f64, td: f64, tr: f64, tf: f64, pw: f64, per: f64 },
    Sine { vo: f64, va: f64, f: f64, td: f64, theta: f64, phase: f64 },
}
impl Wave {
    fn parse(n: &Netlist, s: &str) -> Res<Wave> {
        let Some((name, args)) = s.split_once('(') else { return Ok(Wave::Dc(n.eval(s)?)) };
        let a: Vec<f64> = args.trim_end_matches(')').split([' ', ',', '\t']).filter(|x| !x.is_empty()).map(|x| n.eval(x)).collect::<Res<_>>()?;
        let g = |i: usize| a.get(i).copied().unwrap_or(0.0);
        match name.trim().to_uppercase().as_str() {
            "PULSE" => {
                let (pw, per) = (g(5), g(6));
                // no width or period: stays on, or happens once; zero edges become 1 ns
                let e = |x: f64| if x > 0.0 { x } else { 1e-9 };
                Ok(Wave::Pulse { v1: g(0), v2: g(1), td: g(2), tr: e(g(3)), tf: e(g(4)),
                    pw: if pw > 0.0 { pw } else { f64::INFINITY }, per: if per > 0.0 { per } else { f64::INFINITY } })
            }
            "SINE" | "SIN" => Ok(Wave::Sine { vo: g(0), va: g(1), f: g(2), td: g(3), theta: g(4), phase: g(5) }),
            o => Err(format!("source function {o} isn't supported yet")),
        }
    }
    pub fn at(&self, t: f64) -> f64 {
        match *self {
            Wave::Dc(v) => v,
            Wave::Pulse { v1, v2, td, tr, tf, pw, per } => {
                if t < td { return v1; }
                let u = if per.is_finite() { (t - td) % per } else { t - td };
                if u < tr { v1 + (v2 - v1) * u / tr }
                else if u < tr + pw { v2 }
                else if u < tr + pw + tf { v2 + (v1 - v2) * (u - tr - pw) / tf }
                else { v1 }
            }
            Wave::Sine { vo, va, f, td, theta, phase } => {
                let u = (t - td).max(0.0);
                vo + va * (-u * theta).exp() * (2.0 * PI * f * u + phase * PI / 180.0).sin()
            }
        }
    }
    /// Next corner after t: the time stepper must land on it.
    pub fn corner(&self, t: f64) -> f64 {
        match *self {
            Wave::Dc(_) => f64::INFINITY,
            Wave::Sine { td, .. } => if td > t { td } else { f64::INFINITY },
            Wave::Pulse { td, tr, tf, pw, per, .. } => {
                let base = if per.is_finite() && t > td { td + ((t - td) / per).floor() * per } else { td };
                let eps = 1e-12 * t.abs().max(1e-12);
                for k in 0..2 {
                    let b = if k == 0 { base } else { base + per };
                    for c in [b, b + tr, b + tr + pw, b + tr + pw + tf] {
                        if c > t + eps { return c; }
                    }
                }
                f64::INFINITY
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct Source {
    pub name: String,
    pub wave: Wave,
    pub ac: (f64, f64),
    /// Voltage source: its branch row. Current source: from and to nodes.
    pub row: Option<usize>,
    pub p: usize,
    pub n: usize,
}
#[derive(Clone, Debug)]
struct DiodeAt { m: Diode, a: usize, k: usize }
#[derive(Clone, Debug)]
struct BjtAt { m: Bjt, b: usize, bi: usize, ci: usize, ei: usize, sub: usize }

/// An inductor's branch, or a crystal's motional arm: what an oscillator can ring in.
#[derive(Clone, Debug)]
pub struct Resonator {
    pub row: usize,
    pub l: f64,
    /// Series resistance already in the circuit.
    pub r: f64,
    pub xtal: Option<Crystal>,
}

#[derive(Clone, Debug)]
pub struct Circuit {
    pub n: usize,
    /// "V(node)" or "I(element)" for each unknown.
    pub names: Vec<String>,
    pub g0: Mat<f64>,
    pub c0: Mat<f64>,
    pub sources: Vec<Source>,
    diodes: Vec<DiodeAt>,
    bjts: Vec<BjtAt>,
    pub resonators: BTreeMap<String, Resonator>,
    /// Matrix positions the diodes and transistors touch.
    pub nonlinear: Vec<(usize, usize)>,
    pub warnings: Vec<String>,
    pub model_files: BTreeMap<String, String>,
}

/// One evaluation of the circuit.
pub struct Ev {
    pub f: Vec<f64>,
    pub q: Vec<f64>,
    pub g: Mat<f64>,
    pub c: Mat<f64>,
}
impl Ev {
    pub fn new(n: usize) -> Ev {
        Ev { f: vec![0.0; n], q: vec![0.0; n], g: Mat::zeros(n), c: Mat::zeros(n) }
    }
}

fn volt(x: &[f64], i: usize) -> f64 { if i == GND { 0.0 } else { x[i] } }
fn put(v: &mut [f64], i: usize, x: f64) { if i != GND { v[i] += x } }
fn putm(m: &mut Mat<f64>, i: usize, j: usize, x: f64) { if i != GND && j != GND { m.add(i, j, x) } }

/// Adds a current or charge y from node `a` to node `b`, with its slopes by voltages (p - n).
fn flow(v: &mut [f64], m: &mut Mat<f64>, a: usize, b: usize, y: Dual, sign: f64, by: &[(usize, usize)], fix: f64) {
    put(v, a, sign * (y.v + fix));
    put(v, b, -sign * (y.v + fix));
    for (k, &(p, n)) in by.iter().enumerate() {
        let d = y.d[k];
        if d != 0.0 {
            putm(m, a, p, d); putm(m, a, n, -d); putm(m, b, p, -d); putm(m, b, n, d);
        }
    }
}

impl Circuit {
    pub fn build(net: &Netlist) -> Res<Circuit> {
        let mut names: Vec<String> = vec![];
        let mut idx: BTreeMap<String, usize> = BTreeMap::new();
        for e in &net.elems {
            for nd in &e.nodes {
                if nd != "0" && nd != "gnd" && !idx.contains_key(nd) {
                    idx.insert(nd.clone(), names.len());
                    names.push(format!("V({nd})"));
                }
            }
        }
        let node = |s: &str| idx.get(s).copied().unwrap_or(GND);
        let mut touched = vec![0usize; names.len()];
        let mut lin: Vec<(bool, usize, usize, f64)> = vec![]; // (is capacitance, row, col, value)
        let two = |lin: &mut Vec<_>, cap: bool, a: usize, b: usize, g: f64| {
            for (i, j, v) in [(a, a, g), (b, b, g), (a, b, -g), (b, a, -g)] {
                if i != GND && j != GND { lin.push((cap, i, j, v)); }
            }
        };
        let (mut sources, mut diodes, mut bjts) = (vec![], vec![], vec![]);
        let mut resonators = BTreeMap::new();
        let mut warnings = net.warnings.clone();
        let mut model_files = BTreeMap::new();
        for e in &net.elems {
            let at = |m: String| format!("{}: {m}", e.name);
            let nd: Vec<usize> = e.nodes.iter().map(|s| node(s)).collect();
            for &i in &nd { if i != GND { touched[i] += 1; } }
            let par = |k: &str| e.params.get(k).map(|v| net.eval(v)).transpose().map_err(at);
            let known = |ks: &[&str]| match e.params.keys().find(|k| !ks.contains(&k.as_str())) {
                Some(k) => Err(at(format!("parameter {k} isn't supported yet"))),
                None => Ok(()),
            };
            // a branch: v(a) - v(b) = r i + L di/dt, with its current as an unknown
            let branch = |names: &mut Vec<String>, lin: &mut Vec<(bool, usize, usize, f64)>, a: usize, b: usize| {
                let m = names.len();
                names.push(format!("I({})", e.name));
                for (nd, s) in [(a, 1.0), (b, -1.0)] {
                    if nd != GND { lin.push((false, nd, m, s)); lin.push((false, m, nd, s)); }
                }
                m
            };
            match e.name.as_bytes()[0] {
                b'R' => {
                    known(&[])?;
                    let r = net.eval(&e.value).map_err(at)?;
                    if r == 0.0 { return Err(at("0 ohms: use a wire or a 0 V source".into())); }
                    two(&mut lin, false, nd[0], nd[1], 1.0 / r);
                }
                b'C' => {
                    known(&[])?;
                    two(&mut lin, true, nd[0], nd[1], net.eval(&e.value).map_err(at)?);
                }
                b'L' => {
                    known(&["RSER", "CPAR"])?;
                    let l = net.eval(&e.value).map_err(at)?;
                    let r = par("RSER")?.unwrap_or(0.0);
                    if let Some(cp) = par("CPAR")? { two(&mut lin, true, nd[0], nd[1], cp); }
                    let m = branch(&mut names, &mut lin, nd[0], nd[1]);
                    lin.push((false, m, m, -r));
                    lin.push((true, m, m, -l));
                    resonators.insert(e.name.clone(), Resonator { row: m, l, r, xtal: None });
                }
                b'Y' => {
                    known(&["CL", "ESR", "C0", "CM", "F"])?;
                    let need = |k: &str| par(k)?.ok_or_else(|| at(format!("a crystal needs {k}= (Y1 a b 20Meg CL=18p ESR=40 C0=4p Cm=15f)")));
                    let x = Crystal::new(net.eval(&e.value).map_err(at)?, par("CL")?.unwrap_or(0.0), need("ESR")?, need("C0")?, need("CM")?).map_err(at)?;
                    two(&mut lin, true, nd[0], nd[1], x.c0);
                    let mid = names.len();
                    names.push(format!("V({}#m)", e.name.to_lowercase()));
                    two(&mut lin, true, mid, nd[1], x.cm);
                    let m = branch(&mut names, &mut lin, nd[0], mid);
                    lin.push((false, m, m, -x.rm));
                    lin.push((true, m, m, -x.lm));
                    resonators.insert(e.name.clone(), Resonator { row: m, l: x.lm, r: x.rm, xtal: Some(x) });
                }
                b'V' => {
                    let m = branch(&mut names, &mut lin, nd[0], nd[1]);
                    let ac = (par("AC")?.unwrap_or(0.0), par("ACPHASE")?.unwrap_or(0.0));
                    sources.push(Source { name: e.name.clone(), wave: Wave::parse(net, &e.value).map_err(at)?, ac, row: Some(m), p: nd[0], n: nd[1] });
                }
                b'I' => {
                    let ac = (par("AC")?.unwrap_or(0.0), par("ACPHASE")?.unwrap_or(0.0));
                    sources.push(Source { name: e.name.clone(), wave: Wave::parse(net, &e.value).map_err(at)?, ac, row: None, p: nd[0], n: nd[1] });
                }
                b'E' | b'G' => {
                    known(&[])?;
                    let k = net.eval(&e.value).map_err(at)?;
                    if e.name.starts_with('E') {
                        let m = branch(&mut names, &mut lin, nd[0], nd[1]);
                        for (c, s) in [(nd[2], -k), (nd[3], k)] { if c != GND { lin.push((false, m, c, s)); } }
                    } else {
                        for (r, s) in [(nd[0], k), (nd[1], -k)] { for (c, t) in [(nd[2], s), (nd[3], -s)] {
                            if r != GND && c != GND { lin.push((false, r, c, t)); }
                        } }
                    }
                }
                b'D' | b'Q' => {
                    known(&[])?;
                    let key = e.value.to_uppercase();
                    let shown = key.split('@').next().unwrap().to_string();
                    let md = net.models.get(&key).ok_or_else(|| at(format!("no model {shown}")))?;
                    model_files.insert(shown.clone(), md.file.clone());
                    let inner = |names: &mut Vec<String>, lin: &mut Vec<_>, outer: usize, r: f64, s: &str| {
                        if r <= 0.0 { return outer; }
                        names.push(format!("V({}#{s})", e.name.to_lowercase()));
                        let i = names.len() - 1;
                        two(lin, false, outer, i, 1.0 / r);
                        i
                    };
                    let unused;
                    if e.name.starts_with('D') {
                        if md.kind != "D" { return Err(at(format!("{shown} is a {} model, not a diode", md.kind))); }
                        let (m, u) = Diode::new(&md.params).map_err(at)?;
                        unused = u;
                        let a = inner(&mut names, &mut lin, nd[0], m.rs, "a");
                        diodes.push(DiodeAt { m, a, k: nd[1] });
                    } else {
                        if md.kind != "NPN" && md.kind != "PNP" { return Err(at(format!("{shown} is a {} model, not a bipolar transistor", md.kind))); }
                        let (m, u) = Bjt::new(md.kind == "PNP", &md.params).map_err(at)?;
                        unused = u;
                        let ci = inner(&mut names, &mut lin, nd[0], m.rc, "c");
                        let ei = inner(&mut names, &mut lin, nd[2], m.re, "e");
                        let bi = if m.rb > 0.0 { names.push(format!("V({}#b)", e.name.to_lowercase())); names.len() - 1 } else { nd[1] };
                        bjts.push(BjtAt { m, b: nd[1], bi, ci, ei, sub: nd.get(3).copied().unwrap_or(GND) });
                    }
                    if !unused.is_empty() {
                        let w = format!("model {shown}: ignored {}", unused.join(", "));
                        if !warnings.contains(&w) { warnings.push(w); }
                    }
                }
                _ => unreachable!(),
            }
        }
        for (i, t) in touched.iter().enumerate() {
            if *t < 2 { warnings.push(format!("{} has only one connection", names[i])); }
        }
        let n = names.len();
        let (mut g0, mut c0) = (Mat::zeros(n), Mat::zeros(n));
        for (cap, i, j, v) in lin { if cap { c0.add(i, j, v) } else { g0.add(i, j, v) } }
        // Islands joined to ground only through capacitors: a trillion ohms fixes their DC level.
        let nodes = |i: usize| i < n && names[i].starts_with('V');
        let mut root: Vec<usize> = (0..=n).collect();
        fn find(r: &mut Vec<usize>, mut i: usize) -> usize { while r[i] != i { r[i] = r[r[i]]; i = r[i]; } i }
        let join = |r: &mut Vec<usize>, a: usize, b: usize| { let (a, b) = (find(r, a.min(n)), find(r, b.min(n))); r[a.min(b)] = a.max(b); };
        for (i, v) in names.iter().enumerate() {
            if v.starts_with('V') {
                // a resistor to ground leaves the row's sum above zero
                let sum: f64 = (0..n).filter(|&j| nodes(j)).map(|j| g0.at(i, j)).sum();
                if sum.abs() > 1e-9 * g0.at(i, i).abs() && g0.at(i, i) != 0.0 { join(&mut root, i, n); }
                for j in 0..i { if nodes(j) && g0.at(i, j) != 0.0 { join(&mut root, i, j); } }
            } else {
                let ends: Vec<usize> = (0..n).filter(|&j| nodes(j) && g0.at(j, i) != 0.0).collect();
                match ends[..] { [a, b] => join(&mut root, a, b), [a] => join(&mut root, a, n), _ => {} }
            }
        }
        for d in &diodes { join(&mut root, d.a, d.k); }
        for q in &bjts { join(&mut root, q.bi, q.ei); join(&mut root, q.bi, q.ci); }
        for i in 0..n {
            if !names[i].starts_with('V') || find(&mut root, i) == find(&mut root, n) { continue; }
            join(&mut root, i, n);
            g0.add(i, i, 1e-12);
            if !names[i].contains('#') { warnings.push(format!("{} has no DC path to ground: added 1 TΩ", names[i])); }
        }
        let mut set = std::collections::BTreeSet::new();
        let mut all = |v: &[usize]| for &a in v { for &b in v { if a != GND && b != GND { set.insert((a, b)); } } };
        for d in &diodes { all(&[d.a, d.k]); }
        for q in &bjts { all(&[q.b, q.bi, q.ci, q.ei]); if q.m.has_cs() { all(&[q.ci, q.sub]); } }
        Ok(Circuit { n, names, g0, c0, sources, diodes, bjts, resonators, nonlinear: set.into_iter().collect(), warnings, model_files })
    }

    /// Junction voltages remembered between Newton steps.
    pub fn new_limits(&self) -> Vec<f64> {
        let mut v = vec![0.0; self.diodes.len() + 2 * self.bjts.len()];
        for (k, d) in self.diodes.iter().enumerate() { v[k] = d.m.vcrit; }
        for (k, q) in self.bjts.iter().enumerate() { v[self.diodes.len() + 2 * k] = q.m.vcrit; }
        v
    }

    /// Currents, charges and slopes at x. With `lim`, junction voltages move in limited steps and
    /// the currents are carried back to x along the tangent. Returns whether any was limited.
    pub fn eval(&self, x: &[f64], mut lim: Option<&mut Vec<f64>>, gmin: f64, e: &mut Ev) -> bool {
        let n = self.n;
        e.g.a.copy_from_slice(&self.g0.a);
        e.c.a.copy_from_slice(&self.c0.a);
        for i in 0..n {
            let (gr, cr) = (&self.g0.a[i * n..(i + 1) * n], &self.c0.a[i * n..(i + 1) * n]);
            let (mut f, mut q) = (0.0, 0.0);
            for j in 0..n { f += gr[j] * x[j]; q += cr[j] * x[j]; }
            e.f[i] = f;
            e.q[i] = q;
        }
        let mut limited = false;
        let mut limit = |k: usize, v: f64, vt: f64, vcrit: f64| match lim.as_deref_mut() {
            None => v,
            Some(old) => {
                let w = pnjlim(v, old[k], vt, vcrit);
                old[k] = w;
                limited |= (w - v).abs() > 1e-9;
                w
            }
        };
        for (k, d) in self.diodes.iter().enumerate() {
            let v = volt(x, d.a) - volt(x, d.k);
            let w = limit(k, v, d.m.nvt(), d.m.vcrit);
            let (i, q) = d.m.eval(w, gmin);
            let by = [(d.a, d.k)];
            flow(&mut e.f, &mut e.g, d.a, d.k, i, 1.0, &by, i.d[0] * (v - w));
            flow(&mut e.q, &mut e.c, d.a, d.k, q, 1.0, &by, q.d[0] * (v - w));
        }
        let nd = self.diodes.len();
        for (k, t) in self.bjts.iter().enumerate() {
            let s = t.m.sign;
            let (vb, vbi, vc, ve) = (volt(x, t.b), volt(x, t.bi), volt(x, t.ci), volt(x, t.ei));
            let (vbe, vbc) = (s * (vbi - ve), s * (vbi - vc));
            let wbe = limit(nd + 2 * k, vbe, VT, t.m.vcrit);
            let wbc = limit(nd + 2 * k + 1, vbc, VT, t.m.vcrit);
            let o = t.m.eval(wbe, wbc, s * (vb - vc), s * (vb - vbi), gmin);
            let by = [(t.bi, t.ei), (t.bi, t.ci), (t.b, t.ci), (t.b, t.bi)];
            let (de, dc) = (vbe - wbe, vbc - wbc);
            let fix = |y: &Dual| y.d[0] * de + y.d[1] * dc;
            flow(&mut e.f, &mut e.g, t.ci, t.ei, o.ic, s, &by, fix(&o.ic));
            flow(&mut e.f, &mut e.g, t.bi, t.ei, o.ib, s, &by, fix(&o.ib));
            if t.b != t.bi { flow(&mut e.f, &mut e.g, t.b, t.bi, o.irb, s, &by, fix(&o.irb)); }
            flow(&mut e.q, &mut e.c, t.bi, t.ei, o.qbe, s, &by, fix(&o.qbe));
            flow(&mut e.q, &mut e.c, t.bi, t.ci, o.qbc, s, &by, fix(&o.qbc));
            flow(&mut e.q, &mut e.c, t.b, t.ci, o.qbx, s, &by, 0.0);
            if t.m.has_cs() {
                let q = t.m.qcs(s * (volt(x, t.sub) - vc));
                flow(&mut e.q, &mut e.c, t.sub, t.ci, q, s, &[(t.sub, t.ci)], 0.0);
            }
        }
        limited
    }

    /// Adds the sources at time t, scaled (for source stepping).
    pub fn add_sources(&self, t: f64, scale: f64, f: &mut [f64]) {
        for s in &self.sources {
            let v = s.wave.at(t) * scale;
            match s.row {
                Some(m) => f[m] -= v,
                None => { put(f, s.p, v); put(f, s.n, -v); }
            }
        }
    }

    pub fn index(&self, name: &str) -> Res<usize> {
        let t = name.trim();
        let k = if t.contains('(') { t.to_string() } else { format!("V({t})") };
        self.names.iter().position(|n| n.eq_ignore_ascii_case(&k))
            .ok_or_else(|| format!("nothing called {k}; there are {}", self.names.iter().filter(|n| !n.contains('#')).cloned().collect::<Vec<_>>().join(", ")))
    }

    /// Largest error allowed for unknown i: volts for nodes, amps for branches.
    pub fn abstol(&self, i: usize) -> f64 {
        if self.names[i].starts_with('V') { 1e-6 } else { 1e-12 }
    }
}

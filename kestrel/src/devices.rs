//! Diode and bipolar transistor (Gummel-Poon) equations, at 27 C. They are written once, on
//! numbers that carry their own derivatives, so currents, charges and slopes always agree.
use crate::Res;
use std::collections::BTreeMap;
use std::ops::{Add, Div, Mul, Neg, Sub};

pub const VT: f64 = 1.380649e-23 * 300.15 / 1.602176634e-19;

/// A value with its derivatives by up to four inputs.
#[derive(Clone, Copy, Debug)]
pub struct Dual {
    pub v: f64,
    pub d: [f64; 4],
}
impl Dual {
    pub fn k(v: f64) -> Dual {
        Dual { v, d: [0.0; 4] }
    }
    pub fn var(v: f64, i: usize) -> Dual {
        let mut r = Dual::k(v);
        r.d[i] = 1.0;
        r
    }
    #[inline]
    fn chain(self, v: f64, s: f64) -> Dual {
        Dual { v, d: self.d.map(|x| x * s) }
    }
    /// Exponential that goes on as a straight line beyond 80, so it never overflows.
    #[inline]
    pub fn exp(self) -> Dual {
        if self.v > 80.0 {
            let e = 80f64.exp();
            self.chain(e * (1.0 + self.v - 80.0), e)
        } else {
            let e = self.v.exp();
            self.chain(e, e)
        }
    }
    pub fn sqrt(self) -> Dual {
        let s = self.v.sqrt();
        self.chain(s, 0.5 / s)
    }
    pub fn powf(self, p: f64) -> Dual {
        self.chain(self.v.powf(p), p * self.v.powf(p - 1.0))
    }
}
impl Add for Dual {
    type Output = Dual;
    #[inline]
    fn add(self, o: Dual) -> Dual {
        Dual { v: self.v + o.v, d: std::array::from_fn(|i| self.d[i] + o.d[i]) }
    }
}
impl Sub for Dual {
    type Output = Dual;
    #[inline]
    fn sub(self, o: Dual) -> Dual {
        Dual { v: self.v - o.v, d: std::array::from_fn(|i| self.d[i] - o.d[i]) }
    }
}
impl Mul for Dual {
    type Output = Dual;
    #[inline]
    fn mul(self, o: Dual) -> Dual {
        Dual { v: self.v * o.v, d: std::array::from_fn(|i| self.d[i] * o.v + self.v * o.d[i]) }
    }
}
impl Div for Dual {
    type Output = Dual;
    #[inline]
    fn div(self, o: Dual) -> Dual {
        let q = self.v / o.v;
        Dual { v: q, d: std::array::from_fn(|i| (self.d[i] - q * o.d[i]) / o.v) }
    }
}
impl Neg for Dual {
    type Output = Dual;
    fn neg(self) -> Dual {
        self.chain(-self.v, -1.0)
    }
}
impl Mul<f64> for Dual {
    type Output = Dual;
    #[inline]
    fn mul(self, o: f64) -> Dual {
        self.chain(self.v * o, o)
    }
}
impl Add<f64> for Dual {
    type Output = Dual;
    #[inline]
    fn add(self, o: f64) -> Dual {
        Dual { v: self.v + o, d: self.d }
    }
}

/// Junction depletion charge, with SPICE's straight-line capacitance above FC*VJ.
fn depletion(v: Dual, cj: f64, vj: f64, m: f64, fc: f64) -> Dual {
    if cj == 0.0 {
        return Dual::k(0.0);
    }
    if v.v < fc * vj {
        let arg = (v * (-1.0 / vj)) + 1.0;
        (arg.powf(1.0 - m) * -1.0 + 1.0) * (cj * vj / (1.0 - m))
    } else {
        let f1 = vj * (1.0 - (1.0 - fc).powf(1.0 - m)) / (1.0 - m);
        let f2 = (1.0 - fc).powf(1.0 + m);
        let f3 = 1.0 - fc * (1.0 + m);
        let v0 = fc * vj;
        let lin = (v + -v0) * (f3 / f2);
        let quad = (v * v + -(v0 * v0)) * (m / (2.0 * vj * f2));
        (lin + quad + f1) * cj
    }
}

/// Newton step limiter for a junction (SPICE's pnjlim).
pub fn pnjlim(new: f64, old: f64, vt: f64, vcrit: f64) -> f64 {
    if new > vcrit && (new - old).abs() > 2.0 * vt {
        if old > 0.0 {
            let a = 1.0 + (new - old) / vt;
            if a > 0.0 { old + vt * a.ln() } else { vcrit }
        } else {
            vt * (new / vt).ln()
        }
    } else {
        new
    }
}

/// Reads model parameters: known names with defaults; anything else that matters is reported.
struct Params<'a> {
    p: &'a BTreeMap<String, f64>,
    seen: Vec<&'static str>,
}
impl<'a> Params<'a> {
    fn get(&mut self, k: &'static str, d: f64) -> f64 {
        self.seen.push(k);
        self.p.get(k).copied().unwrap_or(d)
    }
    /// Parameters where zero means infinite.
    fn inv(&mut self, k: &'static str) -> f64 {
        let v = self.get(k, 0.0);
        if v == 0.0 { 0.0 } else { 1.0 / v }
    }
    fn unused(&self, harmless: &[&str]) -> Vec<String> {
        self.p.iter().filter(|(k, v)| **v != 0.0 && !self.seen.contains(&k.as_str()) && !harmless.contains(&k.as_str()))
            .map(|(k, _)| k.clone()).collect()
    }
}

#[derive(Clone, Debug)]
pub struct Diode {
    is: f64, n: f64, pub rs: f64, cjo: f64, vj: f64, m: f64, tt: f64, fc: f64, bv: f64, ibv: f64,
    pub vcrit: f64,
}
impl Diode {
    pub fn new(p: &BTreeMap<String, f64>) -> Res<(Diode, Vec<String>)> {
        let mut g = Params { p, seen: vec![] };
        let (is, n) = (g.get("IS", 1e-14), g.get("N", 1.0));
        let cjo = g.get("CJO", 0.0) + g.get("CJ0", 0.0);
        let d = Diode {
            is, n, rs: g.get("RS", 0.0), cjo, vj: g.get("VJ", 1.0), m: g.get("M", 0.5), tt: g.get("TT", 0.0),
            fc: g.get("FC", 0.5), bv: g.get("BV", 0.0), ibv: g.get("IBV", 1e-10),
            vcrit: n * VT * (n * VT / (2f64.sqrt() * is)).ln(),
        };
        // Temperature and noise parameters have no effect at 27 C without noise analysis.
        let u = g.unused(&["EG", "XTI", "KF", "AF", "IAVE", "VPK", "IPK", "IRMS", "ISURGE", "TNOM", "TIKF"]);
        Ok((d, u))
    }
    pub fn nvt(&self) -> f64 {
        self.n * VT
    }
    /// Current and charge at junction voltage v (input 0).
    pub fn eval(&self, v: f64, gmin: f64) -> (Dual, Dual) {
        let v = Dual::var(v, 0);
        let id = ((v * (1.0 / self.nvt())).exp() + -1.0) * self.is;
        let q = id * self.tt + depletion(v, self.cjo, self.vj, self.m, self.fc);
        let mut i = id + v * gmin;
        if self.bv > 0.0 {
            i = i - ((-v + -self.bv) * (1.0 / VT)).exp() * self.ibv;
        }
        (i, q)
    }
}

#[derive(Clone, Debug)]
pub struct Bjt {
    /// +1 for NPN, -1 for PNP.
    pub sign: f64,
    is: f64, bf: f64, nf: f64, ivaf: f64, iikf: f64, ise: f64, ne: f64,
    br: f64, nr: f64, ivar: f64, iikr: f64, isc: f64, nc: f64,
    pub rb: f64, rbm: f64, pub re: f64, pub rc: f64,
    cje: f64, vje: f64, mje: f64, tf: f64, xtf: f64, ivtf: f64, itf: f64,
    cjc: f64, vjc: f64, mjc: f64, xcjc: f64, tr: f64, cjs: f64, vjs: f64, mjs: f64, fc: f64,
    nk: f64,
    pub vcrit: f64,
}
/// Everything the transistor puts into the equations, in NPN sense. Inputs: 0 vbe and 1 vbc
/// (internal), 2 external base to internal collector, 3 drop across the base resistance.
pub struct BjtOut {
    pub ic: Dual,
    pub ib: Dual,
    pub irb: Dual,
    pub qbe: Dual,
    pub qbc: Dual,
    pub qbx: Dual,
}
impl Bjt {
    pub fn new(pnp: bool, p: &BTreeMap<String, f64>) -> Res<(Bjt, Vec<String>)> {
        let mut g = Params { p, seen: vec![] };
        if p.get("IRB").is_some_and(|v| *v != 0.0) {
            return Err("base resistance crowding (IRB) isn't supported yet".into());
        }
        let is = g.get("IS", 1e-16);
        let rb = g.get("RB", 0.0);
        let b = Bjt {
            sign: if pnp { -1.0 } else { 1.0 },
            is, bf: g.get("BF", 100.0), nf: g.get("NF", 1.0), ivaf: g.inv("VAF") + g.inv("VA"), iikf: g.inv("IKF") + g.inv("IK"),
            ise: g.get("ISE", 0.0), ne: g.get("NE", 1.5), br: g.get("BR", 1.0), nr: g.get("NR", 1.0),
            ivar: g.inv("VAR") + g.inv("VB"), iikr: g.inv("IKR"), isc: g.get("ISC", 0.0), nc: g.get("NC", 2.0),
            rb, rbm: g.get("RBM", rb), re: g.get("RE", 0.0), rc: g.get("RC", 0.0),
            cje: g.get("CJE", 0.0), vje: g.get("VJE", 0.75), mje: g.get("MJE", 0.33),
            tf: g.get("TF", 0.0), xtf: g.get("XTF", 0.0), ivtf: g.inv("VTF"), itf: g.get("ITF", 0.0),
            cjc: g.get("CJC", 0.0), vjc: g.get("VJC", 0.75), mjc: g.get("MJC", 0.33), xcjc: g.get("XCJC", 1.0),
            tr: g.get("TR", 0.0), cjs: g.get("CJS", 0.0) + g.get("CCS", 0.0), vjs: g.get("VJS", 0.75), mjs: g.get("MJS", 0.0),
            fc: g.get("FC", 0.5), nk: g.get("NK", 0.5),
            vcrit: VT * (VT / (2f64.sqrt() * is)).ln(),
        };
        let u = g.unused(&["EG", "XTI", "XTB", "KF", "AF", "VCEO", "ICRATING", "TNOM", "TRE1", "TRB1", "TRC1", "TRM1"]);
        Ok((b, u))
    }
    pub fn has_cs(&self) -> bool {
        self.cjs != 0.0
    }
    /// Collector-substrate charge at v = substrate to collector (NPN sense).
    pub fn qcs(&self, v: f64) -> Dual {
        depletion(Dual::var(v, 0), self.cjs, self.vjs, self.mjs, 0.0)
    }
    pub fn eval(&self, vbe: f64, vbc: f64, vbx: f64, vrb: f64, gmin: f64) -> BjtOut {
        let (be, bc) = (Dual::var(vbe, 0), Dual::var(vbc, 1));
        let ex = |v: Dual, n: f64| (v * (1.0 / (n * VT))).exp() + -1.0;
        let ibe = ex(be, self.nf) * self.is;
        let ibc = ex(bc, self.nr) * self.is;
        let q1 = Dual::k(1.0) / (bc * -self.ivaf + be * -self.ivar + 1.0);
        let q2 = ibe * self.iikf + ibc * self.iikr;
        let arg = q2 * 4.0 + 1.0;
        let arg = if arg.v > 1e-9 { arg } else { Dual::k(1e-9) };
        let root = if self.nk == 0.5 { arg.sqrt() } else { arg.powf(self.nk) };
        let qb = q1 * (root + 1.0) * 0.5;
        let ict = (ibe - ibc) / qb;
        let mut i_be = ibe * (1.0 / self.bf) + be * gmin;
        let mut i_bc = ibc * (1.0 / self.br) + bc * gmin;
        if self.ise != 0.0 {
            i_be = i_be + ex(be, self.ne) * self.ise;
        }
        if self.isc != 0.0 {
            i_bc = i_bc + ex(bc, self.nc) * self.isc;
        }
        let mut qf = ibe / qb * self.tf;
        if self.xtf != 0.0 && vbe > 0.0 {
            let mut k = Dual::k(self.xtf);
            if self.itf != 0.0 {
                let r = ibe / (ibe + self.itf);
                k = r * r * self.xtf;
            }
            if self.ivtf != 0.0 {
                k = k * (bc * (self.ivtf / 1.44)).exp();
            }
            qf = qf * (k + 1.0);
        }
        let rb = if self.rbm == self.rb { Dual::k(self.rb) } else { Dual::k(self.rb - self.rbm) / qb + self.rbm };
        let vrb = Dual::var(vrb, 3);
        BjtOut {
            ic: ict - i_bc,
            ib: i_be + i_bc,
            irb: if self.rb > 0.0 { vrb / rb } else { Dual::k(0.0) },
            qbe: qf + depletion(be, self.cje, self.vje, self.mje, self.fc),
            qbc: ibc * self.tr + depletion(bc, self.cjc * self.xcjc, self.vjc, self.mjc, self.fc),
            qbx: depletion(Dual::var(vbx, 2), self.cjc * (1.0 - self.xcjc), self.vjc, self.mjc, self.fc),
        }
    }
}

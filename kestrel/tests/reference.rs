//! Kestrel against ngspice 41 on the same circuits, and against closed-form answers. The models
//! are in parts.inc. The oscillator's reference frequency is ngspice's at a 0.125 ns step with
//! the trapezoidal rule's known shift, (w h)^2 / 12, taken out.
use kestrel::{ac, circuit::Circuit, fit, netlist::{number, Netlist}, op, osc, sweep, tran, xtal::Crystal};
use std::f64::consts::PI;
use std::path::Path;

fn build(s: &str) -> Circuit { Circuit::build(&net(s)).unwrap() }
fn net(s: &str) -> Netlist {
    Netlist::parse(&format!("* test\n.include parts.inc\n{s}"), &Path::new(env!("CARGO_MANIFEST_DIR")).join("tests")).unwrap()
}
fn near(what: &str, got: f64, want: f64, rel: f64) {
    assert!((got - want).abs() <= rel * want.abs(), "{what}: got {got}, expected {want}");
}

const AMP: &str = "V1 vcc 0 9\nV2 in 0 0 AC 1\nC1 in b 10n\nR1 vcc b 47k\nR2 b 0 15k\nQ1 c b e TNPN\nR3 vcc c 1.5k\nR4 e 0 330\nQ2 out c e2 TPNP\nR5 vcc e2 220\nR6 out d 1k\nD1 d 0 TD";
const XO: &str = "V1 vcc 0 5\nR1 vcc b 47k\nR2 b 0 56k\nY1 b 0 20Meg CL=18p ESR=40 C0=4p Cm=15f\nQ1 vcc b e TNPN\nC1 b e 27p\nC2 e 0 27p\nRE e 0 2.35k";

#[test]
fn bias_matches_ngspice() {
    let c = build(AMP);
    let x = op::solve(&c).unwrap();
    for (n, v) in [("b", 1.942361678), ("c", 6.362745554), ("e", 1.267229711), ("out", 7.076551706), ("d", 0.6822770418), ("e2", 7.139784865)] {
        near(n, x[c.index(n).unwrap()], v, 2e-5);
    }
}

#[test]
fn response_matches_ngspice() {
    let c = build(AMP);
    let f = [1e3, 1e4, 1e5, 1e6, 1e7, 1e8];
    let r = ac::run(&c, &op::solve(&c).unwrap(), &f).unwrap();
    let o = c.index("out").unwrap();
    let want = [(0.2276754778, -2.10923024), (0.4378877778, -2.97557496), (0.4439788402, -3.12343871), (0.4487536887, -3.13119861), (0.4668131452, 3.030844103), (0.5054635273, 2.064521)];
    for (x, (m, p)) in r.iter().zip(want) {
        near("size", x[o].abs(), m, 3e-4);
        near("phase", x[o].arg(), p, 3e-4);
    }
}

#[test]
fn crystal_oscillator_matches_ngspice() {
    let c = build(XO);
    let o = osc::run(&c, "Y1", &osc::Opts::default()).unwrap();
    let s = o.steady.as_ref().unwrap();
    near("frequency", s.f, 20000077.0, 1e-7);
    near("current", s.current / 2f64.sqrt(), 4.36827e-3, 3e-3);
    let pp = |n: &str| { let (l, h) = s.swing(c.index(n).unwrap()); h - l };
    near("emitter swing", pp("e"), 3.11501, 3e-3);
    near("base swing", pp("b"), 4.75203, 3e-3);
}

#[test]
fn growth_matches_a_transient() {
    let c = build(XO);
    let o = osc::run(&c, "Y1", &osc::Opts { steady: false, ..Default::default() }).unwrap();
    let k = c.index("I(Y1)").unwrap();
    let mut x = op::solve(&c).unwrap();
    x[k] = 1e-6;
    let t = tran::run(&c, &tran::Opts { max_step: 0.5e-9, x0: Some(x), ..tran::Opts::new(30e-6) }).unwrap();
    let peak = |a: f64, b: f64| t.t.iter().zip(&t.x).filter(|(t, _)| **t >= a && **t < b).map(|(_, x)| x[k].abs()).fold(0.0, f64::max);
    near("growth", (peak(28e-6, 28.5e-6) / peak(8e-6, 8.5e-6)).ln() / 20e-6, o.growth, 0.01);
}

/// In LC form the settled state is quick to reach in a transient too, so all of it can be checked.
#[test]
fn balance_matches_a_transient() {
    let c = build("V1 vcc 0 5\nR1 vcc b 47k\nR2 b 0 56k\nL1 b x 3.7u Rser=20\nC3 x 0 100p\nQ1 vcc b e TNPN\nC1 b e 27p\nC2 e 0 27p\nRE e 0 2.35k");
    let o = osc::run(&c, "L1", &osc::Opts::default()).unwrap();
    let s = o.steady.as_ref().unwrap();
    let mut x = op::solve(&c).unwrap();
    x[c.index("I(L1)").unwrap()] = 1e-3;
    let h = 0.1e-9;
    let t = tran::run(&c, &tran::Opts { max_step: h, start: 59e-6, x0: Some(x), ..tran::Opts::new(60e-6) }).unwrap();
    let e = c.index("e").unwrap();
    let v: Vec<f64> = t.x.iter().map(|x| x[e]).collect();
    let (lo, hi) = v.iter().fold((9.0, -9.0), |(l, h): (f64, f64), v| (l.min(*v), h.max(*v)));
    let (a, b) = s.swing(e);
    near("low", lo, a, 5e-3);
    near("high", hi, b, 5e-3);
    let mid = 0.5 * (lo + hi);
    let z: Vec<f64> = (1..v.len()).filter(|&i| v[i - 1] < mid && v[i] >= mid).map(|i| t.t[i - 1] + (mid - v[i - 1]) / (v[i] - v[i - 1]) * (t.t[i] - t.t[i - 1])).collect();
    let f = (z.len() - 1) as f64 / (z[z.len() - 1] - z[0]);
    near("frequency", f * (1.0 + (2.0 * PI * f * h).powi(2) / 12.0), s.f, 2e-4);
}

#[test]
fn crystal_runs_at_its_marked_frequency_with_its_load() {
    let x = Crystal::new(20e6, 18e-12, 40.0, 4e-12, 15e-15).unwrap();
    // reactance of the motional arm and of C0 + CL cancel at the marked frequency
    let w = 2.0 * PI * 20e6;
    let arm = w * x.lm - 1.0 / (w * x.cm);
    near("reactance", arm, 1.0 / (w * 22e-12), 1e-6);
    assert!(Crystal::new(20e6, 18e-12, 40.0, 4e-12, 15e-12).unwrap_err().contains("femto"));
    assert!(Crystal::new(20e-3, 18e-12, 40.0, 4e-12, 15e-15).unwrap_err().contains("20Meg"));
}

#[test]
fn a_lossy_crystal_does_not_start() {
    let mut n = net(XO);
    n.set("Y1.ESR", "600").unwrap();
    let o = osc::run(&Circuit::build(&n).unwrap(), "Y1", &osc::Opts::default()).unwrap();
    assert!(o.margin() < 1.0 && o.growth < 0.0 && o.steady.is_none());
}

#[test]
fn step_response_of_an_rlc() {
    let c = build("V1 a 0 PULSE(0 1 0 1p 1p 1 2)\nR1 a b 10\nL1 b c 1u\nC1 c 0 1n");
    let t = tran::run(&c, &tran::Opts { max_step: 0.5e-9, ..tran::Opts::new(1e-6) }).unwrap();
    let (al, w0) = (10.0 / 2e-6, 1.0 / (1e-15f64).sqrt());
    let wd = (w0 * w0 - al * al).sqrt();
    let k = c.index("c").unwrap();
    for (t, x) in t.t.iter().zip(&t.x) {
        let want = 1.0 - (-al * t).exp() * ((wd * t).cos() + al / wd * (wd * t).sin());
        assert!((x[k] - want).abs() < 2e-3, "at {t}: {} against {want}", x[k]);
    }
}

#[test]
fn sweeps_are_repeatable_and_agree_with_single_runs() {
    let n = net(XO);
    let cases = sweep::random(&n, &["C1=5%".into(), "Q1.BF=50%".into()], 6, 7).unwrap();
    assert_eq!(cases, sweep::random(&n, &["C1=5%".into(), "Q1.BF=50%".into()], 6, 7).unwrap());
    let f = |c: &Circuit| Ok(osc::run(c, "Y1", &osc::Opts::default())?.steady.unwrap().f);
    let r = sweep::run(&n, &cases, f);
    let mut one = n.clone();
    for (k, v) in &cases[3] { one.set(k, &format!("{v:e}")).unwrap(); }
    assert_eq!(*r[3].as_ref().unwrap(), f(&Circuit::build(&one).unwrap()).unwrap());
    assert_eq!(sweep::grid(&["C1=10p:30p:5p".into(), "C2=1p,2p".into()]).unwrap().len(), 10);
}

#[test]
fn reads_spice_the_way_spice_does() {
    for (s, v) in [("4.7k", 4.7e3), ("20Meg", 20e6), ("20M", 20e-3), ("3.7µ", 3.7e-6), ("100nF", 1e-7), ("1e-3", 1e-3), ("-.5", -0.5), ("5V", 5.0)] {
        near(s, number(s).unwrap(), v, 1e-12);
    }
    assert_eq!(number("2N3904"), None);
    let n = net(".param c=10p k={2*(c+5p)}\nR1 a 0 1k ; load\nC1 a 0\n+ {k/3}\nV1 a 0 1");
    near("expression", n.get("C1").unwrap(), 1e-11, 1e-12);
    let bad = |s: &str| Netlist::parse(&format!("t\n{s}"), Path::new(".")).and_then(|n| Circuit::build(&n).map(|_| ())).unwrap_err();
    assert!(bad("R1 a 0 1k\nM1 a b 0 0 X").contains("line 3"));
    assert!(bad("R1 a 0 zzz").contains("R1"));
    assert!(bad("Q1 a b 0 NOSUCHPART").contains("NOSUCHPART"));
}

/// A made-up NanoVNA file: 401 points, noise, and a few degrees of cable. S11 is filled in so
/// that reading the wrong column would show.
fn sweep_file(fs: f64, rm: f64, cm: f64, c0: f64) -> String {
    let mut s = String::from("! test\n# HZ S RI R 50\n");
    let mut k = 12345u64;
    let mut noise = || { k = k.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); ((k >> 33) as f64 / 2f64.powi(31) - 0.5) * 0.004 };
    for i in 0..401 {
        let f = 19.95e6 + 120e3 * i as f64 / 400.0;
        let w = 2.0 * PI * f;
        let x = w / ((2.0 * PI * fs).powi(2) * cm) - 1.0 / (w * cm);
        let d = rm * rm + x * x;
        let (g, b) = (rm / d, -x / d + w * c0);
        // 100Y / (1 + 100Y)
        let (nr, ni) = (100.0 * g, 100.0 * b);
        let (p, q) = (1.0 + nr, ni);
        let m = p * p + q * q;
        let (re, im) = ((nr * p + ni * q) / m, (ni * p - nr * q) / m);
        let (cs, sn) = (0.05f64.cos(), -0.05f64.sin());
        let (re, im) = (re * cs - im * sn + noise(), re * sn + im * cs + noise());
        s += &format!("{f:.0} 0.9 0.1 {re:.6} {im:.6} 0 0 0 0\n");
    }
    s
}

#[test]
fn measures_crystals_from_a_sweep() {
    for (fs, rm, cm, c0) in [(19.9932e6, 40.0, 15e-15, 4e-12), (19.9971e6, 12.0, 6e-15, 2.2e-12), (19.989e6, 75.0, 24e-15, 6.5e-12)] {
        let r = fit::fit(&fit::touchstone(&sweep_file(fs, rm, cm, c0)).unwrap()).unwrap();
        near("fs", r.fs, fs, 1e-6);
        near("rm", r.rm, rm, 0.03);
        near("cm", r.cm, cm, 0.02);
        near("c0", r.c0, c0, 0.05);
    }
    assert!(fit::fit(&fit::touchstone(&sweep_file(21e6, 40.0, 15e-15, 4e-12)).unwrap()).is_err());
    assert!(fit::touchstone("# HZ Z RI R 50\n1 2 3").is_err());
}

/// The same crystals from reflection alone (.s1p), calibrated at the crystal.
#[test]
fn measures_crystals_from_reflection() {
    for (fs, rm, cm, c0) in [(19.9932e6, 40.0, 15e-15, 4e-12), (19.9971e6, 12.0, 6e-15, 2.2e-12), (19.989e6, 50.0, 24e-15, 6.5e-12)] {
        let mut s = String::from("# HZ S RI R 50\n");
        for i in 0..401 {
            let f = 19.97e6 + 70e3 * i as f64 / 400.0;
            let w = 2.0 * PI * f;
            let x = w / ((2.0 * PI * fs).powi(2) * cm) - 1.0 / (w * cm);
            let d = rm * rm + x * x;
            // (1 - 50Y) / (1 + 50Y)
            let (g, b) = (50.0 * rm / d, 50.0 * (-x / d + w * c0));
            let m = (1.0 + g).powi(2) + b * b;
            s += &format!("{f:.0} {:.6} {:.6}\n", (1.0 - g * g - b * b) / m, -2.0 * b / m);
        }
        let r = fit::fit(&fit::touchstone(&s).unwrap()).unwrap();
        near("fs", r.fs, fs, 1e-6);
        near("rm", r.rm, rm, 0.02);
        near("cm", r.cm, cm, 0.02);
        near("c0", r.c0, c0, 0.03);
    }
}

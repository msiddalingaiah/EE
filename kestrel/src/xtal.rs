//! Crystals, from the numbers on a datasheet to the four parts of the equivalent circuit.
use crate::Res;
use std::f64::consts::PI;

#[derive(Clone, Debug)]
pub struct Crystal {
    /// Marked frequency: the frequency with the load capacitance CL across the crystal.
    pub f: f64,
    pub cl: f64,
    pub esr: f64,
    pub c0: f64,
    pub cm: f64,
    pub lm: f64,
    pub rm: f64,
    pub fs: f64,
}

impl Crystal {
    /// `cl` = 0 means the marked frequency is the series resonance.
    pub fn new(f: f64, cl: f64, esr: f64, c0: f64, cm: f64) -> Res<Crystal> {
        if !(f >= 1e3) {
            return Err(format!("crystal frequency {f} Hz is too low (write 20Meg for 20 MHz: in SPICE, M is milli)"));
        }
        if !(esr > 0.0 && c0 > 0.0 && cm > 0.0 && cl >= 0.0) {
            return Err("a crystal needs ESR, C0 and Cm above zero".into());
        }
        if cm > c0 / 50.0 {
            return Err(format!("Cm = {cm:.3e} F is too large next to C0 = {c0:.3e} F: Cm is in femtofarads (for example 15f)"));
        }
        // With CL across it, the motional arm resonates with C0 + CL in series with Cm.
        let pull = if cl > 0.0 { (1.0 + cm / (c0 + cl)).sqrt() } else { 1.0 };
        let fs = f / pull;
        let lm = 1.0 / ((2.0 * PI * fs).powi(2) * cm);
        // Some datasheets quote ESR at the load, which is Rm (1 + C0/CL)^2. Taking ESR as Rm itself is
        // the cautious reading: it never makes start-up look easier than it is.
        let rm = esr;
        Ok(Crystal { f, cl, esr, c0, cm, lm, rm, fs })
    }
    pub fn q(&self) -> f64 {
        2.0 * PI * self.fs * self.lm / self.rm
    }
}

//! DC operating point: Newton's method, then gmin stepping, then source stepping.
use crate::circuit::{Circuit, Ev, GMIN};
use crate::Res;

fn newton(c: &Circuit, x: &mut Vec<f64>, gshunt: f64, scale: f64, t: f64, max: usize) -> Result<usize, String> {
    let mut e = Ev::new(c.n);
    let mut lim = c.new_limits();
    let mut worst = 0;
    for it in 0..max {
        let limited = c.eval(x, Some(&mut lim), GMIN, &mut e);
        c.add_sources(t, scale, &mut e.f);
        for i in 0..c.n {
            if c.names[i].starts_with('V') {
                e.g.add(i, i, gshunt);
                e.f[i] += gshunt * x[i];
            }
        }
        let mut d: Vec<f64> = e.f.iter().map(|v| -v).collect();
        e.g.solve(&mut d).map_err(|k| format!("{} isn't fixed at DC: it has no DC path to ground, or a loop of sources and inductors sets it twice", c.names[k]))?;
        let mut done = !limited && it > 0;
        let mut big = 0.0;
        for i in 0..c.n {
            let tol = 1e-6 * x[i].abs().max((x[i] + d[i]).abs()) + c.abstol(i);
            if d[i].abs() > tol { done = false; }
            if d[i].abs() / tol > big { big = d[i].abs() / tol; worst = i; }
            x[i] += d[i];
        }
        if x.iter().any(|v| !v.is_finite()) { return Err(format!("{} ran away", c.names[worst])); }
        if done { return Ok(it + 1); }
    }
    Err(format!("{} kept changing after {max} steps", c.names[worst]))
}

pub fn solve(c: &Circuit) -> Res<Vec<f64>> {
    solve_at(c, 0.0)
}

/// Operating point with the sources as they are at time t.
pub fn solve_at(c: &Circuit, t: f64) -> Res<Vec<f64>> {
    let mut x = vec![0.0; c.n];
    let Err(first) = newton(c, &mut x, 0.0, 1.0, t, 100) else { return Ok(x) };
    // gmin stepping: a shrinking resistor from every node to ground
    let mut x = vec![0.0; c.n];
    let mut g = 1e-2;
    while g > 1e-13 && newton(c, &mut x, g, 1.0, t, 60).is_ok() { g /= 10.0; }
    if g <= 1e-13 && newton(c, &mut x, 0.0, 1.0, t, 100).is_ok() { return Ok(x); }
    // source stepping: bring the supplies up
    let (mut x, mut at, mut step) = (vec![0.0; c.n], 0.0f64, 0.1);
    while at < 1.0 && step > 1e-4 {
        let to = (at + step).min(1.0);
        let mut y = x.clone();
        if newton(c, &mut y, 0.0, to, t, 60).is_ok() { x = y; at = to; step *= 2.0; } else { step /= 4.0; }
    }
    if at >= 1.0 { return Ok(x); }
    Err(format!("no operating point: {first}. Bringing the supplies up gradually got to {:.0}%.", at * 100.0))
}

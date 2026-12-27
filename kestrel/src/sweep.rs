//! Many versions of one circuit, spread over the processor's cores.
use crate::circuit::Circuit;
use crate::netlist::{number, Netlist};
use crate::Res;

pub type Case = Vec<(String, f64)>;

/// "C1=22p,27p,33p", or "C1=22p:33p:1p" for a range. Several make a grid.
pub fn grid(vary: &[String]) -> Res<Vec<Case>> {
    let mut cases: Vec<Case> = vec![vec![]];
    for v in vary {
        let (k, list) = v.split_once('=').ok_or(format!("{v}: write it as C1=22p,27p or C1=22p:33p:1p"))?;
        let num = |s: &str| number(s).ok_or(format!("{v}: \"{s}\" isn't a number"));
        let vals: Vec<f64> = if list.contains(':') {
            let p: Vec<f64> = list.split(':').map(num).collect::<Res<_>>()?;
            let [a, b, s] = p[..] else { return Err(format!("{v}: a range is from:to:step")) };
            if !(s > 0.0 && b >= a) { return Err(format!("{v}: the step must be above zero, and the end after the start")); }
            (0..=((b - a) / s + 1e-9) as usize).map(|i| a + i as f64 * s).collect()
        } else { list.split(',').map(num).collect::<Res<_>>()? };
        cases = cases.iter().flat_map(|c| vals.iter().map(move |x| { let mut c = c.clone(); c.push((k.to_uppercase(), *x)); c })).collect();
    }
    Ok(cases)
}

/// Random versions within tolerances like "C1=5%", evenly spread; the same seed gives the same parts.
pub fn random(net: &Netlist, tol: &[String], runs: usize, seed: u64) -> Res<Vec<Case>> {
    let mut t = vec![];
    for v in tol {
        let (k, p) = v.split_once('=').ok_or(format!("{v}: write it as C1=5%"))?;
        let p: f64 = p.trim_end_matches('%').parse().map_err(|_| format!("{v}: write it as C1=5%"))?;
        t.push((k.to_uppercase(), net.get(k)?, p / 100.0));
    }
    let mut s = seed;
    let mut rnd = || { // splitmix64
        s = s.wrapping_add(0x9e3779b97f4a7c15);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58476d1ce4e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d049bb133111eb);
        (z ^ (z >> 31)) as f64 / u64::MAX as f64 * 2.0 - 1.0
    };
    Ok((0..runs).map(|_| t.iter().map(|(k, v, p)| (k.clone(), v * (1.0 + p * rnd()))).collect()).collect())
}

/// Runs `f` on every case, in parallel; the results keep the order of the cases.
pub fn run<T: Send>(net: &Netlist, cases: &[Case], f: impl Fn(&Circuit) -> Res<T> + Sync) -> Vec<Res<T>> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map(|x| x.get()).unwrap_or(1).min(cases.len().max(1));
    let mut all: Vec<(usize, Res<T>)> = std::thread::scope(|s| {
        let hs: Vec<_> = (0..threads).map(|_| s.spawn(|| {
            let mut out = vec![];
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(case) = cases.get(i) else { break out };
                let one = || { let mut n = net.clone(); for (k, v) in case { n.set(k, &format!("{v:e}"))?; } f(&Circuit::build(&n)?) };
                out.push((i, one()));
            }
        })).collect();
        hs.into_iter().flat_map(|h| h.join().unwrap()).collect()
    });
    all.sort_by_key(|x| x.0);
    all.into_iter().map(|x| x.1).collect()
}

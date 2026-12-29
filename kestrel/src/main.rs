use kestrel::circuit::Circuit;
use kestrel::linalg::C64;
use kestrel::netlist::{number, Netlist};
use kestrel::{ac, fit, op, osc, sweep, tran, xtal, Res};
use std::fmt::Write as _;
use std::path::Path;

const HELP: &str = "kestrel: circuit solver

  kestrel op    circuit.cir                     bias voltages and currents
  kestrel ac    circuit.cir [--sweep dec,50,1k,1Meg]     response (or the file's .ac line)
  kestrel tran  circuit.cir [--stop 10u]        response in time (or the file's .tran line)
  kestrel osc   circuit.cir --at Y1             oscillator: start margin, frequency, amplitude, drive
  kestrel sweep circuit.cir --at Y1 --vary C1=22p,27p,33p     the same for every combination
  kestrel sweep circuit.cir --at Y1 --tol C1=5% --runs 500    the same for random parts
  kestrel xtal  20Meg CL=18p ESR=40 C0=4p Cm=15f     crystal datasheet values as L, C, R parts
  kestrel xtal  --fit y1.s2p,y2.s2p --mark 20Meg     measure crystals from NanoVNA sweeps, .s1p or .s2p (or a folder)

Options
  --set C1=33p     change a value first; also Q1.BF, Y1.ESR or a .param (repeat as needed)
  --probe out,e    nodes or currents to report, such as out or I(V1)
  --csv file       write the waveforms (tran, ac), one period (osc) or every case (sweep)
  --json           results as JSON
  --max_step 1n, --start 1m, --reltol 1e-4        for tran
  --harmonics 15, --band 1Meg,100Meg              for osc and sweep
  --seed 1                                        for sweep --tol

Models that a netlist names but doesn't define come from KESTREL_LIB, then LTspice's folders.
";

struct Args { pos: Vec<String>, opt: Vec<(String, String)> }
impl Args {
    fn parse() -> Res<Args> {
        let (mut a, mut it) = (Args { pos: vec![], opt: vec![] }, std::env::args().skip(1));
        while let Some(x) = it.next() {
            let Some(k) = x.strip_prefix("--") else { a.pos.push(x); continue };
            let k = k.replace('-', "_");
            if !["set", "probe", "csv", "json", "max_step", "start", "reltol", "harmonics", "band", "seed", "at", "vary", "tol", "runs", "stop", "sweep", "help", "fit", "mark"].contains(&k.as_str()) {
                return Err(format!("unknown option --{k}; run kestrel --help"));
            }
            let v = if k == "json" || k == "help" { "1".into() } else { it.next().ok_or(format!("--{k} needs a value"))? };
            a.opt.push((k, v));
        }
        Ok(a)
    }
    fn all(&self, k: &str) -> Vec<String> { self.opt.iter().filter(|o| o.0 == k).map(|o| o.1.clone()).collect() }
    fn get(&self, k: &str) -> Option<&str> { self.opt.iter().rev().find(|o| o.0 == k).map(|o| o.1.as_str()) }
    fn num(&self, k: &str) -> Res<Option<f64>> { self.get(k).map(|v| number(v).ok_or(format!("--{k}: \"{v}\" isn't a number"))).transpose() }
}

/// Engineering notation: 4.7k, 27p.
fn eng(v: f64) -> String {
    if v == 0.0 || !v.is_finite() { return format!("{v}"); }
    let e = ((v.abs().log10() + 1e-9) / 3.0).floor().clamp(-6.0, 4.0) as i32;
    let s = ["a", "f", "p", "n", "µ", "m", "", "k", "M", "G", "T"][(e + 6) as usize];
    let m = v / 1000f64.powi(e);
    format!("{:.*} {s}", if m.abs() >= 100.0 { 1 } else if m.abs() >= 10.0 { 2 } else { 3 }, m)
}
fn js(s: &str) -> String {
    let mut o = String::from("\"");
    for ch in s.chars() {
        match ch { '"' => o.push_str("\\\""), '\\' => o.push_str("\\\\"), c if (c as u32) < 32 => { let _ = write!(o, "\\u{:04x}", c as u32); } c => o.push(c) }
    }
    o + "\""
}
fn jn(v: f64) -> String { if v.is_finite() { format!("{v:e}") } else { "null".into() } }
fn obj(kv: &[(&str, String)]) -> String { format!("{{{}}}", kv.iter().map(|(k, v)| format!("{}:{v}", js(k))).collect::<Vec<_>>().join(",")) }
fn unit(c: &Circuit, i: usize) -> &'static str { if c.names[i].starts_with('V') { "V" } else { "A" } }

fn csv(path: &str, head: &[String], rows: impl Iterator<Item = Vec<f64>>) -> Res<()> {
    let mut s = head.iter().map(|h| h.to_string()).collect::<Vec<_>>().join(",") + "\n";
    for r in rows { s += &r.iter().map(|v| format!("{v:.9e}")).collect::<Vec<_>>().join(","); s.push('\n'); }
    std::fs::write(path, s).map_err(|e| format!("can't write {path}: {e}"))
}

fn probes(c: &Circuit, a: &Args) -> Res<Vec<usize>> {
    match a.get("probe") {
        Some(p) => p.split(',').map(|x| c.index(x)).collect(),
        None => Ok((0..c.n).filter(|&i| !c.names[i].contains('#')).collect()),
    }
}
fn start_x(c: &Circuit, net: &Netlist) -> Res<Option<Vec<f64>>> {
    let mut x: Option<Vec<f64>> = None;
    for d in net.directives.iter().filter(|d| d[0].eq_ignore_ascii_case(".ic")) {
        for w in &d[1..] {
            let (k, v) = w.split_once('=').ok_or(format!(".ic: write {w} as V(node)=1 or I(L1)=1m"))?;
            let i = c.index(k)?;
            if x.is_none() { x = Some(op::solve(c)?); }
            x.as_mut().unwrap()[i] = net.eval(v)?;
        }
    }
    Ok(x)
}
fn osc_opts(a: &Args) -> Res<osc::Opts> {
    let mut o = osc::Opts::default();
    if let Some(h) = a.num("harmonics")? { if !(1.0..=100.0).contains(&h) { return Err("--harmonics: 1 to 100".into()); } o.harmonics = h as usize; }
    if let Some(b) = a.get("band") {
        let v: Vec<f64> = b.split(',').filter_map(number).collect();
        if v.len() != 2 || !(v[0] > 0.0 && v[1] > v[0]) { return Err("--band: from,to in Hz".into()); }
        o.band = (v[0], v[1]);
    }
    Ok(o)
}

fn main() {
    if let Err(e) = go() { eprintln!("kestrel: {e}"); std::process::exit(1); }
}

fn go() -> Res<()> {
    let a = Args::parse()?;
    if a.pos.is_empty() || a.get("help").is_some() { print!("{HELP}"); return Ok(()); }
    let cmd = a.pos[0].as_str();
    let json = a.get("json").is_some();
    if cmd == "xtal" && a.get("fit").is_some() { return measure(&a, json); }
    if cmd == "xtal" { return crystal(&a, json); }
    if !["op", "ac", "tran", "osc", "sweep"].contains(&cmd) { return Err(format!("unknown command {cmd}; run kestrel --help")); }
    let [_, file] = &a.pos[..] else { return Err(format!("kestrel {cmd} takes one netlist")) };
    let mut net = Netlist::load(Path::new(file))?;
    for s in a.all("set") { let (k, v) = s.split_once('=').ok_or(format!("--set {s}: write it as C1=33p"))?; net.set(k, v)?; }
    let c = Circuit::build(&net)?;
    for w in &c.warnings { eprintln!("warning: {w}"); }
    match cmd {
        "op" => {
            let x = op::solve(&c)?;
            let p = probes(&c, &a)?;
            if json { println!("{}", obj(&p.iter().map(|&i| (c.names[i].as_str(), jn(x[i]))).collect::<Vec<_>>())); }
            else { for i in p { println!("{:<14}{:>12}{}", c.names[i], eng(x[i]), unit(&c, i)); } }
        }
        "ac" => {
            let words: Vec<String> = match a.get("sweep") {
                Some(s) => s.split(',').map(|x| x.to_string()).collect(),
                None => net.directives.iter().find(|d| d[0].eq_ignore_ascii_case(".ac")).map(|d| d[1..].to_vec()).ok_or("no .ac line in the netlist, and no --sweep")?,
            };
            if words.len() != 4 { return Err("an AC sweep is type,points,start,stop: dec,50,1k,1Meg".into()); }
            let fr = ac::frequencies(&words[0], net.eval(&words[1])? as usize, net.eval(&words[2])?, net.eval(&words[3])?)?;
            let r = ac::run(&c, &op::solve(&c)?, &fr)?;
            let p = probes(&c, &a)?;
            let deg = |z: C64| z.arg().to_degrees();
            if let Some(f) = a.get("csv") {
                let mut h = vec!["freq".to_string()];
                for &i in &p { h.push(format!("mag {}", c.names[i])); h.push(format!("deg {}", c.names[i])); }
                csv(f, &h, fr.iter().zip(&r).map(|(f, x)| std::iter::once(*f).chain(p.iter().flat_map(|&i| [x[i].abs(), deg(x[i])])).collect()))?;
            }
            let peak = |i: usize| (0..fr.len()).max_by(|&m, &n| r[m][i].abs().total_cmp(&r[n][i].abs())).unwrap();
            if json {
                println!("{}", obj(&p.iter().map(|&i| { let k = peak(i); (c.names[i].as_str(), obj(&[("peak", jn(r[k][i].abs())), ("at_hz", jn(fr[k]))])) }).collect::<Vec<_>>()));
            } else { for i in p { let k = peak(i); println!("{:<14}peak {}{} at {}Hz", c.names[i], eng(r[k][i].abs()), unit(&c, i), eng(fr[k])); } }
        }
        "tran" => {
            let d = net.directives.iter().find(|d| d[0].eq_ignore_ascii_case(".tran")).map(|d| d[1..].iter().map(|x| net.eval(x)).collect::<Res<Vec<f64>>>()).transpose()?.unwrap_or_default();
            // ".tran stop" or ".tran step stop [start [max step]]"
            let (stop, start, ms) = match d.len() { 0 => (0.0, 0.0, 0.0), 1 => (d[0], 0.0, 0.0), _ => (d[1], *d.get(2).unwrap_or(&0.0), *d.get(3).unwrap_or(&0.0)) };
            let stop = a.num("stop")?.unwrap_or(stop);
            if !(stop > 0.0) { return Err("no .tran line in the netlist, and no --stop".into()); }
            let mut o = tran::Opts::new(stop);
            o.start = a.num("start")?.unwrap_or(start);
            if ms > 0.0 { o.max_step = ms; }
            if let Some(m) = a.num("max_step")? { o.max_step = m; }
            if let Some(m) = a.num("reltol")? { o.reltol = m; }
            o.x0 = start_x(&c, &net)?;
            let t = tran::run(&c, &o)?;
            let p = probes(&c, &a)?;
            if let Some(f) = a.get("csv") {
                csv(f, &std::iter::once("time".to_string()).chain(p.iter().map(|&i| c.names[i].clone())).collect::<Vec<_>>(),
                    t.t.iter().zip(&t.x).map(|(t, x)| std::iter::once(*t).chain(p.iter().map(|&i| x[i])).collect()))?;
            }
            let mm = |i: usize| t.x.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(l, h), x| (l.min(x[i]), h.max(x[i])));
            if json {
                println!("{}", obj(&p.iter().map(|&i| { let (l, h) = mm(i); (c.names[i].as_str(), obj(&[("min", jn(l)), ("max", jn(h)), ("end", jn(t.x.last().unwrap()[i]))])) }).collect::<Vec<_>>()));
            } else {
                println!("{} steps, {} retried", t.steps, t.rejected);
                for i in p { let (l, h) = mm(i); println!("{:<14}min {:>12}{u}   max {:>12}{u}", c.names[i], eng(l), eng(h), u = unit(&c, i)); }
            }
        }
        "osc" => {
            let at = a.get("at").ok_or("--at: name the crystal or coil that sets the frequency")?;
            let r = osc::run(&c, at, &osc_opts(&a)?)?;
            let p: Vec<usize> = probes(&c, &a)?.into_iter().filter(|&i| a.get("probe").is_some() || c.names[i].starts_with('V')).collect();
            if let (Some(f), Some(s)) = (a.get("csv"), &r.steady) {
                let w: Vec<Vec<f64>> = p.iter().map(|&i| s.wave(i, 256)).collect();
                csv(f, &std::iter::once("time".to_string()).chain(p.iter().map(|&i| c.names[i].clone())).collect::<Vec<_>>(),
                    (0..256).map(|k| std::iter::once(k as f64 / 256.0 / s.f).chain(w.iter().map(|w| w[k])).collect()))?;
            }
            if json { println!("{}", osc_json(&c, &r, &p)); } else { osc_text(&c, &r, &p); }
        }
        _ => {
            let at = a.get("at").ok_or("--at: name the crystal or coil that sets the frequency")?;
            let (vary, tol) = (a.all("vary"), a.all("tol"));
            let cases = match (vary.is_empty(), tol.is_empty()) {
                (false, true) => sweep::grid(&vary)?,
                (true, false) => sweep::random(&net, &tol, a.num("runs")?.unwrap_or(200.0) as usize, a.num("seed")?.unwrap_or(1.0) as u64)?,
                _ => return Err("give --vary C1=22p,27p or --tol C1=5% (one kind at a time)".into()),
            };
            let (o, p) = (osc_opts(&a)?, if a.get("probe").is_some() { probes(&c, &a)? } else { vec![] });
            let rs = sweep::run(&net, &cases, |c| {
                let r = osc::run(c, at, &o)?;
                let s = r.steady.as_ref();
                let mut v = vec![r.negative_r(), r.margin(), s.map_or(f64::NAN, |s| s.f), r.start_time().unwrap_or(f64::NAN), r.drive().unwrap_or(f64::NAN)];
                v.extend(p.iter().map(|&i| s.map_or(f64::NAN, |s| { let (l, h) = s.swing(i); h - l })));
                Ok(v)
            });
            let keys: Vec<String> = cases.first().map(|c| c.iter().map(|k| k.0.clone()).collect()).unwrap_or_default();
            let mut cols: Vec<String> = ["negative_r", "margin", "frequency", "start_time", "drive_level"].iter().map(|s| s.to_string()).collect();
            cols.extend(p.iter().map(|&i| format!("pp {}", c.names[i])));
            let bad: Vec<(usize, &String)> = rs.iter().enumerate().filter_map(|(i, r)| r.as_ref().err().map(|e| (i, e))).collect();
            if let Some(f) = a.get("csv") {
                csv(f, &keys.iter().chain(&cols).cloned().collect::<Vec<_>>(), cases.iter().zip(&rs).map(|(c, r)| c.iter().map(|k| k.1)
                    .chain(match r { Ok(v) => v.clone(), Err(_) => vec![f64::NAN; cols.len()] }).collect()))?;
            }
            let good: Vec<&Vec<f64>> = rs.iter().filter_map(|r| r.as_ref().ok()).collect();
            let starts = good.iter().filter(|v| v[1] > 1.0).count();
            if json {
                let rows = cases.iter().zip(&rs).map(|(k, r)| {
                    let mut kv: Vec<(&str, String)> = k.iter().map(|(a, b)| (a.as_str(), jn(*b))).collect();
                    match r { Ok(v) => for (n, x) in cols.iter().zip(v) { kv.push((n, jn(*x))); }, Err(e) => kv.push(("error", js(e))) }
                    obj(&kv)
                }).collect::<Vec<_>>().join(",\n");
                println!("[{rows}]");
            } else if tol.is_empty() {
                println!("{}{:>12}{:>9}{:>16}{:>12}{:>12}{}", keys.iter().map(|k| format!("{k:>12}")).collect::<String>(), "neg. R", "margin", "frequency", "starts in", "drive", p.iter().map(|&i| format!("{:>12}", c.names[i])).collect::<String>());
                for (k, r) in cases.iter().zip(&rs) {
                    print!("{}", k.iter().map(|x| format!("{:>12}", eng(x.1))).collect::<String>());
                    match r {
                        Ok(v) if v[1] <= 1.0 => println!("{:>11}Ω{:>8.2}x  doesn't start", eng(v[0]), v[1]),
                        Ok(v) => println!("{:>11}Ω{:>8.1}x{:>12.6} MHz{:>11}s{:>11}W{}", eng(v[0]), v[1], v[2] / 1e6, eng(v[3]), eng(v[4]), v[5..].iter().map(|x| format!("{:>10}pp", eng(*x) + "V")).collect::<String>()),
                        Err(e) => println!("  failed: {e}"),
                    }
                }
            } else {
                println!("{} runs: {} start, {} don't, {} couldn't be solved", rs.len(), starts, good.len() - starts, bad.len());
                println!("{:<14}{:>15}{:>15}{:>15}", "", "lowest", "middle", "highest");
                for (j, n) in cols.iter().enumerate() {
                    let mut v: Vec<f64> = good.iter().map(|r| r[j]).filter(|x| x.is_finite()).collect();
                    if v.is_empty() { continue; }
                    v.sort_by(f64::total_cmp);
                    let s = |x: f64| if n == "frequency" { format!("{:.6} MHz", x / 1e6) } else { eng(x) };
                    println!("{:<14}{:>15}{:>15}{:>15}", n, s(v[0]), s(v[v.len() / 2]), s(v[v.len() - 1]));
                }
            }
            for (i, e) in bad.iter().take(3) { eprintln!("case {}: {e}", i + 1); }
        }
    }
    Ok(())
}

fn ppm(r: &osc::Osc) -> Option<f64> { Some((r.steady.as_ref()?.f / r.res.xtal.as_ref()?.f - 1.0) * 1e6) }

fn osc_text(c: &Circuit, r: &osc::Osc, p: &[usize]) {
    println!("Start-up at {}", r.at);
    println!("  negative resistance  -{}Ω against {}Ω of loss", eng(r.negative_r()), eng(r.res.r));
    println!("  margin               {:.2}x{}", r.margin(), if r.spare <= 0.0 { ": doesn't start" } else { "" });
    let Some(s) = &r.steady else { return };
    println!("  time from noise      {}s at most", eng(r.start_time().unwrap()));
    println!("Settled");
    println!("  frequency            {:.6} MHz{}", s.f / 1e6, ppm(r).map(|p| format!(" ({p:+.1} ppm from marked)")).unwrap_or_default());
    println!("  resonator current    {}A rms", eng(s.current / 2f64.sqrt()));
    println!("  power in resonator   {}W", eng(r.drive().unwrap()));
    for &i in p { let (l, h) = s.swing(i); println!("  {:<20} {}{u} p-p ({} to {}{u}), average {}{u}", c.names[i], eng(h - l), eng(l), eng(h), eng(s.coef[i][0]), u = unit(c, i)); }
    if s.tail > 1e-3 { println!("  note: harmonic {} is still {:.1e} of the fundamental; try more --harmonics", s.harmonics, s.tail); }
}
fn osc_json(c: &Circuit, r: &osc::Osc, p: &[usize]) -> String {
    let mut kv = vec![("at", js(&r.at)), ("starts", (r.spare > 0.0).to_string()), ("negative_r", jn(r.negative_r())), ("loss_r", jn(r.res.r)), ("margin", jn(r.margin())),
        ("start_frequency", jn(r.f_start)), ("growth_rate", jn(r.growth))];
    if let Some(s) = &r.steady {
        kv.push(("start_time", jn(r.start_time().unwrap())));
        kv.push(("frequency", jn(s.f)));
        if let Some(x) = ppm(r) { kv.push(("ppm", jn(x))); }
        kv.push(("resonator_current_rms", jn(s.current / 2f64.sqrt())));
        kv.push(("drive_level", jn(r.drive().unwrap())));
        kv.push(("last_harmonic", jn(s.tail)));
        kv.push(("nodes", obj(&p.iter().map(|&i| { let (l, h) = s.swing(i); (c.names[i].as_str(), obj(&[("min", jn(l)), ("max", jn(h)), ("pp", jn(h - l)), ("average", jn(s.coef[i][0])), ("fundamental", jn(s.coef[i][1].hypot(s.coef[i][2])))])) }).collect::<Vec<_>>())));
    }
    obj(&kv)
}

fn crystal(a: &Args, json: bool) -> Res<()> {
    let u = "write it as: kestrel xtal 20Meg CL=18p ESR=40 C0=4p Cm=15f";
    let f = a.pos.get(1).and_then(|s| number(s)).ok_or(u)?;
    let mut v = [0.0; 4];
    for w in &a.pos[2..] {
        let (k, x) = w.split_once('=').ok_or(u)?;
        let i = ["CL", "ESR", "C0", "CM"].iter().position(|n| k.eq_ignore_ascii_case(n)).ok_or(format!("{k}: a crystal has CL, ESR, C0 and Cm"))?;
        v[i] = number(x).ok_or(format!("{w} isn't a number"))?;
    }
    let x = xtal::Crystal::new(f, v[0], v[1], v[2], v[3])?;
    if json { println!("{}", obj(&[("lm", jn(x.lm)), ("cm", jn(x.cm)), ("rm", jn(x.rm)), ("c0", jn(x.c0)), ("fs", jn(x.fs)), ("q", jn(x.q()))])); return Ok(()); }
    println!("* {:.6} MHz crystal between a and b: series resonance {:.6} MHz, Q = {:.0}", f / 1e6, x.fs / 1e6, x.q());
    println!("Lm a m1 {:.12e} Rser={}\nCm m1 b {:e}\nC0 a b {:e}", x.lm, x.rm, x.cm, x.c0);
    println!("* Keep every digit of Lm: rounding it to 3 figures moves the frequency by up to thousands of ppm.");
    println!("* In transient runs, the largest time step also shifts the frequency: about {:.0} ppm at 50 points per cycle, {:.0} at 200.",
        (2.0 * std::f64::consts::PI / 50.0f64).powi(2) / 12.0 * 1e6, (2.0 * std::f64::consts::PI / 200.0f64).powi(2) / 12.0 * 1e6);
    Ok(())
}

/// Fits saved sweeps, one line for each crystal, and the netlist lines to paste.
fn measure(a: &Args, json: bool) -> Res<()> {
    let mark = a.num("mark")?;
    let mut files: Vec<std::path::PathBuf> = vec![];
    let named = a.all("fit").iter().flat_map(|s| s.split(',').map(|x| x.to_string()).collect::<Vec<_>>()).chain(a.pos[1..].iter().cloned()).collect::<Vec<_>>();
    for f in named {
        let p = Path::new(&f);
        if p.is_dir() {
            let mut v: Vec<_> = std::fs::read_dir(p).map_err(|e| format!("{f}: {e}"))?.filter_map(|e| Some(e.ok()?.path()))
                .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("s2p") || x.eq_ignore_ascii_case("s1p"))).collect();
            v.sort();
            if v.is_empty() { return Err(format!("{f}: no .s1p or .s2p files")); }
            files.extend(v);
        } else { files.push(p.into()); }
    }
    let mut out = vec![];
    for p in &files {
        let name = p.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let r = std::fs::read_to_string(p).map_err(|e| e.to_string()).and_then(|t| fit::touchstone(&t)).and_then(|s| fit::fit(&s));
        out.push((name, r));
    }
    // in terms of the marked frequency when a sensible load explains it, else the series resonance
    let line = |i: usize, r: &fit::Fit| {
        let tail = format!("ESR={:.2} C0={:.3}p Cm={:.4}f", r.rm, r.c0 * 1e12, r.cm * 1e15);
        match mark.and_then(|m| r.load_for(m).filter(|c| (4e-12..60e-12).contains(c)).map(|c| (m, c))) {
            Some((m, c)) => format!("Y{} a b {} CL={:.4}p {tail}", i + 1, m, c * 1e12),
            None => format!("Y{} a b {:.1} {tail}", i + 1, r.fs),
        }
    };
    if json {
        let rows = out.iter().enumerate().map(|(i, (n, r))| match r {
            Ok(r) => obj(&[("name", js(n)), ("fs", jn(r.fs)), ("rm", jn(r.rm)), ("lm", jn(r.lm)), ("cm", jn(r.cm)), ("c0", jn(r.c0)), ("q", jn(r.q())),
                ("cl_for_mark", mark.and_then(|m| r.load_for(m)).map_or("null".into(), jn)), ("rms", jn(r.rms)), ("line", js(&line(i, r))),
                ("warnings", format!("[{}]", r.warnings.iter().map(|w| js(w)).collect::<Vec<_>>().join(",")))]),
            Err(e) => obj(&[("name", js(n)), ("error", js(e))]),
        }).collect::<Vec<_>>().join(",\n");
        println!("[{rows}]");
    } else {
        println!("{:<16}{:>16}{:>10}{:>10}{:>10}{:>10}{:>10}", "", "series res.", "ESR", "Cm", "C0", "Q", "CL*");
        for (n, r) in &out {
            match r {
                Ok(r) => println!("{:<16}{:>12.6} MHz{:>8.1} Ω{:>7.2} fF{:>7.2} pF{:>10.0}{:>10}", n, r.fs / 1e6, r.rm, r.cm * 1e15, r.c0 * 1e12, r.q(),
                    mark.and_then(|m| r.load_for(m)).map_or("-".into(), |c| format!("{:.1} pF", c * 1e12))),
                Err(e) => println!("{n:<16}failed: {e}"),
            }
        }
        for (n, r) in &out { if let Ok(r) = r { for w in &r.warnings { println!("  {n}: {w}"); } } }
        if mark.is_some() { println!("* load that would bring it to the marked frequency; the crystal's own tolerance moves this by a few pF"); }
        println!();
        for (i, (_, r)) in out.iter().enumerate() { if let Ok(r) = r { println!("{}", line(i, r)); } }
    }
    if out.iter().all(|o| o.1.is_err()) { return Err("no crystal could be measured".into()); }
    Ok(())
}

//! Reads SPICE netlists: elements, .model, .param, .include/.lib, and the analysis lines. What
//! isn't understood is an error with its line number, never skipped silently.
use crate::Res;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Elem {
    pub name: String,
    pub line: usize,
    pub nodes: Vec<String>,
    /// Value as written: a number, {expression}, model name or source function.
    pub value: String,
    pub params: BTreeMap<String, String>,
}
#[derive(Clone, Debug)]
pub struct Model {
    pub kind: String,
    pub params: BTreeMap<String, f64>,
    pub file: String,
}
#[derive(Clone, Debug, Default)]
pub struct Netlist {
    pub title: String,
    pub elems: Vec<Elem>,
    pub models: BTreeMap<String, Model>,
    pub params: BTreeMap<String, String>,
    /// .tran, .ac, .ic and .op lines, in words.
    pub directives: Vec<Vec<String>>,
    pub dir: PathBuf,
    pub warnings: Vec<String>,
}

/// A SPICE number: 4.7k, 27p, 3.7µ, 20Meg, 1mil; letters after the suffix are units.
pub fn number(s: &str) -> Option<f64> {
    let s = s.trim();
    let b = s.as_bytes();
    let mut i = 0;
    let digits = |i: &mut usize| {
        let a = *i;
        while *i < b.len() && b[*i].is_ascii_digit() {
            *i += 1;
        }
        *i > a
    };
    if i < b.len() && (b[i] == b'+' || b[i] == b'-') {
        i += 1;
    }
    let mut any = digits(&mut i);
    if i < b.len() && b[i] == b'.' {
        i += 1;
        any |= digits(&mut i);
    }
    if !any {
        return None;
    }
    if i < b.len() && (b[i] | 32) == b'e' {
        let mut j = i + 1;
        if j < b.len() && (b[j] == b'+' || b[j] == b'-') {
            j += 1;
        }
        if digits(&mut j) {
            i = j;
        }
    }
    let v: f64 = s[..i].parse().ok()?;
    let suf = s[i..].to_lowercase();
    if !suf.chars().all(|ch| ch.is_alphabetic() || ch == 'µ') {
        return None;
    }
    let m = match suf.chars().next() {
        _ if suf.starts_with("meg") => 1e6,
        _ if suf.starts_with("mil") => 25.4e-6,
        Some('t') => 1e12, Some('g') => 1e9, Some('k') => 1e3, Some('m') => 1e-3,
        Some('u') | Some('µ') | Some('μ') => 1e-6,
        Some('n') => 1e-9, Some('p') => 1e-12, Some('f') => 1e-15,
        _ => 1.0,
    };
    Some(v * m)
}

/// Splits a line into words; {..}, (..) and "..." stay whole, and "a = b" becomes "a=b".
fn words(s: &str) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    let (mut cur, mut depth, mut quote) = (String::new(), 0i32, false);
    for ch in s.chars() {
        match ch {
            '"' => { quote = !quote; cur.push(ch); }
            '{' | '(' if !quote => { depth += 1; cur.push(ch); }
            '}' | ')' if !quote => { depth -= 1; cur.push(ch); }
            _ if (ch.is_whitespace() || ch == ',') && depth <= 0 && !quote => {
                if !cur.is_empty() { out.push(std::mem::take(&mut cur)); }
            }
            _ => cur.push(ch),
        }
    }
    if !cur.is_empty() { out.push(cur); }
    let mut r: Vec<String> = vec![];
    for w in out {
        let join = r.last().is_some_and(|l| l.ends_with('=')) || (w.starts_with('=') && !r.is_empty())
            // "PULSE (0 5 ...)"
            || (w.starts_with('(') && r.last().is_some_and(|l| matches!(l.to_uppercase().as_str(), "PULSE" | "SINE" | "SIN" | "NPN" | "PNP" | "D")));
        if join { r.last_mut().unwrap().push_str(&w) } else { r.push(w) }
    }
    r
}

/// Reads a text file as UTF-8, UTF-16 or Latin-1 (LTspice writes all three).
fn read_text(p: &Path) -> Res<String> {
    let b = std::fs::read(p).map_err(|e| format!("can't read {}: {e}", p.display()))?;
    if b.starts_with(&[0xff, 0xfe]) || (b.len() > 1 && b[1] == 0) {
        let w: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
        return Ok(String::from_utf16_lossy(&w).trim_start_matches('\u{feff}').to_string());
    }
    Ok(match String::from_utf8(b) {
        Ok(s) => s.trim_start_matches('\u{feff}').to_string(),
        Err(e) => e.into_bytes().iter().map(|&x| x as char).collect(),
    })
}

/// Folders searched for models: KESTREL_LIB, then LTspice's own on this computer.
pub fn library_dirs() -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::var_os("KESTREL_LIB").map(|s| std::env::split_paths(&s).collect()).unwrap_or_default();
    if let Some(h) = std::env::var_os("USERPROFILE") {
        v.push(Path::new(&h).join("Documents").join("LTspice"));
    }
    if let Some(l) = std::env::var_os("LOCALAPPDATA") {
        v.push(Path::new(&l).join("LTspice").join("lib").join("cmp"));
        v.push(Path::new(&l).join("LTspice").join("lib").join("sub"));
    }
    v
}

fn logical_lines(text: &str) -> Vec<(usize, String)> {
    let mut v: Vec<(usize, String)> = vec![];
    for (i, l) in text.lines().enumerate() {
        let l = l.split(';').next().unwrap().trim();
        if l.is_empty() || l.starts_with('*') { continue; }
        if let Some(r) = l.strip_prefix('+') {
            if let Some(last) = v.last_mut() {
                last.1.push(' ');
                last.1.push_str(r);
                continue;
            }
        }
        v.push((i + 1, l.to_string()));
    }
    v
}

fn parse_model(line: &str, file: &str) -> Res<(String, Model)> {
    // ".model NAME KIND(params)" with the bracket optional
    let flat: String = line.chars().map(|ch| if ch == '(' || ch == ')' { ' ' } else { ch }).collect();
    let w = words(&flat);
    if w.len() < 3 {
        return Err("a .model line needs a name and a type".into());
    }
    let mut params = BTreeMap::new();
    for p in &w[3..] {
        let Some((k, v)) = p.split_once('=') else { continue };
        if let Some(x) = number(v) {
            params.insert(k.trim().to_uppercase(), x);
        }
    }
    Ok((w[1].to_uppercase(), Model { kind: w[2].to_uppercase(), params, file: file.into() }))
}

impl Netlist {
    pub fn load(path: &Path) -> Res<Netlist> {
        let mut n = Netlist::parse(&read_text(path)?, path.parent().unwrap_or(Path::new(".")))?;
        if n.title.is_empty() {
            n.title = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        }
        Ok(n)
    }

    /// As in every SPICE, the first line is the title.
    pub fn parse(text: &str, dir: &Path) -> Res<Netlist> {
        let mut n = Netlist { dir: dir.into(), ..Default::default() };
        n.title = text.lines().next().unwrap_or("").trim_start_matches('*').trim().to_string();
        let body = text.split_once('\n').map(|(_, b)| format!("\n{b}")).unwrap_or_default();
        n.read(&body, "netlist", false)?;
        n.find_models()?;
        Ok(n)
    }

    fn read(&mut self, text: &str, file: &str, library: bool) -> Res<()> {
        let mut in_sub = false;
        for (line, l) in logical_lines(text) {
            let at = |e: String| format!("{file} line {line}: {e}\n    {l}");
            let low = l.to_lowercase();
            if low.starts_with(".subckt") {
                if !library { return Err(at("subcircuits aren't supported yet".into())); }
                in_sub = true;
            }
            if low.starts_with(".ends") { in_sub = false; continue; }
            if in_sub { continue; }
            if low.starts_with(".model") {
                let (k, m) = parse_model(&l, file).map_err(at)?;
                // the first definition wins, as the nearest one is read first
                self.models.entry(k).or_insert(m);
                continue;
            }
            if library { continue; }
            let w = words(&l);
            if l.starts_with('.') {
                match w[0].to_lowercase().as_str() {
                    ".end" => break,
                    ".backanno" => {}
                    ".param" => for p in &w[1..] {
                        let (k, v) = p.split_once('=').ok_or_else(|| at("expected name=value".into()))?;
                        self.params.insert(k.to_uppercase(), v.into());
                    },
                    ".lib" | ".include" | ".inc" => {
                        let name = w[1..].join(" ").trim_matches('"').to_string();
                        // LTspice's exported netlists give full Windows paths
                        let base = name.rsplit(['\\', '/']).next().unwrap().to_string();
                        let mut c = vec![self.dir.join(&name)];
                        c.extend(library_dirs().iter().map(|d| d.join(&base)));
                        let p = c.iter().find(|p| p.is_file()).ok_or_else(|| at(format!("can't find {base}")))?;
                        let t = read_text(p)?;
                        self.read(&t, &p.display().to_string(), true)?;
                    }
                    ".tran" | ".ac" | ".ic" | ".op" => self.directives.push(w),
                    d => return Err(at(format!("{d} isn't supported yet"))),
                }
                continue;
            }
            let kind = l.chars().next().unwrap().to_ascii_uppercase();
            let nn = match kind {
                'R' | 'C' | 'L' | 'V' | 'I' | 'D' | 'Y' => 2,
                'Q' => 3,
                'E' | 'G' => 4,
                _ => return Err(at(format!("elements starting with {kind} aren't supported yet"))),
            };
            if w.len() < nn + 1 { return Err(at("too few nodes".into())); }
            let mut nodes: Vec<String> = w[1..=nn].iter().map(|s| s.to_lowercase()).collect();
            let mut rest: Vec<String> = w[nn + 1..].to_vec();
            if kind == 'Q' {
                // "Q1 c b e [substrate] model"; LTspice writes the substrate as 0
                let extra = rest.iter().take_while(|x| !x.contains('=')).count();
                if extra >= 2 { nodes.push(rest.remove(0).trim_matches(['[', ']']).to_lowercase()); }
            }
            let mut e = Elem { name: w[0].to_uppercase(), line, nodes, value: String::new(), params: BTreeMap::new() };
            if self.elems.iter().any(|x| x.name == e.name) { return Err(at(format!("{} appears twice", e.name))); }
            if kind == 'V' || kind == 'I' {
                let mut i = 0;
                while i < rest.len() {
                    if rest[i].eq_ignore_ascii_case("ac") {
                        e.params.insert("AC".into(), rest.get(i + 1).cloned().unwrap_or("1".into()));
                        i += 1;
                        if let Some(ph) = rest.get(i + 1).filter(|x| number(x).is_some()) {
                            e.params.insert("ACPHASE".into(), ph.clone());
                            i += 1;
                        }
                    } else if rest[i].eq_ignore_ascii_case("dc") || rest[i] == "\"\"" {
                    } else if let Some((k, _)) = rest[i].split_once('=').filter(|_| !rest[i].contains('(')) {
                        return Err(at(format!("source parameter {k} isn't supported yet")));
                    } else {
                        e.value = rest[i].clone();
                    }
                    i += 1;
                }
                if e.value.is_empty() { e.value = "0".into(); }
            } else {
                for r in rest {
                    if let Some((k, v)) = r.split_once('=').filter(|_| !r.starts_with('{')) {
                        e.params.insert(k.to_uppercase(), v.into());
                    } else if e.value.is_empty() {
                        e.value = r;
                    } else {
                        return Err(at(format!("don't know what \"{r}\" means here")));
                    }
                }
                if e.value.is_empty() { return Err(at("no value or model given".into())); }
            }
            self.elems.push(e);
        }
        Ok(())
    }

    /// Models named by an element but not defined are looked up in the library folders, so a
    /// netlist can just say 2N3904.
    fn find_models(&mut self) -> Res<()> {
        let missing: Vec<(String, String)> = self.elems.iter()
            .filter(|e| matches!(e.name.as_bytes()[0], b'Q' | b'D'))
            .filter(|e| !self.models.contains_key(&e.value.to_uppercase()))
            .map(|e| (e.name.clone(), e.value.to_uppercase())).collect();
        for (el, m) in missing {
            if self.models.contains_key(&m) { continue; }
            let ext = if el.starts_with('Q') { "bjt" } else { "dio" };
            let dirs = library_dirs();
            for d in &dirs {
                for f in [format!("user.{ext}"), format!("standard.{ext}"), format!("{m}.mod"), format!("{m}.lib")] {
                    let p = d.join(f);
                    if self.models.contains_key(&m) || !p.is_file() { continue; }
                    let file = p.display().to_string();
                    for (_, l) in logical_lines(&read_text(&p)?) {
                        let mut it = l.split_whitespace();
                        if it.next().is_some_and(|x| x.eq_ignore_ascii_case(".model"))
                            && it.next().is_some_and(|x| x.split('(').next().unwrap().eq_ignore_ascii_case(&m)) {
                            let (k, v) = parse_model(&l, &file)?;
                            self.models.entry(k).or_insert(v);
                        }
                    }
                }
            }
            if !self.models.contains_key(&m) {
                return Err(format!("{el} uses model {m}, which isn't in the netlist or the library folders. \
                    Add a .model line or a .lib line, or set KESTREL_LIB to a folder that has it."));
            }
        }
        Ok(())
    }

    /// Value of a number or {expression}.
    pub fn eval(&self, s: &str) -> Res<f64> {
        self.eval_depth(s, 0)
    }
    fn eval_depth(&self, s: &str, depth: usize) -> Res<f64> {
        if depth > 20 { return Err(format!("parameters refer to each other in a circle at {s}")); }
        if let Some(v) = number(s) { return Ok(v); }
        let t = s.trim().trim_start_matches('{').trim_end_matches('}');
        let mut p = Expr { n: self, s: t.chars().collect(), i: 0, depth };
        let v = p.sum()?;
        p.skip();
        if p.i < p.s.len() { return Err(format!("can't read the value \"{s}\"")); }
        Ok(v)
    }

    /// Changes a value: "C1", "Y1.ESR", "Q1.BF" (for that transistor's model) or a .param name.
    pub fn set(&mut self, key: &str, val: &str) -> Res<()> {
        let k = key.to_uppercase();
        if self.params.contains_key(&k) {
            self.params.insert(k, val.into());
            return Ok(());
        }
        let (el, par) = k.split_once('.').map(|(a, b)| (a.to_string(), Some(b.to_string()))).unwrap_or((k.clone(), None));
        let Some(i) = self.elems.iter().position(|e| e.name == el) else {
            return Err(format!("{key}: no element or .param has that name"));
        };
        match par {
            None if matches!(el.as_bytes()[0], b'Q' | b'D') => { self.elems[i].value = val.into(); self.find_models()?; }
            None => self.elems[i].value = val.into(),
            Some(p) if matches!(el.as_bytes()[0], b'Q' | b'D') => {
                let v = self.eval(val)?;
                let own = format!("{}@{el}", self.elems[i].value.to_uppercase().split('@').next().unwrap());
                let mut m = self.models.get(&self.elems[i].value.to_uppercase()).ok_or("no model")?.clone();
                m.params.insert(p, v);
                self.models.insert(own.clone(), m);
                self.elems[i].value = own;
            }
            Some(p) => { self.elems[i].params.insert(p, val.into()); }
        }
        Ok(())
    }

    /// Present value of a key that `set` accepts.
    pub fn get(&self, key: &str) -> Res<f64> {
        let k = key.to_uppercase();
        if let Some(v) = self.params.get(&k) { return self.eval(v); }
        let (el, par) = k.split_once('.').map(|(a, b)| (a, Some(b))).unwrap_or((&k, None));
        let e = self.elems.iter().find(|e| e.name == el).ok_or(format!("{key}: no element or .param has that name"))?;
        match par {
            None => self.eval(&e.value),
            Some(p) if matches!(el.as_bytes()[0], b'Q' | b'D') => self.models.get(&e.value.to_uppercase())
                .and_then(|m| m.params.get(p)).copied().ok_or(format!("{key}: its model doesn't set {p}")),
            Some(p) => self.eval(e.params.get(p).ok_or(format!("{key}: not set in the netlist"))?),
        }
    }
}

struct Expr<'a> { n: &'a Netlist, s: Vec<char>, i: usize, depth: usize }
impl Expr<'_> {
    fn skip(&mut self) { while self.i < self.s.len() && self.s[self.i].is_whitespace() { self.i += 1 } }
    fn peek(&mut self) -> Option<char> { self.skip(); self.s.get(self.i).copied() }
    fn sum(&mut self) -> Res<f64> {
        let mut v = self.prod()?;
        while let Some(ch @ ('+' | '-')) = self.peek() {
            self.i += 1;
            let r = self.prod()?;
            v = if ch == '+' { v + r } else { v - r };
        }
        Ok(v)
    }
    fn prod(&mut self) -> Res<f64> {
        let mut v = self.atom()?;
        while let Some(ch @ ('*' | '/')) = self.peek() {
            self.i += 1;
            let r = self.atom()?;
            v = if ch == '*' { v * r } else { v / r };
        }
        Ok(v)
    }
    fn atom(&mut self) -> Res<f64> {
        match self.peek() {
            Some('-') => { self.i += 1; Ok(-self.atom()?) }
            Some('(') => {
                self.i += 1;
                let v = self.sum()?;
                if self.peek() != Some(')') { return Err("missing ) in an expression".into()); }
                self.i += 1;
                Ok(v)
            }
            _ => {
                let a = self.i;
                while self.i < self.s.len() {
                    let ch = self.s[self.i];
                    let exp = (ch == '-' || ch == '+') && self.i > a + 1 && self.s[self.i - 1].to_ascii_lowercase() == 'e' && self.s[a].is_ascii_digit() && self.s[self.i - 2].is_ascii_digit();
                    if ch.is_alphanumeric() || ch == '_' || ch == '.' || exp { self.i += 1 } else { break }
                }
                let t: String = self.s[a..self.i].iter().collect();
                if let Some(v) = number(&t) { return Ok(v); }
                match self.n.params.get(&t.to_uppercase()) {
                    Some(v) => self.n.eval_depth(v, self.depth + 1),
                    None => Err(format!("\"{t}\" isn't a number or a .param")),
                }
            }
        }
    }
}

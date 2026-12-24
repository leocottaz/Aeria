//! Calcul copié tel quel : « 1249 x 0,85 », « (12 + 8)*4,5 = ». Le « fois » s'écrit x, X, × ou *.
//! Ce qui ressemble à autre chose (taille d'image, date, score) n'est calculé que s'il finit par « = ».

#[derive(Clone, PartialEq, Debug)]
pub struct Sum {
    /// le calcul, tel qu'il a été compris : « 1 249 × 0,85 »
    pub shown: String,
    /// « 1 061,65 », précédé de « ≈ » s'il est arrondi
    pub result: String,
    /// à coller : « 1061,65 »
    pub plain: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Tok {
    /// valeur, place dans `texts`
    Num(f64, usize),
    Op(char),
}

pub fn read(t: &str) -> Option<Sum> {
    let t = t.trim();
    if t.chars().count() > 60 {
        return None;
    }
    let body = t.trim_end_matches('?').trim_end();
    let asked = body.ends_with('=');
    let body = body.trim_end_matches('=').trim_end();
    let (toks, nums) = tokens(body)?;
    if !asked && looks_else(body, &toks, &nums) {
        return None;
    }
    let mut p = Parser { toks: &toks, at: 0, ops: 0 };
    let v = p.sum()?;
    if p.at < toks.len() || p.ops == 0 || !v.is_finite() || v.abs() > 1e15 {
        return None;
    }
    if !asked && v < 0.0 && nums.len() == 2 && toks[1] == Tok::Op('-') {
        return None; // « 10 - 12 » : un intervalle
    }
    let text = rounded(v);
    let plain = text.replace('−', "-");
    let near = (plain.replace(',', ".").parse::<f64>().ok()? - v).abs() > 1e-9 * v.abs().max(1e-6);
    let result = format!("{}{}", if near { "≈ " } else { "" }, spaced(&text));
    Some(Sum { shown: shown(&toks, &nums), result, plain })
}

fn tokens(t: &str) -> Option<(Vec<Tok>, Vec<String>)> {
    let c: Vec<char> = t.chars().map(|c| if c.is_whitespace() { ' ' } else { c }).collect();
    let run = |mut i: usize| {
        while c.get(i).is_some_and(char::is_ascii_digit) {
            i += 1;
        }
        i
    };
    let (mut toks, mut nums, mut i) = (vec![], vec![], 0);
    while i < c.len() {
        if !c[i].is_ascii_digit() {
            match c[i] {
                ' ' => {}
                'x' | 'X' | '×' | '*' => toks.push(Tok::Op('*')),
                '/' | '÷' => toks.push(Tok::Op('/')),
                '-' | '−' => toks.push(Tok::Op('-')),
                o @ ('+' | '(' | ')') => toks.push(Tok::Op(o)),
                _ => return None,
            }
            i += 1;
            continue;
        }
        let mut end = run(i);
        let mut n: String = c[i..end].iter().collect();
        // Milliers : « 1 249 ».
        while n.len() <= 3 || end - i > n.len() {
            let next = run(end + 1);
            if c.get(end) != Some(&' ') || next != end + 4 {
                break;
            }
            n.extend(&c[end + 1..next]);
            end = next;
        }
        if matches!(c.get(end), Some(',' | '.')) {
            let next = run(end + 1);
            if next == end + 1 {
                return None;
            }
            n.push(',');
            n.extend(&c[end + 1..next]);
            end = next;
        }
        toks.push(Tok::Num(n.replace(',', ".").parse().ok()?, nums.len()));
        nums.push(n);
        i = end;
    }
    Some((toks, nums))
}

/// Taille (1920x1080, 120x80x40), date (24/12, 2026 - 12 - 24), score (3-2).
fn looks_else(t: &str, toks: &[Tok], nums: &[String]) -> bool {
    let ops: Vec<char> = toks.iter().filter_map(|t| if let Tok::Op(o) = t { Some(*o) } else { None }).collect();
    let all = |o: char| !ops.is_empty() && ops.iter().all(|x| *x == o);
    let glued = !t.contains(char::is_whitespace);
    let whole = nums.iter().all(|n| !n.contains(','));
    if glued && whole && all('*') && !t.contains('*') && (nums.len() > 2 || nums.iter().all(|n| n.len() >= 3)) {
        return true;
    }
    if !(all('/') || all('-')) || t.contains('÷') {
        return false;
    }
    let year = |n: &String| n.len() == 4 && (n.starts_with("19") || n.starts_with("20"));
    glued || (whole && nums.len() == 3 && (year(&nums[0]) || year(&nums[2])))
}

struct Parser<'a> {
    toks: &'a [Tok],
    at: usize,
    ops: usize,
}

impl Parser<'_> {
    fn op(&mut self, of: &[char]) -> Option<char> {
        let Some(Tok::Op(o)) = self.toks.get(self.at).copied().filter(|t| matches!(t, Tok::Op(o) if of.contains(o))) else {
            return None;
        };
        self.at += 1;
        Some(o)
    }

    fn sum(&mut self) -> Option<f64> {
        let mut v = self.product()?;
        while let Some(o) = self.op(&['+', '-']) {
            self.ops += 1;
            let r = self.product()?;
            v = if o == '+' { v + r } else { v - r };
        }
        Some(v)
    }

    fn product(&mut self) -> Option<f64> {
        let mut v = self.atom()?;
        while let Some(o) = self.op(&['*', '/']) {
            self.ops += 1;
            let r = self.atom()?;
            v = if o == '*' { v * r } else { v / r };
        }
        Some(v)
    }

    fn atom(&mut self) -> Option<f64> {
        if self.op(&['-']).is_some() {
            return self.atom().map(|v| -v);
        }
        if self.op(&['(']).is_some() {
            let v = self.sum()?;
            return self.op(&[')']).map(|_| v);
        }
        let Some(Tok::Num(v, _)) = self.toks.get(self.at) else { return None };
        self.at += 1;
        Some(*v)
    }
}

/// Quatre décimales utiles au plus : « 1061,65 », « 0,00002 », « −3 ».
fn rounded(v: f64) -> String {
    let a = v.abs();
    if a < 1e-10 {
        return "0".into();
    }
    let places = if a < 1.0 { (4 - a.log10().ceil() as i32).clamp(4, 14) } else { 4 };
    let s = format!("{a:.*}", places as usize);
    let s = s.trim_end_matches('0').trim_end_matches('.').replace('.', ",");
    if v < 0.0 { format!("−{s}") } else { s }
}

/// Milliers séparés par une espace insécable.
fn spaced(n: &str) -> String {
    let (sign, n) = n.strip_prefix('−').map_or(("", n), |n| ("−", n));
    let whole = n.split(',').next().unwrap_or(n);
    let mut out = String::from(sign);
    for (i, d) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push('\u{a0}');
        }
        out.push(d);
    }
    out + &n[whole.len()..]
}

fn shown(toks: &[Tok], nums: &[String]) -> String {
    let mut out = String::new();
    for (i, t) in toks.iter().enumerate() {
        let first = i == 0 || matches!(toks[i - 1], Tok::Op(o) if o != ')');
        match t {
            Tok::Num(_, n) => out += &spaced(&nums[*n]),
            Tok::Op('-') if first => out.push('−'),
            Tok::Op('*') => out += " × ",
            Tok::Op('/') => out += " ÷ ",
            Tok::Op('-') => out += " − ",
            Tok::Op('+') => out += " + ",
            Tok::Op(o) => out.push(*o),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eq(s: &str) -> Option<String> {
        read(s).map(|r| format!("{} = {}", r.shown, r.result).replace('\u{a0}', " "))
    }

    #[test]
    fn calculs() {
        for (s, r) in [
            ("1249 x 0,85", "1 249 × 0,85 = 1 061,65"),
            ("1249*0,85", "1 249 × 0,85 = 1 061,65"),
            ("1249X0.85", "1 249 × 0,85 = 1 061,65"),
            ("1249 × 0,85", "1 249 × 0,85 = 1 061,65"),
            ("12x4", "12 × 4 = 48"),
            ("12*4*2", "12 × 4 × 2 = 96"),
            ("(12 + 8)*4,5 =", "(12 + 8) × 4,5 = 90"),
            ("1 249 x 2", "1 249 × 2 = 2 498"),
            ("1 234 567 + 1", "1 234 567 + 1 = 1 234 568"),
            ("3 x 14,90 + 5 = ?", "3 × 14,90 + 5 = 49,7"),
            ("2 + 3 x 4 - 6 / 2", "2 + 3 × 4 − 6 ÷ 2 = 11"),
            ("100 - 20 - 5", "100 − 20 − 5 = 75"),
            ("-3 * -2", "−3 × −2 = 6"),
            ("2 x (3 - 5)", "2 × (3 − 5) = −4"),
            ("10 / 4", "10 ÷ 4 = 2,5"),
            ("10÷4", "10 ÷ 4 = 2,5"),
            ("10 / 3", "10 ÷ 3 = ≈ 3,3333"),
            ("0,1 + 0,2", "0,1 + 0,2 = 0,3"),
            ("0,1 + 0,2 - 0,3", "0,1 + 0,2 − 0,3 = 0"),
            ("0,00001 x 2", "0,00001 × 2 = 0,00002"),
            ("1920x1080 =", "1 920 × 1 080 = 2 073 600"),
        ] {
            assert_eq!(eq(s).as_deref(), Some(r), "{s}");
        }
        assert_eq!(read("1249 x -2").unwrap().plain, "-2498");
        assert_eq!(read("10 / 3").unwrap().plain, "3,3333");
    }

    #[test]
    fn pas_des_calculs() {
        for s in [
            "", "42", "x", "=", "-5", "(5)", "5 +", "5 x", "(2 + 3", "2 + 3)", "2 (3 + 4)", "12 34 + 1", "1.249,50 x 2", "1/0 =", "2 x prix",
            "1920x1080", "1920×1080", "120x80x40", "24/12", "10/4", "29/12/2026", "29 / 12 / 2026", "2026-12-24", "2026 - 12 - 24", "3-2", "10 - 12",
            "+5 + 3", "1,5", "12.",
        ] {
            assert_eq!(eq(s), None, "{s}");
        }
        assert_eq!(read(&"(".repeat(60)), None);
    }
}

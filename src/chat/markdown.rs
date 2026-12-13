//! Markdown des réponses et des notes de version : blocs (titres, listes, citations, code, tableaux), et texte mis en
//! forme caractère par caractère.

use crate::gfx::{BOLD, CODE, ITALIC, LINK, STRIKE};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    P,
    H(u8),
    Rule,
    Bullet,
    Number(u32),
    Quote,
    Code,
    /// `rows` (en-tête d'abord) et `align`
    Table,
}

/// Alignement d'une colonne de tableau (`:--`, `:-:`, `--:`).
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Debug)]
pub struct Block {
    pub kind: Kind,
    /// premier élément d'une liste
    pub first: bool,
    pub text: Vec<u16>,
    pub style: Vec<u8>,
    /// liens : début, fin (UTF-16), adresse
    pub links: Vec<(usize, usize, String)>,
    /// tableau : lignes de cellules (la première est l'en-tête, en gras), alignement de chaque colonne
    pub rows: Vec<Vec<Block>>,
    pub align: Vec<Align>,
}

pub fn parse(src: &str) -> Vec<Block> {
    let mut out = Vec::new();
    for (i, part) in src.split("```").enumerate() {
        if i % 2 == 0 {
            blocks(part, &mut out);
        } else {
            let code = part.split_once('\n').map_or(part, |(_, c)| c);
            let text: Vec<u16> = code.strip_suffix('\n').unwrap_or(code).encode_utf16().collect();
            out.push(Block { kind: Kind::Code, style: vec![0; text.len()], text, ..Block::new(Kind::Code) });
        }
    }
    out
}

fn blocks(src: &str, out: &mut Vec<Block>) {
    let mut para: Vec<&str> = Vec::new();
    // liste en cours : numérotée ou non, éléments
    let mut list: Option<(bool, Vec<String>)> = None;
    fn end_para(para: &mut Vec<&str>, out: &mut Vec<Block>) {
        if !para.is_empty() {
            out.push(inline(Kind::P, &para.join("\n")));
            para.clear();
        }
    }
    fn end_list(list: &mut Option<(bool, Vec<String>)>, out: &mut Vec<Block>) {
        if let Some((ordered, items)) = list.take() {
            for (i, t) in items.iter().enumerate() {
                let b = inline(if ordered { Kind::Number(i as u32 + 1) } else { Kind::Bullet }, t);
                out.push(Block { first: i == 0, ..b });
            }
        }
    }
    let lines: Vec<&str> = src.split('\n').collect();
    let mut n = 0;
    while n < lines.len() {
        let line = lines[n];
        n += 1;
        let t = line.trim();
        // Tableau : une ligne à « | », puis la ligne de séparation « |---|:--:| ».
        if let Some(align) = lines.get(n).filter(|_| t.contains('|')).and_then(|l| separator(l)) {
            let head = cells(t);
            if head.len() == align.len() {
                end_para(&mut para, out);
                end_list(&mut list, out);
                n += 1;
                let mut rows = vec![head];
                while let Some(l) = lines.get(n).map(|l| l.trim()).filter(|l| !l.is_empty() && l.contains('|')) {
                    rows.push(cells(l));
                    n += 1;
                }
                let rows = rows
                    .into_iter()
                    .enumerate()
                    .map(|(r, mut row)| {
                        row.resize(align.len(), String::new());
                        row.iter().map(|c| inline_styled(Kind::P, c, if r == 0 { BOLD } else { 0 })).collect()
                    })
                    .collect();
                out.push(Block { rows, align, ..Block::new(Kind::Table) });
                continue;
            }
        }
        let single = |k: Kind, s: &str, para: &mut Vec<&str>, list: &mut Option<_>, out: &mut Vec<Block>| {
            end_para(para, out);
            end_list(list, out);
            out.push(inline(k, s));
        };
        if t.is_empty() {
            end_para(&mut para, out);
            end_list(&mut list, out);
        } else if let Some((n, s)) = heading(line) {
            single(Kind::H(n), s, &mut para, &mut list, out);
        } else if rule(t) {
            single(Kind::Rule, "", &mut para, &mut list, out);
        } else if let Some((ordered, s)) = item(line) {
            end_para(&mut para, out);
            if list.as_ref().is_some_and(|l| l.0 != ordered) {
                end_list(&mut list, out);
            }
            list.get_or_insert((ordered, Vec::new())).1.push(s.into());
        } else if let Some(s) = line.strip_prefix('>') {
            single(Kind::Quote, s.strip_prefix(' ').unwrap_or(s), &mut para, &mut list, out);
        } else if let (Some((_, items)), true) = (&mut list, line.starts_with("  ")) {
            if let Some(last) = items.last_mut() {
                *last += " ";
                *last += t;
            }
        } else {
            end_list(&mut list, out);
            para.push(line);
        }
    }
    end_para(&mut para, out);
    end_list(&mut list, out);
}

/// Cellules d'une ligne de tableau ; « \| » garde la barre dans la cellule.
fn cells(line: &str) -> Vec<String> {
    let t = line.trim();
    let t = t.strip_prefix('|').unwrap_or(t);
    let t = if t.ends_with('|') && !t.ends_with("\\|") { &t[..t.len() - 1] } else { t };
    let mut out = vec![String::new()];
    let mut chars = t.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                out.last_mut().unwrap().push('|');
                chars.next();
            }
            '|' => out.push(String::new()),
            _ => out.last_mut().unwrap().push(c),
        }
    }
    out.into_iter().map(|c| c.trim().to_string()).collect()
}

/// « |---|:--:|--:| » → alignement de chaque colonne.
fn separator(line: &str) -> Option<Vec<Align>> {
    let t = line.trim();
    if !t.contains('-') || !t.contains('|') {
        return None;
    }
    cells(t)
        .iter()
        .map(|c| {
            let (l, r) = (c.starts_with(':'), c.ends_with(':'));
            let dashes = c.trim_matches(':');
            (!dashes.is_empty() && dashes.bytes().all(|b| b == b'-')).then_some(match (l, r) {
                (true, true) => Align::Center,
                (false, true) => Align::Right,
                _ => Align::Left,
            })
        })
        .collect()
}

fn heading(line: &str) -> Option<(u8, &str)> {
    let n = line.bytes().take_while(|&b| b == b'#').count();
    let rest = &line[n..];
    ((1..=6).contains(&n) && rest.starts_with(char::is_whitespace)).then(|| (n as u8, rest.trim_start()))
}

/// « --- », « * * * »…
fn rule(t: &str) -> bool {
    let c = t.chars().next().unwrap_or(' ');
    matches!(c, '-' | '*' | '_') && t.chars().all(|x| x == c || x.is_whitespace()) && t.chars().filter(|&x| x == c).count() >= 3
}

fn item(line: &str) -> Option<(bool, &str)> {
    let t = line.trim_start();
    let (ordered, rest) = match t.strip_prefix(['-', '*', '+', '•']) {
        Some(r) => (false, r),
        None => {
            let n = t.bytes().take_while(u8::is_ascii_digit).count();
            (true, t[n..].strip_prefix(['.', ')']).filter(|_| n > 0)?)
        }
    };
    rest.starts_with(char::is_whitespace).then(|| (ordered, rest.trim_start()))
}

// ------------------------------------------------------------------ dans un paragraphe

fn inline(kind: Kind, s: &str) -> Block {
    inline_styled(kind, s, 0)
}

fn inline_styled(kind: Kind, s: &str, style: u8) -> Block {
    let mut b = Block::new(kind);
    b.run(&s.chars().collect::<Vec<_>>(), style);
    b
}

/// Position de `mark` dans `c` à partir de `from`.
fn find(c: &[char], from: usize, mark: &[char]) -> Option<usize> {
    (from..c.len().saturating_sub(mark.len() - 1)).find(|&i| c[i..].starts_with(mark))
}

fn starts(c: &[char], i: usize, s: &str) -> bool {
    s.chars().enumerate().all(|(k, x)| c.get(i + k) == Some(&x))
}

impl Block {
    fn new(kind: Kind) -> Block {
        Block { kind, first: true, text: Vec::new(), style: Vec::new(), links: Vec::new(), rows: Vec::new(), align: Vec::new() }
    }

    fn push(&mut self, s: &[char], style: u8) {
        for ch in s {
            let mut b = [0; 2];
            for u in ch.encode_utf16(&mut b) {
                self.text.push(*u);
                self.style.push(style);
            }
        }
    }

    fn link(&mut self, label: &[char], url: &[char], style: u8) {
        let at = self.text.len();
        self.run(label, style | LINK);
        self.links.push((at, self.text.len(), url.iter().collect()));
    }

    fn run(&mut self, c: &[char], style: u8) {
        let word = |x: &char| x.is_alphanumeric() || *x == '_';
        let mut i = 0;
        while i < c.len() {
            let before = i.checked_sub(1).map(|k| c[k]);
            let pair = |s: &str, flag: u8, this: &mut Block| -> Option<usize> {
                let mark: Vec<char> = s.chars().collect();
                let from = i + mark.len();
                let end = starts(c, i, s).then(|| find(c, from, &mark)).flatten().filter(|&e| e > from)?;
                if c[from..end].contains(&mark[0]) {
                    return None;
                }
                if flag == CODE { this.push(&c[from..end], style | CODE) } else { this.run(&c[from..end], style | flag) }
                Some(end + mark.len())
            };
            if let Some(n) = pair("`", CODE, self).or_else(|| pair("**", BOLD, self)).or_else(|| pair("~~", STRIKE, self)) {
                i = n;
                continue;
            }
            if c[i] == '*' && before.is_none_or(|b| b != '*' && !word(&b)) {
                let end = find(c, i + 1, &['*']).filter(|&e| e > i + 1 && !c[i + 1..e].contains(&'\n'));
                if let Some(e) = end.filter(|&e| !c.get(e + 1).is_some_and(word)) {
                    self.run(&c[i + 1..e], style | ITALIC);
                    i = e + 1;
                    continue;
                }
            }
            // Image « ![texte](adresse) » : pas d'image dans le dock, un lien vers elle.
            if c[i] == '!' && c.get(i + 1) == Some(&'[') && style & LINK == 0 {
                i += 1;
                continue;
            }
            if c[i] == '[' && style & LINK == 0 {
                let mid = find(c, i + 1, &[']']).filter(|&m| m > i + 1 && c.get(m + 1) == Some(&'('));
                let end = mid.and_then(|m| find(c, m + 2, &[')']));
                if let (Some(m), Some(e)) = (mid, end) {
                    let url = &c[m + 2..e];
                    let http = starts(url, 0, "https://") || starts(url, 0, "http://");
                    if http && !url.iter().any(|x| x.is_whitespace()) {
                        self.link(&c[i + 1..m], url, style);
                        i = e + 1;
                        continue;
                    }
                }
            }
            let open = before.is_none_or(|b| b.is_whitespace() || b == '(');
            if open && style & LINK == 0 && (starts(c, i, "https://") || starts(c, i, "http://")) {
                let n = c[i..].iter().position(|x| x.is_whitespace() || matches!(x, '<' | ')')).unwrap_or(c.len() - i);
                let at = self.text.len();
                self.push(&c[i..i + n], style | LINK);
                self.links.push((at, self.text.len(), c[i..i + n].iter().collect()));
                i += n;
                continue;
            }
            self.push(&c[i..i + 1], style);
            i += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shown(b: &Block) -> String {
        String::from_utf16_lossy(&b.text)
    }

    #[test]
    fn blocs() {
        let b = parse("# Titre\nun\ndeux\n\n- a\n- b\n  suite\n1. c\n> dit\n---\n```rust\nlet x = 1;\n```\nfin");
        let kinds: Vec<Kind> = b.iter().map(|b| b.kind).collect();
        use Kind::*;
        assert_eq!(kinds, [H(1), P, Bullet, Bullet, Number(1), Quote, Rule, Code, P]);
        assert_eq!(shown(&b[1]), "un\ndeux");
        assert_eq!(shown(&b[3]), "b suite");
        assert_eq!(shown(&b[7]), "let x = 1;");
        assert!(b[2].first && !b[3].first && b[4].first);
    }

    #[test]
    fn mise_en_forme() {
        let b = &parse("a **gras *et*** `x*y` ~~non~~ 2*3*4")[0];
        assert_eq!(shown(b), "a **gras et** x*y non 2*3*4"); // comme la page : pas d'étoile dans un gras
        let b = &parse("un **mot** et *deux*")[0];
        assert_eq!(shown(b), "un mot et deux");
        assert_eq!((b.style[3], b.style[10], b.style[0]), (BOLD, ITALIC, 0));
    }

    #[test]
    fn liens() {
        let b = &parse("Voir [le site](https://a.fr/x) ou (https://b.fr/y).")[0];
        assert_eq!(shown(b), "Voir le site ou (https://b.fr/y).");
        let urls: Vec<&str> = b.links.iter().map(|l| l.2.as_str()).collect();
        assert_eq!(urls, ["https://a.fr/x", "https://b.fr/y"]);
        assert!(parse("[x](javascript:alert)")[0].links.is_empty());
        let b = &parse("![Capture](https://a.fr/c.png)")[0];
        assert_eq!((shown(b).as_str(), b.links[0].2.as_str()), ("Capture", "https://a.fr/c.png"));
    }

    #[test]
    fn tableaux() {
        let b = parse("Avant\n| Fonction | État | Taille |\n|:--|:-:|--:|\n| **Notes** | ✅ | 12 |\n| a \\| b |\n\nAprès");
        let kinds: Vec<Kind> = b.iter().map(|b| b.kind).collect();
        assert_eq!(kinds, [Kind::P, Kind::Table, Kind::P]);
        let t = &b[1];
        assert_eq!(t.align, [Align::Left, Align::Center, Align::Right]);
        assert_eq!(t.rows.len(), 3);
        assert_eq!(t.rows[0][0].style[0], BOLD);
        assert_eq!(shown(&t.rows[1][0]), "Notes");
        assert_eq!(t.rows[1][0].style[0], BOLD);
        assert_eq!(shown(&t.rows[2][0]), "a | b");
        assert_eq!(t.rows[2].len(), 3);
        // Sans ligne de séparation : texte ordinaire.
        assert_eq!(parse("a | b\nc | d")[0].kind, Kind::P);
        assert_eq!(parse("###### six")[0].kind, Kind::H(6));
    }
}

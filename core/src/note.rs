//! Contenu d'une note : paragraphes mis en forme, lus et écrits en HTML (format des notes
//! enregistrées, repris de l'ancienne version), et les modifications de l'éditeur. Aucun dessin ici.

use std::any::Any;
use std::rc::Rc;

/// Mise en forme d'un texte riche : un drapeau par caractère UTF-16.
pub const BOLD: u8 = 1;
pub const ITALIC: u8 = 2;
pub const UNDER: u8 = 4;
pub const STRIKE: u8 = 8;
/// Surligné : dessiné sous le texte, il ne change pas sa mise en page.
pub const MARK: u8 = 16;

const NL: u16 = b'\n' as u16;
const SP: u16 = b' ' as u16;
const NBSP: u16 = 0xA0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    P,
    H1,
    H2,
    Quote,
    Ul,
    Ol,
    /// case à cocher, faite ou non
    Check(bool),
}

impl Kind {
    pub fn list(self) -> bool {
        matches!(self, Kind::Ul | Kind::Ol | Kind::Check(_))
    }
    /// Même sorte de paragraphe, cochée ou non.
    pub fn same(self, o: Kind) -> bool {
        std::mem::discriminant(&self) == std::mem::discriminant(&o)
    }
}

/// Un paragraphe : texte UTF-16 et mise en forme de chaque unité. Un « \n » y est un simple retour à la ligne.
#[derive(Clone)]
pub struct Block {
    pub kind: Kind,
    pub text: Vec<u16>,
    pub style: Vec<u8>,
    /// mise en page gardée par l'écran, à refaire quand le texte ou la largeur change ; inconnue ici
    pub laid: Option<(u64, Rc<dyn Any>)>,
}

impl Block {
    pub fn new(kind: Kind) -> Block {
        Block { kind, text: Vec::new(), style: Vec::new(), laid: None }
    }
    fn push(&mut self, c: u16, style: u8) {
        self.text.push(c);
        self.style.push(style);
    }
    fn cut(&mut self, at: usize) -> Block {
        self.laid = None;
        Block { kind: self.kind, text: self.text.split_off(at), style: self.style.split_off(at), laid: None }
    }
    fn append(&mut self, b: Block) {
        self.laid = None;
        self.text.extend(b.text);
        self.style.extend(b.style);
    }
}

// ------------------------------------------------------------------ HTML

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        n => {
            let n = n.strip_prefix('#')?;
            let code = match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok()?,
                None => n.parse().ok()?,
            };
            char::from_u32(code)?
        }
    })
}

/// Valeur d'un attribut, en minuscules ; `Some("")` s'il est présent sans valeur.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let low = tag.to_lowercase();
    let mut rest = &low[low.find(char::is_whitespace)?..];
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_whitespace() || matches!(c, '/' | '=' | '"' | '\''));
        if rest.is_empty() {
            return None;
        }
        let end = rest.find(|c: char| c.is_whitespace() || c == '=' || c == '/').unwrap_or(rest.len());
        let found = &rest[..end] == name;
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(v) = rest.strip_prefix('=') {
            let v = v.trim_start();
            (value, rest) = match v.chars().next().filter(|q| matches!(q, '"' | '\'')) {
                Some(q) => v[1..].split_once(q).unwrap_or((&v[1..], "")),
                None => v.split_at(v.find(char::is_whitespace).unwrap_or(v.len())),
            };
        }
        if found {
            return Some(value.to_string());
        }
    }
}

/// Fond posé sur un élément : c'est ainsi que le navigateur surligne.
fn highlighted(tag: &str) -> bool {
    attribute(tag, "style").is_some_and(|s| {
        s.split(';').filter_map(|d| d.split_once(':')).any(|(k, v)| {
            let v: String = v.split_whitespace().collect();
            let none = matches!(v.as_str(), "" | "transparent" | "none" | "initial") || v.ends_with(",0)");
            matches!(k.trim(), "background" | "background-color") && !none
        })
    })
}

struct Open {
    tag: String,
    style: u8,
    kind: Option<Kind>,
}

struct Reader {
    out: Vec<Block>,
    cur: Option<Block>,
    /// le paragraphe en cours contient un retour à la ligne : même vide, il compte
    broke: bool,
    stack: Vec<Open>,
}

impl Reader {
    /// Sorte de paragraphe d'après les éléments ouverts.
    fn kind(&self) -> Kind {
        self.stack.iter().rev().find_map(|o| o.kind).unwrap_or(Kind::P)
    }
    fn block(&mut self) -> &mut Block {
        let k = self.kind();
        self.cur.get_or_insert_with(|| Block::new(k))
    }
    fn flush(&mut self) {
        let broke = std::mem::take(&mut self.broke);
        let Some(mut b) = self.cur.take() else { return };
        if b.text.last() == Some(&SP) {
            b.text.pop();
        }
        // Le dernier <br> d'un paragraphe ne se voit pas.
        if b.text.last() == Some(&NL) {
            b.text.pop();
        }
        b.style.truncate(b.text.len());
        if !b.text.is_empty() || broke || b.kind.list() {
            self.out.push(b);
        }
    }
    fn text(&mut self, t: &str) {
        let style = self.stack.iter().fold(0, |s, o| s | o.style);
        let mut units = [0; 2];
        for c in t.chars() {
            if matches!(c, ' ' | '\n' | '\t' | '\r') {
                // Espaces ordinaires : un seul, et jamais en début de ligne.
                if let Some(b) = self.cur.as_mut().filter(|b| !matches!(b.text.last(), None | Some(&SP) | Some(&NL))) {
                    b.push(SP, style);
                }
                continue;
            }
            let b = self.block();
            for u in c.encode_utf16(&mut units) {
                b.push(*u, style);
            }
        }
    }
    fn open(&mut self, name: &str, tag: &str) {
        let mark = if highlighted(tag) { MARK } else { 0 };
        let (style, kind) = match name {
            "b" | "strong" => (BOLD | mark, None),
            "i" | "em" => (ITALIC | mark, None),
            "u" => (UNDER | mark, None),
            "s" | "strike" | "del" => (STRIKE | mark, None),
            "mark" => (MARK, None),
            "span" => (mark, None),
            "h1" => (0, Some(Kind::H1)),
            "h2" | "h3" | "h4" | "h5" | "h6" => (0, Some(Kind::H2)),
            "blockquote" => (0, Some(Kind::Quote)),
            "ol" => (0, Some(Kind::Ol)),
            "ul" if attribute(tag, "data-check").is_some() => (0, Some(Kind::Check(false))),
            "ul" => (0, Some(Kind::Ul)),
            "li" => {
                let done = attribute(tag, "class").is_some_and(|c| c.split_whitespace().any(|c| c == "done"));
                (0, (done && self.kind() == Kind::Check(false)).then_some(Kind::Check(true)))
            }
            _ => (0, None),
        };
        if block_tag(name) {
            self.flush();
        }
        if self.stack.len() < Self::DEEP {
            self.stack.push(Open { tag: name.into(), style, kind });
        }
        if name == "li" {
            self.block();
        }
    }
    /// Des milliers de balises jamais fermées : au-delà, elles ne changent plus rien, seul leur texte reste.
    const DEEP: usize = 200;
    fn close(&mut self, name: &str) {
        if let Some(i) = self.stack.iter().rposition(|o| o.tag == name) {
            if block_tag(name) {
                self.flush();
            }
            self.stack.truncate(i);
        }
    }
}

fn block_tag(name: &str) -> bool {
    matches!(name, "p" | "div" | "ul" | "ol" | "li" | "blockquote" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

/// HTML quelconque → paragraphes : seules les balises que l'éditeur connaît comptent, le reste garde son texte.
pub fn parse(html: &str) -> Vec<Block> {
    let mut r = Reader { out: Vec::new(), cur: None, broke: false, stack: Vec::new() };
    let mut rest = html;
    while !rest.is_empty() {
        let next = rest.find(['<', '&']).unwrap_or(rest.len());
        r.text(&rest[..next]);
        rest = &rest[next..];
        if let Some(after) = rest.strip_prefix('&') {
            // Une entité est courte : chercher plus loin relirait tout le texte à chaque « & ».
            let known = after.bytes().take(10).position(|b| b == b';').and_then(|n| Some((entity(&after[..n])?, n + 1)));
            let (c, n) = known.unwrap_or(('&', 0));
            r.text(c.encode_utf8(&mut [0; 4]));
            rest = &after[n..];
        } else if let Some(after) = rest.strip_prefix('<') {
            if let Some(c) = after.strip_prefix("!--") {
                rest = c.split_once("-->").map_or("", |x| x.1);
                continue;
            }
            if !after.starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!') {
                r.text("<");
                rest = after;
                continue;
            }
            let Some((tag, tail)) = after.split_once('>') else { break };
            rest = tail;
            let name: String = tag.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
            let name = name.to_ascii_lowercase();
            if tag.starts_with('/') {
                r.close(&name);
            } else if name == "br" {
                r.block().push(NL, 0);
                r.broke = true;
            } else if matches!(name.as_str(), "script" | "style" | "template" | "head" | "title") {
                let end = format!("</{name}");
                let close = rest.match_indices("</").find(|(i, _)| rest.as_bytes()[*i..].get(..end.len()).is_some_and(|s| s.eq_ignore_ascii_case(end.as_bytes())));
                rest = close.map_or("", |(i, _)| &rest[i..]);
            } else if !matches!(name.as_str(), "img" | "hr" | "input" | "wbr" | "meta" | "link" | "") {
                r.open(&name, tag);
            }
        }
    }
    r.flush();
    r.out
}

/// Texte brut → un paragraphe par ligne.
pub fn from_text(t: &str) -> Vec<Block> {
    let line = |l: &str| {
        let text: Vec<u16> = l.trim_end_matches('\r').encode_utf16().map(|c| if c < 32 { SP } else { c }).collect();
        Block { kind: Kind::P, style: vec![0; text.len()], text, laid: None }
    };
    t.split('\n').map(line).collect()
}

fn inline(b: &Block) -> String {
    const TAGS: [(u8, &str); 5] = [(MARK, "mark"), (BOLD, "b"), (ITALIC, "i"), (UNDER, "u"), (STRIKE, "s")];
    let n = b.text.len();
    let mut out = String::new();
    let mut i = 0;
    while i < n {
        let style = b.style[i];
        let end = (i..n).find(|&j| b.style[j] != style).unwrap_or(n);
        let tags = TAGS.iter().filter(|t| style & t.0 != 0);
        tags.clone().for_each(|t| out += &format!("<{}>", t.1));
        // Les espaces que le navigateur fusionnerait deviennent insécables.
        let units: Vec<u16> = (i..end)
            .map(|j| {
                let near = |k: Option<&u16>| k.is_none_or(|&c| c == SP || c == NL);
                let lost = b.text[j] == SP && (near(j.checked_sub(1).map(|k| &b.text[k])) || j + 1 == n);
                if lost { NBSP } else { b.text[j] }
            })
            .collect();
        for c in String::from_utf16_lossy(&units).chars() {
            match c {
                '&' => out += "&amp;",
                '<' => out += "&lt;",
                '>' => out += "&gt;",
                '\u{a0}' => out += "&nbsp;",
                '\n' => out += "<br>",
                c => out.push(c),
            }
        }
        tags.rev().for_each(|t| out += &format!("</{}>", t.1));
        i = end;
    }
    if matches!(b.text.last(), None | Some(&NL)) {
        out += "<br>";
    }
    out
}

pub fn to_html(blocks: &[Block]) -> String {
    let mut out = String::new();
    for (i, b) in blocks.iter().enumerate() {
        let before = i.checked_sub(1).is_some_and(|j| blocks[j].kind.same(b.kind));
        let after = blocks.get(i + 1).is_some_and(|n| n.kind.same(b.kind));
        let (open, close) = match b.kind {
            Kind::Ul => ("<ul>", "</ul>"),
            Kind::Ol => ("<ol>", "</ol>"),
            Kind::Check(_) => ("<ul data-check=\"\">", "</ul>"),
            _ => ("", ""),
        };
        if !before {
            out += open;
        }
        let (tag, class) = match b.kind {
            Kind::P => ("p", ""),
            Kind::H1 => ("h1", ""),
            Kind::H2 => ("h2", ""),
            Kind::Quote => ("blockquote", ""),
            Kind::Check(true) => ("li", " class=\"done\""),
            _ => ("li", ""),
        };
        out += &format!("<{tag}{class}>{}</{tag}>", inline(b));
        if !after {
            out += close;
        }
    }
    out
}

/// Lignes de texte brut (aperçu des cartes) ; les listes gardent leurs puces.
pub fn lines(blocks: &[Block]) -> Vec<String> {
    let mut out = Vec::new();
    let mut n = 0;
    for b in blocks {
        let t = String::from_utf16_lossy(&b.text);
        n = if b.kind == Kind::Ol { n + 1 } else { 0 };
        match b.kind {
            Kind::Ul => out.push(format!("• {}", t.trim())),
            Kind::Ol => out.push(format!("{n}. {}", t.trim())),
            Kind::Check(done) => out.push(format!("{} {}", if done { '☑' } else { '☐' }, t.trim())),
            _ => out.extend(t.split('\n').map(|l| l.trim().to_string())),
        }
    }
    out.retain(|l| !l.is_empty());
    out
}

// ------------------------------------------------------------------ lignes à marqueurs (téléphone)

/// Sorte de paragraphe d'après le début d'une ligne, et longueur de ce marqueur : « # » titre, « ## » sous-titre,
/// « > » citation, « • » ou « - » puce, « 1. » liste numérotée, « ☐ » ou « ☑ » case à cocher.
pub fn marker(line: &[u16]) -> (Kind, usize) {
    const MARKS: [(&str, Kind); 7] = [
        ("## ", Kind::H2), ("# ", Kind::H1), ("> ", Kind::Quote), ("• ", Kind::Ul), ("- ", Kind::Ul),
        ("☐ ", Kind::Check(false)), ("☑ ", Kind::Check(true)),
    ];
    for (m, k) in MARKS {
        if m.encode_utf16().eq(line.iter().copied().take(m.encode_utf16().count())) {
            return (k, m.encode_utf16().count());
        }
    }
    let n = line.iter().take_while(|c| (0x30..=0x39).contains(*c)).count();
    if n > 0 && line[n..].starts_with(&[b'.' as u16, SP]) { (Kind::Ol, n + 2) } else { (Kind::P, 0) }
}

/// Paragraphes → texte modifiable, un paragraphe par ligne avec son marqueur, et le style de chaque unité.
pub fn to_marked(blocks: &[Block]) -> (Vec<u16>, Vec<u8>) {
    let (mut text, mut style, mut n) = (Vec::new(), Vec::new(), 0);
    for (i, b) in blocks.iter().enumerate() {
        if i > 0 {
            text.push(NL);
        }
        n = if b.kind == Kind::Ol { n + 1 } else { 0 };
        let mark = match b.kind {
            Kind::P => String::new(),
            Kind::H1 => "# ".into(),
            Kind::H2 => "## ".into(),
            Kind::Quote => "> ".into(),
            Kind::Ul => "• ".into(),
            Kind::Ol => format!("{n}. "),
            Kind::Check(done) => if done { "☑ " } else { "☐ " }.into(),
        };
        text.extend(mark.encode_utf16());
        style.resize(text.len(), 0);
        text.extend(b.text.iter().map(|&c| if c == NBSP { SP } else { c }));
        style.extend(&b.style);
    }
    (text, style)
}

/// L'inverse de `to_marked`. Un style trop court est complété par du texte simple.
pub fn from_marked(text: &[u16], style: &[u8]) -> Vec<Block> {
    let mut at = 0;
    let line = |raw: &[u16]| {
        let start = at;
        at += raw.len() + 1;
        let line = raw.strip_suffix(&[b'\r' as u16]).unwrap_or(raw);
        let (kind, skip) = marker(line);
        let text = line[skip..].iter().map(|&c| if c < 32 { SP } else { c }).collect();
        let style = (skip..line.len()).map(|i| style.get(start + i).copied().unwrap_or(0)).collect();
        Block { kind, text, style, laid: None }
    };
    text.split(|&c| c == NL).map(line).collect()
}

// ------------------------------------------------------------------ édition

/// Paragraphe, puis position UTF-16 dans son texte.
pub type Pos = (usize, usize);

struct Snap {
    blocks: Vec<Block>,
    caret: Pos,
    anchor: Pos,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tool {
    Style(u8),
    H1,
    H2,
    Ul,
    Ol,
    Check,
    Quote,
    Clear,
}

pub struct Doc {
    /// jamais vide
    pub blocks: Vec<Block>,
    pub caret: Pos,
    pub anchor: Pos,
    /// mise en forme choisie sans sélection, pour le prochain texte
    pen: Option<u8>,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// une frappe continue s'annule d'un coup
    typing: bool,
}

const SPACES: [u16; 4] = [SP, NBSP, NL, 0x202F];

/// Début du mot voisin dans un texte (Ctrl + flèche).
pub fn word_edge(t: &[u16], mut i: usize, right: bool) -> usize {
    let space = |i: usize| SPACES.contains(&t[i]);
    if right {
        while i < t.len() && !space(i) {
            i += 1;
        }
        while i < t.len() && space(i) {
            i += 1;
        }
    } else {
        while i > 0 && space(i - 1) {
            i -= 1;
        }
        while i > 0 && !space(i - 1) {
            i -= 1;
        }
    }
    i
}

impl Doc {
    pub fn new(html: &str) -> Doc {
        let mut blocks = parse(html);
        if blocks.is_empty() {
            blocks.push(Block::new(Kind::P));
        }
        let mut d =
            Doc { blocks, caret: (0, 0), anchor: (0, 0), pen: None, undo: Vec::new(), redo: Vec::new(), typing: false };
        d.go(d.end(), false);
        d
    }

    pub fn html(&self) -> String {
        if self.blank() && self.blocks.len() == 1 { String::new() } else { to_html(&self.blocks) }
    }
    /// Rien d'écrit : l'indication s'affiche.
    pub fn blank(&self) -> bool {
        let empty = |b: &Block| !b.kind.list() && b.kind != Kind::Quote && b.text.iter().all(|c| SPACES.contains(c));
        self.blocks.iter().all(empty)
    }

    // ---------------------------------------------------------- positions

    pub fn end(&self) -> Pos {
        let b = self.blocks.len() - 1;
        (b, self.blocks[b].text.len())
    }
    pub fn range(&self) -> (Pos, Pos) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn selected(&self) -> bool {
        self.caret != self.anchor
    }
    pub fn go(&mut self, p: Pos, select: bool) {
        let b = p.0.min(self.blocks.len() - 1);
        self.caret = (b, p.1.min(self.blocks[b].text.len()));
        if !select {
            self.anchor = self.caret;
        }
        (self.pen, self.typing) = (None, false);
    }

    /// Caractère voisin, sans couper une paire UTF-16, en passant d'un paragraphe à l'autre.
    pub fn step(&self, (b, i): Pos, right: bool) -> Pos {
        let t = &self.blocks[b].text;
        if right && i == t.len() {
            return if b + 1 < self.blocks.len() { (b + 1, 0) } else { (b, i) };
        }
        if !right && i == 0 {
            return if b > 0 { (b - 1, self.blocks[b - 1].text.len()) } else { (b, i) };
        }
        let j = if right { i + 1 } else { i - 1 };
        let split = t.get(j).is_some_and(|c| (0xDC00..0xE000).contains(c));
        (b, if !split { j } else if right { j + 1 } else { j.saturating_sub(1) })
    }

    /// Début du mot voisin (Ctrl + flèche).
    pub fn word(&self, p: Pos, right: bool) -> Pos {
        let i = word_edge(&self.blocks[p.0].text, p.1, right);
        if i == p.1 { self.step(p, right) } else { (p.0, i) }
    }

    pub fn select_word(&mut self, (b, i): Pos) {
        let t = &self.blocks[b].text;
        let part = |c: u16| c == b'_' as u16 || char::from_u32(c as u32).is_none_or(char::is_alphanumeric);
        let start = t[..i].iter().rposition(|&c| !part(c)).map_or(0, |k| k + 1);
        let end = t[i..].iter().position(|&c| !part(c)).map_or(t.len(), |k| i + k);
        self.go((b, start), false);
        self.go((b, end), true);
    }

    pub fn select_all(&mut self) {
        self.go((0, 0), false);
        self.go(self.end(), true);
    }

    pub fn selection(&self) -> Vec<u16> {
        let (a, z) = self.range();
        let mut out = Vec::new();
        for b in a.0..=z.0 {
            let t = &self.blocks[b].text;
            let (from, to) = (if b == a.0 { a.1 } else { 0 }, if b == z.0 { z.1 } else { t.len() });
            out.extend(&t[from..to]);
            if b < z.0 {
                out.push(NL);
            }
        }
        out
    }

    // ---------------------------------------------------------- annuler

    fn snap(&self) -> Snap {
        let mut blocks = self.blocks.clone();
        blocks.iter_mut().for_each(|b| b.laid = None);
        Snap { blocks, caret: self.caret, anchor: self.anchor }
    }
    /// À appeler avant chaque modification.
    fn change(&mut self, typing: bool) {
        if !(typing && self.typing) {
            self.undo.push(self.snap());
            let size = |s: &Snap| s.blocks.iter().map(|b| b.text.len() + 40).sum::<usize>();
            while self.undo.len() > 100 || (self.undo.len() > 1 && self.undo.iter().map(size).sum::<usize>() > 300_000) {
                self.undo.remove(0);
            }
        }
        self.typing = typing;
        self.redo.clear();
    }
    pub fn undo(&mut self, forward: bool) {
        let from = if forward { &mut self.redo } else { &mut self.undo };
        let Some(s) = from.pop() else { return };
        let now = self.snap();
        if forward { self.undo.push(now) } else { self.redo.push(now) }
        (self.blocks, self.caret, self.anchor) = (s.blocks, s.caret, s.anchor);
        (self.pen, self.typing) = (None, false);
    }

    // ---------------------------------------------------------- texte

    /// Mise en forme du caractère qui précède (ou qui suit, en début de paragraphe).
    fn style_at(&self, (b, i): Pos) -> u8 {
        self.blocks[b].style.get(i.saturating_sub(1)).copied().unwrap_or(0)
    }

    fn remove(&mut self, a: Pos, z: Pos) {
        let tail = self.blocks[z.0].cut(z.1);
        self.blocks[a.0].cut(a.1);
        self.blocks[a.0].append(tail);
        self.blocks.drain(a.0 + 1..=z.0);
        (self.caret, self.anchor) = (a, a);
    }
    fn remove_selection(&mut self) {
        let (a, z) = self.range();
        if a != z {
            self.remove(a, z);
        }
    }

    fn put(&mut self, t: &[u16], style: u8) {
        let (b, i) = self.caret;
        let block = &mut self.blocks[b];
        block.laid = None;
        block.text.splice(i..i, t.iter().copied());
        block.style.splice(i..i, t.iter().map(|_| style));
        self.caret.1 += t.len();
        self.anchor = self.caret;
    }

    pub fn insert(&mut self, c: u16) {
        self.change(!self.selected());
        let style = self.pen.unwrap_or_else(|| self.style_at(self.range().0));
        self.remove_selection();
        self.put(&[c], style);
        // La moitié haute d'une paire attend l'autre : la mise en forme choisie reste.
        if !(0xD800..0xDC00).contains(&c) {
            self.pen = None;
        }
        if c == SP || c == NBSP {
            self.shortcut();
        }
    }

    /// Raccourcis à la Markdown, en début de ligne : « # », « ## », « - », « 1. », « > », « [] » puis espace.
    fn shortcut(&mut self) {
        let b = &self.blocks[self.caret.0];
        if b.kind.list() || self.caret.1 != b.text.len() {
            return;
        }
        let tool = match String::from_utf16_lossy(&b.text[..b.text.len() - 1]).as_str() {
            "#" => Tool::H1,
            "##" => Tool::H2,
            "-" | "*" => Tool::Ul,
            "1." => Tool::Ol,
            ">" => Tool::Quote,
            "[]" => Tool::Check,
            _ => return,
        };
        self.change(false);
        self.remove((self.caret.0, 0), self.caret);
        self.set_kind(tool);
    }

    pub fn paste(&mut self, t: &[u16]) {
        self.change(false);
        let style = self.style_at(self.range().0);
        self.remove_selection();
        for (n, line) in t.split(|&c| c == NL).enumerate() {
            if n > 0 {
                self.split();
            }
            let line: Vec<u16> = line.iter().filter(|&&c| c != 13).map(|&c| if c < 32 { SP } else { c }).collect();
            self.put(&line, style);
        }
    }

    fn split(&mut self) {
        let (b, i) = self.caret;
        let mut next = self.blocks[b].cut(i);
        next.kind = match next.kind {
            // Après un titre, on revient au texte ; une nouvelle case n'hérite pas du « fait ».
            Kind::H1 | Kind::H2 if next.text.is_empty() => Kind::P,
            Kind::Check(_) => Kind::Check(false),
            k => k,
        };
        self.blocks.insert(b + 1, next);
        self.caret = (b + 1, 0);
        self.anchor = self.caret;
    }

    /// Entrée. `soft` (Maj + Entrée) : retour à la ligne dans le même paragraphe.
    pub fn enter(&mut self, soft: bool) {
        self.change(false);
        self.remove_selection();
        if soft {
            return self.put(&[NL], 0);
        }
        let b = &mut self.blocks[self.caret.0];
        if b.text.is_empty() && (b.kind.list() || b.kind == Kind::Quote) {
            b.kind = Kind::P; // une ligne vide sort de la liste ou de la citation
            b.laid = None;
            return;
        }
        self.split();
    }

    /// Retour arrière ou Suppr, d'un caractère ou d'un mot.
    pub fn delete(&mut self, right: bool, word: bool) {
        if self.selected() {
            self.change(false);
            return self.remove_selection();
        }
        let p = self.caret;
        if !right && p.1 == 0 && self.blocks[p.0].kind != Kind::P {
            self.change(false);
            self.blocks[p.0].kind = Kind::P;
            self.blocks[p.0].laid = None;
            return;
        }
        let q = if word { self.word(p, right) } else { self.step(p, right) };
        if p != q {
            self.change(p.0 == q.0 && !word);
            self.remove(p.min(q), p.max(q));
        }
    }

    // ---------------------------------------------------------- mise en forme

    /// Paragraphes touchés par la sélection.
    fn touched(&self) -> std::ops::RangeInclusive<usize> {
        let (a, z) = self.range();
        a.0..=z.0
    }
    /// Morceaux de texte sélectionnés : paragraphe, début, fin.
    fn spans(&self) -> Vec<(usize, usize, usize)> {
        let (a, z) = self.range();
        let all = (a.0..=z.0).map(|b| {
            let n = self.blocks[b].text.len();
            (b, if b == a.0 { a.1 } else { 0 }, if b == z.0 { z.1 } else { n })
        });
        all.filter(|s| s.1 < s.2).collect()
    }

    /// Outil en vigueur à l'endroit du curseur.
    pub fn active(&self, t: Tool) -> bool {
        let kind = self.blocks[self.range().0.0].kind;
        match t {
            Tool::Style(f) => {
                let spans = self.spans();
                if spans.is_empty() {
                    return self.pen.unwrap_or_else(|| self.style_at(self.caret)) & f != 0;
                }
                spans.iter().all(|&(b, i, j)| self.blocks[b].style[i..j].iter().all(|s| s & f != 0))
            }
            Tool::H1 => kind == Kind::H1,
            Tool::H2 => kind == Kind::H2,
            Tool::Ul => kind == Kind::Ul,
            Tool::Ol => kind == Kind::Ol,
            Tool::Check => matches!(kind, Kind::Check(_)),
            Tool::Quote => kind == Kind::Quote,
            Tool::Clear => false,
        }
    }

    pub fn apply(&mut self, t: Tool) {
        let on = self.active(t);
        match t {
            Tool::Style(f) if !self.selected() => {
                let s = self.pen.unwrap_or_else(|| self.style_at(self.caret));
                self.pen = Some(s ^ f);
            }
            Tool::Style(f) => {
                self.change(false);
                for (b, i, j) in self.spans() {
                    let block = &mut self.blocks[b];
                    block.style[i..j].iter_mut().for_each(|s| *s = if on { *s & !f } else { *s | f });
                    block.laid = None;
                }
            }
            Tool::Clear => {
                self.change(false);
                for (b, i, j) in self.spans() {
                    self.blocks[b].style[i..j].fill(0);
                }
                self.pen = Some(0);
                for b in self.touched() {
                    let block = &mut self.blocks[b];
                    if !block.kind.list() {
                        block.kind = Kind::P;
                    }
                    block.laid = None;
                }
            }
            _ => {
                self.change(false);
                self.set_kind(t);
            }
        }
    }

    /// Change la sorte des paragraphes choisis ; s'ils l'ont déjà, ils redeviennent du texte.
    fn set_kind(&mut self, t: Tool) {
        let want = match t {
            Tool::H1 => Kind::H1,
            Tool::H2 => Kind::H2,
            Tool::Ul => Kind::Ul,
            Tool::Ol => Kind::Ol,
            Tool::Check => Kind::Check(false),
            _ => Kind::Quote,
        };
        let on = self.touched().all(|b| self.blocks[b].kind.same(want));
        for b in self.touched() {
            let block = &mut self.blocks[b];
            if on || !block.kind.same(want) {
                block.kind = if on { Kind::P } else { want };
            }
            block.laid = None;
        }
    }

    pub fn toggle_check(&mut self, b: usize) {
        if let Some(Kind::Check(done)) = self.blocks.get(b).map(|b| b.kind) {
            self.change(false);
            self.blocks[b].kind = Kind::Check(!done);
            self.blocks[b].laid = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round(html: &str) -> String {
        to_html(&parse(html))
    }
    fn typed(d: &mut Doc, t: &str) {
        t.encode_utf16().for_each(|c| d.insert(c));
    }

    #[test]
    fn collage_enorme() {
        let t = std::time::Instant::now();
        let text = |b: Vec<Block>| b.iter().map(|b| String::from_utf16_lossy(&b.text)).collect::<String>();
        assert_eq!(text(parse(&("<script>é</SCRIPT>".repeat(30_000) + "fin"))), "fin");
        assert!(text(parse(&("<b>".repeat(100_000) + "fin"))).ends_with("fin"));
        assert_eq!(text(parse(&"&".repeat(100_000))).len(), 100_000);
        assert!(t.elapsed().as_secs() < 5, "{:?}", t.elapsed());
    }

    #[test]
    fn lignes_a_marqueurs() {
        let html = "<h1>Titre <b>gras</b></h1><p>Du <mark><b>surligné</b></mark> 🌞 &amp; fin</p><ul data-check=\"\"><li>lait</li>\
<li class=\"done\"><i>pain</i></li></ul><ol><li>un</li><li>deux</li></ol><ul><li>puce</li></ul><h2>x</h2><blockquote>cité</blockquote>\
<p><br></p><p>fin</p>";
        let (text, style) = to_marked(&parse(html));
        let shown = "# Titre gras\nDu surligné 🌞 & fin\n☐ lait\n☑ pain\n1. un\n2. deux\n• puce\n## x\n> cité\n\nfin";
        assert_eq!(String::from_utf16_lossy(&text), shown);
        assert_eq!((text.len(), style[8], style[16]), (style.len(), BOLD, MARK | BOLD));
        assert_eq!(to_html(&from_marked(&text, &style)), html);
        let len = |s: &str| marker(&s.encode_utf16().collect::<Vec<_>>()).1;
        assert_eq!(["12. a", "- a", "☑ a", "1.a", "#a", ""].map(len), [4, 2, 2, 0, 0, 0]);
    }

    #[test]
    fn html_inchange_a_l_aller_retour() {
        for h in [
            "<h1>Titre</h1><p>Du <b>gras</b> et <mark><b>surligné</b></mark></p>",
            "<ul data-check=\"\"><li class=\"done\">a</li><li>b</li></ul><ol><li>un</li></ol><ul><li>c</li></ul>",
            "<p><br></p><blockquote>x &lt; y &amp; z<br>suite</blockquote>",
            "<p>a &nbsp;b&nbsp;</p>",
            "<p>a<br><br></p><p>émoji 🎉</p>",
        ] {
            assert_eq!(round(h), h);
        }
    }

    #[test]
    fn html_etranger_nettoye() {
        assert_eq!(round("bonjour <em>toi</em><script>alert(1)</script>"), "<p>bonjour <i>toi</i></p>");
        assert_eq!(round("<div><p>a</p><p></p></div>\n  <h3 id=x>b</h3>"), "<p>a</p><h2>b</h2>");
        assert_eq!(round("<span style=\"background-color: rgba(255, 214, 90, 0.38);\">m</span>"), "<p><mark>m</mark></p>");
        assert_eq!(round("<b style='background-color: transparent'>m</b>"), "<p><b>m</b></p>");
        assert_eq!(round("<blockquote><p>a</p><p>b</p></blockquote>"), "<blockquote>a</blockquote><blockquote>b</blockquote>");
        assert_eq!(round("a < b &eacute;"), "<p>a &lt; b &amp;eacute;</p>");
        // Entrées tronquées : jamais de panique.
        for h in ["<", "<p", "&", "<p style=", "<!-- x", "</", "<p =\"a\">x", "<b / / >é</b>", "<ul é='"] {
            parse(h);
        }
    }

    #[test]
    fn apercu_des_cartes() {
        let b = parse("<p>a</p><ul data-check><li class=done>b</li><li>c</li></ul><ol><li>d</li><li>e</li></ol><p><br></p>");
        assert_eq!(lines(&b), ["a", "☑ b", "☐ c", "1. d", "2. e"]);
    }

    #[test]
    fn listes_et_titres_au_clavier() {
        let mut d = Doc::new("");
        typed(&mut d, "# Titre");
        d.enter(false);
        typed(&mut d, "- un");
        d.enter(false);
        typed(&mut d, "deux");
        d.enter(false);
        d.enter(false); // une ligne vide sort de la liste
        typed(&mut d, "fin");
        assert_eq!(d.html(), "<h1>Titre</h1><ul><li>un</li><li>deux</li></ul><p>fin</p>");
        d.go((1, 0), false);
        d.delete(false, false);
        assert_eq!(d.html(), "<h1>Titre</h1><p>un</p><ul><li>deux</li></ul><p>fin</p>");
        d.delete(false, false);
        assert_eq!(d.html(), "<h1>Titreun</h1><ul><li>deux</li></ul><p>fin</p>");
    }

    #[test]
    fn mise_en_forme() {
        let mut d = Doc::new("<p>un deux</p><p>trois</p>");
        d.go((0, 3), false);
        d.go((1, 2), true);
        d.apply(Tool::Style(BOLD));
        assert_eq!(d.html(), "<p>un <b>deux</b></p><p><b>tr</b>ois</p>");
        assert!(d.active(Tool::Style(BOLD)));
        d.apply(Tool::Style(BOLD));
        assert_eq!(d.html(), "<p>un deux</p><p>trois</p>");
        d.apply(Tool::Check);
        d.toggle_check(1);
        assert_eq!(d.html(), "<ul data-check=\"\"><li>un deux</li><li class=\"done\">trois</li></ul>");
        // Sans sélection : le style vaut pour la suite.
        let mut d = Doc::new("<p>a</p>");
        d.apply(Tool::Style(ITALIC));
        typed(&mut d, "bc");
        d.apply(Tool::Style(ITALIC));
        typed(&mut d, "d");
        assert_eq!(d.html(), "<p>a<i>bc</i>d</p>");
    }

    #[test]
    fn annuler_et_refaire() {
        let mut d = Doc::new("<p>a</p>");
        typed(&mut d, "bcd");
        d.enter(false);
        d.undo(false);
        assert_eq!(d.html(), "<p>abcd</p>");
        d.undo(false); // toute la frappe d'un coup
        assert_eq!(d.html(), "<p>a</p>");
        d.undo(true);
        d.undo(true);
        assert_eq!(d.html(), "<p>abcd</p><p><br></p>");
        d.select_all();
        typed(&mut d, "x");
        assert_eq!(d.html(), "<p>x</p>");
    }

    #[test]
    fn coller_et_couper() {
        let mut d = Doc::new("<ul><li>ab</li></ul>");
        d.go((0, 1), false);
        d.paste(&"1\r\n2".encode_utf16().collect::<Vec<_>>());
        assert_eq!(d.html(), "<ul><li>a1</li><li>2b</li></ul>");
        d.select_all();
        assert_eq!(String::from_utf16_lossy(&d.selection()), "a1\n2b");
        d.delete(true, false);
        assert_eq!(d.html(), "<ul><li><br></li></ul>");
        d.delete(false, false);
        assert_eq!(d.html(), "");
        typed(&mut d, "🎉");
        d.delete(false, false);
        assert!(d.blank());
    }

    #[test]
    fn mots() {
        let mut d = Doc::new("<p>un deux trois</p>");
        assert_eq!(d.word((0, 0), true), (0, 3));
        assert_eq!(d.word((0, 8), false), (0, 3));
        d.select_word((0, 4));
        assert_eq!(d.range(), ((0, 3), (0, 7)));
        d.go((0, 8), false);
        d.delete(false, true);
        assert_eq!(d.html(), "<p>un trois</p>");
    }
}

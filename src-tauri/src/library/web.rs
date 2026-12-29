//! A web page and a sheet of comma-separated values, read into blocks.

use super::extract::Block;

fn entity(name: &str) -> Option<char> {
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "rsquo" => '’',
        "lsquo" => '‘',
        "ldquo" => '“',
        "rdquo" => '”',
        _ => {
            let n = name.strip_prefix('#')?;
            let code = match n.strip_prefix(['x', 'X']) {
                Some(h) => u32::from_str_radix(h, 16).ok()?,
                None => n.parse().ok()?,
            };
            char::from_u32(code).map(|c| if c == '\u{a0}' { ' ' } else { c })?
        }
    })
}

fn unescaped(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let named = rest
            .bytes()
            .take(11)
            .position(|b| b == b';')
            .and_then(|e| Some((entity(&rest[1..e])?, e)));
        match named {
            Some((c, e)) => {
                out.push(c);
                rest = &rest[e + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out + rest
}

#[derive(Default)]
struct Page {
    out: Vec<Block>,
    text: String,
    pre: usize,
    /// The lists open: the next number of a numbered one.
    lists: Vec<Option<u32>>,
    rows: Option<Vec<Vec<String>>>,
    in_cell: bool,
}

impl Page {
    fn flush(&mut self) {
        if self.in_cell {
            self.text.push(' ');
            return;
        }
        let t = std::mem::take(&mut self.text);
        if self.pre > 0 {
            for l in t.lines().filter(|l| !l.trim().is_empty()) {
                self.out.push(Block::Para {
                    text: l.trim_end().to_string(),
                    mono: true,
                });
            }
            return;
        }
        let text = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            self.out.push(Block::Para { text, mono: false });
        }
    }

    fn close_cell(&mut self) {
        if !self.in_cell {
            return;
        }
        self.in_cell = false;
        let t = std::mem::take(&mut self.text);
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if let Some(r) = self.rows.as_mut().and_then(|r| r.last_mut()) {
            r.push(t);
        }
    }

    fn tag(&mut self, name: &str, closes: bool) {
        match (name, closes) {
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) if !self.in_cell => self.flush(),
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) if !self.in_cell => {
                let t = std::mem::take(&mut self.text);
                let text = t.split_whitespace().collect::<Vec<_>>().join(" ");
                if !text.is_empty() {
                    self.out.push(Block::Heading {
                        level: name.as_bytes()[1] - b'0',
                        text,
                    });
                }
            }
            ("pre", false) if !self.in_cell => {
                self.flush();
                self.pre += 1;
            }
            ("pre", true) if self.pre > 0 => {
                self.flush();
                self.pre -= 1;
            }
            ("ul" | "ol", false) => {
                self.flush();
                self.lists.push((name == "ol").then_some(1));
            }
            ("ul" | "ol", true) => {
                self.flush();
                self.lists.pop();
            }
            ("li", false) => {
                self.flush();
                if let Some(Some(n)) = self.lists.last_mut() {
                    self.text.push_str(&format!("{n}. "));
                    *n += 1;
                }
            }
            ("br", _) => self.text.push(if self.pre > 0 { '\n' } else { ' ' }),
            ("table", false) if self.rows.is_none() => {
                self.flush();
                self.rows = Some(Vec::new());
            }
            ("table", true) => {
                self.close_cell();
                if let Some(mut rows) = self.rows.take() {
                    rows.retain(|r| !r.is_empty());
                    if !rows.is_empty() {
                        self.out.push(Block::Table { rows });
                    }
                }
            }
            ("tr", false) => {
                self.close_cell();
                if let Some(r) = &mut self.rows {
                    r.push(Vec::new());
                }
            }
            ("td" | "th", false) => {
                self.close_cell();
                if let Some(r) = &mut self.rows {
                    if r.is_empty() {
                        r.push(Vec::new());
                    }
                    self.text.clear();
                    self.in_cell = true;
                }
            }
            ("td" | "th", true) => self.close_cell(),
            ("p" | "div" | "li" | "section" | "article" | "blockquote" | "dt" | "dd" | "hr", _)
                if self.pre == 0 =>
            {
                self.flush()
            }
            _ => {}
        }
    }
}

/// What is not text on a page.
const SKIPPED: &[&str] = &["script", "style", "head", "noscript", "svg", "template"];

pub fn html(src: &str) -> Vec<Block> {
    // Compared without case; the same length, so places in one hold in the
    // other.
    let lower = src.to_ascii_lowercase();
    let mut p = Page::default();
    let mut at = 0;
    while at < src.len() {
        let Some(open) = src[at..].find('<').map(|i| at + i) else {
            p.text.push_str(&unescaped(&src[at..]));
            break;
        };
        p.text.push_str(&unescaped(&src[at..open]));
        if src[open..].starts_with("<!--") {
            at = src[open..].find("-->").map_or(src.len(), |i| open + i + 3);
            continue;
        }
        let begins = src[open + 1..]
            .starts_with(|c: char| c.is_ascii_alphabetic() || c == '/' || c == '!' || c == '?');
        if !begins {
            p.text.push('<');
            at = open + 1;
            continue;
        }
        let end = src[open..].find('>').map_or(src.len(), |i| open + i + 1);
        let inside = lower[open + 1..end].trim_end_matches('>');
        let closes = inside.starts_with('/');
        let name: String = inside
            .trim_start_matches('/')
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        at = end;
        if !closes && SKIPPED.contains(&name.as_str()) {
            let last = format!("</{name}");
            at = lower[end..]
                .find(&last)
                .and_then(|i| lower[end + i..].find('>').map(|j| end + i + j + 1))
                .unwrap_or(src.len());
            continue;
        }
        p.tag(&name, closes);
    }
    p.close_cell();
    p.flush();
    p.out
}

/// One table: the separator is the one its first line uses most, unless
/// given.
pub fn csv(src: &str, separator: Option<char>) -> Vec<Block> {
    let first = src.lines().next().unwrap_or_default();
    let sep = separator.unwrap_or_else(|| {
        [',', ';', '\t']
            .into_iter()
            .max_by_key(|c| (first.matches(*c).count(), *c == ','))
            .unwrap_or(',')
    });
    let mut rows = vec![vec![String::new()]];
    let mut quoted = false;
    let mut chars = src.chars().peekable();
    while let Some(c) = chars.next() {
        let row = rows.last_mut().expect("there is always a row");
        let cell = row.last_mut().expect("there is always a cell");
        match c {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                cell.push('"');
            }
            '"' if quoted => quoted = false,
            '"' if cell.is_empty() => quoted = true,
            '\n' if !quoted => rows.push(vec![String::new()]),
            '\r' if !quoted => {}
            '\n' => cell.push(' '),
            c if c == sep && !quoted => row.push(String::new()),
            c => cell.push(c),
        }
    }
    rows.iter_mut()
        .flatten()
        .for_each(|c| *c = c.trim().to_string());
    rows.retain(|r| r.iter().any(|c| !c.is_empty()));
    if rows.is_empty() {
        Vec::new()
    } else {
        vec![Block::Table { rows }]
    }
}

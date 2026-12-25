//! A JSON reply read exactly as the Python reader of versions up to
//! 2.31.0 read it, so that a reply reads the same whichever version
//! collected it: by Python 3.12's `json.loads` (its C scanner, `_json.c`)
//! with that reader's own hooks (no NaN or Infinity, every number within a
//! double, every string valid Unicode, nesting no deeper than
//! [`MAX_DEPTH`]), then written back by `json.dumps` on its reply line and
//! read from that line by the collector.
//!
//! Both the value and the error are the Python reader's: a reply that is
//! not JSON fails with Python's own message and line (`json: Expecting ','
//! delimiter at line 3`), a number is the one Python's `float` or `int`
//! makes of it and its `repr` carries back, an object keeps its first key's
//! place and its last key's value. The scanner below follows `_json.c`
//! step for step; the session conformance suite holds it to the Python
//! reader's answers, written down, on every reply fixture and on generated
//! broken JSON.

use std::collections::HashMap;

use serde_json::{Map, Number, Value};

/// How deep arrays and objects may nest: the Python reader's limit.
pub(crate) const MAX_DEPTH: usize = 100;

/// Python's C recursion left to the scanner in the Python reader, measured
/// through its own `parse` (Python 3.12 on Linux): an array or object
/// opened past it is a `RecursionError`, which that reader reported as
/// nesting past [`MAX_DEPTH`]. What the scanner calls from inside the
/// containers takes more: one of the reader's hooks (a number, a constant)
/// two levels, an error it raises (`JSONDecodeError`, built by Python
/// code) three. Below this, a syntax error deep inside is reported as that error,
/// as Python reports it.
const RECURSION: usize = 9993;

/// A value as Python holds it after `json.loads`.
enum Py {
    Null,
    Bool(bool),
    /// An int, as `str(int)` writes it.
    Int(String),
    Float(f64),
    /// Code points, an unpaired surrogate escape among them if the reply
    /// had one.
    Str(Vec<u32>),
    List(Vec<Py>),
    /// Keys in their first place, each with its last value: `dict(pairs)`.
    Dict(Vec<(Vec<u32>, Py)>),
    /// An array or object nested past [`MAX_DEPTH`], its contents dropped.
    Deep,
}

/// A container being read: its items so far, and for an object the key
/// whose value comes next.
enum Open {
    List(Vec<Py>),
    /// The pairs, where each key is in them, and the pending key.
    Dict(Vec<(Vec<u32>, Py)>, HashMap<Vec<u32>, usize>, Vec<u32>),
}

/// Why the scan stopped.
enum Stop {
    /// `StopIteration(idx)`: no value starts here. Reported as "Expecting
    /// value" at `idx`.
    Nothing(usize),
    /// A `JSONDecodeError`: its message and position.
    Decode(&'static str, usize),
    /// A `ParseError` one of the Python reader's hooks raised, its message whole.
    Hook(String),
    /// A `RecursionError`.
    Deep,
}

/// An error raised `level` containers deep: past [`RECURSION`] raising
/// it is itself a `RecursionError`. A missing value
/// is raised as `StopIteration` in C and reported at the top, at no cost.
fn deeper(stop: Stop, level: usize) -> Stop {
    match stop {
        Stop::Decode(..) if level + 3 > RECURSION => Stop::Deep,
        Stop::Hook(_) if level + 2 > RECURSION => Stop::Deep,
        other => other,
    }
}

struct Scanner<'a> {
    s: &'a [char],
}

fn is_ws(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r')
}

impl Scanner<'_> {
    fn len(&self) -> usize {
        self.s.len()
    }

    fn at(&self, i: usize) -> Option<char> {
        self.s.get(i).copied()
    }

    fn skip_ws(&self, mut i: usize) -> usize {
        while self.at(i).is_some_and(is_ws) {
            i += 1;
        }
        i
    }

    fn word(&self, i: usize, w: &str) -> bool {
        w.chars()
            .enumerate()
            .all(|(k, c)| self.at(i + k) == Some(c))
    }

    /// `scan_once_unicode`, with `_parse_object_unicode` and
    /// `_parse_array_unicode` unrolled onto a stack of open containers, so
    /// that a reply nested thousands deep is followed as Python follows it
    /// without this thread's stack following it too. A container past
    /// [`MAX_DEPTH`] is kept only as [`Py::Deep`]: it is refused whatever
    /// it holds.
    fn document(&self, idx: usize) -> Result<(Py, usize), Stop> {
        let mut open: Vec<Open> = Vec::new();
        let mut idx = idx;
        loop {
            // A value starts at `idx`.
            let (mut value, mut end) = match self.at(idx) {
                Some('{') => {
                    if open.len() + 1 > RECURSION {
                        return Err(Stop::Deep);
                    }
                    let i = self.skip_ws(idx + 1);
                    if self.at(i) == Some('}') {
                        (Py::Dict(Vec::new()), i + 1)
                    } else {
                        let (key, i) = self.key(i).map_err(|e| deeper(e, open.len() + 1))?;
                        open.push(Open::Dict(Vec::new(), HashMap::new(), key));
                        idx = i;
                        continue;
                    }
                }
                Some('[') => {
                    if open.len() + 1 > RECURSION {
                        return Err(Stop::Deep);
                    }
                    let i = self.skip_ws(idx + 1);
                    if self.at(i) == Some(']') {
                        (Py::List(Vec::new()), i + 1)
                    } else {
                        open.push(Open::List(Vec::new()));
                        idx = i;
                        continue;
                    }
                }
                _ => {
                    let scalar = self.scalar(idx).map_err(|e| deeper(e, open.len()))?;
                    // A number went through one of the Python reader's
                    // hooks, a Python call.
                    if matches!(scalar.0, Py::Int(_) | Py::Float(_)) && open.len() + 2 > RECURSION {
                        return Err(Stop::Deep);
                    }
                    scalar
                }
            };
            // A value ended at `end`: it goes into the container it is in,
            // and each container it closes into the one around it.
            loop {
                let level = open.len();
                let Some(top) = open.last_mut() else {
                    return Ok((value, end));
                };
                // The value is at `level + 1`; one past the limit is kept as a marker.
                if level + 1 > MAX_DEPTH && matches!(value, Py::List(_) | Py::Dict(..)) {
                    value = Py::Deep;
                }
                let i = self.skip_ws(end);
                match top {
                    Open::List(items) => {
                        items.push(value);
                        match self.at(i) {
                            Some(']') => {
                                let Some(Open::List(items)) = open.pop() else {
                                    unreachable!()
                                };
                                value = Py::List(items);
                                end = i + 1;
                            }
                            Some(',') => {
                                idx = self.skip_ws(i + 1);
                                break;
                            }
                            _ => {
                                return Err(deeper(
                                    Stop::Decode("Expecting ',' delimiter", i),
                                    level,
                                ))
                            }
                        }
                    }
                    Open::Dict(pairs, at, key) => {
                        let key = std::mem::take(key);
                        match at.get(&key) {
                            Some(&n) => pairs[n].1 = value,
                            None => {
                                at.insert(key.clone(), pairs.len());
                                pairs.push((key, value));
                            }
                        }
                        match self.at(i) {
                            Some('}') => {
                                let Some(Open::Dict(pairs, ..)) = open.pop() else {
                                    unreachable!()
                                };
                                value = Py::Dict(pairs);
                                end = i + 1;
                            }
                            Some(',') => {
                                let (next_key, j) = self
                                    .key(self.skip_ws(i + 1))
                                    .map_err(|e| deeper(e, level))?;
                                if let Some(Open::Dict(_, _, key)) = open.last_mut() {
                                    *key = next_key;
                                }
                                idx = j;
                                break;
                            }
                            _ => {
                                return Err(deeper(
                                    Stop::Decode("Expecting ',' delimiter", i),
                                    level,
                                ))
                            }
                        }
                    }
                }
            }
        }
    }

    /// An object's key, its `:` and the white space after it: the index
    /// where its value starts.
    fn key(&self, idx: usize) -> Result<(Vec<u32>, usize), Stop> {
        if self.at(idx) != Some('"') {
            return Err(Stop::Decode(
                "Expecting property name enclosed in double quotes",
                idx,
            ));
        }
        let (key, next) = self.string(idx + 1)?;
        let i = self.skip_ws(next);
        if self.at(i) != Some(':') {
            return Err(Stop::Decode("Expecting ':' delimiter", i));
        }
        Ok((key, self.skip_ws(i + 1)))
    }

    /// A value that is not an object or an array.
    fn scalar(&self, idx: usize) -> Result<(Py, usize), Stop> {
        let len = self.len();
        let Some(c) = self.at(idx) else {
            return Err(Stop::Nothing(idx));
        };
        match c {
            '"' => return self.string(idx + 1).map(|(s, end)| (Py::Str(s), end)),
            'n' if idx + 3 < len && self.word(idx, "null") => return Ok((Py::Null, idx + 4)),
            't' if idx + 3 < len && self.word(idx, "true") => return Ok((Py::Bool(true), idx + 4)),
            'f' if idx + 4 < len && self.word(idx, "false") => {
                return Ok((Py::Bool(false), idx + 5))
            }
            'N' if idx + 2 < len && self.word(idx, "NaN") => {
                return Err(Stop::Hook("json: NaN is not a JSON value".into()))
            }
            'I' if idx + 7 < len && self.word(idx, "Infinity") => {
                return Err(Stop::Hook("json: Infinity is not a JSON value".into()))
            }
            '-' if idx + 8 < len && self.word(idx, "-Infinity") => {
                return Err(Stop::Hook("json: -Infinity is not a JSON value".into()))
            }
            _ => {}
        }
        self.number(idx)
    }

    /// `_match_number_unicode`, then the Python reader's `_finite_float` or `_finite_int`.
    fn number(&self, start: usize) -> Result<(Py, usize), Stop> {
        let end_idx = self.len() as isize - 1;
        let digit = |i: usize| self.at(i).is_some_and(|c| c.is_ascii_digit());
        let mut idx = start;
        if self.at(idx) == Some('-') {
            idx += 1;
            if idx as isize > end_idx {
                return Err(Stop::Nothing(start));
            }
        }
        match self.at(idx) {
            Some('1'..='9') => {
                idx += 1;
                while digit(idx) {
                    idx += 1;
                }
            }
            Some('0') => idx += 1,
            _ => return Err(Stop::Nothing(start)),
        }
        let mut is_float = false;
        if (idx as isize) < end_idx && self.at(idx) == Some('.') && digit(idx + 1) {
            is_float = true;
            idx += 2;
            while digit(idx) {
                idx += 1;
            }
        }
        if (idx as isize) < end_idx && matches!(self.at(idx), Some('e' | 'E')) {
            let e_start = idx;
            idx += 1;
            if (idx as isize) < end_idx && matches!(self.at(idx), Some('-' | '+')) {
                idx += 1;
            }
            while digit(idx) {
                idx += 1;
            }
            if digit(idx - 1) {
                is_float = true;
            } else {
                idx = e_start;
            }
        }
        let text: String = self.s[start..idx].iter().collect();
        // `float(text)`, which both hooks ask first: Rust's parse rounds
        // as Python's does, and overflows to infinity as it does.
        let value: f64 = text.parse().unwrap_or(f64::INFINITY);
        if !value.is_finite() {
            let head: String = text.chars().take(40).collect();
            return Err(Stop::Hook(format!("json: number {head} is out of range")));
        }
        if is_float {
            return Ok((Py::Float(value), idx));
        }
        // `int(text)`: JSON allows no leading zeros, so the text is the
        // int's own but for `-0`, which is 0.
        let int = if text == "-0" { "0".to_string() } else { text };
        Ok((Py::Int(int), idx))
    }

    /// `scanstring_unicode`, strict. `end` is the index after the opening quote.
    fn string(&self, end: usize) -> Result<(Vec<u32>, usize), Stop> {
        let len = self.len();
        let begin = end - 1;
        let mut out = Vec::new();
        let mut end = end;
        loop {
            let mut next = end;
            let mut c = '\0';
            while next < len {
                c = self.s[next];
                if c == '"' || c == '\\' {
                    break;
                }
                if (c as u32) <= 0x1f {
                    return Err(Stop::Decode("Invalid control character at", next));
                }
                out.push(c as u32);
                next += 1;
            }
            if next >= len || !(c == '"' || c == '\\') {
                return Err(Stop::Decode("Unterminated string starting at", begin));
            }
            next += 1;
            if c == '"' {
                return Ok((out, next));
            }
            if next == len {
                return Err(Stop::Decode("Unterminated string starting at", begin));
            }
            let e = self.s[next];
            if e != 'u' {
                end = next + 1;
                let ch = match e {
                    '"' => '"',
                    '\\' => '\\',
                    '/' => '/',
                    'b' => '\u{8}',
                    'f' => '\u{c}',
                    'n' => '\n',
                    'r' => '\r',
                    't' => '\t',
                    _ => return Err(Stop::Decode("Invalid \\escape", end - 2)),
                };
                out.push(ch as u32);
                continue;
            }
            next += 1;
            end = next + 4;
            if end >= len {
                return Err(Stop::Decode("Invalid \\uXXXX escape", next - 1));
            }
            let hex = |from: usize, to: usize| -> Result<u32, Stop> {
                let mut v = 0u32;
                for c in &self.s[from..to] {
                    let d = c
                        .to_digit(16)
                        .ok_or(Stop::Decode("Invalid \\uXXXX escape", to - 5))?;
                    v = (v << 4) | d;
                }
                Ok(v)
            };
            let mut u = hex(next, end)?;
            next = end;
            if (0xd800..=0xdbff).contains(&u)
                && end + 6 < len
                && self.s[next] == '\\'
                && self.s[next + 1] == 'u'
            {
                end += 6;
                let low = hex(next + 2, end)?;
                if (0xdc00..=0xdfff).contains(&low) {
                    u = 0x10000 + (((u - 0xd800) << 10) | (low - 0xdc00));
                } else {
                    end -= 6;
                }
            }
            out.push(u);
        }
    }
}

/// The Python reader's `_carriable`: every string valid Unicode, nesting no
/// deeper than [`MAX_DEPTH`], checked in the order Python walks the value.
fn carriable(v: &Py, depth: usize) -> Result<(), String> {
    let valid = |s: &[u32]| {
        if s.iter().any(|c| (0xd800..=0xdfff).contains(c)) {
            Err("json: a string holds an unpaired surrogate escape".to_string())
        } else {
            Ok(())
        }
    };
    match v {
        Py::Str(s) => valid(s),
        Py::Deep => Err(format!("json: nested deeper than {MAX_DEPTH} levels")),
        Py::List(items) => {
            if depth + 1 > MAX_DEPTH {
                return Err(format!("json: nested deeper than {MAX_DEPTH} levels"));
            }
            items.iter().try_for_each(|i| carriable(i, depth + 1))
        }
        Py::Dict(pairs) => {
            if depth + 1 > MAX_DEPTH {
                return Err(format!("json: nested deeper than {MAX_DEPTH} levels"));
            }
            pairs.iter().try_for_each(|(k, v)| {
                valid(k)?;
                carriable(v, depth + 1)
            })
        }
        _ => Ok(()),
    }
}

/// Python's `repr` of a float, as `json.dumps` writes it: the shortest
/// digits that read back to it, positional from 1e-4 up to 1e16, with an
/// exponent of at least two digits otherwise.
fn float_repr(f: f64) -> String {
    let sci = format!("{:e}", f.abs());
    let (mantissa, exp) = sci.split_once('e').unwrap_or((&sci, "0"));
    let exp: i32 = exp.parse().unwrap_or(0);
    let digits: String = mantissa.chars().filter(char::is_ascii_digit).collect();
    let sign = if f.is_sign_negative() { "-" } else { "" };
    if (-4..16).contains(&exp) {
        if exp >= 0 {
            let point = exp as usize + 1;
            let (int, frac) = if digits.len() > point {
                (digits[..point].to_string(), digits[point..].to_string())
            } else {
                (
                    format!("{digits}{}", "0".repeat(point - digits.len())),
                    "0".to_string(),
                )
            };
            format!("{sign}{int}.{frac}")
        } else {
            format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize))
        }
    } else {
        let rest = if digits.len() > 1 {
            format!(".{}", &digits[1..])
        } else {
            String::new()
        };
        let e_sign = if exp < 0 { '-' } else { '+' };
        format!("{sign}{}{rest}e{e_sign}{:02}", &digits[..1], exp.abs())
    }
}

/// The value as the collector read it back from the Python reader's line.
fn to_value(v: Py) -> Value {
    match v {
        Py::Null | Py::Deep => Value::Null,
        Py::Bool(b) => Value::Bool(b),
        // The line's digits, read as serde_json reads any number.
        Py::Int(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
        Py::Float(f) => serde_json::from_str(&float_repr(f)).unwrap_or_else(|_| {
            Number::from_f64(f)
                .map(Value::Number)
                .unwrap_or(Value::Null)
        }),
        Py::Str(s) => Value::String(code_points(&s)),
        Py::List(items) => Value::Array(items.into_iter().map(to_value).collect()),
        Py::Dict(pairs) => {
            let mut map = Map::new();
            for (k, v) in pairs {
                map.insert(code_points(&k), to_value(v));
            }
            Value::Object(map)
        }
    }
}

fn code_points(s: &[u32]) -> String {
    s.iter().filter_map(|c| char::from_u32(*c)).collect()
}

/// `json.loads(raw)` with the Python reader's hooks and checks, as the
/// value the collector read back, or that reader's error (`json: …`).
pub(crate) fn loads(raw: &str) -> Result<Value, String> {
    if raw.starts_with('\u{feff}') {
        return Err("json: Unexpected UTF-8 BOM (decode using utf-8-sig) at line 1".into());
    }
    let chars: Vec<char> = raw.chars().collect();
    let scanner = Scanner { s: &chars };
    let line = |pos: usize| {
        chars[..pos.min(chars.len())]
            .iter()
            .filter(|c| **c == '\n')
            .count()
            + 1
    };
    let fail = |stop: Stop| match stop {
        Stop::Nothing(pos) => format!("json: Expecting value at line {}", line(pos)),
        Stop::Decode(msg, pos) => format!("json: {msg} at line {}", line(pos)),
        Stop::Hook(msg) => msg,
        Stop::Deep => format!("json: nested deeper than {MAX_DEPTH} levels"),
    };
    let start = scanner.skip_ws(0);
    let (value, end) = scanner.document(start).map_err(fail)?;
    let end = scanner.skip_ws(end);
    if end != chars.len() {
        return Err(format!("json: Extra data at line {}", line(end)));
    }
    carriable(&value, 0)?;
    Ok(to_value(value))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn python_s_messages_and_lines() {
        assert_eq!(
            loads("show version"),
            Err("json: Expecting value at line 1".into())
        );
        assert_eq!(
            loads("{\n  \"a\": 1\n  \"b\": 2\n}"),
            Err("json: Expecting ',' delimiter at line 3".into())
        );
        assert_eq!(
            loads("{\"a\" 1}"),
            Err("json: Expecting ':' delimiter at line 1".into())
        );
        assert_eq!(
            loads("{'a': 1}"),
            Err("json: Expecting property name enclosed in double quotes at line 1".into())
        );
        assert_eq!(
            loads("[1, 2,]"),
            Err("json: Expecting value at line 1".into())
        );
        assert_eq!(
            loads("{\"a\": 1} trailing"),
            Err("json: Extra data at line 1".into())
        );
        assert_eq!(
            loads("\"abc"),
            Err("json: Unterminated string starting at at line 1".into()),
            "Python's message ends in `at`, and the Python reader added its own"
        );
        assert_eq!(
            loads("\"a\tb\""),
            Err("json: Invalid control character at at line 1".into())
        );
        assert_eq!(
            loads("\"\\x\""),
            Err("json: Invalid \\escape at line 1".into())
        );
        assert_eq!(
            loads("\"\\u12\""),
            Err("json: Invalid \\uXXXX escape at line 1".into())
        );
        assert_eq!(loads("[NaN]"), Err("json: NaN is not a JSON value".into()));
        assert_eq!(
            loads("1e400"),
            Err("json: number 1e400 is out of range".into())
        );
        assert_eq!(
            loads("[\"\\ud800\"]"),
            Err("json: a string holds an unpaired surrogate escape".into())
        );
        assert_eq!(
            loads(&format!("{}{}", "[".repeat(101), "]".repeat(101))),
            Err("json: nested deeper than 100 levels".into())
        );
    }

    #[test]
    fn values_as_the_python_reader_carried_them_back() {
        assert_eq!(
            loads("{\"a\": 1, \"b\": [true, null, -0, -0.0, 1e2, 0.1]}"),
            Ok(json!({"a": 1, "b": [true, null, 0, -0.0, 100.0, 0.1]}))
        );
        assert_eq!(loads("{\"a\": 1, \"a\": 2}"), Ok(json!({"a": 2})));
        assert_eq!(
            loads("{\"a\": \"\\ud800\", \"a\": 1}"),
            Ok(json!({"a": 1})),
            "the unpaired surrogate is gone before the string check"
        );
        assert_eq!(loads("\"\\ud83d\\ude00\""), Ok(json!("\u{1f600}")));
    }

    #[test]
    fn a_float_is_written_as_python_s_repr() {
        for (f, repr) in [
            (0.1, "0.1"),
            (100000.0, "100000.0"),
            (1e16, "1e+16"),
            (1e15, "1000000000000000.0"),
            (0.0001, "0.0001"),
            (0.00001, "1e-05"),
            (-0.0, "-0.0"),
            (1.5e-7, "1.5e-07"),
            (5e-324, "5e-324"),
            (1.7976931348623157e308, "1.7976931348623157e+308"),
            (123.456, "123.456"),
        ] {
            assert_eq!(float_repr(f), repr);
        }
    }
}

// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Data carried by the `sql` interface: an app's own schemas in the
//! Capsule's database, queried and changed with typed rows, and live
//! queries that push a fresh result whenever it changes.

use serde::{Deserialize, Serialize};

use crate::Bytes;

/// One SQL value. On the wire: `null`, `true`, `42`, `4.2`, `"text"`, or
/// `{"bytes":"<base64>"}`. A float is written with a decimal point or an
/// exponent (`1.0`, `1e+20`), so it reads back as a float.
///
/// Numbers are kept exact or refused, never rounded or replaced: a NaN or
/// infinite float does not encode (JSON has no form for it), and a whole
/// number from 2^63 up to 2^64 - 1 does not decode (it is not an `Int`,
/// and as a `Float` it would be rounded). A JSON reader takes a whole number
/// beyond that, or below -2^63, for a float, so it decodes as one; an
/// engine sends any number outside `Int`'s range as text.
#[derive(Debug, Clone, PartialEq)]
pub enum SqlValue {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes { bytes: Bytes },
}

/// The `{"bytes":"<base64>"}` form of [`SqlValue::Bytes`].
#[derive(Serialize, Deserialize)]
struct BytesForm<B> {
    bytes: B,
}

impl Serialize for SqlValue {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Null => serializer.serialize_unit(),
            Self::Bool(v) => serializer.serialize_bool(*v),
            Self::Int(v) => serializer.serialize_i64(*v),
            Self::Float(v) if !v.is_finite() => Err(serde::ser::Error::custom(
                "a NaN or infinite float has no form on the wire",
            )),
            Self::Float(v) => serializer.serialize_f64(*v),
            Self::Text(v) => serializer.serialize_str(v),
            Self::Bytes { bytes } => BytesForm { bytes }.serialize(serializer),
        }
    }
}

impl<'de> Deserialize<'de> for SqlValue {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(SqlValueVisitor)
    }
}

struct SqlValueVisitor;

impl<'de> serde::de::Visitor<'de> for SqlValueVisitor {
    type Value = SqlValue;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("null, a boolean, a number, a string or {\"bytes\":\"<base64>\"}")
    }

    fn visit_unit<E>(self) -> Result<SqlValue, E> {
        Ok(SqlValue::Null)
    }
    fn visit_none<E>(self) -> Result<SqlValue, E> {
        Ok(SqlValue::Null)
    }
    fn visit_bool<E>(self, v: bool) -> Result<SqlValue, E> {
        Ok(SqlValue::Bool(v))
    }
    fn visit_i64<E>(self, v: i64) -> Result<SqlValue, E> {
        Ok(SqlValue::Int(v))
    }
    fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<SqlValue, E> {
        i64::try_from(v)
            .map(SqlValue::Int)
            .map_err(|_| E::custom("an integer above the 64-bit signed range; send it as text"))
    }
    fn visit_f64<E>(self, v: f64) -> Result<SqlValue, E> {
        Ok(SqlValue::Float(v))
    }
    fn visit_str<E>(self, v: &str) -> Result<SqlValue, E> {
        Ok(SqlValue::Text(v.to_string()))
    }
    fn visit_string<E>(self, v: String) -> Result<SqlValue, E> {
        Ok(SqlValue::Text(v))
    }
    fn visit_map<A: serde::de::MapAccess<'de>>(self, map: A) -> Result<SqlValue, A::Error> {
        let form =
            BytesForm::<Bytes>::deserialize(serde::de::value::MapAccessDeserializer::new(map))?;
        Ok(SqlValue::Bytes { bytes: form.bytes })
    }
}

impl From<i64> for SqlValue {
    fn from(v: i64) -> Self {
        Self::Int(v)
    }
}
impl From<f64> for SqlValue {
    fn from(v: f64) -> Self {
        Self::Float(v)
    }
}
impl From<bool> for SqlValue {
    fn from(v: bool) -> Self {
        Self::Bool(v)
    }
}
impl From<&str> for SqlValue {
    fn from(v: &str) -> Self {
        Self::Text(v.to_string())
    }
}
impl From<String> for SqlValue {
    fn from(v: String) -> Self {
        Self::Text(v)
    }
}
impl From<Vec<u8>> for SqlValue {
    fn from(v: Vec<u8>) -> Self {
        Self::Bytes { bytes: Bytes(v) }
    }
}
impl<T: Into<SqlValue>> From<Option<T>> for SqlValue {
    fn from(v: Option<T>) -> Self {
        v.map_or(Self::Null, Into::into)
    }
}

/// A result column. `type` is the database's type name (`integer`, `text`,
/// `timestamp`, …), a string so a newer engine's types never fail to decode.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
}

/// A result set: columns, then rows of values in column order.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Rows {
    pub columns: Vec<Column>,
    pub rows: Vec<Vec<SqlValue>>,
}

impl Rows {
    /// The value in `row` under the column named `column`.
    pub fn get(&self, row: usize, column: &str) -> Option<&SqlValue> {
        let index = self.columns.iter().position(|c| c.name == column)?;
        self.rows.get(row)?.get(index)
    }
}

/// One statement of a `sql.batch`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Statement {
    pub sql: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub params: Vec<SqlValue>,
}

/// The same statement whatever its spacing: runs of whitespace become one
/// space. The testkit keys its scripted results by this.
pub fn normalize(sql: &str) -> String {
    sql.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Words that make a select-family statement more than a plain read
/// wherever they stand outside quotes and comments: a data-changing `with`
/// (`with gone as (delete ...) select ...`), `select ... into` (which
/// creates a table), a `for update` lock, and `explain analyze` (which runs
/// the statement).
const NOT_READ: &[&str] = &[
    "insert", "update", "delete", "merge", "into", "analyze", "analyse",
];

/// Where a `--` comment starting at `i` ends: at the next line break,
/// `\n` or `\r`.
fn line_end(b: &[u8], i: usize) -> usize {
    (b[i..].iter().position(|&c| c == b'\n' || c == b'\r')).map_or(b.len(), |n| i + n)
}

/// Where a number starting at `i` ends: `0x1f`, `0o17`, `0b101`, or digits
/// with an optional fraction and exponent, `_` between digits.
fn number_end(b: &[u8], mut i: usize) -> usize {
    let run = |mut i: usize, digit: fn(&u8) -> bool| {
        while b.get(i).is_some_and(|c| digit(c) || *c == b'_') {
            i += 1;
        }
        i
    };
    let radix = b.get(i + 1).map(u8::to_ascii_lowercase);
    if b[i] == b'0' {
        let digit: Option<fn(&u8) -> bool> = match radix {
            Some(b'x') => Some(u8::is_ascii_hexdigit),
            Some(b'o') => Some(|c| (b'0'..=b'7').contains(c)),
            Some(b'b') => Some(|c| matches!(c, b'0' | b'1')),
            _ => None,
        };
        if let Some(digit) = digit {
            return run(i + 2, digit);
        }
    }
    i = run(i, u8::is_ascii_digit);
    if b.get(i) == Some(&b'.') && b.get(i + 1) != Some(&b'.') {
        i = run(i + 1, u8::is_ascii_digit);
    }
    if matches!(b.get(i), Some(b'e' | b'E')) {
        let sign = usize::from(matches!(b.get(i + 1), Some(b'+' | b'-')));
        if b.get(i + 1 + sign).is_some_and(u8::is_ascii_digit) {
            i = run(i + 1 + sign, u8::is_ascii_digit);
        }
    }
    i
}

/// The words of `sql` outside string literals, quoted names and comments,
/// lowercased, with `;` as a word of its own, read as the database reads
/// them. `None` for anything it cannot read the same way the database
/// would: a literal, name or comment that does not end, a backslash in a
/// standard string (its meaning hangs on a setting), a string straight after
/// a number, or a string followed by another (which the database may join
/// into one, across a line break).
fn words(sql: &str) -> Option<Vec<String>> {
    let b = sql.as_bytes();
    let (mut i, mut out) = (0, Vec::<String>::new());
    let mut word_end = None;
    // A name starts with a letter, `_` or a non-ASCII byte and goes on with
    // digits and `$` too. A number never takes a `$`: `1$$` is `1` and the
    // start of a dollar-quoted literal.
    let starts_name = |c: u8| c.is_ascii_alphabetic() || c == b'_' || c >= 0x80;
    let name = |c: u8| starts_name(c) || c.is_ascii_digit() || c == b'$';
    let space = |c: u8| matches!(c, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c);
    while i < b.len() {
        let c = b[i];
        if starts_name(c) || c.is_ascii_digit() {
            let start = i;
            if starts_name(c) {
                while i < b.len() && name(b[i]) {
                    i += 1;
                }
            } else {
                i = number_end(b, i);
                // A letter right after a number: `1into` is `1 into` to
                // some versions and an error to others.
                if b.get(i).is_some_and(|&n| starts_name(n)) {
                    return None;
                }
            }
            out.push(sql[start..i].to_ascii_lowercase());
            word_end = Some(i);
        } else if c == b'\'' {
            // The word directly before the quote, if any.
            let before = out.last().filter(|_| word_end == Some(i));
            // `E'...'`: a backslash escapes the next character, a quote too.
            let escapes = before.is_some_and(|w| w == "e");
            if before.is_some_and(|w| w.as_bytes()[0].is_ascii_digit()) {
                return None;
            }
            i += 1;
            loop {
                match *b.get(i)? {
                    b'\\' if escapes => i += 2,
                    b'\\' => return None,
                    b'\'' if b.get(i + 1) == Some(&b'\'') => i += 2,
                    b'\'' => break,
                    _ => i += 1,
                }
            }
            i += 1;
            // Another string after this one, past spaces and `--` comments.
            let mut j = i;
            loop {
                match b.get(j) {
                    Some(&c) if space(c) => j += 1,
                    Some(b'-') if b.get(j + 1) == Some(&b'-') => {
                        j = line_end(b, j);
                    }
                    Some(b'\'') => return None,
                    _ => break,
                }
            }
        } else if c == b'"' {
            // A quoted name stands as the word `"`, whatever it holds.
            i += 1 + sql[i + 1..].find('"')? + 1;
            out.push("\"".into());
        } else if b[i..].starts_with(b"--") {
            i = line_end(b, i);
        } else if b[i..].starts_with(b"/*") {
            // Comments nest.
            let mut depth = 0usize;
            loop {
                if b[i..].starts_with(b"/*") {
                    depth += 1;
                    i += 2;
                } else if b[i..].starts_with(b"*/") {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
                if i >= b.len() && depth > 0 {
                    return None;
                }
            }
        } else if c == b'$' && b.get(i + 1).is_some_and(u8::is_ascii_digit) {
            i += 1; // a parameter, `$1`
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if b.get(i).is_some_and(|&n| name(n)) {
                return None; // `$1a`: not a parameter
            }
        } else if c == b'$' {
            // A dollar-quoted literal, `$$...$$` or `$tag$...$tag$`: the tag
            // is a name without `$`, never starting with a digit.
            let tag_len = sql[i + 1..].find('$')? + 2;
            let tag = &sql[i..i + tag_len];
            let inner = &tag.as_bytes()[1..tag_len - 1];
            let well_formed = inner.first().is_none_or(|&t| starts_name(t))
                && inner.iter().all(|&t| name(t) && t != b'$');
            if !well_formed {
                return None;
            }
            i += tag_len;
            i += sql[i..].find(tag)? + tag_len;
        } else {
            if matches!(c, b';' | b'(' | b')') {
                out.push(char::from(c).to_string());
            }
            i += 1;
        }
    }
    Some(out)
}

/// Does this `explain` (the first of `words`) only plan a read? Its options are plain words,
/// `analyze` not among them and no quoted name (an option name may be
/// quoted), and what it explains starts with `select`, `with`, `values` or
/// `table`.
fn explains_a_read(words: &[String]) -> bool {
    let mut rest = words.iter().map(String::as_str).skip(1).peekable();
    if rest.next_if_eq(&"(").is_some() {
        for option in rest.by_ref() {
            match option {
                ")" => break,
                "(" | "\"" | ";" => return false,
                _ => {}
            }
        }
    } else {
        rest.next_if_eq(&"verbose");
    }
    matches!(rest.next(), Some("select" | "with" | "values" | "table"))
}

/// Is `sql` one plain read: a single `select`, `with`, `values`, `table`,
/// `show` or `explain` statement, outside quotes and comments naming no
/// `insert`, `update`, `delete`, `merge`, `into` or `analyze` and taking no
/// row lock (`for update`, `for no key update`, `for share`, `for key
/// share`)? An `explain` takes only unquoted options and explains a read.
/// Semicolons are allowed at the end only. It reads
/// literals as the database does (`''` and, in `E'...'`, a backslash
/// escape a quote; `$$` after a number opens a literal) and is
/// conservative: a statement it cannot read for sure, such as an
/// unterminated literal, a backslash in a standard string (so the answer
/// does not hang on `standard_conforming_strings`), one string right after
/// another, a letter right after a number, or a NUL byte, is not one. A
/// `--` comment ends at `\n` or `\r`. This is the test engine's check for a
/// query on a schema an app may only read; the engine's guarantee is that
/// it runs such a query in a read-only transaction.
pub fn is_plain_read(sql: &str) -> bool {
    if sql.contains('\0') {
        return false;
    }
    let Some(mut words) = words(sql) else {
        return false;
    };
    while words.last().is_some_and(|w| w == ";") {
        words.pop();
    }
    let first = words.iter().find(|w| *w != "(").map(String::as_str);
    if !matches!(
        first,
        Some("select" | "with" | "values" | "table" | "show" | "explain")
    ) {
        return false;
    }
    if first == Some("explain") && !explains_a_read(&words) {
        return false;
    }
    let lock = words
        .windows(2)
        .any(|w| w[0] == "for" && matches!(w[1].as_str(), "update" | "share" | "no" | "key"));
    !lock
        && !words
            .iter()
            .any(|w| w == ";" || NOT_READ.contains(&w.as_str()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_keep_their_kind() {
        let values: Vec<SqlValue> = vec![
            SqlValue::Null,
            true.into(),
            7i64.into(),
            1.0f64.into(),
            "x".into(),
            vec![1u8, 2].into(),
        ];
        let text = serde_json::to_string(&values).unwrap();
        assert_eq!(text, r#"[null,true,7,1.0,"x",{"bytes":"AQI="}]"#);
        let back: Vec<SqlValue> = serde_json::from_str(&text).unwrap();
        assert_eq!(back, values);
        assert_eq!(SqlValue::from(None::<i64>), SqlValue::Null);
    }

    #[test]
    fn numbers_are_exact_or_refused() {
        // Floats always read back as floats, whole or huge.
        for v in [1.0f64, -0.0, 1e20, -1e300, 9.223372036854776e18, 5e-324] {
            let text = serde_json::to_string(&SqlValue::Float(v)).unwrap();
            assert!(text.contains(['.', 'e']), "{text}");
            let back: SqlValue = serde_json::from_str(&text).unwrap();
            assert_eq!(back, SqlValue::Float(v), "{text}");
        }
        assert_eq!(
            serde_json::to_string(&SqlValue::Float(1e20)).unwrap(),
            "1e+20"
        );
        // NaN and infinities are refused, not written as null.
        for v in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(serde_json::to_string(&SqlValue::Float(v)).is_err());
            assert!(serde_json::to_string(&vec![SqlValue::Float(v)]).is_err());
        }
        // The edges of Int stay exact.
        for v in [i64::MIN, -1, 0, i64::MAX] {
            let text = serde_json::to_string(&SqlValue::Int(v)).unwrap();
            assert_eq!(text, v.to_string());
            assert_eq!(
                serde_json::from_str::<SqlValue>(&text).unwrap(),
                SqlValue::Int(v)
            );
        }
        // Just past i64 and up to u64::MAX: refused, not rounded.
        for text in ["9223372036854775808", "18446744073709551615"] {
            let error = serde_json::from_str::<SqlValue>(text).unwrap_err();
            assert!(error.to_string().contains("send it as text"), "{error}");
            assert!(serde_json::from_str::<Vec<SqlValue>>(&format!("[{text}]")).is_err());
        }
        // Inside a buffered message the same holds.
        let row: serde_json::Value = serde_json::from_str(r#"{"v":9223372036854775808}"#).unwrap();
        assert!(
            serde_json::from_value::<std::collections::BTreeMap<String, SqlValue>>(row).is_err()
        );
    }

    #[test]
    fn other_forms_decode_as_before() {
        let back: SqlValue = serde_json::from_str(r#"{"bytes":"AQI=","extra":1}"#).unwrap();
        assert_eq!(back, vec![1u8, 2].into());
        assert!(serde_json::from_str::<SqlValue>(r#"["AQI="]"#).is_err());
        assert!(serde_json::from_str::<SqlValue>(r#"{"bytes":"not base64"}"#).is_err());
        assert!(serde_json::from_str::<SqlValue>("{}").is_err());
        assert_eq!(
            serde_json::from_str::<SqlValue>("-5").unwrap(),
            SqlValue::Int(-5)
        );
        assert_eq!(
            serde_json::from_str::<SqlValue>("2").unwrap(),
            SqlValue::Int(2)
        );
        assert_eq!(
            serde_json::from_str::<SqlValue>("2.0").unwrap(),
            SqlValue::Float(2.0)
        );
        assert_eq!(
            serde_json::from_str::<SqlValue>(r#""7""#).unwrap(),
            SqlValue::Text("7".into())
        );
    }

    #[test]
    fn rows_by_name_and_normalized_sql() {
        let rows = Rows {
            columns: vec![Column {
                name: "id".into(),
                kind: "integer".into(),
            }],
            rows: vec![vec![SqlValue::Int(3)]],
        };
        assert_eq!(rows.get(0, "id"), Some(&SqlValue::Int(3)));
        assert_eq!(rows.get(0, "nope"), None);
        assert_eq!(normalize(" select  *\n from t "), "select * from t");
    }
}

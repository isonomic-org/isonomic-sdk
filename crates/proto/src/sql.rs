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

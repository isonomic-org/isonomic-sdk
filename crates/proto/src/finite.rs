// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! 32-bit floats read from the wire. A JSON number past the largest
//! 32-bit float would otherwise be read as an infinity: a value the
//! sender never wrote, and one this crate cannot write back (it has no
//! JSON form). Such a number is refused instead.

use serde::de::Error;
use serde::{Deserialize, Deserializer};

/// What a number out of range is answered with. Never the input.
const OUT_OF_RANGE: &str = "a number outside the range of a 32-bit float";

fn narrow<E: Error>(value: f64) -> Result<f32, E> {
    let narrowed = value as f32;
    match narrowed.is_finite() {
        true => Ok(narrowed),
        false => Err(E::custom(OUT_OF_RANGE)),
    }
}

/// For an `Option<f32>` field, with `#[serde(default)]`.
pub(crate) fn option<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<f32>, D::Error> {
    let value = Option::<f64>::deserialize(deserializer)?;
    value.map(narrow).transpose()
}

/// For embeddings: a list of vectors.
pub(crate) fn vectors<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<Vec<f32>>, D::Error> {
    let vectors = Vec::<Vec<f64>>::deserialize(deserializer)?;
    let narrowed = |vector: Vec<f64>| vector.into_iter().map(narrow).collect();
    vectors.into_iter().map(narrowed).collect()
}

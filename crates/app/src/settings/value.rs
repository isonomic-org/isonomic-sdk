// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The types a setting can hold.

use serde_json::Value as Json;

/// The control a setting's type is drawn with.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    Switch,
    /// The stored word and the label of each choice.
    Choice(&'static [(&'static str, &'static str)]),
    Number {
        min: f64,
        max: f64,
        step: f64,
    },
    Text,
    Time,
    /// One of a list the app or the window fills in (a model, an item of
    /// [`App::options`](crate::App::options)), or none.
    Pick,
}

/// A type a setting can hold. A secret never implements it.
pub trait Value: Clone + PartialEq + 'static {
    /// A kept value; `None` for one that is not this type, which then
    /// reads as the default.
    fn read(kept: &Json) -> Option<Self>;
    /// The value to keep. `null` means the key is removed.
    fn write(&self) -> Json;
    fn control() -> Control;
    /// The value as a number, for a range check.
    fn number(&self) -> Option<f64> {
        None
    }
}

impl Value for bool {
    fn read(kept: &Json) -> Option<Self> {
        kept.as_bool()
    }
    fn write(&self) -> Json {
        Json::Bool(*self)
    }
    fn control() -> Control {
        Control::Switch
    }
}

impl Value for f64 {
    fn read(kept: &Json) -> Option<Self> {
        kept.as_f64().filter(|n| n.is_finite())
    }
    fn write(&self) -> Json {
        serde_json::Number::from_f64(*self).map_or(Json::Null, Json::Number)
    }
    fn control() -> Control {
        Control::Number {
            min: f64::MIN,
            max: f64::MAX,
            step: 1.0,
        }
    }
    fn number(&self) -> Option<f64> {
        Some(*self)
    }
}

impl Value for String {
    fn read(kept: &Json) -> Option<Self> {
        kept.as_str().map(str::to_string)
    }
    fn write(&self) -> Json {
        Json::String(self.clone())
    }
    fn control() -> Control {
        Control::Text
    }
}

/// A pick, or none (the default, such as "Recommended"). None is kept by
/// removing the key.
impl Value for Option<String> {
    fn read(kept: &Json) -> Option<Self> {
        kept.as_str().map(|s| Some(s.to_string()))
    }
    fn write(&self) -> Json {
        self.as_ref()
            .map_or(Json::Null, |s| Json::String(s.clone()))
    }
    fn control() -> Control {
        Control::Pick
    }
}

/// A time of day, kept as `"07:30"` and shown the way the computer shows
/// time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Time {
    hour: u8,
    minute: u8,
}

impl Time {
    /// `None` past 23:59.
    pub const fn new(hour: u8, minute: u8) -> Option<Self> {
        if hour < 24 && minute < 60 {
            Some(Self { hour, minute })
        } else {
            None
        }
    }
    pub const fn hour(self) -> u8 {
        self.hour
    }
    pub const fn minute(self) -> u8 {
        self.minute
    }
    /// Read `"07:30"`: two digits, a colon, two digits.
    pub fn parse(text: &str) -> Option<Self> {
        let (h, m) = text.split_once(':')?;
        fn two(s: &str) -> Option<u8> {
            let digits = s.len() == 2 && s.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| s.parse().ok()).flatten()
        }
        Self::new(two(h)?, two(m)?)
    }
}

impl std::fmt::Display for Time {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:02}:{:02}", self.hour, self.minute)
    }
}

impl Value for Time {
    fn read(kept: &Json) -> Option<Self> {
        Self::parse(kept.as_str()?)
    }
    fn write(&self) -> Json {
        Json::String(self.to_string())
    }
    fn control() -> Control {
        Control::Time
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn times_are_kept_as_hours_and_minutes() {
        let t = Time::new(7, 30).unwrap();
        assert_eq!(t.write(), json!("07:30"));
        assert_eq!(Time::read(&json!("22:00")), Time::new(22, 0));
        for junk in [
            json!("7:30"),
            json!("24:00"),
            json!("07:60"),
            json!(730),
            json!("ab:cd"),
        ] {
            assert_eq!(Time::read(&junk), None, "{junk}");
        }
    }

    #[test]
    fn none_is_kept_by_removing_the_key() {
        assert!(None::<String>.write().is_null());
        assert_eq!(Option::<String>::read(&json!("m")), Some(Some("m".into())));
        assert_eq!(f64::read(&json!("1")), None);
    }
}

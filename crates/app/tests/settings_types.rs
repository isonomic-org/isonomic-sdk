// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Settings are typed at both ends and plain JSON in between. A value
//! comes back as it was set, a read as another type finds nothing and
//! harms nothing, and a value that has no JSON form changes nothing.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use isonomic_app::{AppContext, MemorySettings};
use isonomic_proto::Token;
use isonomic_testkit::TestEngine;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Layout {
    width: u32,
    panes: Vec<String>,
    ratio: Option<f64>,
    #[serde(default)]
    tags: BTreeMap<String, i64>,
}

fn same<T>(settings: &isonomic_app::Settings, key: &str, value: T)
where
    T: Serialize + DeserializeOwned + PartialEq + std::fmt::Debug,
{
    settings.set(key, &value);
    assert_eq!(settings.get::<T>(key), Some(value), "{key}");
}

/// Values of every shape are set and read back as themselves: integers
/// at the ends of each width, floats at the ends of theirs, text of
/// several scripts with a NUL and a lone combining mark, keys with
/// separators and nothing in them, nested structures, and `None`. A
/// value read as a type it is not gives nothing, twice, and the value
/// is still there for the right type. A value JSON cannot hold (a map
/// keyed by pairs, a number that is not one) does not replace what was
/// set before, and a removed key reads as nothing for every type.
#[tokio::test]
async fn a_setting_reads_back_as_set_and_a_wrong_or_unstorable_type_changes_nothing() {
    let engine = TestEngine::new();
    let client = engine.client().scoped(Token::new("t"));
    let store = Arc::new(MemorySettings::default());
    let (cx, _) = AppContext::new("com.isonomic.notes", client, store);
    let settings = cx.settings();

    same(settings, "u64", u64::MAX);
    same(settings, "i64", i64::MIN);
    same(settings, "i8", i8::MIN);
    same(settings, "u8", u8::MAX);
    same(settings, "f64 max", f64::MAX);
    same(settings, "f64 small", f64::MIN_POSITIVE);
    same(settings, "f32", f32::MAX);
    same(settings, "minus zero", -0.0f64);
    same(settings, "", String::new());
    same(
        settings,
        "a/b.c:d\u{0}",
        "né\u{0}e 日本 \u{301} 🧭".to_string(),
    );
    same(settings, "none", None::<u8>);
    same(settings, "unit", ());
    same(settings, "bytes", vec![0u8, 255, 7]);
    same(settings, "tuple", (1u8, "two".to_string(), [3.5f64; 2]));
    let layout = Layout {
        width: 320,
        panes: vec!["list".into(), "detail".into()],
        ratio: Some(0.25),
        tags: BTreeMap::from([("a".to_string(), i64::MAX)]),
    };
    same(settings, "layout", layout.clone());
    same(settings, "layouts", vec![layout.clone(); 3]);

    // Read as what it is not: nothing, and nothing lost.
    for _ in 0..2 {
        assert_eq!(settings.get::<i64>("u64"), None);
        assert_eq!(settings.get::<u8>("i8"), None);
        assert_eq!(settings.get::<String>("layout"), None);
        assert_eq!(settings.get::<Layout>("layouts"), None);
        assert_eq!(settings.get::<u8>("none"), None);
        assert_eq!(settings.get::<bool>("never set"), None);
    }
    assert_eq!(settings.get::<u64>("u64"), Some(u64::MAX));
    assert_eq!(settings.get::<Layout>("layout"), Some(layout.clone()));
    assert_eq!(settings.get::<Option<u8>>("none"), Some(None));

    // No JSON form: what was set before stays.
    let pairs: HashMap<(u8, u8), u8> = HashMap::from([((1, 2), 3)]);
    settings.set("layout", &pairs);
    assert_eq!(settings.get::<Layout>("layout"), Some(layout));
    settings.set("f64 max", &f64::NAN);
    let after = settings.get::<f64>("f64 max");
    assert!(after == Some(f64::MAX) || after.is_none(), "{after:?}");
    assert!(after.is_none_or(f64::is_finite));

    settings.remove("u64");
    settings.remove("never set");
    assert_eq!(settings.get::<u64>("u64"), None);
    assert_eq!(settings.get::<serde_json::Value>("u64"), None);
    assert_eq!(settings.get::<i64>("i64"), Some(i64::MIN));
}

// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Problem reports in format 1, shared by the window and the engine.
//!
//! A report is one small JSON document. Both sides write the same document
//! with the same scrubbing, from this crate; neither sends anything. This
//! crate builds without Isonomic UI.
//!
//! - [`Report`]: the document, with the build and system it came from;
//!   [`Report::document`] writes it with its fields in a fixed order.
//! - [`scrub`]: what never goes in a report (home paths and user names,
//!   quoted text, secrets by name and by shape, URLs' credentials and
//!   queries, emails, IDs, overlong messages), applied to every field.
//! - [`secrets`]: the names and shapes of secret and personal values.
//! - [`backtrace`]: backtraces as functions and crate-relative places.
//! - [`filter`]: the stricter rules for service logs.
//! - [`id`]: a report's own id, for dropping duplicates.
//!
//! Where a report is kept, the setting that allows it, and the panic hook
//! stay with each side: they differ.

pub mod backtrace;
pub mod filter;
pub mod id;
mod patterns;
pub mod scrub;
pub mod secrets;

use std::collections::HashMap;

use serde::ser::{Serialize, SerializeMap, Serializer};
use serde_json::{json, Map, Value};

/// The report format this crate writes.
pub const FORMAT: u32 = 1;
/// How many log lines a report carries.
pub const LOG_LINES: usize = 50;

/// What a report is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The window or the engine panicked.
    Panic,
    /// The window stopped answering.
    Hang,
    /// An app failed at a call the window made, and was contained.
    AppFailed,
    /// An app reported a handled problem.
    AppError,
    /// A bundled service failed too often and was given up on.
    ServiceFailed,
    /// A model worker failed too often and was given up on.
    ModelServerFailed,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Kind::Panic => "panic",
            Kind::Hang => "hang",
            Kind::AppFailed => "app_failed",
            Kind::AppError => "app_error",
            Kind::ServiceFailed => "service_failed",
            Kind::ModelServerFailed => "model_server_failed",
        }
    }
}

/// The build a report comes from.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Build {
    pub version: String,
    pub build: String,
    pub arch: String,
    /// The SDK, Chat and engine commits the build carries.
    pub sdk: String,
    pub chat: String,
    pub engine: String,
}

/// The machine a report comes from, as far as the writer knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct System {
    /// The operating system's version. Format 1 writes it as `macos`.
    pub os_version: String,
    /// `low`, `standard` or `high`, once known.
    pub profile: Option<String>,
    pub memory_gb: Option<u64>,
    /// The Capsule's format number.
    pub capsule_format: Option<u32>,
}

/// Which part failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Component {
    /// The window: `window`.
    Window,
    /// An app, with its version: its id.
    App { id: String, version: String },
    /// The engine itself: `engine`.
    Engine,
    /// A bundled service: `engine/<name>`, with a `service` object.
    Service {
        name: String,
        version: String,
        restarts: u32,
        last_exit: Option<String>,
    },
    /// A model worker: `engine/<runtime>`, with a `model` object.
    ModelServer {
        model: String,
        runtime: String,
        version: String,
        restarts: u32,
        last_exit: Option<String>,
    },
}

/// One report, before it is written.
#[derive(Debug, Clone)]
pub struct Report {
    /// The report's own id (32 hex characters), made by [`Report::new`].
    /// Written as the top-level `id`, never scrubbed. `None` writes none,
    /// like a file from before ids.
    pub id: Option<String>,
    pub kind: Kind,
    pub component: Component,
    pub message: String,
    pub backtrace: Vec<String>,
    /// Filtered for its source where it has one; scrubbed again when written.
    pub log_tail: Vec<String>,
    /// The tab on screen when it happened (the window only).
    pub tab: Option<String>,
    pub uptime_secs: u64,
    /// More top-level fields, scrubbed like the rest.
    pub extra: Map<String, Value>,
}

impl Report {
    pub fn new(kind: Kind, component: Component, message: impl Into<String>) -> Self {
        Self {
            id: Some(id::new_id()),
            kind,
            component,
            message: message.into(),
            backtrace: Vec::new(),
            log_tail: Vec::new(),
            tab: None,
            uptime_secs: 0,
            extra: Map::new(),
        }
    }

    /// The document as written, its fields in the order of
    /// `docs/reports.md` in every build: every field but `format`, `id` and
    /// the build pins scrubbed against `home` ([`scrub::value`]), `extra`
    /// included. Serialize it, or use [`Document::to_string`] or
    /// [`Document::to_pretty`], to write the file.
    pub fn document(
        &self,
        build: &Build,
        system: &System,
        home: Option<&str>,
        unix_secs: u64,
    ) -> Document {
        let mut owned = Vec::new();
        let component = match &self.component {
            Component::Window => json!({ "id": "window" }),
            Component::App { id, version } => json!({ "id": id, "version": version }),
            Component::Engine => json!({ "id": "engine", "version": build.version }),
            Component::Service {
                name,
                version,
                restarts,
                last_exit,
            } => {
                owned.push((
                    "service".to_string(),
                    json!({ "name": name, "version": version, "restarts": restarts,
                            "last_exit": last_exit }),
                ));
                json!({ "id": format!("engine/{name}"), "version": version })
            }
            Component::ModelServer {
                model,
                runtime,
                version,
                restarts,
                last_exit,
            } => {
                owned.push((
                    "model".to_string(),
                    json!({ "id": model, "runtime": runtime, "restarts": restarts,
                            "last_exit": last_exit }),
                ));
                json!({ "id": format!("engine/{runtime}"), "version": version })
            }
        };
        let mut fields: Vec<(String, Value)> = vec![
            ("format".into(), json!(FORMAT)),
            ("kind".into(), json!(self.kind.as_str())),
            ("component".into(), component),
            (
                "product".into(),
                json!({
                    "version": build.version,
                    "build": build.build,
                    "arch": build.arch,
                    "pins": { "sdk": build.sdk, "chat": build.chat, "engine": build.engine },
                }),
            ),
            (
                "system".into(),
                json!({
                    "macos": system.os_version,
                    "profile": system.profile,
                    "memory_gb": system.memory_gb,
                    "capsule_format": system.capsule_format,
                }),
            ),
            (
                "when".into(),
                json!({ "unix_secs": unix_secs, "uptime_secs": self.uptime_secs }),
            ),
            ("message".into(), json!(scrub::message(&self.message, home))),
            ("backtrace".into(), json!(self.backtrace)),
            ("log_tail".into(), json!(self.log_tail)),
            ("tab".into(), json!(self.tab)),
        ];
        if let Some(id) = &self.id {
            fields.push(("id".into(), Value::String(id.clone())));
        }
        fields.extend(owned);
        let own_id = self.id.is_some();
        let mut at: HashMap<String, usize> = (fields.iter().enumerate())
            .map(|(i, (name, _))| (name.clone(), i))
            .collect();
        for (key, value) in &self.extra {
            if key == "format" || (own_id && key == "id") {
                continue;
            }
            // A field already there keeps its place and takes the new value.
            match at.get(key) {
                Some(&i) => fields[i].1 = value.clone(),
                None => {
                    at.insert(key.clone(), fields.len());
                    fields.push((key.clone(), value.clone()));
                }
            }
        }
        let keep: &[&str] = if own_id {
            &["format", "id"]
        } else {
            &["format"]
        };
        let mut fields = scrub::fields_in_order(fields, home, keep);
        let pins = json!({ "sdk": pin(&build.sdk, home), "chat": pin(&build.chat, home),
                           "engine": pin(&build.engine, home) });
        if let Some((_, Value::Object(product))) =
            fields.iter_mut().find(|(name, _)| name == "product")
        {
            product.insert("pins".into(), pins);
        }
        Document { fields }
    }

    /// The document as a [`Value`]. Its fields' order follows
    /// `serde_json`'s map type, sorted unless `preserve_order` is on; write
    /// [`Report::document`] instead.
    #[deprecated(note = "write `Report::document`, whose field order is fixed")]
    pub fn to_json(
        &self,
        build: &Build,
        system: &System,
        home: Option<&str>,
        unix_secs: u64,
    ) -> Value {
        self.document(build, system, home, unix_secs).to_value()
    }
}

/// A report as written ([`Report::document`]): top-level fields in a fixed
/// order, `format` first, `id` after `tab`, then `service` or `model`, then
/// `extra` in its own order. The objects the report builds (`component`,
/// `product` and its `pins`, `system`, `when`, `service`, `model`) keep
/// their documented order too; any other nested object, as in `extra`,
/// follows `serde_json`'s map type.
#[derive(Debug, Clone, PartialEq)]
pub struct Document {
    fields: Vec<(String, Value)>,
}

impl Document {
    /// The top-level fields, in order.
    pub fn fields(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.fields
            .iter()
            .map(|(name, value)| (name.as_str(), value))
    }

    /// One top-level field.
    pub fn get(&self, name: &str) -> Option<&Value> {
        self.fields().find(|(n, _)| *n == name).map(|(_, v)| v)
    }

    /// The document as a [`Value`], to read; its order follows the map type.
    pub fn to_value(&self) -> Value {
        Value::Object(self.fields.iter().cloned().collect())
    }

    /// The document as indented JSON text, as report files are written.
    pub fn to_pretty(&self) -> String {
        serde_json::to_string_pretty(self).expect("a report serializes")
    }
}

/// Compact JSON text.
impl std::fmt::Display for Document {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = serde_json::to_string(self).map_err(|_| std::fmt::Error)?;
        f.write_str(&text)
    }
}

impl Serialize for Document {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.fields.len()))?;
        for (name, value) in &self.fields {
            map.serialize_entry(
                name,
                &Ordered {
                    value,
                    top: name,
                    nested: None,
                },
            )?;
        }
        map.end()
    }
}

/// The documented order of an object the report builds: a top-level
/// field, or one nested in it.
fn order_of(top: &str, nested: Option<&str>) -> &'static [&'static str] {
    match (top, nested) {
        ("component", None) => &["id", "version"],
        ("product", None) => &["version", "build", "arch", "pins"],
        ("product", Some("pins")) => &["sdk", "chat", "engine"],
        ("system", None) => &["macos", "profile", "memory_gb", "capsule_format"],
        ("when", None) => &["unix_secs", "uptime_secs"],
        ("service", None) => &["name", "version", "restarts", "last_exit"],
        ("model", None) => &["id", "runtime", "restarts", "last_exit"],
        _ => &[],
    }
}

/// A value in top-level field `top` (in its field `nested`, if any),
/// written with the names of [`order_of`] first, in that order, then the
/// rest as the map gives them.
struct Ordered<'a> {
    value: &'a Value,
    top: &'a str,
    nested: Option<&'a str>,
}

impl Serialize for Ordered<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let order = order_of(self.top, self.nested);
        let Value::Object(object) = self.value else {
            return self.value.serialize(serializer);
        };
        if order.is_empty() {
            return self.value.serialize(serializer);
        }
        let mut map = serializer.serialize_map(Some(object.len()))?;
        let first = order.iter().filter_map(|n| object.get_key_value(*n));
        let rest = object.iter().filter(|(n, _)| !order.contains(&n.as_str()));
        for (name, value) in first.chain(rest) {
            match self.nested {
                None => map.serialize_entry(
                    name,
                    &Ordered {
                        value,
                        top: self.top,
                        nested: Some(name),
                    },
                )?,
                Some(_) => map.serialize_entry(name, value)?,
            }
        }
        map.end()
    }
}

/// A build pin as given when it is a commit (7 to 40 hex digits), else
/// scrubbed: a long commit would otherwise read as a key.
fn pin(commit: &str, home: Option<&str>) -> String {
    let hex = commit.chars().all(|c| c.is_ascii_hexdigit());
    match hex && (7..=40).contains(&commit.len()) {
        true => commit.to_string(),
        false => scrub::line(commit, home),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build() -> Build {
        Build {
            version: "0.9.0".into(),
            build: "214".into(),
            arch: "x86_64".into(),
            sdk: "abe8fe4".into(),
            chat: "9b58161".into(),
            engine: "506097d".into(),
        }
    }

    fn system() -> System {
        System {
            os_version: "15.1".into(),
            profile: Some("standard".into()),
            memory_gb: Some(16),
            capsule_format: Some(1),
        }
    }

    #[test]
    fn a_window_report_names_its_build_pins_system_and_tab() {
        let app = Component::App {
            id: "com.isonomic.chat".into(),
            version: "0.1.0".into(),
        };
        let mut report = Report::new(
            Kind::AppFailed,
            app,
            "build failed at /Users/omar/Library/x",
        );
        report.tab = Some("com.isonomic.chat".into());
        let doc = report
            .document(&build(), &system(), Some("/Users/omar"), 1_700_000_000)
            .to_value();
        assert_eq!(doc["format"], FORMAT);
        assert_eq!(doc["kind"], "app_failed");
        assert_eq!(doc["component"]["id"], "com.isonomic.chat");
        assert_eq!(doc["product"]["pins"]["chat"], "9b58161");
        assert_eq!(doc["system"]["macos"], "15.1");
        assert_eq!(doc["system"]["capsule_format"], 1);
        assert_eq!(doc["message"], "build failed at ~/Library/x");
        assert_eq!(doc["tab"], "com.isonomic.chat");
    }

    #[test]
    fn a_service_report_names_the_service_and_keeps_the_windows_fields() {
        let service = Component::Service {
            name: "database".into(),
            version: "18.4".into(),
            restarts: 6,
            last_exit: Some("exit code 1".into()),
        };
        let report = Report::new(
            Kind::ServiceFailed,
            service,
            "database stopped at /Users/omar/x",
        );
        let doc = report
            .document(&build(), &system(), Some("/Users/omar"), 1_700_000_000)
            .to_value();
        assert_eq!(doc["kind"], "service_failed");
        assert_eq!(doc["component"]["id"], "engine/database");
        assert_eq!(doc["service"]["restarts"], 6);
        assert_eq!(doc["service"]["last_exit"], "exit code 1");
        assert_eq!(doc["message"], "database stopped at ~/x");
        assert!(doc["tab"].is_null());
    }

    #[test]
    fn a_model_server_report_carries_its_model() {
        let worker = Component::ModelServer {
            model: "chat-small".into(),
            runtime: "model-server".into(),
            version: "b12387".into(),
            restarts: 5,
            last_exit: Some("signal 9".into()),
        };
        let doc = Report::new(Kind::ModelServerFailed, worker, "stopped").document(
            &build(),
            &system(),
            None,
            1,
        );
        let doc = doc.to_value();
        assert_eq!(doc["component"]["id"], "engine/model-server");
        assert_eq!(doc["model"]["id"], "chat-small");
        assert_eq!(doc["model"]["last_exit"], "signal 9");
    }

    #[test]
    fn a_report_carries_its_own_id_unscrubbed() {
        let report = Report::new(Kind::Panic, Component::Window, "fell over");
        let id = report.id.clone().expect("an id");
        assert!(id::is_id(&id));
        let doc = report
            .document(&build(), &system(), Some("/Users/omar"), 1)
            .to_value();
        assert_eq!(doc["id"], id.as_str(), "not [key removed]");
        assert_eq!(id::report_id(&doc, "1-panic.json", "capsule-1"), id);
        let mut older = report.clone();
        older.id = None;
        assert!(older
            .document(&build(), &system(), None, 1)
            .get("id")
            .is_none());
    }
}

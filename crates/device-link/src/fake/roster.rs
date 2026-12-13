// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! A stand-in for the identity library: a key log of plain entries and
//! unsigned device records.
//!
//! An entry is `{"position":n,"change":"add:<device>"}` or `remove:`; a
//! device is a member while the log has added it and not removed it. A
//! record is `{"device","expires","net","person"}`. Digests are a plain
//! hash of the entries so far: two logs with different entries at one
//! position are a fork.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::sync::{Arc, Mutex};

use isonomic_proto::link::{LogTip, RefuseCode};
use isonomic_proto::Json;
use serde_json::json;

use crate::{Membership, OwnHello, TipOrder, TransportKey};

/// An unsigned device record, as [`FakeRoster`] reads them.
pub fn record(device: &str, person: &str, net: &TransportKey, expires: u64) -> Json {
    Json(json!({
        "device": device,
        "expires": expires,
        "net": net.to_string(),
        "person": person,
    }))
}

struct Roster {
    person: String,
    device: String,
    net: TransportKey,
    expires: u64,
    now: u64,
    log: Vec<String>,
}

/// One device's view of the person's key log, and its own record. Cheap
/// to clone; clones share the log.
#[derive(Clone)]
pub struct FakeRoster {
    inner: Arc<Mutex<Roster>>,
}

/// The time records are checked at unless a test sets another.
const NOW: u64 = 1_000;

impl FakeRoster {
    /// A device `device` of `person`, holding transport key `net`, with an
    /// empty log and a record valid until a day after now.
    pub fn new(person: &str, device: &str, net: TransportKey) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Roster {
                person: person.into(),
                device: device.into(),
                net,
                expires: NOW + 86_400,
                now: NOW,
                log: Vec::new(),
            })),
        }
    }

    /// Append an entry adding `device` to the log.
    pub fn add(&self, device: &str) {
        self.inner.lock().unwrap().log.push(format!("add:{device}"));
    }

    /// Append an entry removing `device` from the log.
    pub fn remove(&self, device: &str) {
        let mut roster = self.inner.lock().unwrap();
        roster.log.push(format!("remove:{device}"));
    }

    /// Replace this device's log with a copy of `other`'s.
    pub fn copy_log(&self, other: &FakeRoster) {
        let log = other.log();
        self.inner.lock().unwrap().log = log;
    }

    /// The log's entries, oldest first.
    pub fn log(&self) -> Vec<String> {
        self.inner.lock().unwrap().log.clone()
    }

    /// Change this device's record to expire at `expires`.
    pub fn set_expires(&self, expires: u64) {
        self.inner.lock().unwrap().expires = expires;
    }

    /// The time records are checked at.
    pub fn set_now(&self, now: u64) {
        self.inner.lock().unwrap().now = now;
    }

    /// This device's own record.
    pub fn own_record(&self) -> Json {
        let roster = self.inner.lock().unwrap();
        record(&roster.device, &roster.person, &roster.net, roster.expires)
    }
}

fn digest(log: &[String]) -> String {
    let mut hasher = DefaultHasher::new();
    log.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

impl Roster {
    fn tip(&self) -> LogTip {
        LogTip {
            position: self.log.len().saturating_sub(1) as u64,
            digest: digest(&self.log),
        }
    }

    /// Added and not removed since; `Removed` once removed.
    fn standing(&self, device: &str) -> Result<(), RefuseCode> {
        let mut member = Err(RefuseCode::NotMember);
        for entry in &self.log {
            match entry.split_once(':') {
                Some(("add", d)) if d == device => member = Ok(()),
                Some(("remove", d)) if d == device => member = Err(RefuseCode::Removed),
                _ => {}
            }
        }
        member
    }
}

impl Membership for FakeRoster {
    fn hello(&self) -> OwnHello {
        let roster = self.inner.lock().unwrap();
        OwnHello {
            person: roster.person.clone(),
            record: record(&roster.device, &roster.person, &roster.net, roster.expires),
            tip: roster.tip(),
        }
    }

    fn check(
        &self,
        key: &TransportKey,
        person: Option<&str>,
        record: &Json,
    ) -> Result<String, RefuseCode> {
        let roster = self.inner.lock().unwrap();
        let field = |name: &str| record.0.get(name).and_then(|v| v.as_str());
        let (Some(device), Some(net), Some(owner)) =
            (field("device"), field("net"), field("person"))
        else {
            return Err(RefuseCode::NotMember);
        };
        let claimed = person.unwrap_or(owner);
        if owner != roster.person || claimed != roster.person || net != key.to_string() {
            return Err(RefuseCode::NotMember);
        }
        roster.standing(device)?;
        let expires = record
            .0
            .get("expires")
            .and_then(|v| v.as_u64())
            .unwrap_or(0);
        if expires <= roster.now {
            return Err(RefuseCode::ExpiredRecord);
        }
        Ok(device.to_string())
    }

    fn compare(&self, tip: &LogTip) -> TipOrder {
        let roster = self.inner.lock().unwrap();
        let ours = roster.tip();
        let theirs_len = tip.position as usize + 1;
        if theirs_len > roster.log.len() {
            return TipOrder::WeAreBehind;
        }
        if digest(&roster.log[..theirs_len]) != tip.digest {
            return TipOrder::Fork;
        }
        match ours == *tip {
            true => TipOrder::Same,
            false => TipOrder::TheyAreBehind,
        }
    }

    fn entries_after(&self, tip: &LogTip) -> Vec<Json> {
        let roster = self.inner.lock().unwrap();
        let from = tip.position as usize + 1;
        (roster.log.iter().enumerate().skip(from))
            .map(|(position, change)| Json(json!({ "change": change, "position": position })))
            .collect()
    }

    fn append(&self, entries: &[Json]) -> Result<(), RefuseCode> {
        let mut roster = self.inner.lock().unwrap();
        let mut log = roster.log.clone();
        for entry in entries {
            let position = entry.0.get("position").and_then(|v| v.as_u64());
            let change = entry.0.get("change").and_then(|v| v.as_str());
            match (position, change) {
                (Some(p), Some(change)) if p as usize == log.len() => log.push(change.into()),
                _ => return Err(RefuseCode::Fork),
            }
        }
        roster.log = log;
        Ok(())
    }
}

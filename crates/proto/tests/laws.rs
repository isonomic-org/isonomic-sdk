// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Laws of the small pure functions an engine and a window both lean on,
//! over generated inputs: topics, the status light and its folding, the
//! Capsule root, and SQL text as the testkit keys it.

use std::ffi::OsStr;
use std::path::Path;

use isonomic_proto::events::{matches, valid_topic, MAX_TOPIC};
use isonomic_proto::locate::capsule_root;
use isonomic_proto::sql::normalize;
use isonomic_proto::{ServiceState, ServiceStatus, SystemStatus};
use proptest::prelude::*;

fn state() -> impl Strategy<Value = ServiceState> {
    prop_oneof![
        Just(ServiceState::Stopped),
        Just(ServiceState::Starting),
        Just(ServiceState::Healthy),
        Just(ServiceState::Degraded),
    ]
}

fn change() -> impl Strategy<Value = ServiceStatus> {
    ("[a-d]", 0u8..4, state(), any::<u32>(), any::<Option<i64>>()).prop_map(
        |(name, tier, state, restart_count, last_healthy_unix)| ServiceStatus {
            name,
            tier,
            state,
            restart_count,
            last_healthy_unix,
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn a_topic_is_valid_only_as_plain_ascii_of_the_right_length(
        topic in prop_oneof![
            "[a-z0-9._-]{0,140}",
            ".{0,40}",
            "[a-z]{1,5}[A-Z /\u{430}\u{ff41}\u{0}\n*#>+]{1}[a-z]{0,5}",
        ],
    ) {
        let plain = topic.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b));
        let expected = plain && (1..=MAX_TOPIC).contains(&topic.len());
        prop_assert_eq!(valid_topic(&topic), expected, "{:?}", topic);
        // No wildcards: a subscription hears a topic only by its exact name.
        let near = [format!("{topic}."), format!("{topic}*"), topic.to_uppercase() + "x", "*".into(), "#".into()];
        for other in near.into_iter().filter(|other| *other != topic) {
            prop_assert!(!matches(&[other], &topic));
        }
        prop_assert!(matches(std::slice::from_ref(&topic), &topic));
    }

    #[test]
    fn the_light_ignores_order_and_follows_its_rule(states in prop::collection::vec(state(), 0..12)) {
        let light = ServiceState::aggregate(states.iter().copied());
        let mut reversed = states.clone();
        reversed.reverse();
        prop_assert_eq!(light, ServiceState::aggregate(reversed));
        let has = |s| states.contains(&s);
        let expected = if has(ServiceState::Degraded) {
            ServiceState::Degraded
        } else if has(ServiceState::Starting) {
            ServiceState::Starting
        } else if has(ServiceState::Stopped) || states.is_empty() {
            ServiceState::Stopped
        } else {
            ServiceState::Healthy
        };
        prop_assert_eq!(light, expected);
    }

    #[test]
    fn folding_changes_keeps_one_entry_per_service_and_the_newest_of_each(
        changes in prop::collection::vec(change(), 0..40),
    ) {
        let mut status = SystemStatus {
            aggregate: ServiceState::Stopped,
            services: vec![],
            cold_start_ms: None,
        };
        for change in &changes {
            status.apply(change.clone());
            // Applying an event twice, as after a reconnect, changes nothing.
            let once = status.clone();
            status.apply(change.clone());
            prop_assert_eq!(&status, &once);
        }
        let mut names: Vec<&str> = status.services.iter().map(|s| s.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        prop_assert_eq!(names.len(), status.services.len());
        for service in &status.services {
            let newest = changes.iter().rev().find(|c| c.name == service.name);
            prop_assert_eq!(Some(service), newest);
        }
        let light = ServiceState::aggregate(status.services.iter().map(|s| s.state));
        prop_assert_eq!(status.aggregate, light);
    }

    #[test]
    fn the_capsule_root_is_absolute_or_absent(
        dir in prop::option::of(prop_oneof!["/[a-z/. ]{0,20}", "[a-z. ~]{0,10}[a-z/. ]{0,10}"]),
        home in prop::option::of(prop_oneof!["/[a-z/]{0,20}", "[a-z.]{0,10}"]),
    ) {
        let root = capsule_root(dir.as_deref().map(OsStr::new), home.as_deref().map(Path::new));
        match (&dir, &home) {
            // An override decides alone: a relative one is never
            // replaced by the default, which would be another Capsule.
            (Some(dir), _) if dir.starts_with('/') => prop_assert_eq!(root.as_deref(), Some(Path::new(dir))),
            (Some(_), _) => prop_assert_eq!(root, None),
            (None, Some(home)) if home.starts_with('/') => {
                let root = root.expect("an absolute home gives a root");
                prop_assert!(root.is_absolute() && root.starts_with(home));
            }
            (None, _) => prop_assert_eq!(root, None),
        }
    }

    #[test]
    fn normal_sql_is_one_spaced_and_stable(sql in "[a-z0-9 \t\r\n\u{a0}\u{2003}'(),*=]{0,60}") {
        let normal = normalize(&sql);
        prop_assert_eq!(normalize(&normal), normal.clone());
        prop_assert!(!normal.starts_with(' ') && !normal.ends_with(' ') && !normal.contains("  "));
        let words = |text: &str| text.split_whitespace().map(String::from).collect::<Vec<_>>();
        prop_assert_eq!(words(&normal), words(&sql));
    }
}

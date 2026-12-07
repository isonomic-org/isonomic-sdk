// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The test engine's remote providers against a model of themselves. Any
//! sequence of connecting, disconnecting and listing by the shell, with
//! two apps looking on (one may use remote models, one may not), must
//! answer what a small reference model says after every step: which
//! providers are connected, which models each caller sees, and that no
//! id is ever given to two providers. And any address, built from the
//! parts an address can be got wrong in, is kept only when every reader
//! takes it for the same place.

use std::collections::{BTreeSet, HashSet};
use std::net::{Ipv4Addr, Ipv6Addr};

use isonomic_client::ClientError;
use isonomic_proto::connections::ConnectionSecret;
use isonomic_proto::manifest::ModelAccess;
use isonomic_proto::providers::{AddProvider, ModelProvider, ProviderFormat, ProviderState};
use isonomic_proto::{Call, Capabilities, ErrorCode, Manifest};
use isonomic_testkit::TestEngine;
use proptest::prelude::*;

const KEY: &str = "zqxprovidersecret";
/// Names and catalogue keys that collide once they are made into ids.
const NAMES: [&str; 8] = [
    "Example Models",
    "example-models",
    " EXAMPLE  MODELS! ",
    "example-models-2",
    "模型",
    "//",
    "",
    "a/b",
];
const KEYS: [Option<&str>; 6] = [
    None,
    Some(""),
    Some("example"),
    Some("example-2"),
    Some("Example Models"),
    Some(" / "),
];
const URLS: [&str; 4] = [
    "https://models.example.com/v1",
    "http://127.0.0.1:8080/v1",
    "http://models.example.com/v1",
    "https://someone@models.example.com/v1",
];

#[derive(Debug, Clone)]
enum Step {
    /// Name, catalogue key, address, whether the key is blank, whether
    /// the format is one this engine knows, and who asks (0 the shell).
    Add(usize, usize, usize, bool, bool, usize),
    /// Disconnect the provider connected n-th (if any) or an id nobody
    /// was given, asked by the shell or an app.
    Remove(usize, usize),
    List(usize),
}

fn step() -> impl Strategy<Value = Step> {
    let who = || prop::sample::select(vec![0usize, 0, 0, 0, 1, 2]);
    prop_oneof![
        6 => (0usize..8, 0usize..6, 0usize..4, prop::bool::weighted(0.1),
              prop::bool::weighted(0.9), who())
            .prop_map(|(n, k, u, b, f, w)| Step::Add(n, k, u, b, f, w)),
        4 => (0usize..14, who()).prop_map(|(n, w)| Step::Remove(n, w)),
        1 => who().prop_map(Step::List),
    ]
}

fn manifest(remote: bool) -> Manifest {
    Manifest {
        id: format!("com.isonomic.{}", if remote { "far" } else { "near" }),
        name: "Providers".into(),
        version: "0.1.0".into(),
        icon: "sparkle".into(),
        capabilities: Capabilities {
            models: Some(ModelAccess {
                any: true,
                remote,
                ..ModelAccess::default()
            }),
            ..Capabilities::default()
        },
        schemas: Vec::new(),
    }
}

fn code<T: std::fmt::Debug>(result: Result<T, ClientError>) -> Result<T, ErrorCode> {
    match result {
        Ok(value) => Ok(value),
        Err(ClientError::Engine(error)) => {
            assert!(error.message.len() <= 512, "a long refusal");
            assert!(!error.message.contains(KEY), "{}", error.message);
            Err(error.code)
        }
        Err(other) => panic!("not an answer from the engine: {other:?}"),
    }
}

/// The rule for a provider's id, as the interface document words it.
fn well_formed(id: &str) -> bool {
    let plain = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
    !id.is_empty() && id.len() <= 64 && id.bytes().all(plain) && !id.starts_with('-')
}

async fn run(steps: Vec<Step>) -> Result<(), TestCaseError> {
    let engine = TestEngine::new();
    let shell = engine.client();
    let apps = [
        engine.app_client(&manifest(true)),
        engine.app_client(&manifest(false)),
    ];
    // The model: the providers connected, in order, and every id given.
    let mut connected: Vec<ModelProvider> = Vec::new();
    let mut given: HashSet<String> = HashSet::new();
    let mut ever: Vec<String> = Vec::new();

    for step in steps {
        match step {
            Step::Add(name, key, url, blank, known, who) => {
                let add = AddProvider {
                    name: NAMES[name].into(),
                    key: KEYS[key].map(str::to_string),
                    format: match known {
                        true => ProviderFormat::Messages,
                        false => ProviderFormat::Unrecognized,
                    },
                    url: URLS[url].into(),
                    secret: ConnectionSecret::new(if blank { " " } else { KEY }),
                };
                let call = Call::ModelsProviderAdd(add.clone());
                if who > 0 {
                    let answer = code(apps[who - 1].call(call).await);
                    prop_assert_eq!(answer.err(), Some(ErrorCode::CapabilityDenied));
                    continue;
                }
                let expected = if NAMES[name].trim().is_empty() {
                    Err(ErrorCode::BadRequest)
                } else if !known || url >= 2 || blank {
                    Err(ErrorCode::ProviderRefused)
                } else {
                    Ok(())
                };
                let answer = code(shell.models().add_provider(add.clone()).await);
                prop_assert_eq!(answer.as_ref().map(|_| ()).map_err(|c| *c), expected);
                if let Ok(provider) = answer {
                    prop_assert!(well_formed(&provider.id), "id {:?}", provider.id);
                    prop_assert!(given.insert(provider.id.clone()), "{} twice", provider.id);
                    prop_assert_eq!(&provider.name, &add.name);
                    prop_assert_eq!(&provider.key, &add.key);
                    prop_assert_eq!(provider.format, add.format);
                    prop_assert_eq!(&provider.url, &add.url);
                    prop_assert_eq!(provider.state, ProviderState::Ready);
                    prop_assert_eq!(&provider.error, &None);
                    ever.push(provider.id.clone());
                    connected.push(provider);
                }
            }
            Step::Remove(n, who) => {
                let id = match ever.get(n) {
                    Some(id) => id.clone(),
                    None => format!("nobody-{n}"),
                };
                if who > 0 {
                    let call =
                        Call::ModelsProviderRemove(isonomic_proto::providers::RemoveProvider {
                            id,
                        });
                    let answer = code(apps[who - 1].call(call).await);
                    prop_assert_eq!(answer.err(), Some(ErrorCode::CapabilityDenied));
                    continue;
                }
                let before = connected.len();
                connected.retain(|p| p.id != id);
                let expected = match connected.len() < before {
                    true => Ok(()),
                    false => Err(ErrorCode::ProviderNotFound),
                };
                prop_assert_eq!(code(shell.models().remove_provider(&id).await), expected);
            }
            Step::List(who) if who > 0 => {
                let call = Call::ModelsProviders(Default::default());
                let answer = code(apps[who - 1].call(call).await);
                prop_assert_eq!(answer.err(), Some(ErrorCode::CapabilityDenied));
            }
            Step::List(_) => {}
        }
        // After every step, what each caller sees is what the model holds.
        let listed = shell.models().providers().await.unwrap();
        prop_assert_eq!(&listed, &connected);
        let remote: BTreeSet<String> = connected
            .iter()
            .map(|p| format!("{}/chat-remote", p.id))
            .collect();
        let seen = |models: Vec<isonomic_proto::ModelInfo>| -> BTreeSet<String> {
            let remote = models.into_iter().filter(|m| m.remote);
            remote.map(|m| m.id).collect()
        };
        prop_assert_eq!(&seen(shell.models().list().await.unwrap()), &remote);
        prop_assert_eq!(&seen(apps[0].models().list().await.unwrap()), &remote);
        prop_assert!(seen(apps[1].models().list().await.unwrap()).is_empty());
    }
    Ok(())
}

/// The parts of an address, each with the ways it is got wrong.
fn address() -> impl Strategy<Value = (String, bool)> {
    let scheme = prop::sample::select(vec![
        "https://",
        "https://",
        "https://",
        "http://",
        "http://",
        "HTTPS://",
        "ftp://",
        "",
        "//",
        "file:///",
        "http://https://",
        "https:\\\\",
    ]);
    let sign_in = prop::sample::select(vec!["", "", "", "", "someone@", ":key@", "@"]);
    let host = prop::sample::select(vec![
        "models.example.com",
        "models.example.com",
        "a.example",
        "localhost",
        "LOCALHOST",
        "127.0.0.1",
        "127.8.9.10",
        "[::1]",
        "[0:0:0:0:0:0:0:1]",
        "[2001:db8::1]",
        "localhost.example.com",
        "127.0.0.1.example.com",
        "[::1].example.com",
        "localhost.",
        "128.0.0.1",
        "0.0.0.0",
        "[::2]",
        "[::1",
        "::1",
        "",
        "模型.example",
        "a b.example",
        "a\u{202e}.example",
        "exa\tmple.com",
        "a.example\\b",
        "a%2eexample",
        "-",
        "127.1",
    ]);
    let port = prop::sample::select(vec![
        "", "", "", ":443", ":8080", ":0", ":65535", ":65536", ":+80", ":", ":8o", ":80:80",
    ]);
    let path = prop_oneof![
        3 => Just(String::new()),
        3 => Just("/v1".to_string()),
        2 => "/[a-z0-9/._~-]{0,12}",
        2 => "/[ -~]{0,8}",
        2 => "/\\PC{0,6}",
        1 => "/[\\x00-\\x1f\u{7f}\u{85}\u{a0}\u{200b}\u{202e}\u{2028}\u{feff}]{1,2}v1",
    ];
    let pad = prop::sample::select(vec!["", "", "", " ", "\n", "\t "]);
    (scheme, sign_in, host, port, path, pad.clone(), pad).prop_map(
        |(s, i, h, p, path, before, after)| {
            let rest = format!("{i}{h}{p}{path}");
            let own = match h {
                "localhost" | "LOCALHOST" => true,
                h if h.starts_with('[') && h.ends_with(']') => h[1..h.len() - 1]
                    .parse::<Ipv6Addr>()
                    .is_ok_and(|a| a.is_loopback()),
                h => h.parse::<Ipv4Addr>().is_ok_and(|a| a.is_loopback()),
            };
            // The same rule, read off the parts instead of the text: a web
            // address over https (or plain to this computer), with a host
            // of letters, digits, dots and dashes or one bracketed address,
            // a port that is one, and nothing in it that is not seen, that
            // signs in, or that asks a question.
            let host_ok = match h.strip_prefix('[').and_then(|h| h.strip_suffix(']')) {
                Some(inner) => inner.parse::<Ipv6Addr>().is_ok(),
                None => {
                    !h.is_empty()
                        && h.bytes()
                            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_'))
                }
            };
            let port_ok = match p.strip_prefix(':') {
                None => true,
                Some(digits) => {
                    !digits.is_empty()
                        && digits.bytes().all(|b| b.is_ascii_digit())
                        && digits.parse::<u16>().is_ok()
                }
            };
            let seen = !rest.chars().any(|c| {
                c.is_whitespace() || c.is_control() || "\u{200b}\u{202e}\u{feff}".contains(c)
            });
            let plain = !rest.contains(['@', '?', '#']);
            let allowed = (s == "https://" || (s == "http://" && own))
                && i.is_empty()
                && host_ok
                && port_ok
                && seen
                && plain;
            (format!("{before}{s}{rest}{after}"), allowed)
        },
    )
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 96, ..ProptestConfig::default() })]

    #[test]
    fn providers_match_a_reference_model(steps in prop::collection::vec(step(), 1..40)) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(run(steps))?;
    }

    #[test]
    fn an_address_is_kept_only_when_it_reads_one_way(
        addresses in prop::collection::vec(address(), 1..24),
    ) {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let engine = TestEngine::new();
            let models = engine.client().models();
            let mut kept = Vec::new();
            for (url, allowed) in addresses {
                let add = AddProvider {
                    name: "Address".into(),
                    key: None,
                    format: ProviderFormat::Chat,
                    url: url.clone(),
                    secret: ConnectionSecret::new(KEY),
                };
                match code(models.add_provider(add).await) {
                    Ok(provider) => {
                        prop_assert!(allowed, "kept {url:?}");
                        // What is kept is what will be called: nothing
                        // around it, nothing unseen inside it.
                        prop_assert_eq!(&provider.url, url.trim());
                        kept.push(provider);
                    }
                    Err(refusal) => {
                        prop_assert!(!allowed, "refused {url:?}");
                        prop_assert_eq!(refusal, ErrorCode::ProviderRefused);
                    }
                }
                prop_assert_eq!(&models.providers().await.unwrap(), &kept);
            }
            Ok(())
        })?;
    }
}

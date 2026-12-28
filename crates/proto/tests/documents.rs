// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The documents interface's own rules: which manifests may ask for it,
//! who may call it, and the checks on kinds, sizes and names.

use isonomic_proto::auth::{authorize, Caller, Interface};
use isonomic_proto::documents::{
    check, Create, DocumentsAccess, List, Part, WriteCheckpoint, MAX_NAME, MAX_PART, MAX_VERSION,
};
use isonomic_proto::manifest::{BlobAccess, ManifestError};
use isonomic_proto::{Bytes, Call, Capabilities, ErrorCode, Manifest, Reply};

fn manifest(documents: bool, blobs: bool) -> Manifest {
    Manifest {
        id: "com.isonomic.docs".into(),
        name: "Docs".into(),
        version: "1.0.0".into(),
        icon: "document".into(),
        capabilities: Capabilities {
            documents: documents.then(DocumentsAccess::default),
            blobs: blobs.then(BlobAccess::default),
            ..Default::default()
        },
        schemas: vec![],
    }
}

fn code(result: Result<(), isonomic_proto::WireError>) -> Option<ErrorCode> {
    result.err().map(|error| error.code)
}

fn create(kind: &str) -> Call {
    Call::DocumentsCreate(Create { kind: kind.into() })
}

#[test]
fn documents_need_blobs_to_carry_their_snapshots() {
    assert!(manifest(true, true).validate().is_ok());
    assert!(manifest(false, false).validate().is_ok());
    assert!(matches!(
        manifest(true, false).validate(),
        Err(ManifestError::DocumentsWithoutBlobs(_))
    ));
}

#[test]
fn only_an_app_with_the_capability_reaches_documents() {
    let with = manifest(true, true);
    let without = manifest(false, true);
    let call = create("page");
    assert_eq!(call.interface(), Interface::Documents);
    assert!(!Interface::Documents.shell_only());
    fn app(manifest: &Manifest) -> Caller<'_> {
        Caller::App {
            id: "com.isonomic.docs",
            capabilities: &manifest.capabilities,
        }
    }
    assert_eq!(code(authorize(app(&with), &call)), None);
    assert_eq!(code(authorize(Caller::Shell, &call)), None);
    assert_eq!(
        code(authorize(app(&without), &call)),
        Some(ErrorCode::CapabilityDenied)
    );
}

#[test]
fn kinds_parts_and_checkpoints_are_checked_before_any_document() {
    assert_eq!(code(check(&create("page.v2"))), None);
    assert_eq!(code(check(&create("Page"))), Some(ErrorCode::BadRequest));
    assert_eq!(code(check(&create(""))), Some(ErrorCode::BadRequest));
    assert_eq!(
        code(check(&create(&"a".repeat(65)))),
        Some(ErrorCode::BadRequest)
    );
    let list = Call::DocumentsList(List {
        kind: Some("a b".into()),
        after: None,
    });
    assert_eq!(code(check(&list)), Some(ErrorCode::BadRequest));
    assert_eq!(code(check(&Call::DocumentsList(List::default()))), None);

    let part = |size: usize| Part {
        subscription: 1,
        data: Bytes(vec![0; size]),
    };
    let over = MAX_PART as usize + 1;
    assert_eq!(
        code(check(&Call::DocumentsAppend(part(over)))),
        Some(ErrorCode::TooLarge)
    );
    assert_eq!(
        code(check(&Call::DocumentsSend(part(over)))),
        Some(ErrorCode::TooLarge)
    );
    assert_eq!(
        code(check(&Call::DocumentsAppend(part(0)))),
        Some(ErrorCode::BadRequest)
    );
    assert_eq!(code(check(&Call::DocumentsSend(part(0)))), None);
    assert_eq!(
        code(check(&Call::DocumentsAppend(part(MAX_PART as usize)))),
        None
    );

    let checkpoint = |name: &str, version: usize| {
        Call::DocumentsCheckpoint(WriteCheckpoint {
            id: "doc-1".into(),
            name: name.into(),
            version: Bytes(vec![0; version]),
        })
    };
    assert_eq!(code(check(&checkpoint("Draft", MAX_VERSION))), None);
    assert_eq!(
        code(check(&checkpoint(" ", 1))),
        Some(ErrorCode::BadRequest)
    );
    let long = "n".repeat(MAX_NAME + 1);
    assert_eq!(
        code(check(&checkpoint(&long, 1))),
        Some(ErrorCode::TooLarge)
    );
    assert_eq!(
        code(check(&checkpoint("Draft", MAX_VERSION + 1))),
        Some(ErrorCode::TooLarge)
    );
    // Calls on other interfaces pass untouched.
    assert_eq!(code(check(&Call::SystemStatus)), None);
}

#[test]
fn an_open_answer_opens_its_subscription() {
    let line = r#"{"document_opened":{"subscription":7,"document":{"id":"doc-1","kind":"page","size":0,"through":0,"seq":0}}}"#;
    let reply: Reply = serde_json::from_str(line).unwrap();
    assert_eq!(reply.opened_subscription(), Some(7));
}

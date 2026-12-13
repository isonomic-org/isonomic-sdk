// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

use super::*;
use crate::auth::{authorize, memory_reaches, memory_scope, Caller};
use crate::manifest::MemoryAccess;
use crate::{Call, Capabilities};

const CHAT: &str = "com.isonomic.chat";

fn with_memory(user: bool) -> Capabilities {
    Capabilities {
        memory: Some(MemoryAccess { user }),
        ..Default::default()
    }
}

fn app(capabilities: &Capabilities) -> Caller<'_> {
    Caller::App {
        id: CHAT,
        capabilities,
    }
}

fn list(scope: Scope) -> Call {
    Call::MemoryList(ListMemories {
        scope: Some(scope),
        ..Default::default()
    })
}

fn code(result: Result<(), WireError>) -> Option<ErrorCode> {
    result.err().map(|e| e.code)
}

#[test]
fn debug_never_prints_a_user_action_token() {
    let add = AddMemory {
        text: "Lives in Buffalo".into(),
        kind: MemoryKind::Fact,
        scope: Scope::user(),
        user_action: Some(crate::agents::UserActionToken::new("ua-secret-1")),
    };
    let edit = EditMemory {
        id: MemoryId::new("m-1"),
        text: None,
        kind: Some(MemoryKind::Preference),
        user_action: Some(crate::agents::UserActionToken::new("ua-secret-2")),
    };
    let forget = ForgetMemory {
        id: MemoryId::new("m-1"),
        user_action: Some(crate::agents::UserActionToken::new("ua-secret-3")),
    };
    let reset = ResetMemories {
        scope: Scope::own(),
        user_action: Some(crate::agents::UserActionToken::new("ua-secret-4")),
    };
    let shown = format!("{:?} {edit:?} {forget:?} {reset:?}", Call::MemoryAdd(add));
    assert!(!shown.contains("ua-secret"), "{shown}");
    assert_eq!(
        shown
            .matches("user_action: Some(UserActionToken(..))")
            .count(),
        4
    );
    assert!(shown.contains("Lives in Buffalo"), "{shown}");
}

#[test]
fn values_from_a_newer_engine_still_decode() {
    let json = r#"{"id":"m-1","revision":2,"hash":"ab","text":"Answer briefly",
        "kind":"habit","scope":{"kind":"household","app":"com.isonomic.chat"},
        "origin":"import","created_at":1,"updated_at":2,"valid_to":9}"#;
    let memory: Memory = serde_json::from_str(json).unwrap();
    assert_eq!(memory.kind, MemoryKind::Unrecognized);
    assert_eq!(memory.origin, MemoryOrigin::Unrecognized);
    assert_eq!(memory.scope.kind, ScopeKind::Other("household".into()));
    let change = r#"{"op":"merged","id":"m-1","scope":{"kind":"user"}}"#;
    let change: MemoryChange = serde_json::from_str(change).unwrap();
    assert_eq!(change.op, MemoryOp::Other("merged".into()));
    let settings: MemorySettings =
        serde_json::from_str(r#"{"enabled":true,"suggest":false}"#).unwrap();
    assert!(settings.enabled);
}

#[test]
fn a_memory_gives_its_reference() {
    let json = r#"{"id":"m-1","revision":3,"hash":"cd","text":"x","kind":"fact",
        "scope":{"kind":"user"},"origin":"person","created_at":1,"updated_at":2}"#;
    let memory: Memory = serde_json::from_str(json).unwrap();
    let reference = memory.reference();
    assert_eq!((reference.id.as_str(), reference.revision), ("m-1", 3));
    assert_eq!(reference.hash, "cd");
}

#[test]
fn scope_shapes_are_checked() {
    assert!(Scope::user().check().is_ok());
    assert!(Scope::own().container("project-1").check().is_ok());
    assert!(Scope::app(CHAT).check().is_ok());
    let bad = [
        Scope::user().container("project-1"),
        Scope {
            app: Some(CHAT.into()),
            ..Scope::user()
        },
        Scope::own().container(" "),
        Scope::own().container("x".repeat(MAX_CONTAINER_BYTES + 1)),
    ];
    for scope in bad {
        let error = scope.check().unwrap_err();
        assert_eq!(error.code, ErrorCode::BadRequest, "{scope:?}");
    }
}

#[test]
fn a_scope_holds_its_containers() {
    let stored = Scope::app(CHAT).container("p-1");
    assert!(Scope::app(CHAT).holds(&stored));
    assert!(Scope::app(CHAT).container("p-1").holds(&stored));
    assert!(!Scope::app(CHAT).container("p-2").holds(&stored));
    assert!(!Scope::app("com.isonomic.notes").holds(&stored));
    assert!(!Scope::user().holds(&stored));
    assert!(Scope::user().holds(&Scope::user()));
}

#[test]
fn text_rules() {
    assert_eq!(normalized("  Lives \n in   Buffalo "), "lives in buffalo");
    assert!(check_text("Lives in Buffalo").is_ok());
    assert_eq!(check_text(" \n").unwrap_err().code, ErrorCode::BadRequest);
    let long = "x".repeat(MAX_TEXT_BYTES + 1);
    assert_eq!(check_text(&long).unwrap_err().code, ErrorCode::TooLarge);
    assert!(check_text(&long[1..]).is_ok());
    let query = "q".repeat(MAX_QUERY_BYTES + 1);
    assert_eq!(check_query(&query).unwrap_err().code, ErrorCode::TooLarge);
    assert_eq!(page_size(None), DEFAULT_PAGE as usize);
    assert_eq!(page_size(Some(0)), 1);
    assert_eq!(page_size(Some(10_000)), MAX_PAGE as usize);
}

#[test]
fn an_app_needs_the_memory_capability() {
    let none = Capabilities::default();
    let calls = [
        list(Scope::own()),
        Call::MemoryGet(GetMemory {
            id: MemoryId::new("m-1"),
        }),
        Call::MemoryUnsubscribe { subscription: 1 },
    ];
    for call in calls {
        let error = authorize(app(&none), &call).unwrap_err();
        assert_eq!(error.code, ErrorCode::CapabilityDenied, "{call:?}");
        assert!(error.message.contains("may not use memory"), "{error:?}");
    }
}

#[test]
fn an_app_reaches_its_own_scope_and_the_person_s_when_asked() {
    let own = with_memory(false);
    let user = with_memory(true);
    assert_eq!(code(authorize(app(&own), &list(Scope::own()))), None);
    assert_eq!(code(authorize(app(&own), &list(Scope::app(CHAT)))), None);
    let other = list(Scope::app("com.isonomic.notes"));
    let denied = Some(ErrorCode::CapabilityDenied);
    assert_eq!(code(authorize(app(&user), &other)), denied);
    assert_eq!(code(authorize(app(&own), &list(Scope::user()))), denied);
    assert_eq!(code(authorize(app(&user), &list(Scope::user()))), None);
    let agent = Scope {
        kind: ScopeKind::Agent,
        ..Scope::own()
    };
    assert_eq!(code(authorize(app(&user), &list(agent))), denied);
    let reset = |scope| {
        Call::MemoryReset(ResetMemories {
            scope,
            user_action: Some(crate::agents::UserActionToken::new("ua-1")),
        })
    };
    assert_eq!(code(authorize(app(&user), &reset(Scope::user()))), denied);
    assert_eq!(code(authorize(app(&own), &reset(Scope::own()))), None);
}

#[test]
fn the_shell_s_memory_calls_are_its_own() {
    let user = with_memory(true);
    let calls = [
        Call::MemoryExport(ExportMemories::default()),
        Call::MemorySettings(GetMemorySettings {}),
        Call::MemoryConfigure(ConfigureMemory {
            enabled: Some(false),
        }),
        Call::MemoryUserAction(MintMemoryAction { app: CHAT.into() }),
    ];
    for call in calls {
        assert!(call.window_only(), "{call:?}");
        let error = authorize(app(&user), &call).unwrap_err();
        assert_eq!(error.code, ErrorCode::CapabilityDenied, "{call:?}");
        assert_eq!(authorize(Caller::Shell, &call), Ok(()));
    }
}

#[test]
fn the_shell_names_the_app_it_writes_for() {
    let add = |scope| {
        Call::MemoryAdd(AddMemory {
            text: "x".into(),
            kind: MemoryKind::Fact,
            scope,
            user_action: None,
        })
    };
    let reset = Call::MemoryReset(ResetMemories {
        scope: Scope::own(),
        user_action: None,
    });
    for call in [add(Scope::own()), reset] {
        let error = authorize(Caller::Shell, &call).unwrap_err();
        assert_eq!(error.code, ErrorCode::BadRequest, "{call:?}");
    }
    assert_eq!(authorize(Caller::Shell, &add(Scope::app(CHAT))), Ok(()));
    assert_eq!(authorize(Caller::Shell, &add(Scope::user())), Ok(()));
    assert_eq!(authorize(Caller::Shell, &list(Scope::own())), Ok(()));
}

#[test]
fn which_stored_memories_a_caller_reaches() {
    let own = with_memory(false);
    let user = with_memory(true);
    let none = Capabilities::default();
    let chat = Scope::app(CHAT).container("p-1");
    let notes = Scope::app("com.isonomic.notes");
    assert!(memory_reaches(app(&own), &chat));
    assert!(!memory_reaches(app(&own), &notes));
    assert!(!memory_reaches(app(&own), &Scope::user()));
    assert!(memory_reaches(app(&user), &Scope::user()));
    assert!(!memory_reaches(app(&none), &chat));
    assert!(!memory_reaches(app(&user), &Scope::own()));
    for scope in [&chat, &notes, &Scope::user()] {
        assert!(memory_reaches(Caller::Shell, scope));
    }
}

#[test]
fn an_app_s_own_scope_names_the_app() {
    let own = with_memory(false);
    let named = memory_scope(app(&own), Some(&Scope::own().container("p")));
    assert_eq!(named, Some(Scope::app(CHAT).container("p")));
    assert_eq!(memory_scope(app(&own), None), None);
    let shell = memory_scope(Caller::Shell, Some(&Scope::own()));
    assert_eq!(shell, Some(Scope::own()));
    let user = memory_scope(app(&own), Some(&Scope::user()));
    assert_eq!(user, Some(Scope::user()));
}

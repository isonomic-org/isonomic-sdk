// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Between the SDK's agents types and harness-host's, both ways, and the
//! host's errors as wire errors. The event schema is shared and needs none.

use harness_host as host;
use isonomic_proto::agents as sdk;
use isonomic_proto::blobs::CHUNK_BYTES;
use isonomic_proto::{Bytes, ErrorCode, WireError};

pub(crate) fn error(e: host::HostError) -> WireError {
    use host::HostError as E;
    let (code, message) = match e {
        E::NotFound => (ErrorCode::NotFound, "no such thing for this caller".into()),
        E::Unauthorized => (ErrorCode::CapabilityDenied, "not allowed".into()),
        E::ClassNotSupported(class) => (
            ErrorCode::ClassNotSupported,
            format!("{class:?} sessions are not run yet"),
        ),
        E::InvalidPreset(found) => {
            let found: Vec<String> = found
                .iter()
                .map(|d| format!("{}: {}", d.path, d.message))
                .collect();
            (ErrorCode::InvalidPreset, found.join("; "))
        }
        E::NotAtTurnBoundary => (ErrorCode::NotAtTurnBoundary, "not a turn boundary".into()),
        E::ContinueRefused(why) => (ErrorCode::ContinueRefused, why),
        E::NotAllowedToDecide => (
            ErrorCode::NotAllowedToDecide,
            "this caller may not decide approvals or answer questions".into(),
        ),
        E::MissingUserAction => (
            ErrorCode::MissingUserAction,
            "this needs the person's user-action token".into(),
        ),
        E::AlreadyDecided => (ErrorCode::AlreadyDecided, "already decided".into()),
        E::SessionFailed => (ErrorCode::SessionFailed, "the session failed".into()),
        E::InvalidTools(why) => (ErrorCode::InvalidTools, why),
        E::InvalidInput(why) => (ErrorCode::BadRequest, why),
        E::Store(e) => (ErrorCode::Internal, format!("store: {e:?}")),
        E::Model(e) => (ErrorCode::ModelUnavailable, e.message),
        E::PresetMissing(preset) => (
            ErrorCode::InvalidPreset,
            format!("the preset {} is not kept", preset.id),
        ),
        E::Memory { message, .. } => (ErrorCode::MemoryRefused, message),
        E::Busy => (
            ErrorCode::SessionBusy,
            "as many messages wait for this session as it takes".into(),
        ),
        // Captures, undo through the host and compaction are not served
        // by the test engine, so these never reach here from a call.
        E::Capture { code, message } | E::Tool { code, message } => {
            (ErrorCode::Internal, format!("{code}: {message}"))
        }
        E::NothingToCompact => (ErrorCode::Internal, "nothing to compact".into()),
        other => (ErrorCode::Internal, format!("{other:?}")),
    };
    WireError::new(code, message)
}

/// A host update as the wire event that carries it: durable events and
/// live deltas. The host's live context fill, capture progress and command
/// output have no wire event yet, and are never stored, so they are dropped.
pub(crate) fn update(update: host::Update) -> Option<isonomic_proto::Event> {
    use isonomic_proto::Event;
    match update {
        host::Update::Event(event) => Some(Event::SessionEvent(Box::new(event))),
        host::Update::Delta(delta) => Some(Event::LiveDelta(delta)),
        host::Update::Context(_) | host::Update::Capture(_) | host::Update::Output(_) => None,
    }
}

pub(crate) fn create(r: sdk::CreateSession) -> (sdk::PresetId, host::CreateOptions) {
    let options = host::CreateOptions {
        title: r.title,
        location_opt_in: r.location_opt_in,
        limits: None,
        model: r.model,
        // The components text is the testkit's own (`components.rs`); the
        // host takes only `batch` from it.
        components: r.batch.then(batch),
    };
    (r.preset, options)
}

/// The set a batch-drawing app offers: every known show and ask component,
/// so the session still offers what its preset lists, and `batch`.
fn batch() -> sdk::schema::components::Components {
    let show = sdk::display::DISPLAY_SPECS
        .iter()
        .map(|s| s.name.to_string());
    let ask = sdk::ask::ASK_SPECS.iter().map(|s| s.name.to_string());
    sdk::schema::components::Components {
        show: show.collect(),
        ask: ask.collect(),
        catalog: None,
        batch: true,
    }
}

pub(crate) fn filter(f: sdk::ListSessions) -> host::SessionFilter {
    host::SessionFilter {
        archived: f.archived,
        preset: f.preset,
        text: f.text,
        cursor: f.cursor,
        limit: f.limit,
    }
}

pub(crate) fn summary(s: host::SessionSummary) -> sdk::SessionSummary {
    sdk::SessionSummary {
        id: s.id,
        app: s.app,
        class: s.class,
        preset: s.preset,
        title: s.title,
        status: s.status,
        archived: s.archived,
        forked_from: s
            .forked_from
            .map(|(session, seq)| sdk::ForkedFrom { session, seq }),
        model: s.model,
        created_at: s.created_at,
        updated_at: s.updated_at,
        last_seq: s.last_seq,
    }
}

pub(crate) fn snapshot(s: host::SessionSnapshot) -> sdk::SessionSnapshot {
    sdk::SessionSnapshot {
        summary: summary(s.summary),
        turn_open: s.turn_open,
        approvals: s.approvals,
        questions: s.questions,
        awaiting_client: s.awaiting_client,
    }
}

pub(crate) fn fork_point(at: sdk::ForkPoint) -> host::ForkPoint {
    match at {
        sdk::ForkPoint::BeforeTurn(turn) => host::ForkPoint::BeforeTurn(turn),
        sdk::ForkPoint::AfterTurn(turn) => host::ForkPoint::AfterTurn(turn),
    }
}

pub(crate) fn input(i: sdk::SendInput) -> host::Input {
    host::Input {
        content: i.content,
        client_ref: i.client_ref,
        user_action: i
            .user_action
            .map(|t| host::UserActionToken(t.into_string())),
    }
}

pub(crate) fn decision(d: sdk::DecisionInput) -> host::DecisionInput {
    match d {
        sdk::DecisionInput::Allow => host::DecisionInput::Allow,
        sdk::DecisionInput::Deny => host::DecisionInput::Deny,
        sdk::DecisionInput::Text(text) => host::DecisionInput::Text(text),
    }
}

pub(crate) fn answer(a: sdk::AnswerQuestion) -> host::AnswerInput {
    host::AnswerInput {
        selected: a.selected,
        text: a.text,
        skipped: a.skipped,
    }
}

pub(crate) fn outcome(r: sdk::ClientToolResult) -> host::ClientOutcome {
    match r.error {
        Some(error) => host::ClientOutcome::Error(error, r.content),
        None => host::ClientOutcome::Ok(r.content),
    }
}

pub(crate) fn approval(a: host::PendingApproval) -> sdk::PendingApproval {
    sdk::PendingApproval {
        session: a.session,
        app: a.owner,
        request: a.request,
    }
}

/// harness-preset's diagnostic, through the fields the host exposes.
fn diagnostics<D: std::fmt::Debug>(
    found: &[D],
    path: impl Fn(&D) -> (&str, &str, String),
) -> Vec<sdk::Diagnostic> {
    found
        .iter()
        .map(|d| {
            let (at, message, severity) = path(d);
            sdk::Diagnostic {
                severity,
                at: at.to_string(),
                message: message.to_string(),
            }
        })
        .collect()
}

macro_rules! preset_diagnostics {
    ($found:expr) => {
        diagnostics(&$found, |d| {
            (
                d.path.as_str(),
                d.message.as_str(),
                format!("{:?}", d.severity).to_lowercase(),
            )
        })
    };
}

pub(crate) fn preset_summary(p: host::PresetSummary) -> sdk::PresetSummary {
    sdk::PresetSummary {
        diagnostics: preset_diagnostics!(p.diagnostics),
        reference: p.reference,
        owner: p.owner,
        name: p.name,
    }
}

pub(crate) fn preset(p: host::StoredPreset) -> sdk::PresetDetail {
    sdk::PresetDetail {
        diagnostics: preset_diagnostics!(p.diagnostics),
        reference: p.reference,
        owner: p.owner,
        text: p.text,
    }
}

/// One chunk of an artifact's body: at most `CHUNK_BYTES` from `offset`,
/// fewer if `length` asks for fewer. Reading at or past the end of a
/// non-empty body is `bad_request`, not an empty chunk.
pub(crate) fn artifact(
    a: host::ArtifactVersion,
    offset: u64,
    length: Option<u64>,
) -> Result<sdk::ArtifactVersion, WireError> {
    let len = a.bytes.len() as u64;
    if offset > len || (offset == len && len > 0) {
        let message = format!("offset {offset} is past the end of the {len}-byte body");
        return Err(WireError::new(ErrorCode::BadRequest, message));
    }
    let chunk = length.map_or(CHUNK_BYTES, |l| l.min(CHUNK_BYTES));
    let end = offset.saturating_add(chunk).min(len);
    Ok(sdk::ArtifactVersion {
        meta: a.meta,
        bytes: Bytes(a.bytes[offset as usize..end as usize].to_vec()),
        offset,
    })
}

pub(crate) fn purged(r: host::PurgeReport) -> sdk::PurgeReport {
    sdk::PurgeReport {
        sessions: r.sessions,
        events: r.events,
        blobs: r.blobs,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(len: usize) -> host::ArtifactVersion {
        let meta: sdk::ArtifactEvent = serde_json::from_value(serde_json::json!({
            "artifact": "r-1", "version": 1, "op": "create", "title": "Notes",
            "media_type": "text/plain", "blob": "b-1", "bytes": len, "call": "c-1"
        }))
        .unwrap();
        host::ArtifactVersion {
            meta,
            bytes: (0..len).map(|i| (i % 251) as u8).collect(),
        }
    }

    #[test]
    fn an_artifact_body_comes_in_chunks() {
        let len = CHUNK_BYTES as usize + 10;
        let first = artifact(version(len), 0, None).unwrap();
        assert_eq!(first.bytes.0.len() as u64, CHUNK_BYTES);
        let rest = artifact(version(len), CHUNK_BYTES, None).unwrap();
        assert_eq!((rest.offset, rest.bytes.0.len()), (CHUNK_BYTES, 10));
        let small = artifact(version(len), 4, Some(3)).unwrap();
        assert_eq!(small.bytes.0, vec![4, 5, 6]);
        for past in [len as u64, len as u64 + 5] {
            let error = artifact(version(len), past, None).unwrap_err();
            assert_eq!(error.code, ErrorCode::BadRequest);
        }
        assert!(artifact(version(0), 0, None).unwrap().bytes.0.is_empty());
    }
}

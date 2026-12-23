// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The handshake on a connection's first stream, both sides.
//!
//! The caller speaks first. The acceptor reads one `net.hello`, checks the
//! record against the key log, and only then says who it is; to anything
//! else it answers `net.refuse` with a code and closes. Each side checks
//! the other's record against the key the transport authenticated, so a
//! record copied from another device is refused. A device added in entries
//! this side lacks is checked once the logs are level. Whichever side holds the
//! newer key log sends the entries the other lacks; the acceptor's
//! `net.ready` ends it.

use std::io;
use std::time::Duration;

use isonomic_proto::frame::FrameError;
use isonomic_proto::io::{read_frame, write_message};
use isonomic_proto::link::{Hello, LinkFrame, PeerKind, RefuseCode, LINK_VERSIONS};
use isonomic_proto::negotiate;
use isonomic_proto::remote::Role;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt};

use crate::{Access, Membership, TipOrder, TransportKey};

/// Why a connection did not come up, or ended.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum LinkError {
    /// The other side refused this device, with its code.
    #[error("the other device refused the connection ({0:?})")]
    Refused(RefuseCode),
    /// This side refused the other, with this code (sent to it).
    #[error("refused the other device ({0:?})")]
    Rejected(RefuseCode),
    /// A frame that is not the handshake's next, or not a frame at all.
    #[error("the other device broke the handshake: {0}")]
    Protocol(String),
    /// A handshake frame did not arrive in time.
    #[error("the other device did not answer in time")]
    Timeout,
    /// The node is closed, or at its limit.
    #[error("{0}")]
    Unavailable(&'static str),
    #[error("transport: {0}")]
    Io(#[from] io::Error),
}

/// What the caller learnt: the host's device key fingerprint, the version
/// both speak and what the host lets it do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Outcome {
    pub(crate) device: String,
    pub(crate) version: u32,
    pub(crate) roles: Vec<Role>,
}

async fn next<S>(stream: &mut S, wait: Duration) -> Result<LinkFrame, LinkError>
where
    S: AsyncRead + Unpin,
{
    let body = match tokio::time::timeout(wait, read_frame(stream)).await {
        Err(_) => return Err(LinkError::Timeout),
        Ok(Ok(Some(body))) => body,
        Ok(Ok(None)) => return Err(LinkError::Protocol("closed mid-handshake".into())),
        Ok(Err(FrameError::Io(error))) => return Err(LinkError::Io(error)),
        Ok(Err(error)) => return Err(LinkError::Protocol(error.to_string())),
    };
    serde_json::from_slice(&body).map_err(|e| LinkError::Protocol(FrameError::from(e).to_string()))
}

async fn send<S>(stream: &mut S, frame: &LinkFrame) -> Result<(), LinkError>
where
    S: AsyncWrite + Unpin,
{
    write_message(stream, frame).await.map_err(|e| match e {
        FrameError::Io(error) => LinkError::Io(error),
        other => LinkError::Protocol(other.to_string()),
    })
}

/// Refuse the other side with `code`, and end the stream.
async fn refuse<S>(stream: &mut S, code: RefuseCode) -> LinkError
where
    S: AsyncWrite + Unpin,
{
    let _ = send(stream, &LinkFrame::Refuse { code }).await;
    let _ = stream.shutdown().await;
    LinkError::Rejected(code)
}

/// Check the other side's record now, or, when this device does not know
/// it yet but the other holds a newer log, after the logs are level
/// (`None`): the device may be added in the entries it brings.
fn check_or_defer(
    membership: &dyn Membership,
    peer: &TransportKey,
    person: Option<&str>,
    theirs: &Hello,
) -> Result<Option<String>, RefuseCode> {
    match membership.check(peer, person, &theirs.record) {
        Ok(device) => Ok(Some(device)),
        Err(RefuseCode::NotMember) if membership.compare(&theirs.tip) == TipOrder::WeAreBehind => {
            Ok(None)
        }
        Err(code) => Err(code),
    }
}

/// The device a deferred check finds, against the levelled log.
fn recheck(
    membership: &dyn Membership,
    peer: &TransportKey,
    person: Option<&str>,
    theirs: &Hello,
    checked: Option<String>,
) -> Result<String, RefuseCode> {
    match checked {
        Some(device) => Ok(device),
        None => membership.check(peer, person, &theirs.record),
    }
}

/// Bring the two key logs level, once both tips are known. The side that
/// is ahead sends; a fork refuses: the acceptor says so, the caller waits
/// to hear it.
async fn level<S>(
    stream: &mut S,
    membership: &dyn Membership,
    theirs: &Hello,
    acceptor: bool,
    wait: Duration,
) -> Result<(), LinkError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    match membership.compare(&theirs.tip) {
        TipOrder::Same => Ok(()),
        TipOrder::Fork if acceptor => Err(refuse(stream, RefuseCode::Fork).await),
        // The acceptor sees the same fork and says so.
        TipOrder::Fork => match next(stream, wait).await? {
            LinkFrame::Refuse { code } => Err(LinkError::Refused(code)),
            _ => Err(refuse(stream, RefuseCode::Fork).await),
        },
        TipOrder::TheyAreBehind => {
            let entries = membership.entries_after(&theirs.tip);
            send(stream, &LinkFrame::Log { entries }).await
        }
        TipOrder::WeAreBehind => match next(stream, wait).await? {
            LinkFrame::Log { entries } => match membership.append(&entries) {
                Ok(()) => Ok(()),
                Err(code) => Err(refuse(stream, code).await),
            },
            LinkFrame::Refuse { code } => Err(LinkError::Refused(code)),
            _ => Err(refuse(stream, RefuseCode::Version).await),
        },
    }
}

/// The caller's side, on the first stream of a connection it dialled to
/// `peer`.
pub(crate) async fn call<S>(
    stream: &mut S,
    peer: &TransportKey,
    membership: &dyn Membership,
    wait: Duration,
) -> Result<Outcome, LinkError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let own = membership.hello();
    let hello = Hello {
        versions: LINK_VERSIONS.to_vec(),
        kind: Some(PeerKind::Device),
        person: Some(own.person),
        record: own.record,
        tip: own.tip,
    };
    send(stream, &LinkFrame::Hello(hello)).await?;
    let theirs = match next(stream, wait).await? {
        LinkFrame::Hello(theirs) => theirs,
        LinkFrame::Refuse { code } => return Err(LinkError::Refused(code)),
        _ => return Err(refuse(stream, RefuseCode::Version).await),
    };
    let Some(version) = negotiate(LINK_VERSIONS, &theirs.versions) else {
        return Err(refuse(stream, RefuseCode::Version).await);
    };
    let checked = check_or_defer(membership, peer, None, &theirs);
    let checked = match checked {
        Ok(checked) => checked,
        Err(code) => return Err(refuse(stream, code).await),
    };
    level(stream, membership, &theirs, false, wait).await?;
    let device = match recheck(membership, peer, None, &theirs, checked) {
        Ok(device) => device,
        Err(code) => return Err(refuse(stream, code).await),
    };
    match next(stream, wait).await? {
        LinkFrame::Ready { roles } => Ok(Outcome {
            device,
            version,
            roles,
        }),
        LinkFrame::Refuse { code } => Err(LinkError::Refused(code)),
        _ => Err(refuse(stream, RefuseCode::Version).await),
    }
}

/// The acceptor's side, on the first stream of a connection `peer` opened.
/// `full` refuses a member with `not_allowed` after its record verified:
/// this node is at its limit of devices.
pub(crate) async fn answer<S>(
    stream: &mut S,
    peer: &TransportKey,
    membership: &dyn Membership,
    access: &dyn Access,
    full: bool,
    wait: Duration,
) -> Result<Outcome, LinkError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let theirs = match next(stream, wait).await {
        Ok(LinkFrame::Hello(theirs)) => theirs,
        Ok(_) => return Err(refuse(stream, RefuseCode::Version).await),
        Err(LinkError::Protocol(_)) => return Err(refuse(stream, RefuseCode::Version).await),
        Err(error) => return Err(error),
    };
    let Some(version) = negotiate(&theirs.versions, LINK_VERSIONS) else {
        return Err(refuse(stream, RefuseCode::Version).await);
    };
    // Only the person's own devices dial an engine.
    if theirs.kind != Some(PeerKind::Device) {
        return Err(refuse(stream, RefuseCode::NotMember).await);
    }
    let Some(person) = theirs.person.as_deref() else {
        return Err(refuse(stream, RefuseCode::NotMember).await);
    };
    let own = membership.hello();
    // A device added in entries this host lacks is only known once it has
    // sent them: then this host says who it is first, to a caller that
    // names this host's person and holds a newer log.
    let checked = match person == own.person {
        true => check_or_defer(membership, peer, Some(person), &theirs),
        false => membership
            .check(peer, Some(person), &theirs.record)
            .map(Some),
    };
    let checked = match checked {
        Ok(checked) => checked,
        Err(code) => return Err(refuse(stream, code).await),
    };
    let allowed = |device: &str| access.roles(device).filter(|_| !full);
    if let Some(device) = &checked {
        if allowed(device).is_none() {
            return Err(refuse(stream, RefuseCode::NotAllowed).await);
        }
    }
    let hello = Hello {
        versions: LINK_VERSIONS.to_vec(),
        kind: None,
        person: None,
        record: own.record,
        tip: own.tip,
    };
    send(stream, &LinkFrame::Hello(hello)).await?;
    level(stream, membership, &theirs, true, wait).await?;
    let device = match recheck(membership, peer, Some(person), &theirs, checked) {
        Ok(device) => device,
        Err(code) => return Err(refuse(stream, code).await),
    };
    let Some(roles) = allowed(&device) else {
        return Err(refuse(stream, RefuseCode::NotAllowed).await);
    };
    send(
        stream,
        &LinkFrame::Ready {
            roles: roles.clone(),
        },
    )
    .await?;
    Ok(Outcome {
        device,
        version,
        roles,
    })
}

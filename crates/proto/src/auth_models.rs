// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The model checks of [`crate::auth`], made once the engine knows which
//! model a call runs on.

use super::{denied, Caller};
use crate::WireError;

/// The check the engine makes once it knows which model a call runs on:
/// the default it chose, and whether that model is remote.
///
/// A remote caller's sessions run on this host's own models only: a remote
/// model answers `model_not_local`.
pub fn authorize_model(caller: Caller<'_>, model: &str, remote: bool) -> Result<(), WireError> {
    let (id, capabilities) = match caller {
        Caller::App { id, capabilities } => (id, capabilities),
        Caller::Remote { .. } if remote => return Err(crate::remote::model_not_local(model)),
        Caller::Shell | Caller::Remote { .. } => return Ok(()),
    };
    match &capabilities.models {
        Some(access) if access.permits(model, remote) => Ok(()),
        Some(access) if access.names(model) => Err(denied(id, "use remote models")),
        _ => Err(denied(id, format_args!("use model {model}"))),
    }
}

/// Every model a session from `sessions.create` may run on, each for the
/// engine to check with [`authorize_model`] once it knows where the model
/// runs. The reply model is the one the call names (`named`) when it names
/// one, else the `[model] id` of a preset of the app's own (`own`): a named
/// model replaces the preset's, which then never runs. The preset's
/// `title_model` is listed either way, since the title step runs on it
/// whatever the call names. `own` is `None` for a built-in preset, which is
/// the engine's choice. Each model is listed once, reply model first.
pub fn session_models<'a>(
    named: Option<&'a str>,
    own: Option<(&'a str, Option<&'a str>)>,
) -> Vec<&'a str> {
    let reply = named.or(own.map(|(id, _)| id));
    let title = own.and_then(|(_, title)| title);
    let mut models: Vec<&str> = reply.into_iter().collect();
    if let Some(title) = title.filter(|t| !models.contains(t)) {
        models.push(title);
    }
    models
}

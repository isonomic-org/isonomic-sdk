// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! Which schema a sql call runs in, and what an app may do there.

use super::denied;
use crate::manifest::{check_schema_name, Manifest, ManifestError};
use crate::{ErrorCode, WireError};

/// What an app may do in the schema a sql call runs in. Whatever the access,
/// the engine runs every app call under that app's own database role, which
/// may read and write its own schemas and only read the ones it lists, as
/// one prepared statement (never several in one string), and resets the
/// session's state between calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SchemaAccess {
    /// The app's own schema, or the shell: read and write.
    ReadWrite,
    /// A schema the app lists under `capabilities.sql.schemas` but does not
    /// own. The engine opens the transaction read-only from its start
    /// (`BEGIN READ ONLY`) and sends the statement as one prepared statement,
    /// so a statement that would change data fails whatever the method or
    /// the statement.
    ReadOnly,
}

/// Which schema a sql call runs in, and whether this app may use it there:
/// its own schemas for anything, the schemas its manifest lists for reads
/// only. `named` absent means the app's first own schema. The shell
/// (`manifest` absent) may use any schema it names. The same check as
/// [`schema_access`], without the access level.
pub fn authorize_schema(
    manifest: Option<&Manifest>,
    named: Option<&str>,
    write: bool,
) -> Result<String, WireError> {
    schema_access(manifest, named, write).map(|(schema, _)| schema)
}

/// [`authorize_schema`], also giving the access the engine must apply when
/// it runs the call: a [`SchemaAccess::ReadOnly`] call runs in a read-only
/// transaction. `write` is true for `sql.execute` and `sql.batch`, which a
/// read-only schema refuses outright.
pub fn schema_access(
    manifest: Option<&Manifest>,
    named: Option<&str>,
    write: bool,
) -> Result<(String, SchemaAccess), WireError> {
    let Some(manifest) = manifest else {
        let named = named
            .ok_or_else(|| WireError::new(ErrorCode::BadRequest, "the shell must name a schema"))?;
        // The shell may use reserved schemas, but only well-formed names.
        return match check_schema_name(named) {
            Err(e @ ManifestError::BadSchema(_)) => {
                Err(WireError::new(ErrorCode::BadRequest, e.to_string()))
            }
            _ => Ok((named.to_string(), SchemaAccess::ReadWrite)),
        };
    };
    let own = |s: &str| manifest.schemas.iter().any(|o| o.name == s);
    let schema = match named {
        Some(s) => s.to_string(),
        None => match manifest.schemas.first() {
            Some(first) => first.name.clone(),
            None => return Err(denied(&manifest.id, "use sql without a schema of its own")),
        },
    };
    let listed =
        (manifest.capabilities.sql.as_ref()).is_some_and(|sql| sql.schemas.contains(&schema));
    match (own(&schema), listed, write) {
        (true, _, _) => Ok((schema, SchemaAccess::ReadWrite)),
        (false, true, false) => Ok((schema, SchemaAccess::ReadOnly)),
        (false, true, true) => Err(denied(&manifest.id, format_args!("write to {schema}"))),
        _ => Err(denied(&manifest.id, format_args!("use schema {schema}"))),
    }
}

/// The check for `sql.query` and `sql.subscribe`: [`schema_access`] for a
/// read, and in a read-only schema `sql` must also be one plain read
/// ([`crate::sql::is_plain_read`]), else `capability_denied`. One call
/// carries one statement. The test engine relies on this check alone; the
/// engine makes it too, and its read-only transaction, the app's role and
/// the one prepared statement are what hold when a statement the check
/// lets through would still change data, such as a call to a function
/// that writes.
pub fn authorize_read(
    manifest: Option<&Manifest>,
    named: Option<&str>,
    sql: &str,
) -> Result<(String, SchemaAccess), WireError> {
    let (schema, access) = schema_access(manifest, named, false)?;
    if access == SchemaAccess::ReadOnly && !crate::sql::is_plain_read(sql) {
        let app = manifest.map_or("", |m| m.id.as_str());
        return Err(denied(app, format_args!("write to {schema}")));
    }
    Ok((schema, access))
}

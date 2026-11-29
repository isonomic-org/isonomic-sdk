# Tool kits: deviations

Every place the kit code in this repo differs from its design, "Tool kits:
architecture v0.3": what, and why. References are named by ID only; the
register lives in the design. Newest entries go at the end of their
section.

## Planned deviations

The design's own rules (grants, access before the verdict, flat inputs,
result caps, the three-flag rule) are listed in the harness's
`docs/kits-deviations.md`. They hold here unchanged: this repo carries the
harness's types and adds none of its own to them.

## The permissions interface, remembered approvals and kits (#59)

References opened: none named for this issue. It follows the SDK's own
wire rules: new fixture lines only, tolerant decoding.

1. **The schema revision stays 1.** The design gives the kit fields
   revision 2, or revision 1 if they land with display widgets. The harness
   kept revision 1 (its deviation 10), and the SDK reports what the harness
   ships.
2. **The kit tool specs are re-exported as the harness ships them.**
   `agents::kits` carries harness-core's `FILES_SPECS`, `kit_spec`,
   `KitSpec`, `KitField` and `files_errors` beside the frame's types. Only
   the files kit has specs at the pinned commit; the other kits' specs join
   as the pin moves. Nothing was copied into the SDK. (Until the pin
   reached the files kit, this entry recorded that no spec was re-exported.)
3. **Three of the six conformance checks wait.** `permissions.shell_only`,
   `permissions.scoped` and `permissions.request_needs_person` are built,
   and fail against the token-stripping proxy. `permissions.revoked`,
   `kits.remember` and `kits.offered` each need a turn in a session: a
   kit tool called, or the tool list a step was offered. The pinned harness
   now has the files kit and its presets name it, but no conformance check
   sends input (a check cannot know a real model's words), and that rule
   is not changed here. The test engine's own tests, which script its
   model, cover them (`testkit/tests/kits.rs` and `permissions.rs`): after
   a revoke the next read through `read_file` is refused and the next
   session's list has no kit tool; `remember: session` on a files change
   reaches the host, covers the next change in that session and not in
   another, needs the person's token and is cut to what the request
   offers; and an app whose manifest does not name a kit is never granted
   it and never offered one of its tools, under either built-in preset.
   An earlier version of this entry claimed that cover before a test
   showed `remember` reaching the host.
4. **The wire shapes are this repo's.** The design gives the four methods
   and what each carries in prose. The field names (`grant`, `permission`,
   `ask`, `access`, `expires_at`), the one reply (`permissions`, for grant and
   list) and the ids are chosen here, and frozen by the new fixture lines.
5. **A no is a revoke.** The design records each answer, yes or no, with
   four methods. A no to a kit's first question is `permissions.revoke` of
   that kit, which reads `off` from then on, whether or not it was on.
6. **`files` has no switch.** The design lists kit switches beside linked
   folders. The files kit's permissions are the folders, so `kits` leaves it
   out and the test engine refuses `grant { kit: "files" }`.
7. **Commands in a folder are not on the wire.** The design's folder sheet
   also asks whether commands may run there. `access` is `read` or
   `read_write` only; it is an open enum, so the shell kit can add to it.
8. **`permissions.request` reuses `missing_user_action`.** The design adds
   one error code, `not_linkable`; a request without a token answers the
   code a decision without one already answers.
9. **How a request reaches the window, and how its token is minted, are
   not built.** The design says the window is asked and that the call needs
   a user-action token, and names no event, call or mint for either. The
   existing mint is bound to a session and an approval. Nothing was
   invented: the test engine records requests for tests to read and mints
   the token from its scripting handle. This needs the owner's decision
   before an engine can complete a request.
10. **The scratch root is the temporary directory, by path alone.** The
    test engine opens nothing: a folder is linkable when its path lies
    strictly inside the temporary directory. A linked folder is linked,
    empty, in the harness's in-memory file store, which the host's files
    kit works on; the test engine has no call that puts a file there.
11. **The test engine does not model `session` or `expires_at` on a grant**
    (`unsupported`), and lists no remembered approvals: the host's
    in-memory grants keep neither a session-wide standing grant nor a
    listing of what they remember.
12. **One more harness crate, `harness-toolkit`,** at the pinned commit,
    for the in-memory grants and the in-memory file store the host already
    uses. `harness-host` re-exports neither. It is in house and comes from
    the same repository as `harness-host`.
13. **One conformance check makes an empty folder** under the temporary
    directory and removes it, so an engine that opens what it links has
    something to open. The other checks still speak the wire alone.
14. **A narrowed manifest drops what it no longer names.** The design says
    a manifest must name the kits an app may ever offer, and is silent on
    a manifest approved again with fewer. "Never offered" is read the safe
    way: on that approval the engine ends everything the app held for each
    dropped kit (folders, switches, grants and the remembered approvals
    resting on them) and does not hide it for later. Naming the kit again
    asks the person anew. The interface doc states the rule for the engine.
15. **A grant's end time is `expires_at`,** in milliseconds, the name the
    approval request already uses. The design says "until this time" and
    names no field.
16. **A remembered approval's `effect` and `scope` may be absent** to a
    client, so one entry of a newer kind cannot make the whole reply
    unreadable. An engine sends both for the kinds the design names.
17. **`agents.kits` is validated:** a kit named twice or an empty name is
    an invalid manifest. The design does not say; a duplicate would list
    two switches for one kit.

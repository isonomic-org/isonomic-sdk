# Conformance: the `sign_in` group

`run_sign_in(connector, service)` runs apart from `run`, against an engine whose sign-in service is a test one: the test engine's own, or a test sign-in program whose codes land in a mailbox file. `service` is the caller's `TestSignIn`: `code(email)` reads the code the service just sent there, never one read before, and `allow_resend(email, resend_at)` lets it send another now (move its clock on, or wait). The group has one check, with its own limit (`SIGN_IN_LIMIT`, two minutes, for a service that must be waited on).

| Check | What it proves |
| --- | --- |
| `sign_in.email_round_trip` | On a computer that is not signed in, a new email (`SIGN_IN_EMAIL`, unknown to the service) verifies `new` and `email_create` makes an `email` account at this computer's own address, whose methods read the email. Signed out with its data kept, the same email verifies `existing` and `email_join` brings this computer back in at that address. It signs out again at the end, and so does the group after a failure that left an account it made |

The group turns "Only this device" off for its run (`models.remote`) and back as it was. `crates/conformance/tests/sign_in.rs` runs it against the test engine, and shows it fails when no code can be read or the service already knows the email.

**Engine:** run it in the engine's own tests against its test sign-in program (`email-login-test` with a mailbox), reading `code` from the mailbox file. QA's "Recover an account with email" case is this check.

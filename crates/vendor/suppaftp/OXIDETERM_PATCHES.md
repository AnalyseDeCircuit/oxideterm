# OxideTerm patches for suppaftp 12.0.0

Base: [published crate](https://crates.io/crates/suppaftp/12.0.0),
[upstream revision](https://github.com/veeso/suppaftp/tree/38f17ee5984c8b3b3d132daea0e4f61e7c45e2d5/crates/suppaftp)
from the archive's `.cargo_vcs_info.json`. The sources retain their
MIT OR Apache-2.0 license; both license files come from that revision.
The application ships the MIT text. The normalized manifest is used locally,
with publishing disabled, local license paths and an optional zeroize dependency
for Tokio. The workspace patch is pinned to the exact version. The upstream
Docker test suite is not part of the OxideTerm workspace.

## Explicit FTPS on Tokio

[RFC 4217 §12.1, note 1](https://www.rfc-editor.org/rfc/rfc4217#section-12.1)
allows servers to reject PBSZ/PROT until after login. In `src/async_ftp/tokio_ftp.rs`,
`into_secure_control` performs the original AUTH TLS exchange and connector
handshake. Its opaque `SecureControl` handle exposes login and private data
negotiation, not file operations, raw commands or a clear-channel transition.
`protect_data` consumes that handle and returns a usable stream only after
successful replies to both PBSZ 0 and PROT P. The original `into_secure`
still negotiates both commands before returning, without logging in.

OxideTerm logs in between these steps. There is no implicit retry, plaintext
fallback or change to the rustls verifier, domain or passive socket builder.
The Tokio control channel writes PASS from a single zeroizing command buffer
without tracing its contents and retains command-line validation. Keep the
application's no-log feature: server replies can echo credentials.

When rebasing, compare against the published crate, keep the two ordering
contracts distinct and verify the strict TLS and rejection cases in
`crates/transfer/oxideterm-ftp/src/tests.rs`. Do not switch back to an unpatched
version until the upstream API supports this ordering without an unprotected
transfer window.

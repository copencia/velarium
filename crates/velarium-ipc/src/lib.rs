//! Versioned, deny-by-default IPC between untrusted web content and a native
//! Velarium host.
//!
//! The threat model assumes the renderer may be compromised: every field of
//! an incoming message is attacker-controlled. Trust comes only from what the
//! native host attests about the caller (the webview and its committed
//! top-level origin), never from the message itself.
//!
//! A message is processed in this order, stopping at the first failure:
//!
//! 1. size and nesting-depth bounds ([`Limits`]);
//! 2. strict envelope decoding (unknown or duplicate fields are rejected);
//! 3. protocol version ([`PROTOCOL_VERSION`]);
//! 4. session validation against the host-attested caller ([`SessionTable`]);
//! 5. command lookup and capability check ([`Policy`]); unknown commands and
//!    missing grants return the same error so pages cannot enumerate commands;
//! 6. typed payload decoding ([`Command::Request`]);
//! 7. the handler, whose response is bounded like the request.
//!
//! No command may be registered in a prohibited namespace such as `shell`,
//! `fs` or `usb` (see [`PROHIBITED_NAMESPACES`]).
//!
//! See `docs/adr/0002-ipc-capabilities.md` for the design record.

mod capability;
mod dispatch;
mod envelope;
mod error;
mod limits;
mod name;
mod origin;
mod session;

pub use capability::{Capability, Policy};
pub use dispatch::{CallContext, Command, CommandError, Dispatcher, RegistrationError};
pub use envelope::{MAX_SAFE_ID, PROTOCOL_VERSION};
pub use error::ErrorCode;
pub use limits::Limits;
pub use name::{NameError, PROHIBITED_NAMESPACES, RESERVED_NAMESPACE};
pub use origin::{Origin, OriginError};
pub use session::{SessionError, SessionTable, SessionToken, WebViewId};

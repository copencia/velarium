use std::collections::HashMap;
use std::fmt;
use std::panic::{catch_unwind, AssertUnwindSafe};

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::value::{to_raw_value, RawValue};

use crate::capability::{Capability, Policy};
use crate::envelope::{self, IdOnly, Request, MAX_SAFE_ID, PROTOCOL_VERSION};
use crate::error::ErrorCode;
use crate::limits::{exceeds_depth, Limits};
use crate::name::{self, NameError};
use crate::origin::Origin;
use crate::session::{SessionTable, WebViewId};

/// A typed command contract.
///
/// `Request` should use `#[serde(deny_unknown_fields)]` so unexpected input
/// is rejected rather than ignored.
pub trait Command: 'static {
    /// Dotted command name, e.g. `app.orders.get`.
    const NAME: &'static str;
    /// Capability the caller's origin must hold.
    const CAPABILITY: &'static str;
    type Request: DeserializeOwned;
    type Response: Serialize;
}

/// The host-attested caller, passed to handlers.
#[derive(Debug, Clone)]
pub struct CallContext {
    pub webview: WebViewId,
    pub origin: Origin,
}

/// A failure a handler chooses to report to web content. The message is
/// shown to the page, so it must not contain internal details.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandError {
    message: String,
}

impl CommandError {
    const MAX_MESSAGE_CHARS: usize = 256;

    pub fn new(message: impl Into<String>) -> CommandError {
        let message: String = message.into();
        CommandError {
            message: message.chars().take(Self::MAX_MESSAGE_CHARS).collect(),
        }
    }
}

/// Why a command could not be registered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegistrationError {
    InvalidName(NameError),
    InvalidCapability(NameError),
    Duplicate,
}

impl fmt::Display for RegistrationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RegistrationError::InvalidName(e) => write!(f, "invalid command name: {e}"),
            RegistrationError::InvalidCapability(e) => write!(f, "invalid capability: {e}"),
            RegistrationError::Duplicate => f.write_str("command is already registered"),
        }
    }
}

impl std::error::Error for RegistrationError {}

type Handler = Box<dyn Fn(&CallContext, &RawValue) -> Outcome + Send + Sync>;

enum Outcome {
    Ok(Box<RawValue>),
    BadPayload,
    Failed(CommandError),
    Internal,
}

struct Entry {
    capability: Capability,
    handler: Handler,
}

/// Validates and routes requests from web content to registered commands.
pub struct Dispatcher {
    limits: Limits,
    policy: Policy,
    commands: HashMap<String, Entry>,
}

impl Dispatcher {
    /// A dispatcher with no commands. With an empty policy every request is
    /// denied.
    pub fn new(policy: Policy, limits: Limits) -> Dispatcher {
        Dispatcher {
            limits,
            policy,
            commands: HashMap::new(),
        }
    }

    /// Registers an application command. Commands in prohibited namespaces or
    /// the reserved `velarium` namespace are refused.
    pub fn register<C, F>(&mut self, handler: F) -> Result<(), RegistrationError>
    where
        C: Command,
        F: Fn(&CallContext, C::Request) -> Result<C::Response, CommandError>
            + Send
            + Sync
            + 'static,
    {
        name::validate(C::NAME, false).map_err(RegistrationError::InvalidName)?;
        let capability =
            Capability::new(C::CAPABILITY).map_err(RegistrationError::InvalidCapability)?;
        self.insert::<C, F>(capability, handler)
    }

    /// Registers `velarium.runtime.info`, which reports the protocol and
    /// crate version. Like every command it requires an explicit grant of
    /// the `velarium.runtime.info` capability.
    pub fn register_runtime_info(&mut self) -> Result<(), RegistrationError> {
        let capability = Capability::builtin(RuntimeInfo::CAPABILITY)
            .map_err(RegistrationError::InvalidCapability)?;
        self.insert::<RuntimeInfo, _>(capability, |_, _: EmptyRequest| {
            Ok(RuntimeInfoResponse {
                protocol: PROTOCOL_VERSION,
                version: env!("CARGO_PKG_VERSION"),
            })
        })
    }

    fn insert<C, F>(&mut self, capability: Capability, handler: F) -> Result<(), RegistrationError>
    where
        C: Command,
        F: Fn(&CallContext, C::Request) -> Result<C::Response, CommandError>
            + Send
            + Sync
            + 'static,
    {
        if self.commands.contains_key(C::NAME) {
            return Err(RegistrationError::Duplicate);
        }
        let handler: Handler = Box::new(move |ctx, payload| {
            let Ok(request) = serde_json::from_str::<C::Request>(payload.get()) else {
                return Outcome::BadPayload;
            };
            match handler(ctx, request) {
                Ok(response) => match to_raw_value(&response) {
                    Ok(raw) => Outcome::Ok(raw),
                    Err(_) => Outcome::Internal,
                },
                Err(e) => Outcome::Failed(e),
            }
        });
        self.commands.insert(
            C::NAME.to_owned(),
            Entry {
                capability,
                handler,
            },
        );
        Ok(())
    }

    /// Processes one request from `webview`, whose committed top-level origin
    /// the host attests as `origin`. Always returns a response to deliver to
    /// that webview.
    pub fn dispatch(
        &self,
        sessions: &SessionTable,
        webview: WebViewId,
        origin: &Origin,
        message: &[u8],
    ) -> Vec<u8> {
        if message.len() > self.limits.max_message_bytes {
            return self.error(None, ErrorCode::MessageTooLarge);
        }
        if exceeds_depth(message, self.limits.max_depth) {
            return self.error(None, ErrorCode::MessageTooLarge);
        }
        let request: Request = match serde_json::from_slice(message) {
            Ok(r) => r,
            Err(_) => {
                let id = serde_json::from_slice::<IdOnly>(message)
                    .ok()
                    .and_then(|r| r.id)
                    .filter(|id| *id <= MAX_SAFE_ID);
                return self.error(id, ErrorCode::InvalidMessage);
            }
        };
        if request.id > MAX_SAFE_ID {
            return self.error(None, ErrorCode::InvalidMessage);
        }
        let id = Some(request.id);
        if request.v != PROTOCOL_VERSION {
            return self.error(id, ErrorCode::UnsupportedVersion);
        }
        if !sessions.validate(webview, origin, request.session) {
            return self.error(id, ErrorCode::InvalidSession);
        }
        // Unknown and unauthorized commands are indistinguishable to the caller.
        let entry = match self.commands.get(request.cmd) {
            Some(entry) if self.policy.allows(origin, &entry.capability) => entry,
            _ => return self.error(id, ErrorCode::NotPermitted),
        };
        let ctx = CallContext {
            webview,
            origin: origin.clone(),
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| (entry.handler)(&ctx, request.payload)))
            .unwrap_or(Outcome::Internal);
        match outcome {
            Outcome::Ok(raw) => {
                let response = envelope::ok(request.id, &raw);
                if response.len() > self.limits.max_message_bytes {
                    self.error(id, ErrorCode::Internal)
                } else {
                    response
                }
            }
            Outcome::BadPayload => self.error(id, ErrorCode::InvalidPayload),
            Outcome::Failed(e) => envelope::err(id, ErrorCode::CommandFailed, &e.message),
            Outcome::Internal => self.error(id, ErrorCode::Internal),
        }
    }

    fn error(&self, id: Option<u64>, code: ErrorCode) -> Vec<u8> {
        envelope::err(id, code, code.default_message())
    }
}

struct RuntimeInfo;

impl Command for RuntimeInfo {
    const NAME: &'static str = "velarium.runtime.info";
    const CAPABILITY: &'static str = "velarium.runtime.info";
    type Request = EmptyRequest;
    type Response = RuntimeInfoResponse;
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct EmptyRequest {}

#[derive(Serialize)]
struct RuntimeInfoResponse {
    protocol: u32,
    version: &'static str,
}

use serde::Serialize;

/// Error codes returned to web content. The set is part of the versioned
/// protocol; messages are deliberately generic and never include host
/// internals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request exceeds the size or nesting limits.
    MessageTooLarge,
    /// The request is not a well-formed envelope.
    InvalidMessage,
    /// The request's protocol version is not supported.
    UnsupportedVersion,
    /// The session token is missing, stale or does not match the caller.
    InvalidSession,
    /// The command does not exist or the caller lacks its capability.
    NotPermitted,
    /// The payload does not match the command's request type.
    InvalidPayload,
    /// The command ran and reported a failure.
    CommandFailed,
    /// The host could not complete the request.
    Internal,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::MessageTooLarge => "message_too_large",
            ErrorCode::InvalidMessage => "invalid_message",
            ErrorCode::UnsupportedVersion => "unsupported_version",
            ErrorCode::InvalidSession => "invalid_session",
            ErrorCode::NotPermitted => "not_permitted",
            ErrorCode::InvalidPayload => "invalid_payload",
            ErrorCode::CommandFailed => "command_failed",
            ErrorCode::Internal => "internal",
        }
    }

    pub(crate) fn default_message(self) -> &'static str {
        match self {
            ErrorCode::MessageTooLarge => "The request exceeds the allowed size.",
            ErrorCode::InvalidMessage => "The request is not a valid message.",
            ErrorCode::UnsupportedVersion => "The request uses an unsupported protocol version.",
            ErrorCode::InvalidSession => "The request session is not valid.",
            ErrorCode::NotPermitted => "The request is not permitted.",
            ErrorCode::InvalidPayload => "The request payload is not valid for this command.",
            ErrorCode::CommandFailed => "The command could not be completed.",
            ErrorCode::Internal => "The host could not complete the request.",
        }
    }
}

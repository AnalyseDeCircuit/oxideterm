use serde::{Deserialize, Deserializer};
use thiserror::Error;

use super::{impl_packet_for, impl_request_id, Packet, RequestId};

/// Error Codes for SSH_FXP_STATUS
///
/// Unknown status codes (for example from later SFTP drafts or vendor extensions)
/// deserialize as [`StatusCode::Failure`] so a single non-standard reply does not
/// terminate the live SFTP session.
#[derive(Debug, Error, Clone, Copy, PartialEq, Serialize)]
pub enum StatusCode {
    /// Indicates successful completion of the operation.
    #[error("Ok")]
    Ok = 0,
    /// Indicates end-of-file condition; for SSH_FX_READ it means that no more data is available in the file,
    /// and for SSH_FX_READDIR it indicates that no more files are contained in the directory.
    #[error("Eof")]
    Eof = 1,
    /// A reference is made to a file which should exist but doesn't.
    #[error("No such file")]
    NoSuchFile = 2,
    /// Authenticated user does not have sufficient permissions to perform the operation.
    #[error("Permission denied")]
    PermissionDenied = 3,
    /// A generic catch-all error message;
    /// it should be returned if an error occurs for which there is no more specific error code defined.
    #[error("Failure")]
    Failure = 4,
    /// May be returned if a badly formatted packet or protocol incompatibility is detected.
    #[error("Bad message")]
    BadMessage = 5,
    /// A pseudo-error which indicates that the client has no connection to the server
    /// (it can only be generated locally by the client, and MUST NOT be returned by servers).
    #[error("No connection")]
    NoConnection = 6,
    /// A pseudo-error which indicates that the connection to the server has been lost
    /// (it can only be generated locally by the client, and MUST NOT be returned by servers).
    #[error("Connection lost")]
    ConnectionLost = 7,
    /// Indicates that an attempt was made to perform an operation which is not supported for the server
    /// (it may be generated locally by the client if e.g. the version number exchange indicates that a required feature is not supported by the server,
    /// or it may be returned by the server if the server does not implement an operation).
    #[error("Operation unsupported")]
    OpUnsupported = 8,
}

impl From<u32> for StatusCode {
    fn from(code: u32) -> Self {
        match code {
            0 => Self::Ok,
            1 => Self::Eof,
            2 => Self::NoSuchFile,
            3 => Self::PermissionDenied,
            4 => Self::Failure,
            5 => Self::BadMessage,
            6 => Self::NoConnection,
            7 => Self::ConnectionLost,
            8 => Self::OpUnsupported,
            _ => Self::Failure,
        }
    }
}

impl<'de> Deserialize<'de> for StatusCode {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        u32::deserialize(deserializer).map(Self::from)
    }
}

/// Implementation for SSH_FXP_STATUS as defined in the specification draft
/// <https://datatracker.ietf.org/doc/html/draft-ietf-secsh-filexfer-02#section-7>
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Status {
    pub id: u32,
    pub status_code: StatusCode,
    pub error_message: String,
    pub language_tag: String,
}

impl_request_id!(Status);
impl_packet_for!(Status);

#[cfg(test)]
mod tests {
    use bytes::{Buf, Bytes};

    use super::*;

    fn decode_status_with_code(code: u32) -> Status {
        let mut wire = Bytes::try_from(Packet::Status(Status {
            id: 7,
            status_code: StatusCode::Failure,
            error_message: "vendor denied".to_owned(),
            language_tag: "en-US".to_owned(),
        }))
        .unwrap()
        .to_vec();
        // Frame layout: length (4), type (1), id (4), status code (4).
        wire[9..13].copy_from_slice(&code.to_be_bytes());
        let mut bytes = Bytes::from(wire);
        bytes.advance(4);
        match Packet::try_from(&mut bytes).unwrap() {
            Packet::Status(status) => status,
            other => panic!("expected status packet, got {other:?}"),
        }
    }

    #[test]
    fn unknown_status_codes_fall_back_to_failure_preserving_message() {
        assert_eq!(decode_status_with_code(0).status_code, StatusCode::Ok);
        assert_eq!(
            decode_status_with_code(8).status_code,
            StatusCode::OpUnsupported
        );
        for code in [9, 31, 0xFFFF_FFFE] {
            let status = decode_status_with_code(code);
            assert_eq!(status.status_code, StatusCode::Failure, "code {code}");
            assert_eq!(status.id, 7);
            assert_eq!(status.error_message, "vendor denied");
        }
    }
}

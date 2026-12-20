// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

//! Terminal-native X/Y/ZMODEM and Kermit protocol primitives.
//!
//! This crate owns byte-level modem protocol state that can be fed from
//! terminal PTY chunks. It intentionally avoids blocking file descriptors,
//! GPUI types, and direct filesystem side effects.

pub mod consumer;
pub mod crc;
pub mod detector;
pub mod error;
pub mod io;
pub mod kermit;
pub mod stream;
pub mod xymodem;
pub mod xymodem_transfer;
pub mod zmodem;
pub mod zmodem_transfer;

pub use consumer::{
    ModemConsumer, ModemConsumerEvent, ModemTransferDirection, ModemTransferProfile,
    ModemTransferRequest,
};
pub use detector::{DetectedModemProtocol, ModemDetector};
pub use error::{ModemError, ModemTransferError};
pub use io::{MemoryModemIo, ModemIo};
pub use kermit::{
    receive_kermit, receive_kermit_detected, send_kermit_stream, send_kermit_stream_with_report,
};
pub use stream::{ModemReceiveIo, ModemTransfer, ModemWakeCallback};
pub use zmodem_transfer::receive_zmodem_detected;

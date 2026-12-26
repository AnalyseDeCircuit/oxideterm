// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use crate::ModemError;
use std::borrow::Cow;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KermitCharset {
    #[default]
    Transparent,
    Utf8,
    Latin1,
}

impl KermitCharset {
    pub(super) fn designator(self) -> &'static [u8] {
        match self {
            Self::Transparent => b"A",
            Self::Utf8 => b"CI190",
            Self::Latin1 => b"CI6/100",
        }
    }

    pub(super) fn parse(value: &[u8]) -> Result<Self, ModemError> {
        match value {
            b"A" => Ok(Self::Transparent),
            b"CI190" | b"I190" => Ok(Self::Utf8),
            b"CI6/100" | b"I6/100" => Ok(Self::Latin1),
            _ => Err(ModemError::InvalidFrameEncoding),
        }
    }
}

// A UTF-8 scalar can span two disk reads or two independently checked packets.
#[derive(Default)]
pub(super) struct Transcoder {
    carry: Vec<u8>,
}

impl Transcoder {
    pub(super) fn convert<'a>(
        &mut self,
        data: &'a [u8],
        from: KermitCharset,
        to: KermitCharset,
    ) -> Result<Cow<'a, [u8]>, ModemError> {
        use KermitCharset::*;
        if from == Transparent || to == Transparent || (from == Latin1 && to == Latin1) {
            return Ok(Cow::Borrowed(data));
        }
        if from == Latin1 {
            return Ok(Cow::Owned(
                data.iter()
                    .copied()
                    .map(char::from)
                    .collect::<String>()
                    .into_bytes(),
            ));
        }

        // Only a scalar split across two packets needs a joined buffer.
        let joined = (!self.carry.is_empty()).then(|| [self.carry.as_slice(), data].concat());
        self.carry.clear();
        let input = joined.as_deref().unwrap_or(data);
        let valid = match std::str::from_utf8(input) {
            Ok(value) => value,
            Err(e) if e.error_len().is_none() => {
                self.carry.extend_from_slice(&input[e.valid_up_to()..]);
                std::str::from_utf8(&input[..e.valid_up_to()])
                    .map_err(|_| ModemError::InvalidFrameEncoding)?
            }
            Err(_) => return Err(ModemError::InvalidFrameEncoding),
        };
        if to == Latin1 {
            return valid
                .chars()
                .map(|ch| u8::try_from(ch as u32).map_err(|_| ModemError::InvalidFrameEncoding))
                .collect::<Result<Vec<_>, _>>()
                .map(Cow::Owned);
        }
        let len = valid.len();
        if let Some(mut bytes) = joined {
            bytes.truncate(len);
            Ok(Cow::Owned(bytes))
        } else {
            Ok(Cow::Borrowed(&data[..len]))
        }
    }

    pub(super) fn finish(&self) -> Result<(), ModemError> {
        if self.carry.is_empty() {
            Ok(())
        } else {
            Err(ModemError::InvalidFrameEncoding)
        }
    }
}

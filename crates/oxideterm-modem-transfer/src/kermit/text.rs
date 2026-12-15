// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use crate::ModemError;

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
    pub(super) fn convert(
        &mut self,
        data: &[u8],
        from: KermitCharset,
        to: KermitCharset,
    ) -> Result<Vec<u8>, ModemError> {
        use KermitCharset::*;
        if from == Transparent || to == Transparent {
            return Ok(data.to_vec());
        }
        if from == Latin1 {
            return Ok(if to == Utf8 {
                data.iter()
                    .copied()
                    .map(char::from)
                    .collect::<String>()
                    .into_bytes()
            } else {
                data.to_vec()
            });
        }
        self.carry.extend_from_slice(data);
        let valid = match std::str::from_utf8(&self.carry) {
            Ok(value) => value,
            Err(e) if e.error_len().is_none() => {
                std::str::from_utf8(&self.carry[..e.valid_up_to()])
                    .map_err(|_| ModemError::InvalidFrameEncoding)?
            }
            Err(_) => return Err(ModemError::InvalidFrameEncoding),
        };
        let result = if to == Latin1 {
            valid
                .chars()
                .map(|ch| u8::try_from(ch as u32).map_err(|_| ModemError::InvalidFrameEncoding))
                .collect::<Result<_, _>>()?
        } else {
            valid.as_bytes().to_vec()
        };
        self.carry.drain(..valid.len());
        Ok(result)
    }

    pub(super) fn finish(&self) -> Result<(), ModemError> {
        if self.carry.is_empty() {
            Ok(())
        } else {
            Err(ModemError::InvalidFrameEncoding)
        }
    }
}

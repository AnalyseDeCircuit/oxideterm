// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use crate::ModemError;

use super::{KermitTransferMode, tochar, unchar};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct KermitFileAttributes {
    pub file_type: Option<KermitTransferMode>,
    pub size_bytes: Option<u64>,
    pub size_kb: Option<u64>,
    pub mtime_utc: Option<String>,
    pub disposition: Option<char>,
    pub charset: Option<super::KermitCharset>,
    pub identity: Option<String>,
    pub permissions: Option<u32>,
}

fn append(out: &mut Vec<u8>, tag: u8, value: &[u8]) -> Result<(), ModemError> {
    let len = u8::try_from(value.len()).map_err(|_| ModemError::InvalidLength)?;
    out.extend([tag, tochar(len)?]);
    out.extend_from_slice(value);
    Ok(())
}

fn field<'a>(bytes: &mut &'a [u8]) -> Result<(u8, &'a [u8]), ModemError> {
    let [tag, len, rest @ ..] = *bytes else {
        return Err(ModemError::InvalidLength);
    };
    let (value, tail) = rest
        .split_at_checked(unchar(*len)? as usize)
        .ok_or(ModemError::InvalidLength)?;
    *bytes = tail;
    Ok((*tag, value))
}

fn decimal(value: &[u8]) -> Result<u64, ModemError> {
    if !value.iter().all(u8::is_ascii_digit) {
        return Err(ModemError::InvalidLength);
    }
    std::str::from_utf8(value)
        .ok()
        .and_then(|s| s.parse().ok())
        .ok_or(ModemError::InvalidLength)
}

fn timestamp(value: &[u8]) -> Result<&str, ModemError> {
    if !matches!(value.len(), 15 | 17)
        || !value.iter().rev().enumerate().all(|(i, b)| match i {
            2 | 5 => *b == b':',
            8 => *b == b' ',
            _ => b.is_ascii_digit(),
        })
    {
        return Err(ModemError::InvalidFrameEncoding);
    }
    std::str::from_utf8(value).map_err(|_| ModemError::InvalidFrameEncoding)
}

impl KermitFileAttributes {
    pub fn encode(&self) -> Result<Vec<u8>, ModemError> {
        let mut out = Vec::new();
        if let Some(kb) = self.size_kb {
            append(&mut out, b'!', kb.to_string().as_bytes())?;
        }
        if let Some(mode) = self.file_type {
            let value = match mode {
                KermitTransferMode::Binary => b'B',
                KermitTransferMode::Text => b'A',
            };
            append(&mut out, b'"', &[value])?;
        }
        if let Some(time) = &self.mtime_utc {
            append(&mut out, b'#', timestamp(time.as_bytes())?.as_bytes())?;
        }
        if let Some(bytes) = self.size_bytes {
            append(&mut out, b'1', bytes.to_string().as_bytes())?;
        }
        if let Some(charset) = self.charset {
            append(&mut out, b'*', charset.designator())?;
        }
        if let Some(mode) = self.permissions {
            append(&mut out, b'.', b"U1")?;
            append(&mut out, b',', format!("{:04o}", mode & 0o777).as_bytes())?;
        }
        if let Some(id) = &self.identity {
            // System-dependent attribute; unknown peers may ignore it.
            append(&mut out, b'0', format!("OX1:{id}").as_bytes())?;
        }
        if let Some(code) = self.disposition {
            if !code.is_ascii_graphic() {
                return Err(ModemError::InvalidFrameEncoding);
            }
            append(&mut out, b'+', &[code as u8])?;
        }
        Ok(out)
    }

    pub fn decode(mut bytes: &[u8]) -> Result<Self, ModemError> {
        let mut attrs = Self::default();
        let mut unix = false;
        while !bytes.is_empty() {
            let (tag, value) = field(&mut bytes)?;
            match tag {
                b'!' => attrs.size_kb = Some(decimal(value)?),
                b'1' => attrs.size_bytes = Some(decimal(value)?),
                b'"' => {
                    attrs.file_type = Some(match value.first() {
                        Some(b'A') => KermitTransferMode::Text,
                        Some(b'B') => KermitTransferMode::Binary,
                        _ => return Err(ModemError::InvalidFrameEncoding),
                    })
                }
                b'#' => attrs.mtime_utc = Some(timestamp(value)?.to_owned()),
                b'*' => attrs.charset = Some(super::KermitCharset::parse(value)?),
                b'.' => unix = matches!(value, b"U1" | b"UN"),
                b',' if unix && value.len() <= 4 => {
                    attrs.permissions = std::str::from_utf8(value)
                        .ok()
                        .and_then(|s| u32::from_str_radix(s, 8).ok())
                        .map(|m| m & 0o777);
                }
                b'0' if value.starts_with(b"OX1:")
                    && value.len() == 68
                    && value[4..].iter().all(u8::is_ascii_hexdigit) =>
                {
                    attrs.identity = Some(String::from_utf8_lossy(&value[4..]).into_owned());
                }
                b'+' => {
                    let code = value
                        .first()
                        .filter(|c| c.is_ascii_graphic())
                        .ok_or(ModemError::InvalidFrameEncoding)?;
                    attrs.disposition = Some(char::from(*code));
                }
                _ => {}
            }
        }
        Ok(attrs)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KermitAttributeReply {
    Accept,
    Reject(Option<u8>),
    ResendFrom(u64),
}

impl KermitAttributeReply {
    pub fn encode(&self) -> Result<Vec<u8>, ModemError> {
        let mut out = Vec::new();
        match self {
            Self::Accept => {}
            Self::Reject(tag) => {
                out.push(b'N');
                out.extend(tag);
            }
            Self::ResendFrom(offset) => append(&mut out, b'1', offset.to_string().as_bytes())?,
        }
        Ok(out)
    }

    pub fn decode(mut bytes: &[u8]) -> Result<Self, ModemError> {
        match bytes {
            [] | [b'Y'] => Ok(Self::Accept),
            [b'N', tags @ ..] => Ok(Self::Reject(tags.first().copied())),
            [b'1', ..] => {
                let (_, value) = field(&mut bytes)?;
                if !bytes.is_empty() {
                    return Err(ModemError::InvalidLength);
                }
                Ok(Self::ResendFrom(decimal(value)?))
            }
            _ => Err(ModemError::InvalidFrameEncoding),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_fields_and_binary_subtypes_preserve_following_sizes() {
        let attrs = KermitFileAttributes {
            file_type: Some(KermitTransferMode::Binary),
            size_kb: Some(2),
            size_bytes: Some(1025),
            mtime_utc: Some("20261215 10:20:30".into()),
            disposition: Some('R'),
            ..Default::default()
        };
        assert_eq!(
            attrs.encode().unwrap(),
            b"!!2\"!B#120261215 10:20:301$1025+!R"
        );
        let wire = b"!!2\"\"B8#120261215 10:20:30?\"1!1$1025+!R";
        assert_eq!(KermitFileAttributes::decode(wire), Ok(attrs));
        assert_eq!(
            KermitFileAttributes::decode(b"?$ab"),
            Err(ModemError::InvalidLength)
        );
    }

    #[test]
    fn attribute_ack_distinguishes_skip_from_resume_at_zero() {
        use KermitAttributeReply::*;
        assert_eq!(KermitAttributeReply::decode(b"Y"), Ok(Accept));
        for (wire, reply) in [
            (b"".as_slice(), Accept),
            (b"N", Reject(None)),
            (b"N!", Reject(Some(b'!'))),
            (b"1!0", ResendFrom(0)),
            (b"1$4096", ResendFrom(4096)),
        ] {
            assert_eq!(KermitAttributeReply::decode(wire), Ok(reply));
            assert_eq!(reply.encode().unwrap(), wire);
        }
        assert_eq!(
            KermitAttributeReply::decode(b"1$409"),
            Err(ModemError::InvalidLength)
        );
    }
}

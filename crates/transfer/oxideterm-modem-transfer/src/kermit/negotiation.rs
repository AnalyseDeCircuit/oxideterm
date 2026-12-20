// Copyright (C) 2026 OxideTerm contributors.
// SPDX-License-Identifier: GPL-3.0-only

use std::time::Duration;

use crate::ModemError;

use super::{
    CR, DEFAULT_CTL, DEFAULT_QBIN, DEFAULT_REPT, KermitCheckType, KermitConfig, MAX_PACKET_LEN,
    SHORT_MAX, SHORT_OVERHEAD, ctl, tochar, unchar,
};

pub const LP: u8 = 0x02;
pub const SW: u8 = 0x04;
pub const AT: u8 = 0x08;
pub const RESEND: u8 = 0x10;
pub const LS: u8 = 0x20;
const STREAM: u8 = 8;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KermitInitParams {
    pub maxl: u8,
    pub time: u8,
    pub npad: u8,
    pub padc: u8,
    pub eol: u8,
    pub qctl: u8,
    pub qbin: u8,
    pub chkt: KermitCheckType,
    pub rept: u8,
    pub capas: u8,
    pub windo: u8,
    pub maxlx1: u8,
    pub maxlx2: u8,
    pub streaming: bool,
}

fn prefix(byte: u8) -> bool {
    matches!(byte, 33..=62 | 96..=126)
}

impl KermitInitParams {
    pub fn from_config(config: &KermitConfig) -> Self {
        let max = config.max_packet_len.min(MAX_PACKET_LEN);
        let mut capas = 0;
        if config.seven_bit && config.enable_8bit_quoting_if_needed {
            capas |= LS;
        }
        if config.enable_long_packets && max > SHORT_MAX {
            capas |= LP;
        }
        if config.enable_sliding_window && config.window_size > 1 {
            capas |= SW;
        }
        if config.enable_attributes {
            capas |= AT;
            if config.enable_resend {
                capas |= RESEND;
            }
        }
        Self {
            streaming: config.streaming && config.baud_rate.is_none(),
            maxl: max.min(SHORT_MAX) as u8,
            time: config.timeout.as_secs().min(94) as u8,
            npad: 0,
            padc: 0,
            eol: CR,
            qctl: DEFAULT_CTL,
            qbin: if !config.enable_8bit_quoting_if_needed {
                b'N'
            } else if config.seven_bit {
                DEFAULT_QBIN
            } else {
                b'Y'
            },
            chkt: config.check_type,
            rept: if config.enable_repeat_compression {
                DEFAULT_REPT
            } else {
                b' '
            },
            capas,
            windo: if capas & SW != 0 {
                config.window_size.min(31)
            } else {
                1
            },
            maxlx1: if capas & LP != 0 { (max / 95) as u8 } else { 0 },
            maxlx2: if capas & LP != 0 { (max % 95) as u8 } else { 0 },
        }
    }

    pub fn extended_len(&self) -> usize {
        self.maxlx1 as usize * 95 + self.maxlx2 as usize
    }

    pub fn encode(&self) -> Result<Vec<u8>, ModemError> {
        if self.windo > 31 {
            return Err(ModemError::InvalidLength);
        }
        if !prefix(self.qctl) || !ctl(self.padc).is_ascii_graphic() {
            return Err(ModemError::InvalidFrameEncoding);
        }
        let mut fields = vec![
            tochar(self.maxl)?,
            tochar(self.time)?,
            tochar(self.npad)?,
            ctl(self.padc),
            tochar(self.eol)?,
            self.qctl,
            self.qbin,
            self.chkt.wire_char(),
            self.rept,
            tochar(self.capas)?,
            tochar(self.windo)?,
            tochar(self.maxlx1)?,
            tochar(self.maxlx2)?,
        ];
        if self.streaming {
            fields.extend_from_slice(b"0___");
            fields.push(tochar(32 | STREAM)?);
        }
        Ok(fields)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ModemError> {
        let field = |i: usize, default| {
            bytes
                .get(i)
                .copied()
                .filter(|&b| b != b' ')
                .unwrap_or(default)
        };
        let digit = |i: usize, default| {
            bytes
                .get(i)
                .copied()
                .map(unchar)
                .transpose()
                .map(|v| v.unwrap_or(default))
        };
        let capas = digit(9, 0)?;
        // Continuation capability bytes precede WINDO, even if we ignore their bits.
        let mut window = 10;
        let mut flags = capas;
        while flags & 1 != 0 {
            flags = unchar(*bytes.get(window).ok_or(ModemError::InvalidLength)?)?;
            window += 1;
        }
        let windo = digit(window, 1)?;
        if windo > 31 {
            return Err(ModemError::InvalidLength);
        }
        let qctl = field(5, DEFAULT_CTL);
        if !prefix(qctl) {
            return Err(ModemError::InvalidFrameEncoding);
        }
        // A peer advertising LP without the length pair accepts 500 bytes.
        let (maxlx1, maxlx2) = if bytes.len() >= window + 3 {
            (digit(window + 1, 0)?, digit(window + 2, 0)?)
        } else {
            (5, 25)
        };
        Ok(Self {
            maxl: unchar(field(0, b'p'))?,
            time: unchar(field(1, b'%'))?,
            npad: digit(2, 0)?,
            padc: ctl(field(3, b'@')),
            eol: unchar(field(4, b'-'))?,
            qctl,
            qbin: field(6, b'N'),
            chkt: KermitCheckType::try_from(field(7, b'1'))?,
            rept: field(8, b' '),
            capas: capas & !1,
            streaming: digit(window + 7, 0)? & STREAM != 0,
            windo,
            maxlx1,
            maxlx2,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KermitSessionParams {
    pub read_timeout: Duration,
    pub send_max_data_len: usize,
    pub long_packets: bool,
    pub check_type: KermitCheckType,
    pub qbin: Option<u8>,
    pub rept: Option<u8>,
    pub window_size: u8,
    pub attributes_enabled: bool,
    pub resend_enabled: bool,
    pub locking_shift: bool,
    pub streaming: bool,
    pub send_eol: u8,
    pub send_npad: u8,
    pub send_padc: u8,
    pub send_qctl: u8,
    pub recv_qctl: u8,
}

pub fn build_ack_params(local: &KermitConfig, remote: &KermitInitParams) -> KermitInitParams {
    let mut ack = KermitInitParams::from_config(local);
    ack.capas &= remote.capas;
    ack.streaming &= remote.streaming;
    if local.enable_8bit_quoting_if_needed && prefix(remote.qbin) {
        ack.capas |= remote.capas & LS;
    }
    ack.chkt = ack.chkt.min(remote.chkt);
    ack.windo = ack.windo.min(remote.windo).max(1);
    if ack.windo == 1 {
        ack.capas &= !SW;
    }
    if ack.rept != remote.rept || remote.qctl == ack.rept {
        ack.rept = b' ';
    }
    let quote = match (ack.qbin, remote.qbin) {
        (b'Y', other) => other,
        (ours, b'Y') => ours,
        (ours, other) if ours == other => ours,
        _ => b'N',
    };
    ack.qbin = if quote == b'Y'
        || (prefix(quote) && ![ack.qctl, remote.qctl, ack.rept].contains(&quote))
    {
        quote
    } else {
        b'N'
    };
    if !prefix(ack.qbin) {
        ack.capas &= !LS;
    }
    ack
}

impl KermitSessionParams {
    pub fn negotiate(local: &KermitConfig, remote: &KermitInitParams, _is_sender: bool) -> Self {
        // Both roles intersect the same offers; outgoing framing always follows the peer.
        let common = build_ack_params(local, remote);
        let long_packets = common.capas & LP != 0 && remote.extended_len() > SHORT_MAX;
        let limit = if long_packets {
            remote.extended_len().min(common.extended_len())
        } else {
            (remote.maxl.min(common.maxl) as usize).saturating_sub(SHORT_OVERHEAD)
        };
        Self {
            read_timeout: if local.timeout >= Duration::from_secs(1) {
                local
                    .timeout
                    .max(Duration::from_secs(remote.time.min(60) as u64))
            } else {
                local.timeout
            },
            send_max_data_len: limit.saturating_sub(common.chkt.byte_len()),
            long_packets,
            check_type: common.chkt,
            qbin: prefix(common.qbin).then_some(common.qbin),
            rept: prefix(common.rept).then_some(common.rept),
            window_size: if common.capas & SW != 0 {
                common.windo
            } else {
                1
            },
            attributes_enabled: common.capas & AT != 0,
            resend_enabled: common.capas & RESEND != 0,
            locking_shift: common.capas & LS != 0,
            streaming: common.streaming,
            send_eol: remote.eol,
            send_npad: remote.npad,
            send_padc: remote.padc,
            send_qctl: remote.qctl,
            recv_qctl: common.qctl,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_offer_limits_window_and_uses_peer_framing() {
        let wire = b"~%\"@*!&3~>#%9";
        let peer = KermitInitParams::decode(wire).unwrap();
        assert_eq!(peer.encode().unwrap(), wire);
        let local = KermitConfig::default();
        let offer = KermitInitParams::from_config(&local).encode().unwrap();
        assert_eq!(offer[9], b'>');
        let without_resend = KermitConfig {
            enable_resend: false,
            ..local.clone()
        };
        let limited = KermitInitParams::from_config(&without_resend)
            .encode()
            .unwrap();
        assert_eq!(offer[9] - limited[9], 0x10);
        let s = KermitSessionParams::negotiate(&local, &peer, false);
        assert!(s.long_packets && s.attributes_enabled && s.resend_enabled);
        assert_eq!((s.send_max_data_len, s.window_size), (497, 3));
        assert_eq!(s.check_type, KermitCheckType::Type3);
        assert_eq!((s.qbin, s.rept), (Some(b'&'), Some(b'~')));
        assert_eq!(
            (s.send_qctl, s.recv_qctl, s.send_npad, s.send_eol),
            (b'!', b'#', 2, 10)
        );
        assert_eq!(
            build_ack_params(&local, &peer).encode().unwrap(),
            b"~% @-#&3~>#~~"
        );
        let locking_shift = KermitInitParams::decode(b"~% @-#Y3~N#%9").unwrap();
        assert_eq!(locking_shift.capas, LP | SW | AT | LS);
        let s = KermitSessionParams::negotiate(&local, &locking_shift, true);
        assert!(s.attributes_enabled && !s.resend_enabled);
    }

    #[test]
    fn six_byte_ack_cannot_enable_unadvertised_extensions() {
        let peer = KermitInitParams::decode(b"~% @-#").unwrap();
        let s = KermitSessionParams::negotiate(&KermitConfig::default(), &peer, true);
        assert_eq!(s.check_type, KermitCheckType::Type1);
        assert_eq!((s.send_max_data_len, s.window_size), (91, 1));
        assert_eq!((s.rept, s.qbin), (None, None));
        assert!(!s.long_packets && !s.attributes_enabled && !s.resend_enabled);
    }

    #[test]
    fn init_and_ack_negotiate_extensions_and_bound_peer_time() {
        use crate::kermit::{KermitPacketType, packet::decode_packet};
        for (wire, kind) in [
            (b"\x010 S~~ @-#Y3~>#%98\r", KermitPacketType::SendInit),
            (b"\x010 Y~~ @-#Y3~>#%9>\r", KermitPacketType::Ack),
        ] {
            let packet = decode_packet(wire, KermitCheckType::Type1).unwrap();
            assert_eq!(packet.packet_type, kind);
            let peer = KermitInitParams::decode(&packet.data).unwrap();
            for (local_ms, expected_ms) in [(30, 30), (1000, 60000), (70000, 70000)] {
                let local = KermitConfig {
                    timeout: Duration::from_millis(local_ms),
                    ..Default::default()
                };
                let s =
                    KermitSessionParams::negotiate(&local, &peer, kind == KermitPacketType::Ack);
                assert_eq!(s.read_timeout, Duration::from_millis(expected_ms));
                assert!(s.long_packets && s.attributes_enabled && s.resend_enabled);
                assert_eq!((s.window_size, s.send_max_data_len), (3, 497));
                assert_eq!(s.check_type, KermitCheckType::Type3);
            }
        }
    }
}

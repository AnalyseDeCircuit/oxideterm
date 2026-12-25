// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

use super::{CharsetIndex, Handler};

#[inline]
pub(super) fn dispatch(handler: &mut impl Handler, intermediates: &[u8], byte: u8) {
    match (byte, intermediates) {
        (_, [b'('..=b'+' | b'-'..=b'/', ..]) => handler.designate_charset(intermediates, byte),
        (_, [b'%']) | (b'~' | b'}' | b'|', []) => handler.dec_escape(intermediates, byte),
        (b'n', []) => handler.set_active_charset(CharsetIndex::G2),
        (b'o', []) => handler.set_active_charset(CharsetIndex::G3),
        (b'N' | b'O' | b'6' | b'9' | b'V' | b'W', [])
        | (b'3'..=b'6', [b'#'])
        | (b'F' | b'G', [b' ']) => handler.dec_escape(intermediates, byte),
        (b'D', []) => handler.linefeed(),
        (b'E', []) => {
            handler.linefeed();
            handler.carriage_return();
        },
        (b'H', []) => handler.set_horizontal_tabstop(),
        (b'M', []) => handler.reverse_index(),
        (b'Z', []) => handler.identify_terminal(None),
        (b'c', []) => handler.reset_state(),
        (b'7', []) => handler.save_cursor_position(),
        (b'8', [b'#']) => handler.decaln(),
        (b'8', []) => handler.restore_cursor_position(),
        (b'=', []) => handler.set_keypad_application_mode(),
        (b'>', []) => handler.unset_keypad_application_mode(),
        // String terminator, do nothing (parser handles as string terminator).
        (b'\\', []) => (),
        _ => (),
    }
}

// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

use super::{CharsetIndex, Handler, StandardCharset};

#[inline]
pub(super) fn dispatch(handler: &mut impl Handler, intermediates: &[u8], byte: u8) {
    macro_rules! configure_charset {
        ($charset:path, $intermediates:expr) => {{
            let index: CharsetIndex = match $intermediates {
                [b'('] => CharsetIndex::G0,
                [b')'] => CharsetIndex::G1,
                [b'*'] => CharsetIndex::G2,
                [b'+'] => CharsetIndex::G3,
                _ => return,
            };
            handler.configure_charset(index, $charset)
        }};
    }

    match (byte, intermediates) {
        (b'B', intermediates) => configure_charset!(StandardCharset::Ascii, intermediates),
        (b'D', []) => handler.linefeed(),
        (b'E', []) => {
            handler.linefeed();
            handler.carriage_return();
        },
        (b'H', []) => handler.set_horizontal_tabstop(),
        (b'M', []) => handler.reverse_index(),
        (b'Z', []) => handler.identify_terminal(None),
        (b'c', []) => handler.reset_state(),
        (b'0', intermediates) => {
            configure_charset!(StandardCharset::SpecialCharacterAndLineDrawing, intermediates)
        },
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

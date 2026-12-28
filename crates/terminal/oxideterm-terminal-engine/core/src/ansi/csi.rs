// SPDX-License-Identifier: Apache-2.0
//
// This module was originally part of the `alacritty_terminal` crate, which is
// licensed under the Apache License, Version 2.0 and is part of the Alacritty
// project (https://github.com/alacritty/alacritty).
// Adapted by OxideTerm from vte 0.15.0, src/ansi.rs. See ../../NOTICE.

use log::debug;
use crate::parser::Params;

use super::processor::Performer;
use super::sgr::attrs_from_sgr_parameters;
use super::synchronized::SYNC_UPDATE_TIMEOUT;
use super::{
    Attr, ClearMode, CursorShape, CursorStyle, Handler, KeyboardModes, KeyboardModesApplyBehavior,
    LineClearMode, Mode, ModifyOtherKeys, NamedPrivateMode, PrivateMode, ScpCharPath, ScpUpdateMode,
    TabulationClearMode, Timeout,
};

impl<H: Handler, T: Timeout, O: crate::stream::TextObserver> Performer<'_, H, T, O> {
    #[allow(clippy::cognitive_complexity)]
    #[inline]
    pub(super) fn interpret_csi(
        &mut self,
        params: &Params<'_>,
        intermediates: &[u8],
        has_ignored_intermediates: bool,
        action: char,
    ) {
        if has_ignored_intermediates || intermediates.len() > 2 {
            debug!("ignoring invalid CSI header");
            return;
        }

        // These actions consume the leading value even when extra fields
        // follow it. No group iterator is needed for a cursor move or erase.
        let value = params.first();
        let count = value.max(1) as usize;
        let handler = &mut self.handler;
        match (action, intermediates) {
            ('J' | 'K' | 's' | 'r', [b'?'])
            | ('p' | 'q', [b'"'])
            | ('v' | 'w' | 'z' | 'x' | '{' | 'r' | 't' | '}' | '~', [b'$'])
            | ('P' | 'Q' | 'R', [b' '])
            | ('U' | 'V', [])
            | ('x', [b'*'])
            | ('@' | 'A', [b' '])
            | ('}' | '~', [b'\''])
            | ('x', []) => {
                if let Some(values) = params.plain() {
                    handler.dec_control(values, intermediates, action);
                }
            }
            ('@', []) => handler.insert_blank(count),
            ('A', []) => handler.move_up(count),
            ('B', []) | ('e', []) => handler.move_down(count),
            ('b', []) => {
                if let Some(c) = self.state.preceding_char {
                    handler.repeat_graphic(c, count);
                } else {
                    debug!("tried to repeat with no preceding char");
                }
            },
            ('C', []) | ('a', []) => handler.move_forward(count),
            ('D', []) => handler.move_backward(count),
            ('d', []) => handler.goto_line(count as i32 - 1),
            ('E', []) => handler.move_down_and_cr(count),
            ('F', []) => handler.move_up_and_cr(count),
            ('G', []) | ('`', []) => handler.goto_col(count - 1),
            ('H', []) | ('f', []) => {
                let x = match params.plain() {
                    Some(values) => values.get(1).copied(),
                    None => params.iter().nth(1).map(|group| group[0]),
                };
                handler.goto(count as i32 - 1, x.unwrap_or(1).max(1) as usize - 1);
            },
            ('J', []) => {
                let mode = match value {
                    0 => ClearMode::Below,
                    1 => ClearMode::Above,
                    2 => ClearMode::All,
                    3 => ClearMode::Saved,
                    _ => {
                        debug!("unhandled erase mode");
                        return;
                    },
                };

                handler.clear_screen(mode);
            },
            ('K', []) => {
                let mode = match value {
                    0 => LineClearMode::Right,
                    1 => LineClearMode::Left,
                    2 => LineClearMode::All,
                    _ => {
                        debug!("unhandled erase mode");
                        return;
                    },
                };

                handler.clear_line(mode);
            },
            ('L', []) => handler.insert_blank_lines(count),
            ('M', []) => handler.delete_lines(count),
            ('m', []) => {
                if params.is_empty() || (value == 0 && params.len() == 1) {
                    handler.terminal_attribute(Attr::Reset);
                } else {
                    attrs_from_sgr_parameters(&mut params.iter(), |attr| handler.terminal_attribute(attr));
                }
            },
            ('P', []) => handler.delete_chars(count),
            ('S', []) => handler.scroll_up(count),
            ('T', []) => handler.scroll_down(count),
            ('X', []) => handler.erase_chars(count),
            ('Z', []) => handler.move_backward_tabs(count as u16),
            ('h' | 'l', [b'?']) => {
                let mut apply = |param| {
                    if action == 'h' {
                        if param == NamedPrivateMode::SyncUpdate as u16 {
                            self.state.sync_state.timeout.set_timeout(SYNC_UPDATE_TIMEOUT);
                            self.terminated = true;
                        }
                        handler.set_private_mode(PrivateMode::new(param));
                    } else {
                        handler.unset_private_mode(PrivateMode::new(param));
                    }
                };
                match params.plain() {
                    Some(&[single]) => apply(single),
                    Some(values) => values.iter().copied().for_each(apply),
                    None => params.iter().for_each(|group| apply(group[0])),
                }
            },
            _ => self.interpret_extended_csi(params, intermediates, action),
        }
    }

    fn interpret_extended_csi(&mut self, params: &Params<'_>, intermediates: &[u8], action: char) {
        macro_rules! unhandled {
            () => {{
                debug!("unhandled CSI ({} parameters, {} intermediates)", params.len(), intermediates.len());
            }};
        }

        let mut params_iter = params.iter();
        let handler = &mut self.handler;

        let mut next_param_or = |default: u16| match params_iter.next() {
            Some(&[param, ..]) if param != 0 => param,
            _ => default,
        };

        match (action, intermediates) {
            ('c', [] | [b'>'] | [b'=']) if params.plain() == Some(&[0]) => {
                handler.identify_terminal(intermediates.first().map(|&i| i as char))
            },
            ('q', [b'>']) if params.plain() == Some(&[0]) => handler.report_version(),
            ('W', [b'?']) if next_param_or(0) == 5 => handler.set_tabs(8),
            ('g', []) => {
                let mode = match next_param_or(0) {
                    0 => TabulationClearMode::Current,
                    3 => TabulationClearMode::All,
                    _ => {
                        unhandled!();
                        return;
                    },
                };

                handler.clear_tabs(mode);
            },
            ('h', []) => {
                for param in params_iter.map(|param| param[0]) {
                    handler.set_mode(Mode::new(param))
                }
            },
            ('I', []) => handler.move_forward_tabs(next_param_or(1)),
            ('k', [b' ']) => {
                // SCP control.
                let char_path = match next_param_or(0) {
                    0 => ScpCharPath::Default,
                    1 => ScpCharPath::LTR,
                    2 => ScpCharPath::RTL,
                    _ => {
                        unhandled!();
                        return;
                    },
                };

                let update_mode = match next_param_or(0) {
                    0 => ScpUpdateMode::ImplementationDependant,
                    1 => ScpUpdateMode::DataToPresentation,
                    2 => ScpUpdateMode::PresentationToData,
                    _ => {
                        unhandled!();
                        return;
                    },
                };

                handler.set_scp(char_path, update_mode);
            },
            ('l', []) => {
                for param in params_iter.map(|param| param[0]) {
                    handler.unset_mode(Mode::new(param))
                }
            },
            ('f', [b'>']) => match params.plain() {
                Some([0] | [4] | [4, 0]) => handler.set_other_keys_format(false),
                Some([4, 1]) => handler.set_other_keys_format(true),
                _ => unhandled!(),
            },
            ('g', [b'>']) if params.plain() == Some(&[4]) => handler.report_other_keys_format(),
            ('m', [b'>']) => {
                let mask = match params_iter.next() {
                    Some([4]) => None,
                    Some([4, mask]) => Some((*mask & 15) as u8),
                    Some([0]) if params.len() == 1 => return handler.set_modify_other_keys(ModifyOtherKeys::Reset),
                    _ => return unhandled!(),
                };
                let level = match params_iter.next() {
                    None if mask.is_some() => None,
                    None | Some([0]) => Some(ModifyOtherKeys::Reset),
                    Some([1]) => Some(ModifyOtherKeys::EnableExceptWellDefined),
                    Some([2]) => Some(ModifyOtherKeys::EnableAll),
                    Some([3]) => Some(ModifyOtherKeys::IncludeUnmodified),
                    _ => return unhandled!(),
                };
                if params_iter.next().is_some() { return unhandled!(); }
                if let Some(level) = level { handler.set_modify_other_keys(level); }
                if let Some(mask) = mask { handler.set_other_keys_mask(mask); }
            },
            ('m', [b'?']) => {
                if params_iter.next() == Some(&[4]) {
                    handler.report_modify_other_keys();
                } else {
                    unhandled!()
                }
            },
            ('n', [b'>']) if params.len() == 1 && params.iter().next() == Some(&[4]) => {
                handler.set_modify_other_keys(ModifyOtherKeys::Reset);
            },
            ('n', []) if params.len() == 1 => handler.device_status(next_param_or(0) as usize),
            ('n', [b'?']) => match params.plain() {
                Some([63]) => handler.report_macro_checksum(0),
                Some([63, request]) => handler.report_macro_checksum(*request),
                Some([status]) => handler.private_device_status(usize::from(*status)),
                _ => unhandled!(),
            },
            ('p', [b'$']) if params.len() == 1 => {
                let mode = next_param_or(0);
                handler.report_mode(Mode::new(mode));
            },
            ('p', [b'?', b'$']) if params.len() == 1 => {
                let mode = next_param_or(0);
                handler.report_private_mode(PrivateMode::new(mode));
            },
            ('q', [b' ']) => {
                // DECSCUSR (CSI Ps SP q) -- Set Cursor Style.
                let cursor_style_id = next_param_or(0);
                let shape = match cursor_style_id {
                    0 => None,
                    1 | 2 => Some(CursorShape::Block),
                    3 | 4 => Some(CursorShape::Underline),
                    5 | 6 => Some(CursorShape::Beam),
                    _ => {
                        unhandled!();
                        return;
                    },
                };
                let cursor_style =
                    shape.map(|shape| CursorStyle { shape, blinking: cursor_style_id % 2 == 1 });

                handler.set_cursor_style(cursor_style);
            },
            ('r', []) => {
                let top = next_param_or(1) as usize;
                let bottom =
                    params_iter.next().map(|param| param[0] as usize).filter(|&param| param != 0);

                handler.set_scrolling_region(top, bottom);
            },
            ('S', [b'?']) => {
                let item = next_param_or(0);
                let action = next_param_or(0);
                let value = [next_param_or(0), next_param_or(0)];
                handler.graphics_attribute(item, action, value);
            },
            ('p', [b'!']) if params.plain() == Some(&[0]) => {
                self.state.preceding_char = None;
                handler.soft_reset();
            },
            ('s', []) => match params.plain() {
                Some([left]) => handler.save_or_set_margins(*left as usize, None),
                Some([left, right]) => handler.save_or_set_margins(*left as usize, Some(*right as usize)),
                _ => unhandled!(),
            },
            ('t', []) => match next_param_or(1) as usize {
                14 => handler.text_area_size_pixels(),
                16 => handler.cell_size_pixels(),
                18 => handler.text_area_size_chars(),
                22 => handler.push_title(),
                23 => handler.pop_title(),
                _ => unhandled!(),
            },
            ('u', [b'?']) => handler.report_keyboard_mode(),
            ('u', [b'=']) => {
                let mode = KeyboardModes::from_bits_truncate(next_param_or(0) as u8);
                let behavior = match next_param_or(1) {
                    3 => KeyboardModesApplyBehavior::Difference,
                    2 => KeyboardModesApplyBehavior::Union,
                    // Default is replace.
                    _ => KeyboardModesApplyBehavior::Replace,
                };
                handler.set_keyboard_mode(mode, behavior);
            },
            ('u', [b'>']) => {
                let mode = KeyboardModes::from_bits_truncate(next_param_or(0) as u8);
                handler.push_keyboard_mode(mode);
            },
            ('u', [b'<']) => {
                // The default is 1.
                handler.pop_keyboard_modes(next_param_or(1));
            },
            ('u', []) => handler.restore_cursor_position(),
            _ => unhandled!(),
        }
    }
}

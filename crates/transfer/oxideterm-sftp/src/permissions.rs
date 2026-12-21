// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

pub const POSIX_PERMISSION_MASK: u32 = 0o7777;
pub const OWNER_READ: u32 = 0o0400;
pub const OWNER_WRITE: u32 = 0o0200;
pub const OWNER_EXEC: u32 = 0o0100;
pub const GROUP_READ: u32 = 0o0040;
pub const GROUP_WRITE: u32 = 0o0020;
pub const GROUP_EXEC: u32 = 0o0010;
pub const OTHER_READ: u32 = 0o0004;
pub const OTHER_WRITE: u32 = 0o0002;
pub const OTHER_EXEC: u32 = 0o0001;
pub const SETUID: u32 = 0o4000;
pub const SETGID: u32 = 0o2000;
pub const STICKY: u32 = 0o1000;
pub const SPECIAL_MASK: u32 = 0o7000;

pub fn format_octal_permissions(raw: Option<u32>) -> Option<String> {
    raw.map(|mode| format!("{:04o}", mode & POSIX_PERMISSION_MASK))
}

pub fn parse_octal_permissions(input: &str) -> Option<u32> {
    let digits = input.trim();
    if !(3..=4).contains(&digits.len()) || !digits.bytes().all(|b| matches!(b, b'0'..=b'7')) {
        return None;
    }
    u32::from_str_radix(digits, 8).ok()
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PermissionBitState {
    Unchecked,
    Checked,
    Indeterminate,
}

/// Bits absent from both masks retain their per-file values.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct PermissionModeDraft {
    pub set_mask: u32,
    pub clear_mask: u32,
}

impl PermissionModeDraft {
    pub fn from_modes(modes: &[Option<u32>]) -> Self {
        let undecided = Self {
            set_mask: 0,
            clear_mask: 0,
        };
        let Some((Some(first), rest)) = modes.split_first() else {
            return undecided;
        };
        let mut draft = undecided;
        draft.apply_octal(*first);
        for &mode in rest {
            let Some(mode) = mode else {
                return undecided;
            };
            draft.set_mask &= mode;
            draft.clear_mask &= !mode;
        }
        draft
    }

    pub fn bit_state(&self, bit: u32) -> PermissionBitState {
        if self.set_mask & bit != 0 {
            PermissionBitState::Checked
        } else if self.clear_mask & bit != 0 {
            PermissionBitState::Unchecked
        } else {
            PermissionBitState::Indeterminate
        }
    }

    pub fn toggle_bit(&mut self, bit: u32) {
        let bit = bit & POSIX_PERMISSION_MASK;
        if self.bit_state(bit) == PermissionBitState::Checked {
            self.set_mask &= !bit;
            self.clear_mask |= bit;
        } else {
            self.clear_mask &= !bit;
            self.set_mask |= bit;
        }
    }

    pub fn apply_octal(&mut self, mode: u32) {
        self.set_mask = mode & POSIX_PERMISSION_MASK;
        self.clear_mask = !mode & POSIX_PERMISSION_MASK;
    }

    pub fn exact_mode(&self) -> Option<u32> {
        ((self.set_mask | self.clear_mask) == POSIX_PERMISSION_MASK).then_some(self.set_mask)
    }

    pub fn format_exact_octal(&self) -> Option<String> {
        format_octal_permissions(self.exact_mode())
    }

    pub fn has_special_bits_active_or_mixed(&self, initial_modes: &[Option<u32>]) -> bool {
        self.set_mask & SPECIAL_MASK != 0
            || initial_modes
                .iter()
                .flatten()
                .any(|m| m & SPECIAL_MASK != 0)
    }

    pub fn can_apply(&self, has_unknown_target: bool) -> bool {
        self.exact_mode().is_some()
            || (!has_unknown_target && (self.set_mask | self.clear_mask) != 0)
    }

    pub fn has_changes_from(&self, initial: &Self) -> bool {
        self != initial
    }

    pub fn resolve_for_file(&self, current_mode: Option<u32>) -> Result<u32, &'static str> {
        if let Some(mode) = self.exact_mode() {
            return Ok(mode);
        }
        let current = current_mode.ok_or(
            "Current permissions are unknown; enter a full octal mode instead of partial changes.",
        )?;
        Ok((current & POSIX_PERMISSION_MASK & !self.clear_mask) | self.set_mask)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChmodTarget {
    pub path: String,
    pub current_mode: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::PermissionBitState::*;
    use super::*;
    use crate::{FileInfo, FileType, remote_listing_from_file_infos};

    #[test]
    fn octal_format_preserves_special_bits_and_distinguishes_unknown_from_zero() {
        for (raw, expected) in [
            (Some(0o104755), Some("4755")),
            (Some(0o041777), Some("1777")),
            (Some(0o100644), Some("0644")),
            (Some(0), Some("0000")),
            (None, None),
        ] {
            assert_eq!(
                format_octal_permissions(raw).as_deref(),
                expected,
                "{raw:?}"
            );
        }
    }

    #[test]
    fn octal_input_requires_three_or_four_unsigned_octal_digits() {
        assert_eq!(parse_octal_permissions(" 644 "), Some(0o644));
        assert_eq!(parse_octal_permissions("7777"), Some(0o7777));
        assert_eq!(parse_octal_permissions("0000"), Some(0));
        for input in ["", "888", "07777", "-644", "+644", "64", "0o77", "6 4"] {
            assert_eq!(parse_octal_permissions(input), None, "{input:?}");
        }
    }

    #[test]
    fn unknown_selection_leaves_every_bit_undecided_without_implying_special_bits() {
        let known = PermissionModeDraft::from_modes(&[Some(0o100644)]);
        assert_eq!(known.format_exact_octal().as_deref(), Some("0644"));
        for modes in [&[][..], &[None], &[Some(0o644), None]] {
            let draft = PermissionModeDraft::from_modes(modes);
            for index in 0..12 {
                assert_eq!(draft.bit_state(1 << index), Indeterminate, "{modes:?}");
            }
            assert!(!draft.can_apply(false));
            assert!(!draft.has_special_bits_active_or_mixed(modes));
        }
        let modes = [Some(0o2755), None];
        assert!(PermissionModeDraft::from_modes(&modes).has_special_bits_active_or_mixed(&modes));
    }

    #[test]
    fn mixed_edits_preserve_each_files_execute_bits_until_explicitly_overridden() {
        let initial = PermissionModeDraft::from_modes(&[Some(0o755), Some(0o644)]);
        for bit in [OWNER_EXEC, GROUP_EXEC, OTHER_EXEC] {
            assert_eq!(initial.bit_state(bit), Indeterminate);
        }
        assert_eq!(initial.bit_state(OWNER_READ), Checked);
        assert_eq!(initial.bit_state(GROUP_WRITE), Unchecked);
        let mut draft = initial;
        draft.toggle_bit(GROUP_WRITE);
        assert!(draft.has_changes_from(&initial));
        assert!(draft.can_apply(false));
        assert!(!draft.can_apply(true));
        assert_eq!(draft.resolve_for_file(Some(0o755)), Ok(0o775));
        assert_eq!(draft.resolve_for_file(Some(0o644)), Ok(0o664));
        assert_eq!(
            draft.resolve_for_file(None),
            Err(
                "Current permissions are unknown; enter a full octal mode instead of partial changes."
            )
        );
        draft.toggle_bit(GROUP_WRITE);
        assert!(!draft.has_changes_from(&initial));
        draft.toggle_bit(OTHER_EXEC);
        assert_eq!(draft.resolve_for_file(Some(0o644)), Ok(0o645));
        draft.apply_octal(0o104600);
        assert!(draft.can_apply(true));
        assert!(draft.has_special_bits_active_or_mixed(&[None]));
        assert_eq!(draft.resolve_for_file(None), Ok(0o4600));
        assert_eq!(draft.resolve_for_file(Some(0o3777)), Ok(0o4600));
    }

    #[test]
    fn browser_listing_omits_unknown_permissions_but_keeps_special_modes() {
        let entries = [("a", ""), ("b", "4755")].map(|(name, permissions)| FileInfo {
            name: name.into(),
            path: format!("/{name}"),
            file_type: FileType::File,
            size: 0,
            modified: 0,
            permissions: permissions.into(),
            owner: None,
            group: None,
            is_symlink: false,
            symlink_target: None,
        });
        let listing = remote_listing_from_file_infos("/".into(), entries.into());
        assert_eq!(listing.files[0].permissions, None);
        assert_eq!(listing.files[1].permissions.as_deref(), Some("4755"));
    }
}

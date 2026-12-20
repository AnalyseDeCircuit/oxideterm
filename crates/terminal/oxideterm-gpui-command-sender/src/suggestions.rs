// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::{
    TerminalCommandSenderDocumentSnapshot, TerminalCommandSenderStatus,
    TerminalCommandSenderTargetScope, TerminalSenderInputMode,
};

impl TerminalCommandSenderDocumentSnapshot {
    pub fn supports_suggestions(&self) -> bool {
        self.input_mode == TerminalSenderInputMode::Text
            && self.target_scope == TerminalCommandSenderTargetScope::Current
            && self.status != TerminalCommandSenderStatus::Running
    }
    pub fn ghost_text(
        &self,
        draft: &str,
        lookup: impl FnOnce(&str) -> Option<String>,
    ) -> Option<String> {
        if !self.supports_suggestions()
            || draft.is_empty()
            || draft
                .chars()
                .any(|character| matches!(character, '\n' | '\r'))
        {
            return None;
        }
        lookup(draft).filter(|suffix| {
            !suffix
                .chars()
                .any(|character| matches!(character, '\n' | '\r'))
        })
    }
}

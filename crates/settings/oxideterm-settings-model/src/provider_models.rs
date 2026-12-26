// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

//! Borrow model names directly from the provider instead of rebuilding owned rows.

pub fn ai_provider_model_chip_rows(
    provider: &oxideterm_ai::AiProviderView,
    visible_model_count: usize,
    chips_per_row: usize,
) -> std::slice::Chunks<'_, String> {
    let count = if chips_per_row == 0 {
        0
    } else {
        visible_model_count.min(provider.models.len())
    };
    provider.models[..count].chunks(chips_per_row.max(1))
}

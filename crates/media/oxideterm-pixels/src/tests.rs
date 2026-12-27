// Copyright (C) 2026 AnalyseDeCircuit
// SPDX-License-Identifier: GPL-3.0-only

use super::Transform;

#[test]
fn unaligned_pixel_blocks_preserve_channels_and_do_not_touch_partial_pixels() {
    let input: Vec<u8> = (0..=191).collect();
    for n in [0, 3, 4, 15, 16, 31, 32, 33, 63, 64, 71, 132] {
        let src = &input[1..=n];
        for (transform, swap, opaque) in [
            (Transform::SwapRedBlue, true, false),
            (Transform::ForceOpaque, false, true),
            (Transform::RgbaToOpaqueBgra, true, true),
        ] {
            let mut copied = vec![99; n + 4];
            let mut in_place = input.clone();
            transform.copy(src, &mut copied[3..3 + n]);
            transform.apply(&mut in_place[1..=n]);
            let mut expected = Vec::new();
            for p in src.chunks_exact(4) {
                let alpha = if opaque { 255 } else { p[3] };
                expected.extend(if swap {
                    [p[2], p[1], p[0], alpha]
                } else {
                    [p[0], p[1], p[2], alpha]
                });
            }
            let mut expected_copy = vec![99; n + 4];
            expected_copy[3..3 + expected.len()].copy_from_slice(&expected);
            let mut expected_in_place = input.clone();
            expected_in_place[1..1 + expected.len()].copy_from_slice(&expected);
            assert_eq!(copied, expected_copy, "copy length {n}");
            assert_eq!(in_place, expected_in_place, "in-place length {n}");
        }
    }
}

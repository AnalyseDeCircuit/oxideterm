// SPDX-License-Identifier: GPL-3.0-only
use std::{hint::black_box, sync::Arc, time::Instant};

use oxideterm_terminal_emulator::{GraphicsOptions, TerminalEmulator, TerminalSize};

fn main() {
    let size = TerminalSize {
        cols: 120,
        rows: 40,
        cell_width: 9,
        cell_height: 18,
    };
    for (label, target) in [("same row", 1), ("cross row", 40)] {
        let mut term = TerminalEmulator::new(size, GraphicsOptions::default());
        let _ = term.feed_bytes("a".repeat(120 * 40).as_bytes());
        let _ = term.feed_bytes(b"\x1b[1;1H");
        let mut previous = term.snapshot();
        let end = format!("\x1b[{target};120H");
        let commands = [end.as_bytes(), b"\x1b[1;1H"];
        let mut samples = Vec::new();
        for round in 0..6 {
            let mut replaced = 0;
            let start = Instant::now();
            for index in 0..10_000 {
                let _ = term.feed_bytes(black_box(commands[index % 2]));
                let next = term.incremental_snapshot(&previous);
                replaced += next
                    .lines
                    .iter()
                    .zip(&previous.lines)
                    .filter(|(a, b)| !Arc::ptr_eq(&a.cells, &b.cells))
                    .count();
                assert_eq!(
                    (next.cursor_row, next.cursor_col),
                    if index % 2 == 0 {
                        (target - 1, 119)
                    } else {
                        (0, 0)
                    }
                );
                previous = next;
            }
            if round > 0 {
                samples.push((start.elapsed(), replaced));
            }
        }
        samples.sort();
        let (elapsed, replaced) = samples[2];
        println!(
            "{label}: {} ns/move, {replaced} replaced row buffers per 10000 moves",
            elapsed.as_nanos() / 10_000
        );
    }
}

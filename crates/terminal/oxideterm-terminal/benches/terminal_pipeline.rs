use std::{
    collections::hash_map::DefaultHasher,
    hash::{BuildHasher, Hash, Hasher},
    time::{Duration, Instant},
};

use alacritty_terminal::{
    event::VoidListener,
    grid::Dimensions,
    term::{Config, Term},
    vte::{
        Params, Parser, Perform,
        ansi::{Processor, StdSyncHandler},
    },
};
use criterion::{
    BatchSize, BenchmarkId, Criterion, Throughput, black_box, criterion_group, criterion_main,
};
use oxideterm_terminal::{GraphicsOptions, TerminalSession};

const BENCHMARK_ROWS: usize = 40;
const BENCHMARK_COLS: usize = 120;
const BENCHMARK_SCROLL_DELTA: i32 = 1;
const INPUT_CORPUS_BYTES: usize = 256 * 1024;
const CRLF_BENCHMARK_LINE_BYTES: usize = 64;

#[derive(Clone, Copy)]
struct BenchmarkSize;

impl Dimensions for BenchmarkSize {
    fn total_lines(&self) -> usize {
        BENCHMARK_ROWS
    }

    fn screen_lines(&self) -> usize {
        BENCHMARK_ROWS
    }

    fn columns(&self) -> usize {
        BENCHMARK_COLS
    }
}

#[derive(Default)]
struct ParserProgress {
    printable_bytes: usize,
    controls: usize,
}

impl ParserProgress {
    fn record(&mut self) {
        self.controls += 1;
    }
}

impl Perform for ParserProgress {
    fn print(&mut self, character: char) {
        self.printable_bytes += character.len_utf8();
    }

    fn print_text(&mut self, text: &str) {
        self.printable_bytes += text.len();
    }

    fn print_text_lines(&mut self, text: &str, line_count: usize, _max_line_length: usize) {
        self.print_utf8_lines(text, line_count);
    }

    fn print_utf8_lines(&mut self, text: &str, line_count: usize) {
        // Count CR and LF as controls just as in the unbatched callbacks.
        self.printable_bytes += text.len() - 2 * line_count;
        self.controls += 2 * line_count;
    }

    fn execute(&mut self, _byte: u8) {
        self.record();
    }

    fn hook(&mut self, _params: &Params, _intermediates: &[u8], _ignore: bool, _action: char) {
        self.record();
    }

    fn put(&mut self, _byte: u8) {
        self.record();
    }

    fn unhook(&mut self) {
        self.record();
    }

    fn osc_dispatch(&mut self, _params: &[&[u8]], _bell_terminated: bool) {
        self.record();
    }

    fn csi_dispatch(
        &mut self,
        _params: &Params,
        _intermediates: &[u8],
        _ignore: bool,
        _action: char,
    ) {
        self.record();
    }

    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, _byte: u8) {
        self.record();
    }
}

fn repeated_input(pattern: &[u8]) -> Vec<u8> {
    let repetitions = INPUT_CORPUS_BYTES.div_ceil(pattern.len());
    let mut corpus = Vec::with_capacity(repetitions * pattern.len());
    for _ in 0..repetitions {
        corpus.extend_from_slice(pattern);
    }
    corpus
}

fn fixed_size_input(pattern: &[u8]) -> Vec<u8> {
    let mut corpus = repeated_input(pattern);
    corpus.truncate(INPUT_CORPUS_BYTES);
    corpus
}

fn crlf_ascii_input() -> Vec<u8> {
    let mut corpus = vec![b'x'; INPUT_CORPUS_BYTES];
    for line_end in (CRLF_BENCHMARK_LINE_BYTES..=corpus.len()).step_by(CRLF_BENCHMARK_LINE_BYTES) {
        corpus[line_end - 2] = b'\r';
        corpus[line_end - 1] = b'\n';
    }
    corpus
}

fn terminal_input_corpora() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        (
            "plain",
            repeated_input(
                b"oxideterm benchmark plain output cargo check completed successfully 0123456789\r\n",
            ),
        ),
        (
            "ansi",
            repeated_input(
                b"\x1b[38;5;42moxideterm benchmark colored output\x1b[0m cargo check\r\n",
            ),
        ),
        (
            "unicode",
            repeated_input("OxideTerm 中文输出 e\u{301} Rust 🦀 终端基准测试\r\n".as_bytes()),
        ),
        (
            "mixed-log",
            repeated_input(
                "2026-09-11 INFO request completed method=GET path=/api/sessions status=200 elapsed_ms=12 message=连接成功 remote=server.example.com bytes=16384\r\n".as_bytes(),
            ),
        ),
        (
            "osc-links",
            repeated_input(b"\x1b]8;id=build;https://example.com/builds/123456789/logs?step=compile&platform=macos\x1b\\build output with a hyperlink\x1b]8;;\x1b\\\r\n"),
        ),
        (
            "osc-title",
            repeated_input(format!("\x1b]2;{}\x07", "terminal title ".repeat(128)).as_bytes()),
        ),
        (
            "long-csi",
            repeated_input(b"\x1b[1;2;3;4;5;7;8;9;22;23;24;25;27;28;29;38;5;42mX\x1b[0m"),
        ),
        ("cjk", repeated_input("终端输出性能测试中文日本語漢字かなカナ全角文字连续输出\r\n".as_bytes())),
        ("dec-lines", repeated_input(b"\x1b(0lqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqk\r\nx                                                                x\r\nmqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqqj\x1b(B\r\n")),
        ("wrapped-ascii", fixed_size_input(b"x")),
        ("ascii-overwrite", repeated_input(b"\x1b[Habcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwxyz0123456789")),
        ("wide-overwrite", repeated_input("\x1b[Hone中文three\x1b[Habcdefghijklmnopqrstuvwxyz0123456789abcdefghijklmnopqrstuvwxyz0123456789".as_bytes())),
        ("crlf-ascii", crlf_ascii_input()),
    ]
}

fn benchmark_term() -> Term<VoidListener> {
    let mut config = Config::default();
    config.scrolling_history = 20_000;
    Term::new(config, &BenchmarkSize, VoidListener)
}

fn terminal_corpus(lines: usize) -> Vec<u8> {
    let mut corpus = Vec::with_capacity(lines * 96);
    for line in 0..lines {
        corpus.extend_from_slice(
            format!(
                "\x1b[38;5;{}moxideterm benchmark line {line} cargo check\x1b[0m\r\n",
                line % 256
            )
            .as_bytes(),
        );
    }
    corpus
}

fn populated_terminal(lines: usize) -> TerminalSession {
    let mut terminal = TerminalSession::recording_playback(
        BENCHMARK_COLS,
        BENCHMARK_ROWS,
        GraphicsOptions::default(),
        20_000,
    );
    terminal.feed_recording_output(&terminal_corpus(lines));
    terminal
}

fn benchmark_terminal_pipeline(criterion: &mut Criterion) {
    let corpus = terminal_corpus(5_000);
    let mut throughput = criterion.benchmark_group("terminal_stream");
    throughput.throughput(Throughput::Bytes(corpus.len() as u64));
    throughput.bench_function("parse_5000_lines", |bencher| {
        bencher.iter_batched(
            || {
                TerminalSession::recording_playback(
                    BENCHMARK_COLS,
                    BENCHMARK_ROWS,
                    GraphicsOptions::default(),
                    20_000,
                )
            },
            |mut terminal| terminal.feed_recording_output(black_box(&corpus)),
            BatchSize::SmallInput,
        );
    });
    throughput.finish();

    let mut resize_terminal = populated_terminal(20_000);
    let mut narrow = false;
    criterion.bench_function("terminal_resize_20000_lines", |bencher| {
        bencher.iter(|| {
            narrow = !narrow;
            resize_terminal
                .resize_with_cell_size(if narrow { 80 } else { 120 }, 40, 10, 20)
                .unwrap();
            black_box(&resize_terminal);
        });
    });

    let terminal = populated_terminal(20_000);
    let previous_snapshot = terminal.snapshot();
    criterion.bench_function("snapshot_120x40", |bencher| {
        bencher.iter(|| black_box(terminal.snapshot()));
    });
    criterion.bench_function("snapshot_incremental_unchanged_120x40", |bencher| {
        bencher.iter(|| black_box(terminal.snapshot_incremental(black_box(&previous_snapshot))));
    });
    let mut full_scroll_terminal = populated_terminal(20_000);
    let mut full_scroll_delta = BENCHMARK_SCROLL_DELTA;
    criterion.bench_function("snapshot_scroll_full_120x40", |bencher| {
        bencher.iter(|| {
            full_scroll_terminal.scroll_lines(full_scroll_delta);
            let snapshot = full_scroll_terminal.snapshot();
            full_scroll_delta = if snapshot.display_offset == 0 {
                BENCHMARK_SCROLL_DELTA
            } else {
                -BENCHMARK_SCROLL_DELTA
            };
            black_box(snapshot)
        });
    });
    let mut incremental_scroll_terminal = populated_terminal(20_000);
    let mut incremental_scroll_snapshot = incremental_scroll_terminal.snapshot();
    let mut incremental_scroll_delta = BENCHMARK_SCROLL_DELTA;
    criterion.bench_function("snapshot_scroll_incremental_120x40", |bencher| {
        bencher.iter(|| {
            let snapshot = incremental_scroll_terminal.scroll_lines_snapshot_incremental(
                incremental_scroll_delta,
                black_box(&incremental_scroll_snapshot),
            );
            incremental_scroll_delta = if snapshot.display_offset == 0 {
                BENCHMARK_SCROLL_DELTA
            } else {
                -BENCHMARK_SCROLL_DELTA
            };
            incremental_scroll_snapshot = snapshot;
            black_box(incremental_scroll_snapshot.display_offset)
        });
    });
    let mut full_output_terminal = populated_terminal(20_000);
    criterion.bench_function("snapshot_output_scroll_full_120x40", |bencher| {
        bencher.iter_custom(|iterations| {
            let mut measured = Duration::ZERO;
            for _ in 0..iterations {
                full_output_terminal.feed_recording_output(black_box(b"next line\r\n"));
                let started = Instant::now();
                let snapshot = full_output_terminal.snapshot();
                measured += started.elapsed();
                black_box(snapshot.generation);
            }
            measured
        });
    });
    let mut output_scroll_terminal = populated_terminal(20_000);
    let mut output_scroll_snapshot = output_scroll_terminal.snapshot();
    criterion.bench_function("snapshot_output_scroll_incremental_120x40", |bencher| {
        bencher.iter_custom(|iterations| {
            let mut measured = Duration::ZERO;
            for _ in 0..iterations {
                output_scroll_terminal.feed_recording_output(black_box(b"next line\r\n"));
                let started = Instant::now();
                output_scroll_snapshot =
                    output_scroll_terminal.snapshot_incremental(black_box(&output_scroll_snapshot));
                measured += started.elapsed();
            }
            black_box(output_scroll_snapshot.generation);
            measured
        });
    });
    let current_line_updates = [b"\rprogress 0123456789", b"\rprogress 9876543210"];
    let mut full_current_line_terminal = populated_terminal(20_000);
    criterion.bench_function("snapshot_output_current_line_full_120x40", |bencher| {
        bencher.iter_custom(|iterations| {
            let mut measured = Duration::ZERO;
            for iteration in 0..iterations {
                full_current_line_terminal.feed_recording_output(black_box(
                    current_line_updates[iteration as usize % current_line_updates.len()]
                        .as_slice(),
                ));
                let started = Instant::now();
                let snapshot = full_current_line_terminal.snapshot();
                measured += started.elapsed();
                black_box(snapshot.generation);
            }
            measured
        });
    });
    let mut incremental_current_line_terminal = populated_terminal(20_000);
    let mut incremental_current_line_snapshot = incremental_current_line_terminal.snapshot();
    criterion.bench_function(
        "snapshot_output_current_line_incremental_120x40",
        |bencher| {
            bencher.iter_custom(|iterations| {
                let mut measured = Duration::ZERO;
                for iteration in 0..iterations {
                    incremental_current_line_terminal.feed_recording_output(black_box(
                        current_line_updates[iteration as usize % current_line_updates.len()]
                            .as_slice(),
                    ));
                    let started = Instant::now();
                    incremental_current_line_snapshot = incremental_current_line_terminal
                        .snapshot_incremental(black_box(&incremental_current_line_snapshot));
                    measured += started.elapsed();
                }
                black_box(incremental_current_line_snapshot.generation);
                measured
            });
        },
    );
    let search_source = terminal
        .search_source()
        .expect("recording playback sessions expose a background search source");
    criterion.bench_function("search_chunked_20000_lines", |bencher| {
        bencher.iter(|| black_box(search_source.search_matches(black_box("cargo"), &|| false)));
    });
}

fn benchmark_terminal_input_breakdown(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("terminal_input_breakdown");

    for (name, corpus) in terminal_input_corpora() {
        group.throughput(Throughput::Bytes(corpus.len() as u64));
        group.bench_with_input(
            BenchmarkId::new("parser", name),
            &corpus,
            |bencher, corpus| {
                bencher.iter_batched(
                    Parser::new,
                    |mut parser| {
                        let mut performer = ParserProgress::default();
                        parser.advance(&mut performer, black_box(corpus));
                        black_box((performer.printable_bytes, performer.controls))
                    },
                    BatchSize::SmallInput,
                );
            },
        );
        group.bench_with_input(
            BenchmarkId::new("grid", name),
            &corpus,
            |bencher, corpus| {
                bencher.iter_batched(
                    || (Processor::<StdSyncHandler>::new(), benchmark_term()),
                    |(mut parser, mut term)| {
                        parser.advance(&mut term, black_box(corpus));
                        black_box(term)
                    },
                    BatchSize::SmallInput,
                );
            },
        );
        if matches!(name, "plain" | "crlf-ascii") {
            let mut partial_tail_corpus = corpus.clone();
            partial_tail_corpus.push(b'x');
            group.bench_with_input(
                BenchmarkId::new("grid-partial-tail", name),
                &partial_tail_corpus,
                |bencher, corpus| {
                    bencher.iter_batched(
                        || (Processor::<StdSyncHandler>::new(), benchmark_term()),
                        |(mut parser, mut term)| {
                            parser.advance(&mut term, black_box(corpus));
                            black_box(term)
                        },
                        BatchSize::SmallInput,
                    );
                },
            );
        }
        group.bench_with_input(
            BenchmarkId::new("pipeline", name),
            &corpus,
            |bencher, corpus| {
                bencher.iter_batched(
                    || {
                        TerminalSession::recording_playback(
                            BENCHMARK_COLS,
                            BENCHMARK_ROWS,
                            GraphicsOptions::default(),
                            20_000,
                        )
                    },
                    |mut terminal| {
                        terminal.feed_recording_output(black_box(corpus));
                        black_box(terminal)
                    },
                    BatchSize::SmallInput,
                );
            },
        );
        if matches!(name, "osc-title" | "osc-links") {
            group.bench_with_input(
                BenchmarkId::new("pipeline-no-graphics", name),
                &corpus,
                |bencher, corpus| {
                    bencher.iter_batched(
                        || {
                            TerminalSession::recording_playback(
                                BENCHMARK_COLS,
                                BENCHMARK_ROWS,
                                GraphicsOptions {
                                    enabled: false,
                                    ..GraphicsOptions::default()
                                },
                                20_000,
                            )
                        },
                        |mut terminal| {
                            terminal.feed_recording_output(black_box(corpus));
                            black_box(terminal)
                        },
                        BatchSize::SmallInput,
                    );
                },
            );
        }
    }

    group.finish();
}

fn snapshot_benchmark_session() -> TerminalSession {
    let mut terminal = TerminalSession::recording_playback(
        BENCHMARK_COLS,
        BENCHMARK_ROWS,
        GraphicsOptions::default(),
        20_000,
    );
    terminal.feed_recording_output(&terminal_corpus(5_000));
    terminal
}

fn benchmark_terminal_snapshots(criterion: &mut Criterion) {
    let mut group = criterion.benchmark_group("terminal_snapshots");
    for bytes in [57_344, 480_000, 2_400_000] {
        group.bench_with_input(
            BenchmarkId::new("wrapped_unchanged", bytes),
            &bytes,
            |bencher, &bytes| {
                let mut terminal = TerminalSession::recording_playback(
                    120,
                    40,
                    GraphicsOptions::default(),
                    20_000,
                );
                terminal.feed_recording_output(&vec![b'x'; bytes]);
                terminal.feed_recording_output(b"\r\nend");
                let previous = terminal.snapshot_consuming_damage();
                bencher.iter(|| black_box(terminal.snapshot_incremental(&previous)));
            },
        );
        group.bench_with_input(
            BenchmarkId::new("wrapped_scroll", bytes),
            &bytes,
            |bencher, &bytes| {
                let mut terminal = TerminalSession::recording_playback(
                    120,
                    40,
                    GraphicsOptions::default(),
                    20_000,
                );
                terminal.feed_recording_output(&vec![b'x'; bytes]);
                terminal.feed_recording_output(b"\r\nend");
                let mut previous = terminal.snapshot_consuming_damage();
                let mut offset = 0;
                bencher.iter(|| {
                    offset = 1 - offset;
                    previous = terminal.snapshot_with_display_offset(offset, 40, Some(&previous));
                    black_box(&previous);
                });
            },
        );
    }

    group.throughput(Throughput::Elements(
        (BENCHMARK_ROWS * BENCHMARK_COLS) as u64,
    ));

    for (name, screen, unchanged) in [
        ("history_all", false, false),
        ("history_screen", true, false),
        ("history_unchanged", false, true),
    ] {
        group.bench_function(name, |bencher| {
            let terminal = populated_terminal(20_000);
            let baseline = terminal
                .history_capture(false, screen, None, 16 * 1024 * 1024, &|| false)
                .unwrap();
            let previous = unchanged.then_some(&baseline.stamp);
            bencher.iter(|| {
                black_box(
                    terminal
                        .history_capture(false, screen, previous, 16 * 1024 * 1024, &|| false)
                        .unwrap(),
                )
            });
        });
    }

    group.bench_function("full_visible_grid", |bencher| {
        let terminal = snapshot_benchmark_session();
        bencher.iter(|| black_box(terminal.snapshot()));
    });

    for (name, row) in [
        (
            "ansi_runs",
            "\x1b[31mred output ".repeat(4)
                + "\x1b[32mgreen output ".repeat(4).as_str()
                + "\x1b[0m",
        ),
        (
            "low_contrast",
            "\x1b[37;107m".to_owned() + &"low contrast ".repeat(8) + "\x1b[0m",
        ),
        (
            "hyperlinks",
            "\x1b]8;;https://example.com/build/123456789\x1b\\".to_owned()
                + &"linked output ".repeat(8)
                + "\x1b]8;;\x1b\\",
        ),
        ("alternating", "\x1b[31mA\x1b[32mB".repeat(60)),
    ] {
        group.bench_function(name, |bencher| {
            let mut terminal = TerminalSession::recording_playback(
                BENCHMARK_COLS,
                BENCHMARK_ROWS,
                GraphicsOptions::default(),
                20_000,
            );
            terminal
                .feed_recording_output((row.clone() + "\r\n").repeat(BENCHMARK_ROWS).as_bytes());
            bencher.iter(|| black_box(terminal.snapshot()));
        });
    }

    group.bench_function("incremental_unchanged", |bencher| {
        let terminal = snapshot_benchmark_session();
        let previous = terminal.snapshot();
        let previous = terminal.snapshot_incremental(&previous);
        bencher.iter(|| black_box(terminal.snapshot_incremental(&previous)));
    });

    for (name, command) in [
        ("cursor_same_row", b"\x1b[10;20H".as_slice()),
        ("cursor_other_row", b"\x1b[20;20H".as_slice()),
    ] {
        group.bench_function(name, |bencher| {
            let mut terminal = snapshot_benchmark_session();
            let mut previous = terminal.snapshot_consuming_damage();
            bencher.iter_custom(|iterations| {
                let mut elapsed = Duration::ZERO;
                for index in 0..iterations {
                    terminal.feed_recording_output(if index % 2 == 0 {
                        command
                    } else {
                        b"\x1b[10;10H"
                    });
                    let start = Instant::now();
                    previous = black_box(terminal.snapshot_incremental(&previous));
                    elapsed += start.elapsed();
                }
                elapsed
            });
        });
    }

    group.bench_function("incremental_one_row", |bencher| {
        let mut terminal = snapshot_benchmark_session();
        let previous = terminal.snapshot();
        let mut previous = terminal.snapshot_incremental(&previous);
        let mut revision = 0u64;
        bencher.iter_custom(|iterations| {
            let mut measured = Duration::ZERO;
            for _ in 0..iterations {
                let row = format!(
                    "\rupdated terminal snapshot row revision {revision:08} with ASCII output"
                );
                terminal.feed_recording_output(black_box(row.as_bytes()));
                revision = revision.wrapping_add(1);
                let started = Instant::now();
                previous = black_box(terminal.snapshot_incremental(&previous));
                measured += started.elapsed();
            }
            measured
        });
    });

    group.finish();
}

fn benchmark_row_signatures(criterion: &mut Criterion) {
    let terminal = snapshot_benchmark_session();
    let snapshot = terminal.snapshot();
    let state = foldhash::quality::RandomState::default();
    fn hash_rows<H: Hasher>(
        rows: &[oxideterm_terminal_model::TerminalRow],
        mut hasher: impl FnMut() -> H,
    ) {
        for row in rows {
            let mut signature = hasher();
            row.wrapped.hash(&mut signature);
            row.active_input.hash(&mut signature);
            row.cells.hash(&mut signature);
            black_box(signature.finish());
        }
    }
    let mut group = criterion.benchmark_group("row_signature");
    group.throughput(Throughput::Elements(snapshot.lines.len() as u64));
    group.bench_function("siphash", |b| {
        b.iter(|| hash_rows(black_box(&snapshot.lines), DefaultHasher::new));
    });
    group.bench_function("foldhash", |b| {
        b.iter(|| hash_rows(black_box(&snapshot.lines), || state.build_hasher()));
    });
    group.finish();
}

criterion_group!(
    benches,
    benchmark_terminal_pipeline,
    benchmark_terminal_input_breakdown,
    benchmark_terminal_snapshots,
    benchmark_row_signatures
);
criterion_main!(benches);

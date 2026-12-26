//! Repeatable retained-heap and throughput measurements for the terminal history owner.
use std::alloc::{GlobalAlloc, Layout, System};
use std::hint::black_box;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Instant;

use oxideterm_terminal_engine_core::event::VoidListener;
use oxideterm_terminal_engine_core::grid::{CellView, Dimensions, HistoryStorage};
use oxideterm_terminal_engine_core::index::{Column, Direction, Line, Point, Side};
use oxideterm_terminal_engine_core::screen::cell::PackedHistory;
use oxideterm_terminal_engine_core::screen::search::RegexSearch;
use oxideterm_terminal_engine_core::screen::{Config, Term, UnicodeWidthPolicy};
use oxideterm_terminal_engine_core::ansi::Processor;

struct TrackedAllocator;
static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn allocated(bytes: usize) {
    let live = LIVE.fetch_add(bytes, Relaxed) + bytes;
    PEAK.fetch_max(live, Relaxed);
}

// The benchmark has no background workers; counters include requested heap bytes, not allocator
// size classes or process/GPU memory. The same instrumentation is used on both revisions.
unsafe impl GlobalAlloc for TrackedAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            allocated(layout.size());
        }
        ptr
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.fetch_sub(layout.size(), Relaxed);
        unsafe { System.dealloc(ptr, layout) };
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        let next = unsafe { System.realloc(ptr, layout, size) };
        if !next.is_null() {
            LIVE.fetch_sub(layout.size(), Relaxed);
            allocated(size);
        }
        next
    }
}

#[global_allocator]
static ALLOCATOR: TrackedAllocator = TrackedAllocator;

#[derive(Clone, Copy)]
struct Size(usize);
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        40
    }
    fn screen_lines(&self) -> usize {
        40
    }
    fn columns(&self) -> usize {
        self.0
    }
}

const UNICODE_LINE: &str = "OxideTerm Unicode workload: 中文 日本語 한국어 Δοκιμή 🚀 café naïve\r\n";

// Compare width policies on identical PTY text, including single-line reads
// where the parser cannot dispatch a batch. Exclude the fixture from heap totals.
fn unicode_modes() {
    use UnicodeWidthPolicy::{Codepoint, Grapheme};

    let mixed = format!("e\u{301} 👩‍💻 🇯🇵\r\n{}", UNICODE_LINE.repeat(31));
    for (name, line, policy, chunk) in [
        ("unicode", UNICODE_LINE, Codepoint, 16384),
        ("unicode", UNICODE_LINE, Grapheme, 16384),
        ("unicode", UNICODE_LINE, Grapheme, UNICODE_LINE.len()),
        ("cjk", "終端の表示 中国語 한국어 ログ出力 日本語の文字列\r\n", Grapheme, 16384),
        ("multilingual", "Ошибка σύνδεσης: العربية שפה 🌐 status=204\r\n", Grapheme, 16384),
        ("mixed", mixed.as_str(), Grapheme, 16384),
    ] {
        let input = line.as_bytes().repeat(16 * 1024 * 1024 / line.len());
        for sample in 0..6 {
            let before = LIVE.load(Relaxed);
            PEAK.store(before, Relaxed);
            let config = Config {
                scrolling_history: 100_000,
                unicode_width_policy: policy,
                ..Config::default()
            };
            let mut term = Term::new(config, &Size(120), VoidListener);
            let mut parser: Processor = Processor::new();
            let start = Instant::now();
            for bytes in input.chunks(chunk) {
                parser.advance(&mut term, black_box(bytes));
            }
            let rate = input.len() as f64 / 1048576. / start.elapsed().as_secs_f64();
            let retained = LIVE.load(Relaxed) - before;
            let peak = PEAK.load(Relaxed) - before;
            assert_eq!(term.grid().history_size(), 100_000);
            println!("{name} {policy:?} {chunk} {sample}: {rate:.2} MiB/s retained={retained} peak={peak}");
            black_box(term);
        }
    }
}

// Keep the same stream across read sizes. The uneven record lengths shift the
// exceptions relative to both the transport boundaries and the bottom row.
fn batch_lines() {
    let ascii = "INFO request complete status=200 elapsed_ms=12\r\n";
    let run = ascii.repeat(96);
    let wide = format!("{run}{{\"data\":\"{}\"}}\r\n{run}", "x".repeat(600));
    let mixed = format!("{run}{}key\tvalue\r\n{run}", UNICODE_LINE.repeat(64));
    let chinese = "服务已启动正在加载配置等待客户端连接请稍后再次检查运行状态\r\n";
    let localized = "10:23:07 INFO [worker-3] 成功加载服务配置文件，开始连接数据库 35ms 等待上游服务器响应\r\n";
    let alternating = "ID=42 状态：好 A中B文C字D符 かな 한국어 naïve e\u{301} 🌐\r\n";
    for (name, pattern) in [
        ("plain", ascii),
        ("chinese", chinese),
        ("localized", localized),
        ("alternating", alternating),
        ("unicode", UNICODE_LINE),
        ("ansi", "\x1b[32mINFO\x1b[0m request complete\r\n"),
        ("wide", wide.as_str()),
        ("mixed", mixed.as_str()),
    ] {
        let input = pattern.as_bytes().repeat(4 * 1024 * 1024 / pattern.len());
        let records = input.iter().filter(|&&b| b == b'\n').count();
        for chunk in [4096, 16384] {
            let mut rates = [0.; 5];
            for sample in 0..=rates.len() {
                let before = LIVE.load(Relaxed);
                PEAK.store(before, Relaxed);
                let config = Config { scrolling_history: 20_000, ..Config::default() };
                let mut term = Term::new(config, &Size(120), VoidListener);
                let mut parser: Processor = Processor::new();
                let start = Instant::now();
                for bytes in input.chunks(chunk) {
                    parser.advance(&mut term, black_box(bytes));
                }
                let elapsed = start.elapsed().as_secs_f64();
                let retained = LIVE.load(Relaxed) - before;
                let peak = PEAK.load(Relaxed) - before;
                assert_eq!(term.history_size(), 20_000);
                if sample == 0 {
                    continue;
                }
                rates[sample - 1] = input.len() as f64 / 1048576. / elapsed;
                if sample == rates.len() {
                    rates.sort_unstable_by(f64::total_cmp);
                    let stats = &term.batch_stats;
                    println!(
                        "{name} {chunk}: {:.2} MiB/s records={records} ascii={} utf8={} bulk={} direct={} retained={retained} peak={peak}",
                        rates[rates.len() / 2], stats.ascii_lines, stats.utf8_lines,
                        stats.batch_scroll_rows, stats.direct_history_rows,
                    );
                }
            }
        }
    }
}

// Each sample has its own parser and both screen buffers. Keep input construction
// and printing out of the live-allocation interval.
fn resident() {
    let line = b"INFO request completed path=/api/sessions status=200 elapsed_ms=12\r\n";
    let input = line.repeat(10_000);
    println!("chunk,sample,empty,first_scroll,retained,peak,fill_us,limited,cleared,refill_us,cleared_again");
    for chunk in [1, 256] {
        let new_term = || Term::new(
            Config { scrolling_history: 10_000, ..Config::default() },
            &Size(120),
            VoidListener,
        );
        let fill = |term: &mut Term<VoidListener>, parser: &mut Processor| {
            let start = Instant::now();
            for block in input.chunks(chunk * line.len()) {
                parser.advance(term, block);
            }
            start.elapsed().as_micros()
        };
        // A faster single-line run must not shorten the batch case's warm-up.
        // Discard this grid before measuring fresh allocations and the first scroll.
        {
            let mut term = new_term();
            let mut parser = Processor::new();
            let start = Instant::now();
            while start.elapsed() < std::time::Duration::from_millis(200) {
                fill(&mut term, &mut parser);
            }
            black_box((&term, &parser));
        }
        for sample in 0..6 {
            let before = LIVE.load(Relaxed);
            let mut term = new_term();
            let mut parser = Processor::new();
            let live = || LIVE.load(Relaxed) - before;
            let empty = live();
            parser.advance(&mut term, &input[..40 * line.len()]);
            let first = live();
            PEAK.store(LIVE.load(Relaxed), Relaxed);
            let elapsed = fill(&mut term, &mut parser);
            assert_eq!(term.grid().history_size(), 10_000);
            let retained = live();
            let peak = PEAK.load(Relaxed) - before;
            term.grid_mut().update_history(64);
            let limited = live();
            term.grid_mut().clear_history();
            let cleared = live();
            term.grid_mut().update_history(10_000);
            let refill = fill(&mut term, &mut parser);
            term.grid_mut().clear_history();
            let again = live();
            black_box((&term, &parser));
            println!("{chunk},{sample},{empty},{first},{retained},{peak},{elapsed},{limited},{cleared},{refill},{again}");
        }
    }
}

fn main() {
    if std::env::args().any(|arg| arg == "--resident") {
        return resident();
    }
    if std::env::args().any(|arg| arg == "--batch-lines") {
        return batch_lines();
    }
    if std::env::args().any(|arg| arg == "--unicode-modes") {
        return unicode_modes();
    }
    if std::env::args().any(|arg| arg == "--plain") {
        let line = b"OxideTerm benchmark plain text 0123456789 abcdefghijklmnopqrstuvwxyz\r\n";
        let input = line.repeat((16 * 1024 * 1024) / line.len());
        for sample in 0..6 {
            let before = LIVE.load(Relaxed);
            let mut term = Term::new(Config::default(), &Size(120), VoidListener);
            let mut parser: Processor = Processor::new();
            let start = Instant::now();
            for chunk in input.chunks(16 * 1024) {
                parser.advance(&mut term, black_box(chunk));
            }
            let elapsed = start.elapsed().as_secs_f64();
            let retained = LIVE.load(Relaxed).saturating_sub(before);
            println!(
                "plain {sample}: {:.2} MiB/s (retained {:.2} MiB)",
                input.len() as f64 / 1048576. / elapsed,
                retained as f64 / 1048576.
            );
            black_box(term);
        }
        return;
    }
    if std::env::args().any(|arg| arg == "--unicode") {
        let line = UNICODE_LINE.as_bytes();
        let input = line.repeat((16 * 1024 * 1024) / line.len());
        for sample in 0..6 {
            let before = LIVE.load(Relaxed);
            let mut term = Term::new(Config::default(), &Size(120), VoidListener);
            let mut parser: Processor = Processor::new();
            let start = Instant::now();
            for chunk in input.chunks(16 * 1024) {
                parser.advance(&mut term, black_box(chunk));
            }
            let elapsed = start.elapsed().as_secs_f64();
            let retained = LIVE.load(Relaxed).saturating_sub(before);
            println!(
                "unicode {sample}: {:.2} MiB/s (retained {:.2} MiB)",
                input.len() as f64 / 1048576. / elapsed,
                retained as f64 / 1048576.
            );
            black_box(term);
        }
        return;
    }
    if std::env::args().any(|arg| arg == "--ansi") {
        let line = "\x1b[1;38;2;72;183;255;48;2;18;24;38mOxideTerm ANSI style workload\x1b[0m\r\n"
            .as_bytes();
        let input = line.repeat((16 * 1024 * 1024) / line.len());
        for sample in 0..6 {
            let before = LIVE.load(Relaxed);
            let mut term = Term::new(Config::default(), &Size(120), VoidListener);
            let mut parser: Processor = Processor::new();
            let start = Instant::now();
            for chunk in input.chunks(16 * 1024) {
                parser.advance(&mut term, black_box(chunk));
            }
            let elapsed = start.elapsed().as_secs_f64();
            let retained = LIVE.load(Relaxed).saturating_sub(before);
            println!(
                "ansi {sample}: {:.2} MiB/s (retained {:.2} MiB)",
                input.len() as f64 / 1048576. / elapsed,
                retained as f64 / 1048576.
            );
            black_box(term);
        }
        return;
    }
    if std::env::args().any(|arg| arg == "--long-csi") {
        let line = "\x1b[1;2;3;4;5;7;8;9;22;23;24;25;27;28;29;38;2;72;183;255;48;2;18;24;38mOxideTerm long CSI workload\x1b[0m\r\n"
            .as_bytes();
        let input = line.repeat((16 * 1024 * 1024) / line.len());
        for sample in 0..6 {
            let before = LIVE.load(Relaxed);
            let mut term = Term::new(Config::default(), &Size(120), VoidListener);
            let mut parser: Processor = Processor::new();
            let start = Instant::now();
            for chunk in input.chunks(16 * 1024) {
                parser.advance(&mut term, black_box(chunk));
            }
            let elapsed = start.elapsed().as_secs_f64();
            let retained = LIVE.load(Relaxed).saturating_sub(before);
            println!(
                "long-csi {sample}: {:.2} MiB/s (retained {:.2} MiB)",
                input.len() as f64 / 1048576. / elapsed,
                retained as f64 / 1048576.
            );
            black_box(term);
        }
        return;
    }
    println!(
        "case,sample,cell_bytes,retained_bytes,after_read_bytes,resize_peak_bytes,fill_us,steady_us,read_us,resize_us,search_us,after_resize_bytes,after_search_bytes,reverse_search_us,narrow_us,encode_us"
    );
    for (name, cols) in [
        ("short120", 120),
        ("short400", 400),
        ("full400", 400),
        ("color400", 400),
        ("alternating400", 400),
        ("palette17", 400),
        ("palette64", 400),
        ("unique400", 400),
        ("unicode400", 400),
    ] {
        let mut input = String::new();
        let mut random = 0x12345678_u32;
        for line in 0..20_040 {
            if name.starts_with("short") {
                input
                    .push_str("INFO request completed path=/api/sessions status=200 elapsed_ms=12");
            } else {
                for col in 0..cols {
                    random ^= random << 13;
                    random ^= random >> 17;
                    random ^= random << 5;
                    if name == "color400" && col % 40 == 0 {
                        input.push_str(&format!("\x1b[38;5;{}m", 1 + (col / 40) % 8));
                    } else if name == "alternating400" {
                        input.push_str(if col % 2 == 0 { "\x1b[31m" } else { "\x1b[32m" });
                    } else if name.starts_with("palette") {
                        let colors = if name == "palette17" { 17 } else { 64 };
                        input.push_str(&format!("\x1b[38;5;{}m", col % colors));
                    } else if name == "unique400" {
                        input.push_str(&format!(
                            "\x1b[38;2;{};{};{}m",
                            line % 256,
                            col / 256,
                            col % 256
                        ));
                    }
                    if name == "unicode400" {
                        if col % 4 == 0 {
                            input.push('界');
                        } else if col % 4 != 1 {
                            input.push(if col % 4 == 2 { 'e' } else { '\u{301}' });
                            if col % 4 == 3 {
                                input.push(' ');
                            }
                        }
                    } else {
                        input.push(char::from(b'a' + (random % 26) as u8));
                    }
                }
            }
            input.push_str("\x1b[0m\r\n");
        }
        let mut regex = RegexSearch::new("NEVER_MATCH_012345").unwrap();
        for sample in 0..6 {
            let before = LIVE.load(Relaxed);
            let mut term = Term::new(
                Config {
                    scrolling_history: 20_000,
                    ..Config::default()
                },
                &Size(cols),
                VoidListener,
            );
            let mut parser: Processor = Processor::new();
            let start = Instant::now();
            parser.advance(&mut term, input.as_bytes());
            let fill = start.elapsed().as_micros();
            // Isolate conversion from parser/grid work, reusing the same history allocation.
            let encode = {
                let source: Vec<_> = term.grid()[Line(0)]
                    .iter()
                    .map(CellView::into_owned)
                    .collect();
                let mut packed = None;
                let start = Instant::now();
                for _ in 0..20_040 {
                    packed = PackedHistory::encode(black_box(&source), packed);
                    black_box(&packed);
                }
                start.elapsed().as_micros()
            };
            let start = Instant::now();
            parser.advance(&mut term, input.as_bytes());
            let steady = start.elapsed().as_micros();
            let retained = LIVE.load(Relaxed) - before;
            let start = Instant::now();
            for line in -(term.grid().history_size() as i32)..40 {
                let text: String = (&term.grid()[Line(line)])
                    .into_iter()
                    .map(|cell| cell.c)
                    .collect();
                black_box(text);
            }
            let read = start.elapsed().as_micros();
            let after_read = LIVE.load(Relaxed) - before;
            let start = Instant::now();
            assert!(
                term.search_next(
                    &mut regex,
                    Point::new(Line(-(term.grid().history_size() as i32)), Column(0)),
                    Direction::Right,
                    Side::Left,
                    None
                )
                .is_none()
            );
            let search = start.elapsed().as_micros();
            let after_search = LIVE.load(Relaxed) - before;
            let start = Instant::now();
            assert!(
                term.search_next(
                    &mut regex,
                    Point::new(Line(39), Column(cols - 1)),
                    Direction::Left,
                    Side::Right,
                    None,
                )
                .is_none()
            );
            let reverse_search = start.elapsed().as_micros();
            PEAK.store(LIVE.load(Relaxed), Relaxed);
            let start = Instant::now();
            term.resize(Size(cols * 2));
            term.resize(Size(cols));
            let resize = start.elapsed().as_micros();
            let resize_peak = PEAK.load(Relaxed) - before;
            let after_resize = LIVE.load(Relaxed) - before;
            let start = Instant::now();
            term.resize(Size(cols / 2));
            term.resize(Size(cols));
            let narrow = start.elapsed().as_micros();
            if sample != 0 {
                println!(
                    "{name},{sample},{},{retained},{after_read},{resize_peak},{fill},{steady},{read},{resize},{search},{after_resize},{after_search},{reverse_search},{narrow},{encode}",
                    std::mem::size_of::<oxideterm_terminal_engine_core::screen::cell::Cell>()
                );
            }
            black_box(term);
        }
    }
}

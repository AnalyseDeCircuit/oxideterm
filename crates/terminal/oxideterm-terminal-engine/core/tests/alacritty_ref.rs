// Adapted from alacritty_terminal 0.26.0, tests/ref.rs (Apache-2.0). See ../NOTICE.
#![cfg(feature = "serde")]
use serde::Deserialize;
use serde_json as json;

use std::fs::{self, File};
use std::io::Read;
use std::path::Path;

use oxideterm_terminal_engine_core::event::{Event, EventListener};
use oxideterm_terminal_engine_core::grid::{Dimensions, Grid};
use oxideterm_terminal_engine_core::index::{Column, Line};
use oxideterm_terminal_engine_core::screen::cell::Cell;
use oxideterm_terminal_engine_core::screen::test::TermSize;
use oxideterm_terminal_engine_core::screen::{Config, Term};
use oxideterm_terminal_engine_core::ansi;

macro_rules! ref_tests {
    ($($name:ident)*) => {
        $(
            #[test]
            fn $name() {
                let test_dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/alacritty"));
                let test_path = test_dir.join(stringify!($name));
                ref_test(&test_path);
            }
        )*
    };
}

ref_tests! {
    alt_reset
    clear_underline
    colored_reset
    colored_underline
    csi_rep
    decaln_reset
    deccolm_reset
    delete_chars_reset
    delete_lines
    erase_chars_reset
    fish_cc
    grid_reset
    history
    hyperlinks
    indexed_256_colors
    insert_blank_reset
    issue_855
    ll
    newline_with_cursor_beyond_scroll_region
    region_scroll_down
    row_reset
    saved_cursor
    saved_cursor_alt
    scroll_up_reset
    selective_erasure
    sgr
    tab_rendering
    tmux_git_log
    tmux_htop
    underline
    vim_24bitcolors_bce
    vim_large_window_scroll
    vim_simple_edit
    vttest_cursor_movement_1
    vttest_insert
    vttest_origin_mode_1
    vttest_origin_mode_2
    vttest_scroll
    vttest_tab_clear_set
    wrapline_alt_toggle
    zerowidth
    zsh_tab_completion
    erase_in_line
    scroll_in_region_up_preserves_history
    origin_goto
}

fn read_u8<P>(path: P) -> Vec<u8>
where
    P: AsRef<Path>,
{
    let mut res = Vec::new();
    File::open(path.as_ref()).unwrap().read_to_end(&mut res).unwrap();

    res
}

#[derive(Deserialize, Default)]
struct RefConfig {
    history_size: u32,
}

#[derive(Copy, Clone)]
struct Mock;

impl EventListener for Mock {
    fn send_event(&self, _event: Event) {}
}

fn ref_test(dir: &Path) {
    let recording = read_u8(dir.join("alacritty.recording"));
    let serialized_size = fs::read_to_string(dir.join("size.json")).unwrap();
    let serialized_grid = fs::read_to_string(dir.join("grid.json")).unwrap();
    let serialized_cfg = fs::read_to_string(dir.join("config.json")).unwrap();

    let size: TermSize = json::from_str(&serialized_size).unwrap();
    let mut grid: Grid<Cell> = json::from_str(&serialized_grid).unwrap();
    if dir.ends_with("selective_erasure") {
        // The upstream fixture predates DECSCA. Both DECSED and DECSEL erase
        // A and C but must leave B protected. Keep every other cell verbatim.
        for line in [Line(0), Line(1)] {
            for (col, ch) in ['A', 'B', 'C'].into_iter().enumerate() {
                let cell = grid[line].cell_mut(Column(col));
                assert_eq!(*cell, Cell { c: ch, ..Cell::default() });
                if ch == 'B' {
                    cell.extra = Some(std::sync::Arc::new(json::from_value(json::json!({
                        "effects": 16, "zerowidth": [], "underline_color": null, "hyperlink": null
                    })).unwrap()));
                } else {
                    cell.c = ' ';
                }
            }
        }
    }
    let ref_config: RefConfig = json::from_str(&serialized_cfg).unwrap();

    let options =
        Config { scrolling_history: ref_config.history_size as usize, ..Default::default() };

    let mut terminal = Term::new(options, &size, Mock);
    let mut parser: ansi::Processor = ansi::Processor::new();

    // Run the two schedules in separate processes: anonymous OSC 8 IDs are
    // process-wide, and the original fixture asserts their exact values.
    if std::env::var_os("OXIDETERM_REF_FRAGMENTED").is_some() {
        for chunk in recording.chunks(31) {
            match std::str::from_utf8(chunk) {
                Ok(text) => parser.advance_utf8(&mut terminal, text),
                Err(_) => parser.advance(&mut terminal, chunk),
            }
        }
    } else {
        parser.advance(&mut terminal, &recording);
    }

    // Truncate invisible lines from the grid.
    let mut term_grid = terminal.grid().clone();
    term_grid.initialize_all();
    term_grid.truncate();

    assert_eq!(grid.screen_lines(), term_grid.screen_lines());
    assert_eq!(grid.total_lines(), term_grid.total_lines());
    assert_eq!(grid.columns(), term_grid.columns());
    assert_eq!(grid.display_offset(), term_grid.display_offset());
    if grid != term_grid {
        for i in grid.topmost_line().0..=grid.bottommost_line().0 {
            for j in 0..grid.columns() {
                let cell = term_grid[Line(i)].cell(Column(j));
                let original_cell = grid[Line(i)].cell(Column(j));
                if original_cell != cell {
                    println!("[{i}][{j}] {original_cell:?} => {cell:?}",);
                }
            }
        }

        panic!("Ref test failed; grid doesn't match");
    }

    assert_eq!(grid, term_grid);
}

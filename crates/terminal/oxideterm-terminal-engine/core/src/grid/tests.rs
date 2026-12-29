// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
//! Tests for the Grid.

use super::*;

use crate::screen::cell::Cell;

impl GridCell for usize {
    type View<'a> = &'a Self;
    type History = Vec<Self>;
    fn view(&self) -> &Self { self }
    fn is_empty(&self) -> bool {
        *self == 0
    }

    fn reset(&mut self, template: &Self) {
        *self = *template;
    }

    fn flags(&self) -> &Flags {
        unimplemented!();
    }

    fn flags_mut(&mut self) -> &mut Flags {
        unimplemented!();
    }
}

// Scroll up moves lines upward.
#[test]
fn scroll_up() {
    let mut grid = Grid::<usize>::new(10, 1, 0);
    for i in 0..10 {
        *grid[Line(i as i32)].cell_mut(Column(0)) = i;
    }

    grid.scroll_up::<usize>(&(Line(0)..Line(10)), 2);

    assert_eq!(*grid[Line(0)].cell(Column(0)), 2);
    assert_eq!(grid[Line(0)].occ, 1);
    assert_eq!(*grid[Line(1)].cell(Column(0)), 3);
    assert_eq!(grid[Line(1)].occ, 1);
    assert_eq!(*grid[Line(2)].cell(Column(0)), 4);
    assert_eq!(grid[Line(2)].occ, 1);
    assert_eq!(*grid[Line(3)].cell(Column(0)), 5);
    assert_eq!(grid[Line(3)].occ, 1);
    assert_eq!(*grid[Line(4)].cell(Column(0)), 6);
    assert_eq!(grid[Line(4)].occ, 1);
    assert_eq!(*grid[Line(5)].cell(Column(0)), 7);
    assert_eq!(grid[Line(5)].occ, 1);
    assert_eq!(*grid[Line(6)].cell(Column(0)), 8);
    assert_eq!(grid[Line(6)].occ, 1);
    assert_eq!(*grid[Line(7)].cell(Column(0)), 9);
    assert_eq!(grid[Line(7)].occ, 1);
    assert_eq!(*grid[Line(8)].cell(Column(0)), 0); // was 0.
    assert_eq!(grid[Line(8)].occ, 0);
    assert_eq!(*grid[Line(9)].cell(Column(0)), 0); // was 1.
    assert_eq!(grid[Line(9)].occ, 0);
}

// Scroll down moves lines downward.
#[test]
fn scroll_down() {
    let mut grid = Grid::<usize>::new(10, 1, 0);
    for i in 0..10 {
        *grid[Line(i as i32)].cell_mut(Column(0)) = i;
    }

    grid.scroll_down::<usize>(&(Line(0)..Line(10)), 2);

    assert_eq!(*grid[Line(0)].cell(Column(0)), 0); // was 8.
    assert_eq!(grid[Line(0)].occ, 0);
    assert_eq!(*grid[Line(1)].cell(Column(0)), 0); // was 9.
    assert_eq!(grid[Line(1)].occ, 0);
    assert_eq!(*grid[Line(2)].cell(Column(0)), 0);
    assert_eq!(grid[Line(2)].occ, 1);
    assert_eq!(*grid[Line(3)].cell(Column(0)), 1);
    assert_eq!(grid[Line(3)].occ, 1);
    assert_eq!(*grid[Line(4)].cell(Column(0)), 2);
    assert_eq!(grid[Line(4)].occ, 1);
    assert_eq!(*grid[Line(5)].cell(Column(0)), 3);
    assert_eq!(grid[Line(5)].occ, 1);
    assert_eq!(*grid[Line(6)].cell(Column(0)), 4);
    assert_eq!(grid[Line(6)].occ, 1);
    assert_eq!(*grid[Line(7)].cell(Column(0)), 5);
    assert_eq!(grid[Line(7)].occ, 1);
    assert_eq!(*grid[Line(8)].cell(Column(0)), 6);
    assert_eq!(grid[Line(8)].occ, 1);
    assert_eq!(*grid[Line(9)].cell(Column(0)), 7);
    assert_eq!(grid[Line(9)].occ, 1);
}

#[test]
fn scroll_down_with_history() {
    let mut grid = Grid::<usize>::new(10, 1, 1);
    grid.increase_scroll_limit(1);
    for i in 0..10 {
        *grid[Line(i as i32)].cell_mut(Column(0)) = i;
    }

    grid.scroll_down::<usize>(&(Line(0)..Line(10)), 2);

    assert_eq!(*grid[Line(0)].cell(Column(0)), 0); // was 8.
    assert_eq!(grid[Line(0)].occ, 0);
    assert_eq!(*grid[Line(1)].cell(Column(0)), 0); // was 9.
    assert_eq!(grid[Line(1)].occ, 0);
    assert_eq!(*grid[Line(2)].cell(Column(0)), 0);
    assert_eq!(grid[Line(2)].occ, 1);
    assert_eq!(*grid[Line(3)].cell(Column(0)), 1);
    assert_eq!(grid[Line(3)].occ, 1);
    assert_eq!(*grid[Line(4)].cell(Column(0)), 2);
    assert_eq!(grid[Line(4)].occ, 1);
    assert_eq!(*grid[Line(5)].cell(Column(0)), 3);
    assert_eq!(grid[Line(5)].occ, 1);
    assert_eq!(*grid[Line(6)].cell(Column(0)), 4);
    assert_eq!(grid[Line(6)].occ, 1);
    assert_eq!(*grid[Line(7)].cell(Column(0)), 5);
    assert_eq!(grid[Line(7)].occ, 1);
    assert_eq!(*grid[Line(8)].cell(Column(0)), 6);
    assert_eq!(grid[Line(8)].occ, 1);
    assert_eq!(*grid[Line(9)].cell(Column(0)), 7);
    assert_eq!(grid[Line(9)].occ, 1);
}

// Test that GridIterator works.
#[test]
fn test_iter() {
    let assert_indexed = |value: usize, indexed: Option<Indexed<&usize>>| {
        assert_eq!(Some(&value), indexed.map(|indexed| indexed.cell));
    };

    let mut grid = Grid::<usize>::new(5, 5, 0);
    for i in 0..5 {
        for j in 0..5 {
            *grid[Line(i)].cell_mut(Column(j)) = i as usize * 5 + j;
        }
    }

    let mut iter = grid.iter_from(Point::new(Line(0), Column(0)));

    assert_eq!(None, iter.prev());
    assert_indexed(1, iter.next());
    assert_eq!(Column(1), iter.point().column);
    assert_eq!(0, iter.point().line);

    assert_indexed(2, iter.next());
    assert_indexed(3, iter.next());
    assert_indexed(4, iter.next());

    // Test line-wrapping.
    assert_indexed(5, iter.next());
    assert_eq!(Column(0), iter.point().column);
    assert_eq!(1, iter.point().line);

    assert_indexed(4, iter.prev());
    assert_eq!(Column(4), iter.point().column);
    assert_eq!(0, iter.point().line);

    // Make sure iter.cell() returns the current iterator position.
    assert_eq!(&4, iter.cell());

    // Test that iter ends at end of grid.
    let mut final_iter = grid.iter_from(Point { line: Line(4), column: Column(4) });
    assert_eq!(None, final_iter.next());
    assert_indexed(23, final_iter.prev());
}

#[test]
fn shrink_reflow() {
    let mut grid = Grid::<Cell>::new(1, 5, 2);
    *grid[Line(0)].cell_mut(Column(0)) = cell('1');
    *grid[Line(0)].cell_mut(Column(1)) = cell('2');
    *grid[Line(0)].cell_mut(Column(2)) = cell('3');
    *grid[Line(0)].cell_mut(Column(3)) = cell('4');
    *grid[Line(0)].cell_mut(Column(4)) = cell('5');

    grid.resize(true, 1, 2);

    assert_eq!(grid.total_lines(), 3);

    assert_eq!(grid[Line(-2)].len(), 2);
    assert_eq!(grid[Line(-2)].cell(Column(0)), cell('1'));
    assert_eq!(grid[Line(-2)].cell(Column(1)), wrap_cell('2'));

    assert_eq!(grid[Line(-1)].len(), 2);
    assert_eq!(grid[Line(-1)].cell(Column(0)), cell('3'));
    assert_eq!(grid[Line(-1)].cell(Column(1)), wrap_cell('4'));

    assert_eq!(grid[Line(0)].len(), 2);
    assert_eq!(grid[Line(0)].cell(Column(0)), cell('5'));
    assert_eq!(grid[Line(0)].cell(Column(1)), Cell::default());
}

#[test]
fn shrink_reflow_twice() {
    let mut grid = Grid::<Cell>::new(1, 5, 2);
    *grid[Line(0)].cell_mut(Column(0)) = cell('1');
    *grid[Line(0)].cell_mut(Column(1)) = cell('2');
    *grid[Line(0)].cell_mut(Column(2)) = cell('3');
    *grid[Line(0)].cell_mut(Column(3)) = cell('4');
    *grid[Line(0)].cell_mut(Column(4)) = cell('5');

    grid.resize(true, 1, 4);
    grid.resize(true, 1, 2);

    assert_eq!(grid.total_lines(), 3);

    assert_eq!(grid[Line(-2)].len(), 2);
    assert_eq!(grid[Line(-2)].cell(Column(0)), cell('1'));
    assert_eq!(grid[Line(-2)].cell(Column(1)), wrap_cell('2'));

    assert_eq!(grid[Line(-1)].len(), 2);
    assert_eq!(grid[Line(-1)].cell(Column(0)), cell('3'));
    assert_eq!(grid[Line(-1)].cell(Column(1)), wrap_cell('4'));

    assert_eq!(grid[Line(0)].len(), 2);
    assert_eq!(grid[Line(0)].cell(Column(0)), cell('5'));
    assert_eq!(grid[Line(0)].cell(Column(1)), Cell::default());
}

#[test]
fn shrink_reflow_preserves_history_until_widened() {
    let mut grid = Grid::<Cell>::new(1, 4, 2);
    grid.increase_scroll_limit(2);

    for (line, text) in [(Line(-2), "abcd"), (Line(-1), "efgh")] {
        for (column, c) in text.chars().enumerate() {
            *grid[line].cell_mut(Column(column)) = cell(c);
        }
    }

    // Both history rows need two rows at half the width. Truncating to the row limit here
    // would permanently drop the oldest row, so widening could not restore it.
    grid.resize(true, 1, 2);
    grid.scroll_up(&(Line(0)..Line(1)), 0);

    grid.resize(true, 1, 4);
    assert_eq!(grid.total_lines(), 3);
    assert_eq!(grid[Line(-2)].cell(Column(0)), cell('a'));
    assert_eq!(grid[Line(-2)].cell(Column(3)), cell('d'));
    assert_eq!(grid[Line(-1)].cell(Column(0)), cell('e'));
    assert_eq!(grid[Line(-1)].cell(Column(3)), cell('h'));
    assert_eq!(grid[Line(0)].cell(Column(0)), Cell::default());
}

#[test]
fn paged_reflow_keeps_pinned_heads_wide_pairs_and_partial_evictions() {
    let mut grid = Grid::<Cell>::new(2, 8, 1024);
    let region = Line(0)..Line(2);
    for i in 0..1024 {
        let _batch = OutputBatch::begin();
        for (col, c) in format!("{i:04}界 xy").chars().enumerate() {
            *grid[Line(0)].cell_mut(Column(col)) = cell(c);
        }
        grid[Line(0)].cell_mut(Column(4)).flags.insert(Flags::WIDE_CHAR);
        grid[Line(0)].cell_mut(Column(5)).flags.insert(Flags::WIDE_CHAR_SPACER);
        if i == 2 {
            // The four narrow columns occupy ten bytes. The two following
            // wide pairs must still wrap at columns four and six.
            for (col, c) in "éΩЖ\u{10eeee}".chars().enumerate() {
                grid[Line(0)].cell_mut(Column(col)).c = c;
            }
            *grid[Line(0)].cell_mut(Column(6)) = cell('好');
            grid[Line(0)].cell_mut(Column(6)).flags.insert(Flags::WIDE_CHAR);
            *grid[Line(0)].cell_mut(Column(7)) = cell(' ');
            grid[Line(0)].cell_mut(Column(7)).flags.insert(Flags::WIDE_CHAR_SPACER);
        } else if i == 257 {
            // Another F4 scalar in a different page is not a Kitty marker.
            grid[Line(0)].cell_mut(Column(0)).c = '\u{100000}';
        }
        grid.scroll_up(&region, 1);
    }
    let mut candidates = Vec::new();
    grid.visit_placeholder_rows(|line| candidates.push(line));
    assert!(candidates.contains(&-1022));
    assert!(!candidates.contains(&-767));
    grid.scroll_display(Scroll::Top);
    let oldest = grid[Line(-1024)].identity();
    let stamp = grid[Line(-1024)].output_millis().expect("archived output time");
    let text = |grid: &Grid<Cell>, i| grid[Line(i)].iter().map(|c| c.c).collect::<String>();
    grid.resize(true, 2, 5);
    assert_eq!(grid.history_size(), 2048);
    assert_eq!(grid.display_offset(), 2048);
    assert_eq!(grid[Line(-2048)].identity(), oldest);
    assert_eq!(grid[Line(-2048)].output_millis(), Some(stamp));
    assert_eq!(grid[Line(-2047)].output_millis(), Some(stamp));
    assert!(grid[Line(-2048)].cell(Column(4)).flags.contains(Flags::LEADING_WIDE_CHAR_SPACER));
    assert_eq!(text(&grid, -2047), "界 xy ");
    assert_eq!(text(&grid, -2043), "界 好  ");

    // An unread page must survive multiple widths without stale row coordinates.
    grid.resize(true, 2, 8);
    assert_eq!(text(&grid, -513), "0511界 xy");
    grid.resize(true, 2, 4);
    grid.scroll_up(&region, 1);
    assert_eq!(grid.scrolled_out_lines(), 1025);
    grid.resize(true, 2, 8);
    assert_eq!(grid.history_size(), 513);
    assert_eq!(text(&grid, -513), "界 xy    ");
    assert_eq!(text(&grid, -512), "0513界 xy");
    grid.resize(true, 302, 8);
    assert_eq!(text(&grid, 0), "0725界 xy");
    grid[Line(0)].cell_mut(Column(0)).c = 'X';
    assert_eq!(text(&grid, 0), "X725界 xy");
    grid.clear_history();
    assert_eq!(grid.history_size(), 0);
    assert_eq!(text(&grid, 0), "X725界 xy");
    // Temporary blank rows during a large height increase must not become history.
    grid.resize(true, 900, 8);
    assert_eq!(grid.total_lines(), 900);
    assert_eq!(text(&grid, 0), "X725界 xy");
}

#[test]
fn scrolling_after_reflow_shrink_restores_history_limit() {
    let mut grid = Grid::<Cell>::new(1, 4, 2);
    grid.increase_scroll_limit(2);

    for (line, text) in [(Line(-2), "abcd"), (Line(-1), "efgh")] {
        for (column, c) in text.chars().enumerate() {
            *grid[line].cell_mut(Column(column)) = cell(c);
        }
    }

    // Reflow leaves history above the configured row limit until scrolling resumes.
    grid.resize(true, 1, 2);
    grid.scroll_display(Scroll::Top);
    for (output, oldest, newest, evicted) in [("ij", "gh", "ij", 3), ("kl", "ij", "kl", 4)] {
        for (column, c) in output.chars().enumerate() {
            *grid[Line(0)].cell_mut(Column(column)) = cell(c);
        }
        grid.scroll_up(&(Line(0)..Line(1)), 1);

        assert_eq!(grid.history_size(), 2);
        assert_eq!(grid.display_offset(), 2);
        assert_eq!(grid.scrolled_out_lines(), evicted);
        for (line, text) in [(Line(-2), oldest), (Line(-1), newest)] {
            for (column, c) in text.chars().enumerate() {
                assert_eq!(grid[line].cell(Column(column)), cell(c));
            }
        }
        for column in 0..2 {
            assert_eq!(grid[Line(0)].cell(Column(column)), Cell::default());
        }
    }
}

#[test]
fn height_resize_does_not_reclaim_reflowed_history() {
    let mut grid = Grid::<Cell>::new(2, 4, 2);
    grid.increase_scroll_limit(2);
    for (line, text) in
        [(Line(-2), "abcd"), (Line(-1), "efgh"), (Line(0), "ijkl"), (Line(1), "mnop")]
    {
        for (column, c) in text.chars().enumerate() {
            *grid[line].cell_mut(Column(column)) = cell(c);
        }
    }
    grid.cursor.point = Point::new(Line(1), Column(3));

    grid.resize(true, 2, 2);
    grid.resize(true, 1, 2);

    let rows: Vec<String> = (grid.topmost_line().0..1)
        .map(|line| (0..2).map(|column| grid[Line(line)].cell(Column(column)).c).collect())
        .collect();
    assert_eq!(rows, ["cd", "ef", "gh", "ij", "kl", "mn", "op"]);
}

#[test]
fn shrink_reflow_empty_cell_inside_line() {
    let mut grid = Grid::<Cell>::new(1, 5, 3);
    *grid[Line(0)].cell_mut(Column(0)) = cell('1');
    *grid[Line(0)].cell_mut(Column(1)) = Cell::default();
    *grid[Line(0)].cell_mut(Column(2)) = cell('3');
    *grid[Line(0)].cell_mut(Column(3)) = cell('4');
    *grid[Line(0)].cell_mut(Column(4)) = Cell::default();

    grid.resize(true, 1, 2);

    assert_eq!(grid.total_lines(), 2);

    assert_eq!(grid[Line(-1)].len(), 2);
    assert_eq!(grid[Line(-1)].cell(Column(0)), cell('1'));
    assert_eq!(grid[Line(-1)].cell(Column(1)), wrap_cell(' '));

    assert_eq!(grid[Line(0)].len(), 2);
    assert_eq!(grid[Line(0)].cell(Column(0)), cell('3'));
    assert_eq!(grid[Line(0)].cell(Column(1)), cell('4'));

    grid.resize(true, 1, 1);

    assert_eq!(grid.total_lines(), 4);

    assert_eq!(grid[Line(-3)].len(), 1);
    assert_eq!(grid[Line(-3)].cell(Column(0)), wrap_cell('1'));

    assert_eq!(grid[Line(-2)].len(), 1);
    assert_eq!(grid[Line(-2)].cell(Column(0)), wrap_cell(' '));

    assert_eq!(grid[Line(-1)].len(), 1);
    assert_eq!(grid[Line(-1)].cell(Column(0)), wrap_cell('3'));

    assert_eq!(grid[Line(0)].len(), 1);
    assert_eq!(grid[Line(0)].cell(Column(0)), cell('4'));
}

#[test]
fn grow_reflow() {
    let mut grid = Grid::<Cell>::new(2, 2, 0);
    *grid[Line(0)].cell_mut(Column(0)) = cell('1');
    *grid[Line(0)].cell_mut(Column(1)) = wrap_cell('2');
    *grid[Line(1)].cell_mut(Column(0)) = cell('3');
    *grid[Line(1)].cell_mut(Column(1)) = Cell::default();

    grid.resize(true, 2, 3);

    assert_eq!(grid.total_lines(), 2);

    assert_eq!(grid[Line(0)].len(), 3);
    assert_eq!(grid[Line(0)].cell(Column(0)), cell('1'));
    assert_eq!(grid[Line(0)].cell(Column(1)), cell('2'));
    assert_eq!(grid[Line(0)].cell(Column(2)), cell('3'));

    // Make sure rest of grid is empty.
    assert_eq!(grid[Line(1)].len(), 3);
    assert_eq!(grid[Line(1)].cell(Column(0)), Cell::default());
    assert_eq!(grid[Line(1)].cell(Column(1)), Cell::default());
    assert_eq!(grid[Line(1)].cell(Column(2)), Cell::default());
}

#[test]
fn grow_reflow_multiline() {
    let mut grid = Grid::<Cell>::new(3, 2, 0);
    *grid[Line(0)].cell_mut(Column(0)) = cell('1');
    *grid[Line(0)].cell_mut(Column(1)) = wrap_cell('2');
    *grid[Line(1)].cell_mut(Column(0)) = cell('3');
    *grid[Line(1)].cell_mut(Column(1)) = wrap_cell('4');
    *grid[Line(2)].cell_mut(Column(0)) = cell('5');
    *grid[Line(2)].cell_mut(Column(1)) = cell('6');

    grid.resize(true, 3, 6);

    assert_eq!(grid.total_lines(), 3);

    assert_eq!(grid[Line(0)].len(), 6);
    assert_eq!(grid[Line(0)].cell(Column(0)), cell('1'));
    assert_eq!(grid[Line(0)].cell(Column(1)), cell('2'));
    assert_eq!(grid[Line(0)].cell(Column(2)), cell('3'));
    assert_eq!(grid[Line(0)].cell(Column(3)), cell('4'));
    assert_eq!(grid[Line(0)].cell(Column(4)), cell('5'));
    assert_eq!(grid[Line(0)].cell(Column(5)), cell('6'));

    // Make sure rest of grid is empty.
    for r in (1..3).map(Line::from) {
        assert_eq!(grid[r].len(), 6);
        for c in 0..6 {
            assert_eq!(grid[r].cell(Column(c)), Cell::default());
        }
    }
}

#[test]
fn grow_reflow_disabled() {
    let mut grid = Grid::<Cell>::new(2, 2, 0);
    *grid[Line(0)].cell_mut(Column(0)) = cell('1');
    *grid[Line(0)].cell_mut(Column(1)) = wrap_cell('2');
    *grid[Line(1)].cell_mut(Column(0)) = cell('3');
    *grid[Line(1)].cell_mut(Column(1)) = Cell::default();

    grid.resize(false, 2, 3);

    assert_eq!(grid.total_lines(), 2);

    assert_eq!(grid[Line(0)].len(), 3);
    assert_eq!(grid[Line(0)].cell(Column(0)), cell('1'));
    assert_eq!(grid[Line(0)].cell(Column(1)), wrap_cell('2'));
    assert_eq!(grid[Line(0)].cell(Column(2)), Cell::default());

    assert_eq!(grid[Line(1)].len(), 3);
    assert_eq!(grid[Line(1)].cell(Column(0)), cell('3'));
    assert_eq!(grid[Line(1)].cell(Column(1)), Cell::default());
    assert_eq!(grid[Line(1)].cell(Column(2)), Cell::default());
}

#[test]
fn shrink_reflow_disabled() {
    let mut grid = Grid::<Cell>::new(1, 5, 2);
    *grid[Line(0)].cell_mut(Column(0)) = cell('1');
    *grid[Line(0)].cell_mut(Column(1)) = cell('2');
    *grid[Line(0)].cell_mut(Column(2)) = cell('3');
    *grid[Line(0)].cell_mut(Column(3)) = cell('4');
    *grid[Line(0)].cell_mut(Column(4)) = cell('5');

    grid.resize(false, 1, 2);

    assert_eq!(grid.total_lines(), 1);

    assert_eq!(grid[Line(0)].len(), 2);
    assert_eq!(grid[Line(0)].cell(Column(0)), cell('1'));
    assert_eq!(grid[Line(0)].cell(Column(1)), cell('2'));
}

#[test]
fn accurate_size_hint() {
    let grid = Grid::<Cell>::new(5, 5, 2);

    assert_size_hint_matches_count(grid.iter_from(Point::new(Line(0), Column(0))));
    assert_size_hint_matches_count(grid.iter_from(Point::new(Line(2), Column(3))));
    assert_size_hint_matches_count(grid.iter_from(Point::new(Line(4), Column(4))));
    assert_size_hint_matches_count(grid.iter_from(Point::new(Line(4), Column(2))));
    assert_size_hint_matches_count(grid.iter_from(Point::new(Line(10), Column(10))));
    assert_size_hint_matches_count(grid.iter_from(Point::new(Line(2), Column(10))));

    let mut iterator = grid.iter_from(Point::new(Line(3), Column(1)));
    iterator.next();
    iterator.next();
    assert_size_hint_matches_count(iterator);

    assert_size_hint_matches_count(grid.display_iter());
}

fn assert_size_hint_matches_count<T>(iter: impl Iterator<Item = T>) {
    let iterator = iter.into_iter();
    let (lower, upper) = iterator.size_hint();
    let count = iterator.count();
    assert_eq!(lower, count);
    assert_eq!(upper, Some(count));
}

// https://github.com/rust-lang/rust-clippy/pull/6375
#[allow(clippy::all)]
fn cell(c: char) -> Cell {
    let mut cell = Cell::default();
    cell.c = c;
    cell
}

fn wrap_cell(c: char) -> Cell {
    let mut cell = cell(c);
    cell.flags.insert(Flags::WRAPLINE);
    cell
}

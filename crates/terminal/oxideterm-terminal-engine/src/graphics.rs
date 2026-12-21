mod state;
pub use state::{
    GraphicsTarget, GraphicsView, TerminalGraphicsState, TerminalImageSnapshot,
    terminal_image_data_bytes,
};

use crate::TerminalSize;
use oxideterm_terminal_engine_core::{event::EventListener, screen::Term};
use oxideterm_terminal_graphics::{GraphicsCursor, TerminalGraphicsEvent};

pub fn apply_graphics_terminal_event<T: EventListener>(
    term: &mut Term<T>,
    event: &TerminalGraphicsEvent,
) {
    if let TerminalGraphicsEvent::MoveCursor { cols, rows } = event {
        let column = term.grid().cursor.point.column.0.saturating_add(*cols);
        term.advance_graphics_cursor(*rows, column);
    } else if let TerminalGraphicsEvent::SixelCursor { rows, column } = event {
        term.advance_graphics_cursor(*rows, *column);
    }
}

pub fn graphics_cursor_from_term<T: EventListener>(
    term: &Term<T>,
    size: TerminalSize,
) -> GraphicsCursor {
    term.capture_graphics_placeholders();
    term.capture_sixel_background();
    let content = term.renderable_content();
    let line = content.cursor.point.line.0;
    GraphicsCursor {
        line,
        row: viewport_row_for_grid_line(line, content.display_offset).unwrap_or_default(),
        col: content.cursor.point.column.0,
        cols: size.cols,
        rows: size.rows,
        cell_width: size.cell_width,
        cell_height: size.cell_height,
    }
}

fn viewport_row_for_grid_line(line: i32, display_offset: usize) -> Option<usize> {
    (line + display_offset as i32).try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::viewport_row_for_grid_line;
    #[test]
    fn scrolled_grid_lines_map_into_viewport_rows() {
        assert_eq!(viewport_row_for_grid_line(-10, 10), Some(0));
        assert_eq!(viewport_row_for_grid_line(-1, 10), Some(9));
        assert_eq!(viewport_row_for_grid_line(0, 10), Some(10));
        assert_eq!(viewport_row_for_grid_line(-11, 10), None);
    }
}

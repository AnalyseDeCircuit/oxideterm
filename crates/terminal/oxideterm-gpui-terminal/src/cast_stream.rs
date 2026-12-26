use crate::TerminalPane;
use gpui::Context;
use oxideterm_terminal_recording::{AsciicastEvent, IndexedCast};
use std::sync::Arc;

#[derive(Default)]
struct Cursor {
    page: usize,
    offset: usize,
    loaded: Vec<AsciicastEvent>,
    last: Option<f64>,
    finished: bool,
}

pub enum CastStep {
    Idle,
    More,
    Read(usize),
}

pub struct CastStream {
    pub source: Arc<IndexedCast>,
    grid: (usize, usize),
    current: Cursor,
    previous: Option<Cursor>,
}
impl CastStream {
    pub fn new(source: Arc<IndexedCast>, cols: usize, rows: usize) -> Self {
        Self {
            source,
            grid: (cols, rows),
            current: Default::default(),
            previous: None,
        }
    }

    pub fn supply(&mut self, page: usize, events: Vec<AsciicastEvent>) {
        if page == self.current.page && self.current.loaded.is_empty() {
            self.current.loaded = events;
        }
    }

    pub fn drive(
        &mut self,
        pane: &mut TerminalPane,
        at: f64,
        end: bool,
        cx: &mut Context<TerminalPane>,
    ) -> CastStep {
        // Retain a complete seek origin for scrubbing back and forth. Swap the
        // cursor with the matching parser state; never reconstruct from text.
        let rewind =
            self.current.last.is_some_and(|last| last > at) || (self.current.finished && !end);
        let restore = self.previous.as_ref().is_some_and(|old| {
            (!old.finished || end)
                && old.last.is_some_and(|last| last <= at)
                && (rewind || old.last > self.current.last)
        });
        if rewind || restore {
            let next = if restore {
                self.previous.take().unwrap()
            } else {
                Cursor::default()
            };
            self.previous = Some(std::mem::replace(&mut self.current, next));
            pane.swap_cast_checkpoint(self.grid.0, self.grid.1, restore, cx);
        }
        let cursor = &mut self.current;
        if !cursor.loaded.is_empty() {
            let pending = &cursor.loaded[cursor.offset..];
            let due = pending.partition_point(|event| event.at <= at);
            if due != 0 {
                let count = pane.apply_cast_batch(&pending[..due], cx);
                cursor.last = Some(pending[count - 1].at);
                cursor.offset += count;
                if count < due {
                    return CastStep::More;
                }
            }
            if cursor.offset < cursor.loaded.len() {
                return CastStep::Idle;
            }
            cursor.page += 1;
            cursor.offset = 0;
            cursor.loaded.clear();
        }
        if self.source.page_due(cursor.page, at) {
            return CastStep::Read(cursor.page);
        }
        if end && !cursor.finished {
            pane.finish_recording_output(cx);
            cursor.finished = true;
        }
        CastStep::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[gpui::test]
    fn cast_seek_preserves_parser_grid_and_split_sequences(cx: &mut gpui::TestAppContext) {
        let cast = concat!(
            "{\"version\":2,\"width\":40,\"height\":6,\"duration\":1.0}\n",
            "[0.1,\"o\",\"head\\u001b[3\"]\n",
            "[0.2,\"o\",\"1m-red\\u001b[0m\"]\n",
            "[0.3,\"r\",\"50x9\"]\n",
            "[0.4,\"o\",\"-tail\"]\n"
        );
        let (_, source) =
            IndexedCast::read("fixture".into(), std::io::Cursor::new(cast), || false).unwrap();
        let mut stream = CastStream::new(source.clone(), 40, 6);
        let (pane, cx) = cx.add_window_view(|window, cx| {
            let mut pane =
                TerminalPane::new_recording_playback(40, 6, Default::default(), window, cx)
                    .unwrap();
            pane.use_recorded_grid();
            pane
        });
        cx.simulate_resize(gpui::size(gpui::px(890.), gpui::px(410.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        pane.update(cx, |pane, cx| {
            for (at, text, cols, rows) in [
                (0.4, "head-red-tail", 50, 9),
                (0.1, "head", 40, 6),
                (0.2, "head-red", 40, 6),
                (1.0, "head-red-tail", 50, 9),
                (0.6, "head-red-tail", 50, 9),
            ] {
                for _ in 0..12 {
                    match stream.drive(pane, at, at == 1., cx) {
                        CastStep::Idle => break,
                        CastStep::More => continue,
                        CastStep::Read(index) => stream.supply(index, source.page(index).unwrap()),
                    }
                }
                let snapshot = pane.shared_session().lock().snapshot();
                assert_eq!((snapshot.cols, snapshot.rows), (cols, rows));
                assert_eq!(pane.buffer_text().trim(), text, "at {at}");
            }
        });
    }
}

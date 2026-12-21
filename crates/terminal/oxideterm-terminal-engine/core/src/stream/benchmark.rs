use vte::{Params, Perform};

#[derive(Default)]
pub struct ParserCounter(vte::Parser);

impl ParserCounter {
    pub fn count(&mut self, bytes: &[u8]) -> (usize, usize) {
        let mut progress = ParserProgress::default();
        self.0.advance(&mut progress, bytes);
        (progress.printable_bytes, progress.controls)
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

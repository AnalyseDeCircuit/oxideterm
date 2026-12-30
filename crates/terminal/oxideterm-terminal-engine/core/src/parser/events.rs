use super::{Params, SgrLines};

/// Opaque application commands not consumed by graphics ingress. Data is
/// borrowed from each input fragment; only End commits the command.
pub enum Apc<'a> {
    Begin,
    Data(&'a [u8]),
    End,
    Cancel,
}

/// Events borrow this call's input or parser scratch space. Default observers
/// discard controls and opaque payloads rather than rendering them as text.
pub trait EventSink {
    fn vt52(&self) -> bool {
        false
    }
    fn legacy_encoding(&self) -> bool { false }
    fn national_encoding(&self) -> bool { false }
    fn c1_controls(&self) -> bool {
        false
    }
    fn vt52_address(&mut self, _row: u8, _col: u8) {}
    /// Stream observers can track boundaries without buffering titles or clipboard data.
    const CAPTURE_OSC: bool = true;
    /// Raw observers retain the byte event order (ESC and final separately,
    /// DCS with 7-bit data). Displays commit complete strings in the current
    /// encoding and C1 mode before applying side effects.
    const DISPLAY_STRINGS: bool = false;

    fn print(&mut self, c: char);
    fn print_text(&mut self, text: &str);

    #[inline]
    fn print_ascii(&mut self, text: &str) {
        self.print_text(text);
    }

    /// Offsets include CRLF. Only an entirely ASCII batch has a maximum width.
    fn print_indexed_lines(&mut self, text: &str, ends: &[usize], ascii_max: Option<usize>);

    /// Taking nothing leaves the entire input with the ordinary scanner.
    fn print_sgr_lines(&mut self, _lines: &mut SgrLines<'_>) {}

    fn execute(&mut self, _byte: u8) {}
    /// Raw observers still see CAN/SUB. A cancelled DCS/APC has no text cell.
    fn cancel_string(&mut self, byte: u8) { self.execute(byte); }
    fn esc_dispatch(&mut self, _intermediates: &[u8], _ignore: bool, _byte: u8) {}
    fn csi_dispatch(&mut self, _params: &Params<'_>, _intermediates: &[u8], _ignore: bool, _action: char) {}
    fn osc_dispatch(&mut self, _fields: &[&[u8]], _bell_terminated: bool) {}
    fn apc(&mut self, _event: Apc<'_>) {}
    fn hook(&mut self, _params: &Params<'_>, _intermediates: &[u8], _ignore: bool, _action: char) {}
    fn put(&mut self, _byte: u8) {}
    fn unhook(&mut self) {}
    /// Unlike unhook, this waits for both bytes of ST and distinguishes
    /// cancellation. Raw observers keep their original callback ordering.
    fn finish_dcs(&mut self, _complete: bool) {}

    /// Only CSI can transfer ownership of the remaining bytes to sync mode.
    #[inline]
    fn terminated(&self) -> bool {
        false
    }
}

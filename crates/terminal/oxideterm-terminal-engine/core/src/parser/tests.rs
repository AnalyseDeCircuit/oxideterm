use super::{ByteParser, EventSink, Params};

/// Normalize only printable batching. Control order, ignored fields and the
/// byte following a sync start are observable even when the grid is identical.
#[test]
fn split_events_stop_at_sync_without_losing_control_order() {
    #[derive(Default)]
    struct Trace {
        events: String,
        stop: bool,
    }

    impl EventSink for Trace {
        fn print(&mut self, c: char) {
            self.events.push(c);
        }

        fn print_text(&mut self, text: &str) {
            self.events.push_str(text);
        }

        fn print_indexed_lines(&mut self, text: &str, _: &[usize], _: Option<usize>) {
            self.events.push_str(text);
        }

        fn execute(&mut self, byte: u8) {
            self.events.push(char::from(byte));
        }

        fn csi_dispatch(&mut self, params: &Params<'_>, inter: &[u8], ignored: bool, action: char) {
            match (inter, ignored, action) {
                (b"?", false, 'm') => {
                    assert!(params.iter().eq([&[38, 2, 0, 9][..], &[65535]]));
                    self.events.push_str("<color>");
                },
                (b"", true, 'x') => {
                    assert!(params.iter().eq([&[0; 32][..]]));
                    self.events.push_str("<overflow>");
                },
                (b"?", false, 'h') => {
                    assert!(params.iter().eq([&[2026][..]]));
                    self.events.push_str("<sync>");
                    self.stop = true;
                },
                _ => panic!("unexpected CSI"),
            }
        }

        fn hook(&mut self, params: &Params<'_>, inter: &[u8], ignored: bool, action: char) {
            assert!(params.iter().eq([&[1][..], &[2, 0]]));
            assert_eq!((inter, ignored, action), (&b""[..], false, '|'));
            self.events.push_str("<dcs>");
        }

        fn put(&mut self, byte: u8) {
            self.events.push(char::from(byte));
        }

        fn unhook(&mut self) {
            self.events.push_str("</dcs>");
        }

        fn osc_dispatch(&mut self, fields: &[&[u8]], bell: bool) {
            assert_eq!(fields, &[&b"2"[..], b"", b"t"]);
            assert!(bell);
            self.events.push_str("<osc>");
        }

        fn terminated(&self) -> bool {
            self.stop
        }
    }

    let wire = b"a\xe7\x95\x8c\xd8\x1b[?38:2::9\x08;99999m\x1b[::::::::::::::::::::::::::::::::x\
                 \x1b[1\x18\x1bP1;2:0|z\x9c\x1b]2;;t\x07\x1b[?2026hNEXT";
    for split in 0..=wire.len() {
        let mut parser = ByteParser::default();
        let mut trace = Trace::default();
        let mut consumed = 0;
        for chunk in [&wire[..split], &wire[split..]] {
            consumed += parser.advance_until_terminated(&mut trace, chunk);
            if trace.stop {
                break;
            }
        }
        assert_eq!(trace.events, "a界�\x08<color><overflow>\x18<dcs>z</dcs><osc><sync>", "split {split}");
        assert_eq!(&wire[consumed..], b"NEXT", "split {split}");
        assert!(parser.at_boundary(), "split {split}");
    }
}

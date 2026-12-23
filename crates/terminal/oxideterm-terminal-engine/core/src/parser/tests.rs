use super::{ByteParser, EventSink, Params};

#[test]
fn apc_borrows_binary_runs_and_commits_only_at_st() {
    use crate::ansi::{Handler, Processor};
    use super::Apc;

    #[derive(Default)]
    struct Receiver {
        trace: Vec<u8>,
    }

    impl Handler for Receiver {
        fn input(&mut self, c: char) {
            self.trace.push(c as u8);
        }

        fn apc(&mut self, event: Apc<'_>) {
            match event {
                Apc::Begin => self.trace.push(b'<'),
                Apc::Data(bytes) => self.trace.extend_from_slice(bytes),
                Apc::End => self.trace.push(b'>'),
                Apc::Cancel => self.trace.push(b'!'),
            }
        }
    }

    let wire = b"a\x1b_G\xff\0\x1b\\b\x1b_X\x18c\x1b_Y\x1aD\x1b_Z\x1b[0mE\x1b^hidden\x1b\\F";
    for cut in 0..=wire.len() {
        let mut parser: Processor = Processor::default();
        let mut receiver = Receiver::default();
        parser.advance(&mut receiver, &wire[..cut]);
        parser.advance(&mut receiver, &wire[cut..]);
        assert_eq!(receiver.trace, b"a<G\xff\0>b<X!c<Y!D<Z!EF", "cut {cut}");
    }
}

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
                (b"?", false, 'l') => {
                    assert!(params.iter().eq([&[25][..], &[2027], &[65535]]));
                    self.events.push_str("<reset>");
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

    // A split inside é must not consume the following space when the next
    // scalar starts inside the old four-byte lookahead. Use literal output
    // here: the reference parser advances too far in this case.
    let wire = b"a\xe7\x95\x8c\xc3\xa9 \xf0\x9f\x9a\x80\xd8\x1b[?38:2::9\x08;99999m\x1b[::::::::::::::::::::::::::::::::x\
                 \x1b[1\x18\x1bP1;2:0|z\x9c\x1b]2;;t\x07\x1b[?25;2027;99999l\x1b[?2026hNEXT";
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
        assert_eq!(trace.events, "a界é 🚀�\x08<color><overflow>\x18<dcs>z</dcs><osc><reset><sync>", "split {split}");
        assert_eq!(&wire[consumed..], b"NEXT", "split {split}");
        assert!(parser.at_boundary(), "split {split}");
    }
}

/// Grid comparisons cannot see ignored controls or the point at which a
/// transport can safely splice streams. Compare both at every packet cut.
#[test]
fn fragmented_stream_matches_reference_events_and_boundaries() {
    use std::io::{BufRead, BufReader, Write};

    #[derive(Debug, PartialEq)]
    enum Seen {
        Print(u32),
        Control(u8),
        Esc(Vec<u8>, bool, u8),
        Csi(Vec<Vec<u16>>, Vec<u8>, bool, char),
        Osc(Vec<Vec<u8>>, bool),
        Hook(Vec<Vec<u16>>, Vec<u8>, bool, char),
        Data(u8),
        End,
    }

    #[derive(Default)]
    struct Tape(Vec<Seen>);

    impl EventSink for Tape {
        fn print(&mut self, c: char) {
            self.0.push(Seen::Print(c as u32));
        }

        fn print_text(&mut self, text: &str) {
            self.0.extend(text.chars().map(|c| Seen::Print(c as u32)));
        }

        fn print_indexed_lines(&mut self, text: &str, ends: &[usize], max: Option<usize>) {
            let mut start = 0;
            let mut longest = 0;
            for &end in ends {
                let line = text[start..end].strip_suffix("\r\n").unwrap();
                self.print_text(line);
                self.0.extend([Seen::Control(13), Seen::Control(10)]);
                longest = longest.max(line.len());
                start = end;
            }
            assert_eq!(start, text.len());
            if let Some(width) = max {
                assert!(text.is_ascii());
                assert_eq!(width, longest);
            }
        }

        fn execute(&mut self, byte: u8) {
            self.0.push(Seen::Control(byte));
        }

        fn esc_dispatch(&mut self, inter: &[u8], ignore: bool, byte: u8) {
            self.0.push(Seen::Esc(inter.to_vec(), ignore, byte));
        }

        fn csi_dispatch(&mut self, p: &Params<'_>, inter: &[u8], ignore: bool, action: char) {
            self.0.push(Seen::Csi(p.iter().map(<[u16]>::to_vec).collect(), inter.to_vec(), ignore, action));
        }

        fn osc_dispatch(&mut self, fields: &[&[u8]], bell: bool) {
            self.0.push(Seen::Osc(fields.iter().map(|f| f.to_vec()).collect(), bell));
        }

        fn hook(&mut self, p: &Params<'_>, inter: &[u8], ignore: bool, action: char) {
            self.0.push(Seen::Hook(p.iter().map(<[u16]>::to_vec).collect(), inter.to_vec(), ignore, action));
        }

        fn put(&mut self, byte: u8) {
            self.0.push(Seen::Data(byte));
        }

        fn unhook(&mut self) {
            self.0.push(Seen::End);
        }
    }

    fn compare<'a>(reference: &mut impl BufRead, name: &str, chunks: impl Iterator<Item = &'a [u8]>) {
        let mut parser = ByteParser::default();
        let mut validated = ByteParser::default();
        let mut via_text = Tape::default();
        let mut actual = Tape::default();
        let (mut expected, mut packet) = (Vec::new(), Vec::new());
        let mut offset = 0;
        for chunk in chunks {
            offset += chunk.len();
            parser.advance(&mut actual, chunk);
            if let Ok(text) = std::str::from_utf8(chunk) {
                assert_eq!(validated.advance_utf8_until_terminated(&mut via_text, text), chunk.len());
            } else {
                validated.advance(&mut via_text, chunk);
            }
            // The frozen trace includes empty packets and the boundary bit
            // after each one. Never print terminal payloads on a mismatch.
            expected.clear();
            reference.read_until(b'\n', &mut expected).unwrap();
            packet.clear();
            writeln!(packet, "{}{:?}", u8::from(parser.at_boundary()), actual.0).unwrap();
            let start = offset - chunk.len();
            assert!(packet == expected, "{name}: reference mismatch at {start}..{offset}");
            assert!(via_text.0 == actual.0, "{name}: validated events at {start}..{offset}");
            assert_eq!(validated.at_boundary(), parser.at_boundary(), "{name}: boundary at {offset}");
            actual.0.clear();
            via_text.0.clear();
        }
    }

    // Exported by the independent P7 reference scanner, in the case order below.
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/vte-0.15-events.gz");
    let file = std::fs::File::open(fixture).unwrap();
    let mut reference = BufReader::new(flate2::read::GzDecoder::new(file));
    let lines = "ascii\r\n\r\n界a中😀\r\nnarrowα\r\n".repeat(8);
    let cases: &[&[u8]] = &[
        lines.as_bytes(),
        b"\xe2\x82\xac\xc2\x9b\x90\xff\xd8\x1b[31m\xef\xbcZ\x7f\xf0\x9f\x92\xa9",
        b"\x1b[;38:2::1:2:3;4:2m\x1b[?25l\x1b[1\x0b;8H\x1b[1234567;1 q\x1b[0>xZ",
        b"\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19;20;21;22;23;24;25;26;27;28;29;30;31;32;33m",
        b"\x1b(0\x1b( B\x1b(  B\x1b[  !x\x1b[1 \x08;3x\x1b[1\x1aR\x1b\x1b[4m",
        b"\x1b]2;a\x00b;;c\x1b\\\x1b]8;;url\x07X\x1b]8;;\x07\x1b]2;q\x18B\x1b]1;a\x1b[2J",
        b"\x1b]a;b;c;d;e;f;g;h;i;j;k;l;m;n;o;p;q;r\x07X\x1b]0;\xff\x1a!",
        b"\x1b]52;c;YQ==\x1b\\\x1b]7719;probe\x07\x1b]77190;public\x07",
        b"\x1b[?2026h\x1b[?2027hX\x1b[3b\x1b[?2027l\x1b[?2026l",
        b"\x1bP?1;2:3$qab\x7f\xff\x9cA\x1bPqZ\x1b\\B\x1bP1q12\x18C\x1bP5?qX\x1b\\D",
        b"\x1bP1:2:3:4:5:6:7:8:9:0:1:2:3:4:5:6:7:8:9:0:1:2:3:4:5:6:7:8:9:0:1:2:3qX\x1b\\\x1bPqY\x1b\\",
        b"\x1b_Gf=24;data\x1b\\A\x1b_skip\x1aB\x1b^discard\x1b[0mC\x1bXignore\x18D",
    ];
    for (case, &wire) in cases.iter().enumerate() {
        let name = format!("synthetic {case}");
        for i in 0..=wire.len() {
            compare(&mut reference, &name, [&wire[..i], &wire[i..]].into_iter());
        }
        compare(&mut reference, &name, wire.chunks(1));
    }

    // Follow each byte with a common recovery suffix, including from ignored
    // headers, pending UTF-8 and the ESC half of a string terminator.
    let prefixes: &[&[u8]] = &[
        b"", b"\xc3", b"\xe7\x95", b"\xf0\x9f\x9a", b"\x1b", b"\x1b(",
        b"\x1b[", b"\x1b[1", b"\x1b[ ", b"\x1b[1?",
        b"\x1bP", b"\x1bP1", b"\x1bP ", b"\x1bP1?", b"\x1bPq",
        b"\x1b]", b"\x1b_", b"\x1b_\x1b", b"\x1b^", b"\x1bX",
    ];
    for &prefix in prefixes {
        for byte in 0..=u8::MAX {
            compare(&mut reference, &format!("{prefix:?}+{byte}"), [prefix, &[byte], b"1;2m\x18Z"].into_iter());
        }
    }

    // Bytewise delivery exposes every intermediate state; larger packets exercise
    // run scanning, short CSI and re-entry after a partial control or scalar.
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/alacritty");
    let mut recordings: Vec<_> = std::fs::read_dir(root).unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_dir())
        .collect();
    recordings.sort();
    assert_eq!(recordings.len(), 45);
    for dir in recordings {
        let name = dir.file_name().unwrap().to_str().unwrap();
        let bytes = std::fs::read(dir.join("alacritty.recording")).unwrap();
        compare(&mut reference, name, bytes.chunks(1));
        compare(&mut reference, name, bytes.chunks(4093));
    }
    assert!(reference.fill_buf().unwrap().is_empty(), "unconsumed reference packets");
}

// Adapted by OxideTerm from alacritty_terminal 0.26.0; see NOTICE.
use super::*;

use std::mem;

use crate::event::VoidListener;
use crate::grid::{Grid, Scroll};
use crate::index::{Column, Point, Side};
use crate::selection::{Selection, SelectionType};
use crate::screen::cell::{Cell, Flags};
use crate::screen::test::TermSize;
use crate::ansi::{self, CharsetIndex, Handler, StandardCharset};

#[derive(Default)]
struct Replies(std::cell::RefCell<Vec<String>>);

impl EventListener for Replies {
    fn send_event(&self, event: Event) {
        if let Event::PtyWrite(reply) = event {
            self.0.borrow_mut().push(reply);
        }
    }
}

#[test]
fn vt52_split_address_rejects_each_invalid_axis_and_exits_to_ansi() {
    let mut term = Term::new(Config::default(), &TermSize::new(10, 4), Replies::default());
    let mut parser = crate::TerminalParser::new();
    // vttest menu 7 uses out-of-range addresses to erase the right edge.
    for b in b"\x1b[?2l\x1bY!#\x1bY~$\x1bY\"~X\x1bZ\x1b<\x1b[6n" {
        parser.advance(&mut term, std::slice::from_ref(b));
    }
    assert_eq!(term.grid[Line(2)].cell(Column(4)).c, 'X');
    assert_eq!(*term.event_proxy.0.borrow(), ["\x1b/Z", "\x1b[3;6R"]);
    parser.advance(&mut term, b"\x1b[H\x1b*0\x1bNqq\x1b(A#\x1b(B#");
    let text: String = (0..4)
        .map(|x| term.grid[Line(0)].cell(Column(x)).c)
        .collect();
    assert_eq!(text, "─q£#");
    let data = b"abc\x1b[31mred\x1b[0m\r\n".repeat(10);
    for step in [1, data.len()] {
        let mut term = Term::new(Config::default(), &TermSize::new(40, 3), Replies::default());
        let mut parser = crate::TerminalParser::new();
        parser.advance(&mut term, b"\x1b[3;1H\x1b[?2l");
        for chunk in data.chunks(step) {
            parser.advance(&mut term, chunk);
        }
        let line: String = (0..11)
            .map(|x| term.grid[Line(1)].cell(Column(x)).c)
            .collect();
        assert_eq!(line, "abc31mred0m");
    }
}

#[test]
fn split_c1_strings_respect_utf8_and_reply_width() {
    #[derive(Default)]
    struct Wire(std::cell::RefCell<Vec<u8>>);
    impl EventListener for Wire {
        fn send_event(&self, event: Event) {
            match event {
                Event::PtyWrite(text) => self.0.borrow_mut().extend(text.bytes()),
                Event::PtyWriteC1(data) => self.0.borrow_mut().extend(data),
                _ => (),
            }
        }
    }
    let wire=b"\x1b F\x9d2;a\xc3\x9cb\x9c\x9fdata\x9c\x9eprivate\x9c\x98other\x9c\x90$q\"q\x9c\x9b6n\x1b G\x1b[14t\x9b16t\x9b18t\x90$q\"q\x9c";
    for step in [1, 3, wire.len()] {
        let mut term = Term::new(Config::default(), &TermSize::new(40, 3), Wire::default());
        term.cell_pixels = (8, 16);
        let mut parser = crate::TerminalParser::new();
        for chunk in wire.chunks(step) {
            parser.advance(&mut term, chunk);
        }
        assert_eq!(term.title.as_deref(), Some("aÜb"));
        assert_eq!(
            term.event_proxy.0.borrow().as_slice(),
            b"\x1bP1$r0\"q\x1b\\\x1b[1;1R\x9b4;48;320t\x9b6;16;8t\x9b8;3;40t\x901$r0\"q\x9c"
        );
    }

    // A legal continuation stays inside DCS, but E0 9C and F4 9C are
    // impossible UTF-8 prefixes. Their ST must release the following log.
    let input = b"\x90A\xc3\x9chidden\x9cA\x90A\xe0\x9cB\x90A\xf4\x9cC\
        \x90A\xe2\x9cD\x90A\xe2\x9c\x93hidden\x9cE\
        \x90A\xf0\x9c\x80\x80hidden\x9cF\x1b%@\x90A\xc3\x9cG\x1b%G\
        \x90A\xc3\x9chidden\x9cH";
    for split in 0..=input.len() {
        let mut term = Term::new(Config::default(), &TermSize::new(40, 3), Wire::default());
        let mut parser = crate::TerminalParser::new();
        parser.advance(&mut term, &input[..split]);
        parser.advance(&mut term, &input[split..]);
        let text: String = (0..8).map(|x| term.grid[Line(0)].cell(Column(x)).c).collect();
        assert_eq!(text, "ABCDEFGH", "split {split}");
    }

    // The final bytes of 初 and 成 look like OSC and DCS respectively.
    // A following pipe would turn a false DCS into a private key download.
    for text in ["初OK", "成|tail"] {
        let wire = format!("\x1b%G{text}");
        let input = wire.as_bytes();
        for split in 0..=input.len() {
            for validated in [false, true] {
                let mut term = Term::new(Config::default(), &TermSize::new(40, 3), Wire::default());
                let mut parser = crate::TerminalParser::new();
                parser.advance(&mut term, b"\x1b%@");
                let mut recorded = Vec::new();
                for part in [&input[..split], &input[split..]] {
                    let valid = if validated { std::str::from_utf8(part).ok() } else { None };
                    parser.advance_shell(
                        &mut term,
                        crate::parser::ShellInput::new(part, valid, None),
                        Some(&mut recorded),
                        &mut |_, _| {},
                    );
                }
                let end = Point::new(Line(0), Column(30));
                assert_eq!(term.bounds_to_string(Point::default(), end), text, "split {split}");
                assert_eq!(recorded, input, "split {split}");
            }
        }
    }
}

#[test]
fn downloaded_keys_stay_out_of_recordings_and_soft_glyphs_are_session_local() {
    let mut term = Term::new(Config::default(), &TermSize::new(40, 4), Replies::default());
    let mut parser = crate::TerminalParser::new();
    let mut wire = Vec::new();
    for part in b"A\x1bP0;1|17/410D\x1b\\\x901;0|18/42\x9c\x1bP0;1|17/43\x1b\\\x9d7577;invalid\x9cB"
        .chunks(1)
    {
        parser.advance_shell(
            &mut term,
            crate::parser::ShellInput::new(part, None, None),
            Some(&mut wire),
            &mut |_, _| {},
        );
    }
    assert_eq!(wire, b"AB");
    assert_eq!(
        term.function_key(6, true, false).unwrap().as_slice(),
        b"A\r"
    );
    assert_eq!(term.function_key(7, true, false).unwrap().as_slice(), b"B");
    assert!(term.function_key(6, false, false).is_none());
    assert!(term.event_proxy.0.borrow().is_empty());
    parser.advance(
        &mut term,
        b"\x1bP1;1;0;5;0;2;10;0{ @~???~/@???@\x1b\\\x1b( @!\x1b(B",
    );
    let glyph = term.grid[Line(0)].cell(Column(2)).raster().unwrap().clone();
    assert_eq!(
        glyph.rows,
        [17, 17, 17, 17, 17, 17, 17, 0, 0, 0, 0, 0, 0, 0, 0, 0]
    );
    parser.advance(&mut term, b"\x1bc\x1b( @!");
    assert!(term.grid[Line(0)].cell(Column(0)).raster().is_none());
    assert!(term.function_key(6, true, false).is_none());
    for byte in b"\x1bP0;1|private\xe2\x9c\x93still-private\xe2\x9cOK" {
        parser.advance_shell(
            &mut term,
            crate::parser::ShellInput::new(std::slice::from_ref(byte), None, None),
            Some(&mut wire),
            &mut |_, _| {},
        );
    }
    assert_eq!(wire, b"ABOK");
    // In the reverse direction, even a valid UTF-8 slice can contain a
    // real C1 key download once the peer has selected legacy encoding.
    let data = "\x1b%@Ð1;1|17/4142\x1b\\Z";
    parser.advance_shell(
        &mut term,
        crate::parser::ShellInput::new(data.as_bytes(), Some(data), None),
        Some(&mut wire),
        &mut |_, _| {},
    );
    assert_eq!(wire, b"ABOK\x1b%@\xc3Z");
}

#[test]
fn page_copy_status_line_and_right_hand_sets_survive_split_controls() {
    let mut term = Term::new(Config::default(), &TermSize::new(12, 4), Replies::default());
    let mut parser = crate::TerminalParser::new();
    for b in b"\x1b[?42h\x1b(K[\\]\x1b(B\x1b%@\x1b[?42l\x1b*Z\x1b}\xdc\x1b%G\xc3\x9c\x1b[2$~\x1b[1$}status\x1b[0$}\x1b[1;1;1;5;1;2;2;2$v\x1b[1 Q" {
        parser.advance(&mut term,std::slice::from_ref(b));
    }
    let row = |t: &Term<Replies>, y| {
        (0..12)
            .map(|x| t.grid()[Line(y)].cell(Column(x)).c)
            .collect::<String>()
    };
    assert_eq!(row(&term, 1).trim_end(), " ÄÖÜÑÜ");
    assert_eq!(row(&term, 3).trim_end(), "status");
    parser.advance(&mut term, b"\x1b[?64l\x1b[1 R\x1b[2J");
    assert_eq!(row(&term, 1).trim_end(), " ÄÖÜÑÜ");
    parser.advance(&mut term, b"\x1b[?64h\x1b[4;1HX");
    assert_eq!(row(&term, 2).trim_end(), "X");
    assert_eq!(row(&term, 3).trim_end(), "status");
    term.resize(TermSize::new(12, 5));
    assert_eq!(row(&term, 4).trim_end(), "status");
    term.resize(TermSize::new(12, 4));
    parser.advance(&mut term, b"\x1b[2 P\x1b[2J\x1b[0$~");
    assert_eq!(row(&term, 3).trim_end(), "");
    parser.advance(&mut term, b"\x1b[1V\x1b[?42h\x1b%@\x1b(K\xdb\x1b[U \x1b[V");
    assert_eq!(term.grid.cursor.point, Point::default());
    assert_eq!(row(&term, 0).trim_end(), "Ä");
}

#[test]
fn selective_erase_and_overlapping_rectangles_preserve_wide_pairs_and_protection() {
    let mut term = Term::new(Config::default(), &TermSize::new(10, 4), Replies::default());
    let mut parser = crate::TerminalParser::new();
    let row = |t: &Term<Replies>, y| {
        (0..10)
            .map(|x| t.grid[Line(y)].cell(Column(x)).c)
            .collect::<String>()
    };
    parser.advance(
        &mut term,
        "A\x1b[1\"q界B\x1b[0mC\x1b[0\"qD\x1b[?2K".as_bytes(),
    );
    assert_eq!(row(&term, 0), " 界 BC     ");
    parser.advance(&mut term, b"\x1b[1;2;1;5;1;1;4;1$v\x1b[1;1;1;7$\x7b");
    assert_eq!(row(&term, 0), " 界 界 BC   ");
    parser.advance(
        &mut term,
        b"\x1b[1;5;1;5$z\x1b[97;2;1;3;4$x\x1b[2*x\x1b[2;2;3;3;1$r\x1b[2;3;3;4;1$t",
    );
    assert_eq!(row(&term, 0), " 界   BC   ");
    assert_eq!(row(&term, 2), "aaaa      ");
    for i in 0..4 {
        assert_eq!(
            term.grid[Line(1)]
                .cell(Column(i))
                .flags
                .contains(Flags::BOLD),
            i == 1 || i == 3
        );
    }
    parser.advance(&mut term, b"\x1b[2K");
    assert_eq!(row(&term, 0), "          ");
}

#[test]
fn double_line_width_tracks_scrolling_history_and_single_width_reset() {
    let mut term = Term::new(Config::default(), &TermSize::new(10, 3), Replies::default());
    let mut parser = crate::TerminalParser::new();
    parser.advance(
        &mut term,
        b"abcdeXXXXX\r\x1b#6\x1b[9G\x1b[6n\r\n\x1b#3XYZ\r\n\x1b#4XYZ\n",
    );
    assert_eq!(*term.event_proxy.0.borrow(), ["\x1b[1;5R"]);
    assert_eq!(term.grid[Line(-1)].rendition(), 1);
    assert_eq!(term.grid[Line(-1)].cell(Column(5)).c, ' ');
    assert_eq!(term.grid[Line(0)].rendition(), 2);
    assert_eq!(term.grid[Line(1)].rendition(), 3);
    assert_eq!(term.grid[Line(2)].rendition(), 0);
    parser.advance(&mut term, b"\x1b[H\x1b#5\x1b[9G!");
    assert_eq!(term.grid[Line(0)].cell(Column(8)).c, '!');
}

#[test]
fn origin_relative_motion_and_reports_use_the_same_margins() {
    let mut term = Term::new(Config::default(), &TermSize::new(80, 24), Replies::default());
    let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
    parser.advance(&mut term, b"\x1b[5;20r\x1b[?6h\x1b[3;2H\x1b[B\x1b[7G\x1b[6n\x1b[?6n");
    assert_eq!(term.grid.cursor.point, Point::new(Line(7), Column(6)));
    parser.advance(&mut term, b"\x1b[300A\x1b[6n\x1b[300B\x1b[6n\x1b[3F\x1b[E\x1b[6n");
    parser.advance(&mut term, b"\x1b[2d\x1b[?6$p\x1b[6n\x1b[?6l\x1b[6n\x1b[5n");
    assert_eq!(*term.event_proxy.0.borrow(), [
        "\x1b[4;7R", "\x1b[?4;7R", "\x1b[1;7R", "\x1b[16;7R", "\x1b[14;1R",
        "\x1b[?6;1$y", "\x1b[2;1R", "\x1b[1;1R", "\x1b[0n",
    ]);
    parser.advance(&mut term, b"\x1b[2;3H\x1b[9A\x1b[99;100r\x1b[?6h");
    assert_eq!(term.grid.cursor.point, Point::new(Line(4), Column(0)));
}

#[test]
fn line_endings_substitution_and_tab_reset_obey_wire_controls() {
    let mut term = Term::new(Config::default(), &TermSize::new(32, 10), Replies::default());
    let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
    parser.advance(&mut term, b"abc\x1b[20h\nA\x0bB\x0cC\x1b[20$p\x1b[20l\n");
    parser.advance(&mut term, b"\x1bP$qm\x1a\x1bP\xff\x1a\x1b_app\x1aD\x1a");
    for (row, col, ch) in [(1, 0, 'A'), (2, 0, 'B'), (3, 0, 'C'), (4, 1, 'D'), (4, 2, '\u{fffd}')] {
        assert_eq!(term.grid[Line(row)].cell(Column(col)).c, ch);
    }
    parser.advance(&mut term, b"\x1b[3g\x1b[4G\x1bH\r\t\x1b[6n\x1b[?5W\r\x1b[2I\x1b[6n\x1b[Z\x1b[6n");
    assert_eq!(*term.event_proxy.0.borrow(), ["\x1b[20;1$y", "\x1b[5;4R", "\x1b[5;17R", "\x1b[5;9R"]);
}

#[test]
fn alternate_modes_separate_cursor_saves_from_buffer_clears() {
    let mut term = Term::new(Config::default(), &TermSize::new(40, 12), Replies::default());
    let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
    parser.advance(&mut term, b"P\x1b[3;6H\x1b[?1048h\x1b[?47h\x1b[HA\x1b[?47l\x1b[6n");
    assert_eq!(term.grid[Line(0)].cell(Column(0)).c, 'P');
    parser.advance(&mut term, b"\x1b[?1048l\x1b[6n\x1b[?1047h\x1b[?47$p\x1b[?1047$p");
    assert_eq!(term.grid[Line(0)].cell(Column(0)).c, 'A');
    parser.advance(&mut term, b"\x1b[?1047l\x1b[?47h");
    assert_eq!(term.grid[Line(0)].cell(Column(0)).c, ' ');
    parser.advance(&mut term, b"\x1b[HOLD\x1b[?47l\x1b[4;8H\x1b[?1049h");
    assert_eq!(term.grid[Line(0)].cell(Column(0)).c, ' ');
    parser.advance(&mut term, b"\x1b[HNEW\x1b[?1049h\x1b[?1049$p");
    assert_eq!(term.grid[Line(0)].cell(Column(0)).c, 'N');
    parser.advance(&mut term, b"\x1b[?1049l\x1b[6n\x1b[?1049$p\x1b[?9999$p");
    assert_eq!(*term.event_proxy.0.borrow(), [
        "\x1b[1;2R", "\x1b[3;6R", "\x1b[?47;1$y", "\x1b[?1047;1$y",
        "\x1b[?1049;1$y", "\x1b[4;8R", "\x1b[?1049;2$y", "\x1b[?9999;0$y",
    ]);
    for mode in [47, 1047, 1049] {
        parser.advance(&mut term, format!("\x1b[?{mode}h").as_bytes());
        assert!(term.mode.contains(TermMode::ALT_SCREEN));
        for byte in format!("\x1b[?{mode}\x7fl").bytes() {
            parser.advance(&mut term, &[byte]);
        }
        assert!(!term.mode.contains(TermMode::ALT_SCREEN));
        assert_eq!(term.grid[Line(0)].cell(Column(0)).c, 'P');
    }
    parser.advance(&mut term, b"\x1b[3;10r\x1b[?6h\x1b[?1049h\x1b[?6l\x1b[5;9r\x1b[?1049l");
    assert!(term.mode.contains(TermMode::ORIGIN));
    assert_eq!(term.grid.cursor.point, Point::new(Line(4), Column(0)));
}

#[test]
fn terminal_queries_commit_only_at_st_and_report_current_state() {
    for program_version in [None, Some(""), Some("bad\x1b\\version")] {
        let config = Config { program_version, ..Config::default() };
        let mut term = Term::new(config, &TermSize::new(80, 24), Replies::default());
        crate::TerminalParser::new().advance(&mut term, b"\x1b[>q");
        assert_eq!(*term.event_proxy.0.borrow(), ["\x1bP>|OxideTerm Engine\x1b\\"]);
    }
    let config = Config { program_version: Some("2.3.4"), ..Config::default() };
    let mut term = Term::new(config, &TermSize::new(80, 24), Replies::default());
    let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
    parser.advance(&mut term, b"\x1b[c\x1b[>0c\x1b[=c\x1b[>q\x1b[3;17r\x1b[5 q\x1b[1;4:3;91;48;5;7;58;2;3;4;5m");
    assert_eq!(*term.event_proxy.0.borrow(), [
        "\x1b[?6c", "\x1b[>0;2600;1c", "\x1bP!|00000000\x1b\\", "\x1bP>|OxideTerm(2.3.4)\x1b\\",
    ]);
    term.event_proxy.0.borrow_mut().clear();
    parser.advance(&mut term, b"\x1bP$qm\x18\x1bP+q436f\x1b[1m\x1bP$qm\x1b");
    assert!(term.event_proxy.0.borrow().is_empty());
    for byte in b"\\\x1bP$qr\x9c\x1bP$q q\x1b\\\x1bP$qbad\x1b\\\x1bP+q436f;6b75\x1b\\\x1b[?1h\x1bP+q6B75\x1b\\\x1bP+qxyz\x1b\\" {
        parser.advance(&mut term, std::slice::from_ref(byte));
    }
    assert_eq!(*term.event_proxy.0.borrow(), [
        "\x1bP1$r0;1;4:3;91;48;5;7;58;2;3;4;5m\x1b\\",
        "\x1bP1$r3;17r\x1b\\", "\x1bP1$r5 q\x1b\\", "\x1bP0$r\x1b\\",
        "\x1bP1+r436f=323536;6b75=1B5B41\x1b\\", "\x1bP1+r6B75=1B4F41\x1b\\", "\x1bP0+r\x1b\\",
    ]);
    term.event_proxy.0.borrow_mut().clear();
    parser.advance(&mut term, b"\x1bP+q");
    parser.advance(&mut term, &[b'4'; 1025]);
    parser.advance(&mut term, b"\x1b\\\x1b[6n\x1b[?62n\x1b[?63;17n\x1b[?63;1;2n");
    assert_eq!(*term.event_proxy.0.borrow(), ["\x1b[1;1R", "\x1b[0*{", "\x1bP17!~0000\x1b\\"]);
    term.event_proxy.0.borrow_mut().clear();
    term.set_terminal_name(Some("vt220"));
    term.set_legacy_keys(crate::attributes::LegacyKeys{backspace:"\x7f",delete:"\x08"});
    parser.advance(&mut term,b"\x1b[?67h\x1b=\x1bP+q544E;6B6273;6B64636831;6B656E74\x1b\\");
    assert_eq!(*term.event_proxy.0.borrow(),["\x1bP1+r544E=7674323230;6B6273=08;6B64636831=08;6B656E74=1B4F4D\x1b\\"]);
    term.event_proxy.0.borrow_mut().clear();
    // A corrupted header or payload must not synthesize a reply. A clean
    // presentation-state query immediately afterwards must still work.
    for byte in b"\x1bP$q\x7fm\x1b\\\x1bP+\x7fQ544e\x1b\\\x1b[1\xff$w\x1b[2$\x7fw\x1b[3g\x1b[2$w" {
        parser.advance(&mut term, std::slice::from_ref(byte));
    }
    assert_eq!(*term.event_proxy.0.borrow(), ["\x1bP2$u\x1b\\"]);
    term.event_proxy.0.borrow_mut().clear();
    for byte in b"\x1b[0m\x1b[Hstale\r\x1b[2\x7fK\x1b[1\x7fmOK\x1b[?25\x7fl\x1b[6\x7fn" {
        parser.advance(&mut term, std::slice::from_ref(byte));
    }
    let text: String = (0..5).map(|x| term.grid[Line(0)].cell(Column(x)).c).collect();
    assert_eq!(text, "OK   ");
    assert!(term.grid[Line(0)].cell(Column(0)).flags.contains(Flags::BOLD));
    assert!(!term.mode.contains(TermMode::SHOW_CURSOR));
    assert!(term.event_proxy.0.borrow().is_empty());
    for byte in b"\x1b[H\x1b(0q\x1b(\x7fBq\x1b\x7fZ\x1b\x7fP$qm\x1b\\" {
        parser.advance(&mut term, std::slice::from_ref(byte));
    }
    assert_eq!(term.grid[Line(0)].cell(Column(0)).c, '─');
    assert_eq!(term.grid[Line(0)].cell(Column(1)).c, 'q');
    assert!(term.event_proxy.0.borrow().is_empty());
}

#[test]
fn horizontal_margins_scroll_only_the_rectangle_and_decstr_preserves_cells() {
    let mut term = Term::new(Config::default(), &TermSize::new(8, 3), Replies::default());
    let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
    parser.advance(&mut term, b"A111111a\r\nB222222b\r\nC333333c");
    parser.advance(&mut term, b"\x1b[?69h\x1b[2;7s\x1b[?6h\x1b[3;1H\n\x1b[6n\x1bP$qs\x1b\\");
    let row = |t: &Term<Replies>, y| (0..8).map(|x| t.grid[Line(y)].cell(Column(x)).c).collect::<String>();
    assert_eq!(row(&term, 0), "A222222a");
    assert_eq!(row(&term, 1), "B333333b");
    assert_eq!(row(&term, 2), "C      c");
    assert_eq!(term.grid.history_size(), 0);
    parser.advance(&mut term, "\x1b[H界1234X\x1b[1G\x1b[2@\x1b[?66h\x1b[?66$p\x1b[5;53m\x1b[!p\x1b[6n\x1b[?69$p\x1b[?66$p".as_bytes());
    assert_eq!(row(&term, 0), "A界 1234a");
    assert_eq!(row(&term, 1), "B  X333b");
    assert_eq!(*term.event_proxy.0.borrow(), ["\x1b[3;1R", "\x1bP1$r2;7s\x1b\\", "\x1b[?66;1$y", "\x1b[2;2R", "\x1b[?69;2$y", "\x1b[?66;2$y"]);
    parser.advance(&mut term, b"\rQ\x1b[8GZ");
    assert_eq!(row(&term, 1), "Q  X333Z");
    assert_eq!(term.grid[Line(1)].cell(Column(0)).effects(), 0);
}

#[test]
fn osc_notifications_filter_controls_and_keep_chunk_visibility_until_completion() {
    use crate::event::NotificationWhen;
    #[derive(Default)]
    struct Requests(std::cell::RefCell<Vec<NotificationWhen>>);
    impl EventListener for Requests {
        fn send_event(&self, event: Event) {
            if let Event::Notification(when) = event { self.0.borrow_mut().push(when); }
        }
    }
    for (bytes, expected) in [
        (b"\x1b]9;ready\x07".as_slice(), NotificationWhen::Always),
        (b"\x1b]777;notify;title;body\x1b\\", NotificationWhen::Always),
        (b"\x1b]99;i=a:o=invisible:d=0;title\x07\x1b]99;i=a:p=body;done\x07", NotificationWhen::Invisible),
        (b"\x1b]99;o=unfocused;title\x07", NotificationWhen::Unfocused),
    ] {
        let mut term = Term::new(Config::default(), &TermSize::new(8, 3), Requests::default());
        let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
        parser.advance(&mut term, b"\x1b]9;4;1;80\x07\x1b]99;p=icon;abc\x07\x1b]777;other;abc\x07");
        assert!(term.event_proxy.0.borrow().is_empty());
        for part in bytes.chunks(2) { parser.advance(&mut term, part); }
        parser.advance(&mut term, b"\x1bc\x1b]9;duplicate\x07");
        assert_eq!(*term.event_proxy.0.borrow(), [expected]);
    }
}

#[test]
fn activity_packets_coalesce_without_losing_prompt_and_context_boundaries() {
    #[derive(Default)]
    struct Port(std::cell::RefCell<Vec<Event>>);
    impl EventListener for Port {
        fn send_event(&self, event: Event) {
            self.0.borrow_mut().push(event);
        }
    }
    let mut term = Term::new(Config::default(), &TermSize::new(40, 8), Port::default());
    let mut parser = crate::TerminalParser::new();
    let mut recorded = Vec::new();
    for b in b"X\x1b]7501;?\x07\x1b]9;4;1;65\x07\x1b]7501;state=done:app=build\x07\x1b]7501;id=test:state=blocked:kind=auth:msg=SGk=\x07\x1b]7501;state=error:msg=Cg==\x07\x1b]9;4;0;0\x07\x1b]3008;start=a;type=remote;targethost=host\x07\x1b]3008;start=b;type=container;container=app\x07Y" {
        parser.advance_shell(&mut term,crate::parser::ShellInput::new(std::slice::from_ref(b),None,None),Some(&mut recorded),&mut |_,_|{});
    }
    assert_eq!(recorded, b"X\x1b]9;4;1;65\x07\x1b]9;4;0;0\x07Y");
    let mut events = term.event_proxy.0.borrow_mut();
    let [Event::PtyWrite(answer), Event::Activity(handle)] = events.as_slice() else {
        panic!("expected one reply and one coalesced delivery")
    };
    assert_eq!(answer, "\x1b]7501;?\x1b\\");
    let handle = handle.clone();
    events.clear();
    drop(events);
    let activity = handle.take_snapshot();
    let task = activity.primary().unwrap();
    assert!(task.need == Some(crate::signals::Need::Authentication));
    assert_eq!(activity.application(task), Some("build"));
    assert_eq!(task.message.as_ref().unwrap().as_str(), "Hi");
    assert_eq!(
        activity.contexts[1].container.as_ref().unwrap().as_str(),
        "app"
    );
    parser.advance(
        &mut term,
        b"\x1b]133;A\x07\x1b]3008;start=a;targethost=next\x07",
    );
    let activity = handle.take_snapshot();
    assert!(activity.primary().unwrap().state == crate::signals::State::Done);
    assert_eq!(activity.contexts.len(), 1);
    assert_eq!(
        activity.contexts[0].target_host.as_ref().unwrap().as_str(),
        "next"
    );
    parser.advance(&mut term, b"\x1bc");
    let activity = handle.take_snapshot();
    assert!(activity.records.is_empty());
    assert_eq!(
        activity.contexts[0].target_host.as_ref().unwrap().as_str(),
        "next"
    );
    parser.advance(&mut term,b"\x1b]7501;id=old:state=error\x07\x1b]7501;id=next:state=working:progress=23\x07");
    assert_eq!(handle.take_snapshot().primary().unwrap().progress,Some(23));

    use crate::signals::State;
    // Ordinary OSC 133/633 command boundaries must not synthesize activity badges.
    parser.advance(&mut term, b"\x1bc\x1b]133;C\x07\x1b]133;D;0\x07\x1b]133;A\x07");
    assert!(handle.take_snapshot().primary().is_none());
    parser.advance(&mut term, b"\x1b]633;C\x07\x1b]633;D;1\x07\x1b]633;A\x07");
    assert!(handle.take_snapshot().primary().is_none());
    // Explicit OSC 9;4 and OSC 7501 signals still drive activity, and prompt clears in-flight states.
    parser.advance(&mut term, b"\x1b]9;4;1;49\x07");
    assert_eq!(handle.take_snapshot().primary().unwrap().progress, Some(49));
    parser.advance(&mut term, b"\x1b]9;4;0\x07");
    assert!(handle.take_snapshot().primary().is_none());
    parser.advance(&mut term, b"\x1b]7501;app=pi:state=blocked:kind=permission\x07");
    assert!(handle.take_snapshot().primary().unwrap().need == Some(crate::signals::Need::Permission));
    parser.advance(&mut term, b"\x1b]7501;app=pi:state=error\x07\x1b]633;D;0\x07\x1b]633;A\x07");
    let activity = handle.take_snapshot();
    assert!(activity.primary().unwrap().state == State::Error);
    assert_eq!(activity.application(activity.primary().unwrap()), Some("pi"));
    parser.advance(&mut term, b"\x1b]7501;state=clear\x07\x1b]133;C\x07\x1b]133;A\x07");
    assert!(handle.take_snapshot().primary().is_none());
}

#[test]
fn rejected_sizing_cannot_trigger_observers_or_replace_rep() {
    #[derive(Default)]
    struct Output(String);
    impl crate::stream::TextObserver for Output {
        fn text(&mut self,text:&str,_:bool){ self.0.push_str(text); }
        fn control(&mut self,_:u8){}
    }
    let mut term = Term::new(Config::default(),&TermSize::new(8,3),Replies::default());
    let mut parser=crate::TerminalParser::new();
    let mut observer=Output::default();
    let input=b"Q\x1b]66;s=0;Password:\x07\x1b]66;s=4;PIN:\x07\x1b[2b";
    parser.advance_shell_observed(&mut term,crate::parser::ShellInput::new(input,None,None),None,&mut observer,&mut |_,_|{});
    assert_eq!(observer.0,"Q");
    assert_eq!((0..3).map(|i|term.grid[Line(0)].cell(Column(i)).c).collect::<String>(),"QQQ");
}

#[test]
fn clipboard_fragments_require_a_complete_transaction_and_never_enter_recording() {
    #[derive(Default)]
    struct Port(std::cell::RefCell<Vec<Event>>);
    impl EventListener for Port {
        fn send_event(&self, event: Event) {
            self.0.borrow_mut().push(event);
        }
    }
    let mut term = Term::new(
        Config {
            osc52: Osc52::CopyPaste,
            ..Config::default()
        },
        &TermSize::new(40, 8),
        Port::default(),
    );
    let mut parser = crate::TerminalParser::new();
    let mut wire = Vec::new();
    for part in b"A\x1b]5522;type=write:id=ab\x1b\\\x1b]5522;type=wdata:mime=dGV4dC9wbGFpbg==;SGVsb\x07\x1b]5522;type=wdata:mime=dGV4dC9wbGFpbg==;G8=\x07\x1b]5522;type=wdata\x1b\\\x1b]7577;invalid\x07B".chunks(3){
        parser.advance_shell(&mut term,crate::parser::ShellInput::new(part,None,None),Some(&mut wire),&mut |_,_|{});
    }
    assert_eq!(wire, b"AB");
    let events = term.event_proxy.0.borrow();
    let [Event::MimeClipboard(request)] = events.as_slice() else {
        panic!("incomplete clipboard transaction")
    };
    assert_eq!(request.id, ":id=ab");
    let crate::clipboard::Action::Write(entries) = &request.action else {
        panic!("not a write")
    };
    assert_eq!(entries[0].0, "text/plain");
    assert_eq!(entries[0].1.as_slice(), b"Hello");
    drop(events);
    term.event_proxy.0.borrow_mut().clear();
    parser.advance(&mut term,b"\x1b]5522;type=write\x07\x1b]5522;type=wdata:mime=dGV4dC9wbGFpbg==;!\x07\x1b]5522;type=wdata\x07");
    assert!(
        matches!(term.event_proxy.0.borrow().as_slice(),[Event::PtyWrite(reply)] if reply=="\x1b]5522;type=write:status=EINVAL\x1b\\")
    );
    for (name, expected) in [
        ("", None),
        (":name=UGFzdGUgZXZlbnQ=", Some(b"test".as_slice())),
    ] {
        term.event_proxy.0.borrow_mut().clear();
        parser.advance(
            &mut term,
            format!("\x1b]5522;type=read:pw=dGVzdA=={name};Lg==\x07").as_bytes(),
        );
        let events = term.event_proxy.0.borrow();
        let [Event::MimeClipboard(request)] = events.as_slice() else {
            panic!("expected a clipboard request")
        };
        let crate::clipboard::Action::Read { password, .. } = &request.action else {
            panic!("not a read")
        };
        assert_eq!(password.as_ref().map(|p| p.as_slice()), expected);
    }
}

#[test]
fn keyboard_input_modes_negotiate_report_and_reset() {
    let mut term = Term::new(Config::default(), &TermSize::new(80, 24), Replies(Default::default()));
    let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
    parser.advance(&mut term, b"\x1b[?9001$p\x1b[?9001h\x1b[?9001$p");
    assert!(term.mode().contains(TermMode::WIN32_INPUT));
    parser.advance(&mut term, b"\x1b[?9001l\x1b[?9001$p");
    assert!(!term.mode().contains(TermMode::WIN32_INPUT));
    parser.advance(&mut term, b"\x1b[?9001h\x1bc\x1b[?9001$p");
    assert!(!term.mode().contains(TermMode::WIN32_INPUT));
    assert_eq!(*term.event_proxy.0.borrow(), ["\x1b[?9001;2$y", "\x1b[?9001;1$y", "\x1b[?9001;2$y", "\x1b[?9001;2$y"]);
    term.event_proxy.0.borrow_mut().clear();
    parser.advance(&mut term, b"\x1b[?4m\x1b[>4;1m\x1b[?4m\x1b[>4;");
    assert!(term.mode().contains(TermMode::MODIFY_OTHER_KEYS));
    parser.advance(&mut term, b"2m\x1b[?4m");
    assert!(term.mode().contains(TermMode::MODIFY_OTHER_KEYS_ALL));
    parser.advance(&mut term, b"\x1b[>4n\x1b[?4m\x1b[>4;2m\x1b[>4m\x1b[?4m\x1b[>4;1m\x1bc\x1b[?4m");
    assert!(!term.mode().intersects(TermMode::MODIFY_OTHER_KEYS | TermMode::MODIFY_OTHER_KEYS_ALL));
    assert_eq!(*term.event_proxy.0.borrow(), [
        "\x1b[>4;0m", "\x1b[>4;1m", "\x1b[>4;2m", "\x1b[>4;0m", "\x1b[>4;0m", "\x1b[>4;0m",
    ]);

    term.config.kitty_keyboard = true;
    term.set_title(Some("saved".into()));
    term.push_title();
    term.set_title(Some("current".into()));
    term.event_proxy.0.borrow_mut().clear();
    parser.advance(&mut term, b"\x1b[>1u\x1b[>2u");
    for _ in 2..=KEYBOARD_MODE_STACK_MAX_DEPTH {
        parser.advance(&mut term, b"\x1b[>4u");
    }
    term.pop_title();
    assert_eq!(term.title.as_deref(), Some("saved"));
    term.pop_keyboard_modes((KEYBOARD_MODE_STACK_MAX_DEPTH - 1) as u16);
    parser.advance(&mut term, b"\x1b[?u\x1b[<u\x1b[?u");
    assert_eq!(*term.event_proxy.0.borrow(), ["\x1b[?2u", "\x1b[?0u"]);
}

fn assert_batch_input_matches_scalar(
    size: &TermSize,
    text: &str,
    setup: impl Fn(&mut Term<VoidListener>),
) {
    let mut scalar = Term::new(Config::default(), size, VoidListener);
    let mut batch = Term::new(Config::default(), size, VoidListener);
    setup(&mut scalar);
    setup(&mut batch);
    scalar.reset_damage();
    batch.reset_damage();

    for character in text.chars() {
        scalar.input(character);
    }
    batch.input_text(text);

    assert_eq!(batch.grid.cursor, scalar.grid.cursor);
    assert_eq!(batch.history_size(), scalar.history_size());
    assert_eq!(batch.grid.display_offset(), scalar.grid.display_offset());
    let top_line = -(scalar.history_size() as i32);
    for line in top_line..scalar.screen_lines() as i32 {
        assert_eq!(batch.grid[Line(line)], scalar.grid[Line(line)]);
        assert_eq!(batch.grid[Line(line)].occupied_len(), scalar.grid[Line(line)].occupied_len());
    }
    assert_eq!(batch.damage.full, scalar.damage.full);
    assert_eq!(batch.damage.lines, scalar.damage.lines);
}

fn assert_batch_line_input_matches_scalar(
    mut config: Config,
    size: &TermSize,
    text: &str,
    setup: impl Fn(&mut Term<VoidListener>),
) {
    let mut scalar = Term::new(config.clone(), size, VoidListener);
    let mut batch = Term::new(mem::take(&mut config), size, VoidListener);
    setup(&mut scalar);
    setup(&mut batch);
    scalar.reset_damage();
    batch.reset_damage();

    for character in text.chars() {
        match character {
            '\r' => scalar.carriage_return(),
            '\n' => scalar.linefeed(),
            _ => scalar.input(character),
        }
    }
    let lines = text.split_terminator("\r\n");
    let line_count = lines.clone().count();
    let max_line_length = lines.map(str::len).max().unwrap_or(0);
    batch.input_text_lines(text, line_count, max_line_length);

    assert_eq!(batch.grid.cursor, scalar.grid.cursor);
    assert!(batch.vi_mode_cursor == scalar.vi_mode_cursor);
    assert_eq!(batch.history_size(), scalar.history_size());
    assert_eq!(batch.grid.scrolled_out_lines(), scalar.grid.scrolled_out_lines());
    assert_eq!(batch.grid.display_offset(), scalar.grid.display_offset());
    let top_line = -(scalar.history_size() as i32);
    for line in top_line..scalar.screen_lines() as i32 {
        assert_eq!(batch.grid[Line(line)], scalar.grid[Line(line)]);
        assert_eq!(batch.grid[Line(line)].occupied_len(), scalar.grid[Line(line)].occupied_len());
    }
    assert_eq!(batch.damage.full, scalar.damage.full);
    assert_eq!(batch.damage.scroll_up, scalar.damage.scroll_up);
    if !batch.damage.full && batch.damage.scroll_up == 0 {
        // Scroll damage implicitly replaces every newly exposed row. The scalar path also
        // records cell bounds for those rows, while the batched path relies on that stronger
        // scroll contract, so raw line bounds need only match when no scroll occurred.
        assert_eq!(batch.damage.lines, scalar.damage.lines);
    }
}

#[test]
fn batch_ascii_input_matches_scalar_wrapping_scrolling_and_style() {
    let size = TermSize::new(8, 3);
    assert_batch_input_matches_scalar(&size, "abcdef", |_| {});
    // Cover both cut pairs, full interior pairs and the previous row's
    // leading spacer, on compact as well as combining-mark rows.
    for (start, text) in [(0, "abcdef"), (1, "abcdef"), (1, "a界b文"), (0, "界abc")] {
        for combining in [false, true] {
            assert_batch_input_matches_scalar(&size, text, |term| {
                term.goto(0, 7);
                for c in "甲乙丙丁".chars() {
                    term.input(c);
                    if combining { term.input('\u{301}'); }
                }
                term.goto(1, start);
            });
        }
    }
    assert_batch_input_matches_scalar(&size, "0123456789abcdefghijklmnopqrstuvwxyz", |term| {
        term.grid.cursor.template.fg = Color::Indexed(42);
        term.grid.cursor.template.bg = Color::Indexed(17);
        term.grid.cursor.template.flags.insert(Flags::BOLD | Flags::UNDERLINE);
        term.grid.cursor.template.set_hyperlink(Some(crate::screen::cell::Hyperlink::new(
            Some("batch-test"),
            "https://example.com".to_owned(),
        )));
    });
}

#[test]
fn insert_and_delete_move_overlapping_spans_and_clear_with_current_background() {
    let mut term = Term::new(Config::default(), &TermSize::new(10, 2), VoidListener);
    term.input_text("abcdefghij");
    term.goto(0, 2);
    term.grid.cursor.template.bg = Color::Indexed(37);
    term.insert_blank(3);
    let text = |row: &crate::grid::Row<Cell>| row.iter().map(|cell| cell.c).collect::<String>();
    assert_eq!(text(&term.grid[Line(0)]), "ab   cdefg");
    assert_eq!(term.grid[Line(0)].cell(Column(4)).bg, Color::Indexed(37));
    term.delete_chars(4);
    let row = &term.grid[Line(0)];
    assert_eq!(text(row), "abdefg    ");
    assert!(row.iter().skip(6).all(|cell| cell == Cell::from(Color::Indexed(37))));
    term.erase_chars(2);
    assert_eq!(text(&term.grid[Line(0)]), "ab  fg    ");

    term.clear_line(ansi::LineClearMode::All);
    let stamp = term.grid.history_revision();
    term.erase_chars(3);
    term.clear_line(ansi::LineClearMode::Right);
    assert_eq!(term.grid.history_revision(), stamp);
    assert!(term.grid[Line(0)].iter().all(|cell| cell == Cell::from(Color::Indexed(37))));
    term.grid.cursor.template.bg = Cell::default().bg;
    term.clear_line(ansi::LineClearMode::Right);
    let row = &term.grid[Line(0)];
    assert!(row.iter().take(2).all(|cell| cell == Cell::from(Color::Indexed(37))));
    assert!(row.iter().skip(2).all(|cell| cell == Cell::default()));
}

#[test]
fn wide_pair_overwrite_repairs_both_neighbors_and_wraps_combining_text() {
    let mut term = Term::new(Config::default(), &TermSize::new(4, 2), VoidListener);
    term.grid.cursor.template.bg = Color::Indexed(42);
    term.input('中');
    term.input('文');
    term.goto(0, 1);
    term.input('界');

    // The new glyph covers the spacer of 中 and the head of 文.
    let row = &term.grid[Line(0)];
    for (col, (c, flags)) in [
        (' ', Flags::empty()),
        ('界', Flags::WIDE_CHAR),
        (' ', Flags::WIDE_CHAR_SPACER),
        (' ', Flags::empty()),
    ].into_iter().enumerate() {
        let cell = row.cell(Column(col));
        assert_eq!((cell.c, cell.flags, cell.bg), (c, flags, Color::Indexed(42)));
    }

    // One free column is not enough: leave a wrap marker, and attach the
    // combining mark to the glyph on the next line, not to its spacer.
    term.input('語');
    term.input('\u{301}');
    assert_eq!(term.grid[Line(0)].cell(Column(3)).flags,
        Flags::LEADING_WIDE_CHAR_SPACER | Flags::WRAPLINE);
    let row = &term.grid[Line(1)];
    let glyph = row.cell(Column(0));
    assert_eq!((glyph.c, glyph.flags, glyph.zerowidth()), ('語', Flags::WIDE_CHAR, Some(&['\u{301}'][..])));
    assert_eq!(row.cell(Column(1)).flags, Flags::WIDE_CHAR_SPACER);
    assert_eq!(term.grid.cursor.point, Point::new(Line(1), Column(2)));

    // Erasing the head alone used to leave a spacer which erased the next
    // packet's freshly written 'A'. Check the wire result, not just parity.
    for edit in ["\x1b[1K", "\x1b[1J", "\x1b[X", "\x1b[P", "\x1b[C\x1b[@\r"] {
        let input = format!("界\r{edit}ABCD");
        for cut in 0..=input.len() {
            let mut term = Term::new(Config::default(), &TermSize::new(8, 2), VoidListener);
            let mut parser: ansi::Processor = ansi::Processor::new();
            parser.advance(&mut term, &input.as_bytes()[..cut]);
            parser.advance(&mut term, &input.as_bytes()[cut..]);
            let row = &term.grid[Line(0)];
            assert_eq!(row.iter().map(|cell| cell.c).collect::<String>(), "ABCD    ", "{edit:?} at {cut}");
            assert!(row.iter().all(|c| !c.flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER)));
        }
    }
    for edit in ["\x1b[K", "\x1b[J", "\x1b[X", "\x1b[P", "\x1b[@"] {
        let mut term = Term::new(Config::default(), &TermSize::new(8, 2), VoidListener);
        let mut parser: ansi::Processor = ansi::Processor::new();
        parser.advance(&mut term, format!("A界B\x1b[3G{edit}").as_bytes());
        let row = &term.grid[Line(0)];
        assert_eq!(row.cell(Column(0)).c, 'A');
        assert_eq!(row.cell(Column(1)).c, ' ', "{edit:?}");
        assert!(row.iter().all(|c| !c.flags.intersects(Flags::WIDE_CHAR | Flags::WIDE_CHAR_SPACER)));
    }
    // A pre-existing orphan has no authority over its unrelated neighbor.
    for text in ["X", "WXYZ"] {
        let mut term = Term::new(Config::default(), &TermSize::new(8, 2), VoidListener);
        term.input('a');
        term.grid[Line(0)].cell_mut(Column(1)).flags.insert(Flags::WIDE_CHAR_SPACER);
        let mut parser: ansi::Processor = ansi::Processor::new();
        parser.advance(&mut term, text.as_bytes());
        assert_eq!(term.grid[Line(0)].cell(Column(0)).c, 'a');
    }
}

#[test]
fn batch_input_preserves_complex_terminal_state() {
    let size = TermSize::new(8, 3);
    assert_batch_input_matches_scalar(&size, "ASCII中文e\u{301}", |_| {});
    for cols in [3, 7, 80] {
        let size = TermSize::new(cols, 4);
        assert_batch_input_matches_scalar(&size, "[INFO] 服务器 web-01 已连接，延迟 12ms שלום بَيت 한글e\u{301}", |_| {});
    }
    for text in ["jklmnop", "jk中語"] {
        assert_batch_input_matches_scalar(&size, text, |term| {
            term.configure_charset(
                CharsetIndex::G0,
                StandardCharset::SpecialCharacterAndLineDrawing,
            );
        });
    }
    for text in ["insert", "insert中文"] {
        assert_batch_input_matches_scalar(&size, text, |term| {
            term.mode.insert(TermMode::INSERT);
        });
    }
    for columns in [2, 8, 120] {
        let size = TermSize::new(columns, 3);
        for start in 0..columns {
            for text in ["x", "overlap", "0123456789abcdefghijklmnop", "é中文e\u{301}🦀Δ한"] {
                assert_batch_input_matches_scalar(&size, text, |term| {
                    for c in "a界e\u{301}中b文界".chars() {
                        term.input(c);
                    }
                    term.goto(0, start);
                    term.grid.cursor.template.fg = Color::Indexed(42);
                    term.grid.cursor.template.set_hyperlink(Some(
                        crate::screen::cell::Hyperlink::new(
                            Some("wide-overwrite"), "https://example.com".into(),
                        ),
                    ));
                });
            }
        }
    }
}

#[test]
fn batch_dec_charset_matches_scalar_mapping_and_wrapping() {
    let text: String = (0x20u8..=0x7e).map(char::from).collect();
    for columns in [2, 7, 80] {
        assert_batch_input_matches_scalar(&TermSize::new(columns, 3), &text, |term| {
            term.configure_charset(
                CharsetIndex::G0,
                StandardCharset::SpecialCharacterAndLineDrawing,
            );
            term.grid
                .cursor
                .template
                .flags
                .insert(Flags::BOLD | Flags::UNDERLINE);
        });
    }
}

#[test]
fn batch_ascii_lines_match_scalar_scrolling_history_and_style() {
    let size = TermSize::new(8, 3);
    let text = "1\r\ncolored \r\nmid   \r\n\r\nabcXXXXX\r\n        \r\n12345678\r\nseven\r\nend\r\n";
    for history in [0, 1, 5, 30] {
        for styled in [false, true] {
            let config = Config { scrolling_history: history, ..Config::default() };
            assert_batch_line_input_matches_scalar(config, &size, text, |term| {
                // The cursor row is not fresh: its suffix must survive the first write.
                term.goto(2, 0);
                term.input_text("old tail");
                term.carriage_return();
                if styled {
                    term.grid.cursor.template.fg = Color::Indexed(42);
                    term.grid.cursor.template.bg = Color::Indexed(17);
                    term.grid.cursor.template.flags.insert(Flags::BOLD | Flags::UNDERLINE);
                    term.grid.cursor.template.set_hyperlink(Some(crate::screen::cell::Hyperlink::new(
                        Some("batch-line-test"), "https://example.com".to_owned(),
                    )));
                }
            });
        }
    }
}

#[test]
fn rep_matches_literal_input_across_wide_wraps_styles_and_cluster_boundaries() {
    let size = TermSize::new(7, 3);
    for (prefix, ch, count) in [
        ("abc界\r\x1b[4G\x1b[32m", 'x', 31),
        ("\x1b[58;5;9m", '界', 17),
        ("\x1b(0", 'q', 12),
        ("abcde\r\x1b[4h", 'X', 3),
        ("\x1b[?7l", '界', 9),
        ("A", '\u{301}', 4),
        ("", '🇺', 5),
    ] {
        let make = || {
            let config = Config { unicode_width_policy: UnicodeWidthPolicy::Grapheme, ..Config::default() };
            let mut term = Term::new(config, &size, VoidListener);
            let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
            parser.advance(&mut term, prefix.as_bytes());
            (parser, term)
        };
        let (mut parser, mut actual) = make();
        let (_, mut expected) = make();
        let wire = format!("{ch}\x1b[{count}b");
        let mut observed = String::new();
        parser.advance_inner(&mut actual, wire.as_bytes(), Some(&wire), &mut observed);
        assert_eq!(observed, ch.to_string());
        for _ in 0..=count { expected.input(ch); }
        // A subsequent mark must attach to the last repeated glyph.
        actual.input('\u{301}');
        expected.input('\u{301}');
        assert_eq!(actual.grid.cursor, expected.grid.cursor, "{ch:?}");
        assert_eq!(actual.history_size(), expected.history_size());
        for i in -(expected.history_size() as i32)..3 {
            assert_eq!(actual.grid[Line(i)], expected.grid[Line(i)], "{ch:?} row {i}");
        }
    }
}

#[test]
fn batch_sgr_records_preserve_erase_colors_boundaries_and_rep() {
    // A byte at a time forces the incremental CSI path instead of record lookahead.
    let block = concat!(
        "\x1b[48;2;7;8;9mcolored  \x1b[0m\r\n",
        "prefix \x1b[38:2::12:34:56mcolored\x1b[m tail\r\n",
        "\x1b[1;32mfinalZ\x1b[0m\r\n",
    );
    let stream = format!(
        "{}\x1b[44mblue\r\n\x1b[0mclear\r\n\x1b[58;5;7m界\x1b[0m\r\n{}\x1b[3b",
        block.repeat(5), block.repeat(8),
    );
    let make = || {
        let mut term = Term::new(
            Config { scrolling_history: 14, ..Config::default() }, &TermSize::new(32, 3), VoidListener,
        );
        term.goto(2, 0);
        term.input_text("old界 remainder");
        term.carriage_return();
        term
    };
    let mut scalar = make();
    let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
    for byte in stream.as_bytes() {
        parser.advance(&mut scalar, std::slice::from_ref(byte));
    }
    for chunk in [stream.len(), 257, 131] {
        let mut batch = make();
        let mut parser = ansi::Processor::<ansi::StdSyncHandler>::new();
        let mut printable = String::new();
        for bytes in stream.as_bytes().chunks(chunk) {
            let valid = (chunk == stream.len()).then_some(stream.as_str());
            parser.advance_inner(&mut batch, bytes, valid, &mut printable);
        }
        let plain = "colored  \r\nprefix colored tail\r\nfinalZ\r\n";
        assert_eq!(printable, format!("{}blue\r\nclear\r\n界\r\n{}", plain.repeat(5), plain.repeat(8)));
        assert_eq!(batch.grid.cursor, scalar.grid.cursor);
        assert_eq!(batch.grid.scrolled_out_lines(), scalar.grid.scrolled_out_lines());
        assert_eq!(batch.history_size(), scalar.history_size());
        for i in -(scalar.history_size() as i32)..3 {
            let row = &batch.grid[Line(i)];
            let expected = &scalar.grid[Line(i)];
            assert_eq!(row, expected, "chunk={chunk} line={i}");
            assert_eq!(row.occupied_len(), expected.occupied_len());
        }
        assert_eq!(batch.grid[Line(-4)].cell(Column(8)).bg, Color::Spec(Rgb { r: 7, g: 8, b: 9 }));
        assert_eq!(batch.grid[Line(-4)].cell(Column(9)), Cell::default());
        assert_eq!(batch.grid[Line(2)].cell(Column(2)).c, 'Z');
    }
}

#[test]
fn batch_ascii_lines_match_scalar_without_scrollback() {
    let size = TermSize::new(6, 2);
    let config = Config { scrolling_history: 0, ..Config::default() };
    assert_batch_line_input_matches_scalar(
        config,
        &size,
        "one\r\ntwo\r\nthree\r\nfour\r\n",
        |_| {},
    );
}

#[test]
fn batch_ascii_lines_match_scalar_across_partial_and_wrapped_input() {
    let size = TermSize::new(6, 3);
    assert_batch_line_input_matches_scalar(
        Config::default(),
        &size,
        "abcdefgh\r\nsecond\r\nthird\r\n",
        |term| term.input('界'),
    );
    for prefix in ["ab", "abcdef"] {
        assert_batch_line_input_matches_scalar(
            Config::default(), &size, "cdef\r\nsecond\r\nthird\r\nfourth\r\nfifth\r\nsixth\r\n",
            |term| {
                term.goto(2, 0);
                term.input_text(prefix);
            },
        );
    }

    // Both short runs cross the top of the screen. Pending history rows
    // must not be reused across a wrap, even with a tiny history limit.
    let before = "cdef\r\nsecond\r\n\r\nfourth\r\n5   \r\nsixth\r\n7\r\n";
    let after = "eight\r\nnine\r\n10\r\n11\r\n12\r\n13\r\n14\r\n";
    let wide = "several physical rows\r\n";
    for text in [
        format!("{wide}{before}{after}"),
        format!("{before}{wide}{after}"),
        format!("{before}{wide}{wide}{after}"),
        format!("{before}{after}{wide}"),
    ] {
        for history in [0, 1, 2, 64] {
            let config = Config { scrolling_history: history, ..Config::default() };
            assert_batch_line_input_matches_scalar(config, &size, &text, |term| {
                term.goto(2, 0);
                term.input_text("abcdef");
                term.grid.cursor.template.bg = Color::Indexed(17);
            });
        }
    }
}

#[test]
fn char_width_fast_matches_unicode_width_for_all_scalars() {
    for code in 0..=0x10ffffu32 {
        if let Some(c) = char::from_u32(code) {
            assert_eq!(
                char_width_fast(c),
                c.width(),
                "mismatch for U+{code:04X}"
            );
            // The mixed-run byte budget relies on this lower bound.
            if c.len_utf8() < 3 {
                assert_ne!(c.width(), Some(2), "short wide glyph U+{code:04X}");
            }
            if is_simple_wide_lead(c.encode_utf8(&mut [0; 4]).as_bytes()[0]) {
                assert_eq!(c.width(), Some(2), "U+{code:04X}");
                assert!(grapheme::is_grapheme_fast_path_safe(c), "U+{code:04X}");
            }
        }
    }
}

#[test]
fn placeholder_rows_follow_scroll_and_screen_switch_without_dirtying_plain_output() {
    use graphics::GraphicsGridChange::Placeholders;
    let mut term = Term::new(
        Config { scrolling_history: 8, ..Config::default() }, &TermSize::new(20, 3), VoidListener,
    );
    let events = term.graphics_events();
    term.grid.cursor.template.fg = Color::Indexed(42);
    term.input_text("a\u{10eeee}中");
    term.capture_graphics_placeholders();
    assert!(events.drain().iter().any(|change| matches!(change,
        Placeholders { alternate: false, line: 0, runs }
            if runs.len() == 1 && runs[0].col == 1 && runs[0].image == 42)));

    term.swap_alt();
    term.input_text("alternate文字");
    term.capture_graphics_placeholders();
    assert!(!events.drain().iter().any(|change| matches!(change,
        Placeholders { alternate: true, .. })));
    term.swap_alt();
    term.goto(2, 0);
    term.capture_graphics_placeholders();
    let _ = events.drain();
    term.input_utf8_lines("1界\r\n2界\r\n", 2);
    term.capture_graphics_placeholders();
    assert!(!events.drain().iter().any(|change| matches!(change, Placeholders { .. })));
    events.invalidate_placeholders();
    term.capture_graphics_placeholders();
    assert!(events.drain().iter().any(|change| matches!(change,
        Placeholders { alternate: false, line: -2, runs }
            if runs.len() == 1 && runs[0].image == 42)));

    term.clear_screen(ansi::ClearMode::Saved);
    term.input('\u{10eeee}');
    term.capture_graphics_placeholders();
    let _ = events.drain();
    term.carriage_return();
    term.input_text("中文");
    term.capture_graphics_placeholders();
    assert!(events.drain().iter().any(|change| matches!(change,
        Placeholders { alternate: false, line: 2, runs } if runs.is_empty())));
    assert!(!events.has_placeholders());
}

#[test]
fn batch_utf8_lines_match_scalar_scrolling_history_and_style() {
    use crate::grid::CellView;
    use UnicodeWidthPolicy::{Codepoint, Grapheme};
    let text = concat!(
        "中文1\r\n日本語 🚀 \r\n한국어Δοκιμή\r\ncafé naïve\r\n汉字满格测试八字\r\n",
        "e\u{301} combining\r\n超长一行超过十六列宽度测试汉字\r\nend中文\r\n",
        "🇫🇷 👩\u{200d}💻\r\n\u{0605}x\r\nक\u{093e} \u{1100}가\r\n",
        "ЖΩ 🌿中\r\nעברית\r\nالعربية\r\nΔ🌐\r\n終わり\r\n",
        "界éŁΔοκιμήЖ🚀\r\nα\u{301}Ж界\r\n\u{0605}Ω\r\nAБВΓΔE界\r\n",
    );
    // Cross several lookahead windows before and after a cluster.
    // Different records expose off-by-one history rotation.
    let windowed = concat!(
        "甲乙丙丁\r\nαβγδε\r\n第六行\r\n\r\n語🚀字\r\nnarrowé\r\n7\r\n8\r\n九十\r\n",
        "✈\u{fe0f}a\u{301}\r\n",
        "1界\r\n2é\r\n三四五六\r\n末  \r\nΔΩδ\r\n中文かな\r\n7界\r\n8字\r\n",
        "全角文字\r\nrésumé\r\n",
    );
    // Full-width rows reach both direct history and the fresh screen.
    // An odd remaining column and a combining mark require normal repair.
    let wide_rows = concat!(
        "首行\r\n甲乙丙丁戊己庚辛\r\n文字かな한국，。\r\n跨越🚀四字节字符\r\n",
        "123456789012345界\r\n全角文字e\u{301}\r\n",
        "空\r\n历史记录整行中文\r\n一二三四五六七八\r\n标点，。收尾测试\r\n",
        "倒数第二行的文字\r\n最后一行恰好满列\r\n",
    );
    let log_rows = concat!(
        "cursor\r\n",
        "INFO: 服务器收到新的连接请求 host=1\r\n",
        "A一二三四五六七八9九十甲乙丙丁戊己\r\n",
        "WARN 载入用户配置发生错误，正在重试 🚀\r\n",
        "שלום العربية test界\u{301}\r\nש\u{05b0}ب\u{064e}界\r\n",
        "中文连续八个汉字e\u{301}\r\n",
        "0\r\n1\r\n2\r\n3\r\n",
        "é中文🚀é字  \r\na中b文c字d\r\n全角宽度 mixed end   \r\n",
        "[OK] 首次连接验证已经完成   \r\n",
        "t=1 重新连接远程服务器成功 ok\r\n",
    );
    // Overflow the inline ranges both in direct history and on screen.
    // Combining marks follow a wide glyph at and before the right margin.
    let fragmented = concat!(
        "0\r\n1\r\na中b文c字d🚀界  \r\nA一B二C三D四E五\r\n2\r\n3\r\n",
        "一a二b三c四d五e六f七g\r\n中a文b語c🚀d界e字\r\n",
        "12345678901234界\u{301}尾\r\n123456789012345界x\r\n",
        "12345678界\u{301}end\r\na中b文c字d🚀終e界\r\n",
    );
    // Independent glyphs outside the cheap ranges must remain batchable.
    let independent = measure_utf8_prefix("ЖΩ 🌿中", 7, true);
    assert_eq!((independent.text(), independent.cols, independent.wide_count), ("ЖΩ 🌿中", 7, 2));
    let long = format!("first\r\n{}界a中b字c語d🚀\r\ntail\r\n", "p".repeat(251)).repeat(4);
    let transitions = "a甲b乙c丙d丁e戊f己g庚h辛中文混排测试终端abcdefghij🚀Ω界\u{301}\r\n".repeat(8);
    // Overflow the interval index, then alternate ambiguous narrow and
    // wide scalars through the last bit of the tail and into the next span.
    let tail = format!("a甲b乙c丙d丁e戊f己€中{}end\r\n", "€🚀中".repeat(12)).repeat(8);
    let overflow = format!("{}end\r\n", "🚀€".repeat(40)).repeat(4);
    for (history, text, columns) in [0, 1, 5, 30].into_iter().flat_map(|h| {
        [(h, text, 16), (h, windowed, 16), (h, wide_rows, 16), (h, log_rows, 48),
         (h, fragmented, 24), (h, fragmented, 16), (h, long.as_str(), 280),
         (h, transitions.as_str(), 64), (h, tail.as_str(), 96), (h, overflow.as_str(), 160)]
    }) {
        let size = TermSize::new(columns, 3);
        for (styled, unicode_width_policy) in [
            (false, Codepoint), (true, Codepoint), (false, Grapheme), (true, Grapheme),
        ] {
            let config = Config {
                scrolling_history: history,
                unicode_width_policy,
                ..Config::default()
            };
            let mut batch = Term::new(config.clone(), &size, VoidListener);
            let mut scalar = Term::new(config, &size, VoidListener);
            for term in [&mut batch, &mut scalar] {
                term.goto(2, 0);
                term.input_text("old界tail");
                term.carriage_return();
                if styled {
                    term.grid.cursor.template.fg = Color::Indexed(42);
                    term.grid.cursor.template.bg = Color::Indexed(17);
                    term.grid.cursor.template.flags.insert(Flags::BOLD | Flags::UNDERLINE);
                    if text == wide_rows {
                        term.grid.cursor.template.set_underline_color(Some(Color::Indexed(7)));
                        term.grid.cursor.template.set_hyperlink(Some(crate::screen::cell::Hyperlink::new(
                            Some("wide-row"), "https://example.com".to_owned(),
                        )));
                    }
                }
            }
            let line_count = text.matches("\r\n").count();
            batch.input_utf8_lines(text, line_count);
            for line in text.split_inclusive("\r\n") {
                for c in line.strip_suffix("\r\n").unwrap().chars() {
                    scalar.input(c);
                }
                scalar.carriage_return();
                scalar.linefeed();
            }
            assert_eq!(batch.grid.cursor.point, scalar.grid.cursor.point);
            assert_eq!(
                batch.grid.cursor.input_needs_wrap,
                scalar.grid.cursor.input_needs_wrap
            );
            assert_eq!(batch.grid.history_size(), scalar.grid.history_size());
            for line in -(batch.grid.history_size() as i32)..batch.screen_lines() as i32 {
                let b: Vec<Cell> = batch.grid[Line(line)].iter().map(|c| c.into_owned()).collect();
                let s: Vec<Cell> = scalar.grid[Line(line)].iter().map(|c| c.into_owned()).collect();
                assert_eq!(b, s, "line={line} history={history} styled={styled} mode={unicode_width_policy:?}");
                assert_eq!(batch.grid[Line(line)].occupied_len(), scalar.grid[Line(line)].occupied_len());
            }
        }
    }
}

#[test]
fn batch_lines_keep_the_scrolled_view_and_selection_on_retained_text() {
    for line in ["ascii", "界面"] {
        let mut term = Term::new(
            Config { scrolling_history: 16, ..Config::default() },
            &TermSize::new(8, 3),
            VoidListener,
        );
        term.input_text_lines("A\r\nkeep\r\nC\r\nD\r\n", 4, 4);
        term.scroll_display(Scroll::Top);
        let mut selection = Selection::new(
            SelectionType::Simple, Point::new(Line(-1), Column(0)), Side::Left,
        );
        selection.update(Point::new(Line(-1), Column(3)), Side::Right);
        term.selection = Some(selection);
        let output = format!("{line}\r\n").repeat(12);
        if line.is_ascii() {
            term.input_text_lines(&output, 12, line.len());
        } else {
            term.input_utf8_lines(&output, 12);
        }
        assert_eq!(term.selection_to_string().as_deref(), Some("keep"));
        assert_eq!(term.grid.display_offset(), 14);
        assert_eq!(term.grid[Line(-14)].cell(Column(0)).c, 'A');
        assert_eq!(term.grid[Line(-10)].cell(Column(0)).c, line.chars().next().unwrap());
    }
}

#[test]
fn scroll_display_page_up() {
    let size = TermSize::new(5, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 11 lines of scrollback.
    for _ in 0..20 {
        term.newline();
    }

    // Scrollable amount to top is 11.
    term.scroll_display(Scroll::PageUp);
    assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-1), Column(0)));
    assert_eq!(term.grid.display_offset(), 10);

    // Scrollable amount to top is 1.
    term.scroll_display(Scroll::PageUp);
    assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-2), Column(0)));
    assert_eq!(term.grid.display_offset(), 11);

    // Scrollable amount to top is 0.
    term.scroll_display(Scroll::PageUp);
    assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-2), Column(0)));
    assert_eq!(term.grid.display_offset(), 11);
}

#[test]
fn scroll_display_page_down() {
    let size = TermSize::new(5, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 11 lines of scrollback.
    for _ in 0..20 {
        term.newline();
    }

    // Change display_offset to topmost.
    term.grid_mut().scroll_display(Scroll::Top);
    term.vi_mode_cursor = ViModeCursor::new(Point::new(Line(-11), Column(0)));

    // Scrollable amount to bottom is 11.
    term.scroll_display(Scroll::PageDown);
    assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-1), Column(0)));
    assert_eq!(term.grid.display_offset(), 1);

    // Scrollable amount to bottom is 1.
    term.scroll_display(Scroll::PageDown);
    assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(0)));
    assert_eq!(term.grid.display_offset(), 0);

    // Scrollable amount to bottom is 0.
    term.scroll_display(Scroll::PageDown);
    assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(0)));
    assert_eq!(term.grid.display_offset(), 0);
}

#[test]
fn simple_selection_works() {
    let size = TermSize::new(5, 5);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let grid = term.grid_mut();
    for i in 0..4 {
        if i == 1 {
            continue;
        }

        grid[Line(i)].cell_mut(Column(0)).c = '"';

        for j in 1..4 {
            grid[Line(i)].cell_mut(Column(j)).c = 'a';
        }

        grid[Line(i)].cell_mut(Column(4)).c = '"';
    }
    grid[Line(2)].cell_mut(Column(0)).c = ' ';
    grid[Line(2)].cell_mut(Column(4)).c = ' ';
    grid[Line(2)].cell_mut(Column(4)).flags.insert(Flags::WRAPLINE);
    grid[Line(3)].cell_mut(Column(0)).c = ' ';

    // Multiple lines contain an empty line.
    term.selection = Some(Selection::new(
        SelectionType::Simple,
        Point { line: Line(0), column: Column(0) },
        Side::Left,
    ));
    if let Some(s) = term.selection.as_mut() {
        s.update(Point { line: Line(2), column: Column(4) }, Side::Right);
    }
    assert_eq!(term.selection_to_string(), Some(String::from("\"aaa\"\n\n aaa ")));

    // A wrapline.
    term.selection = Some(Selection::new(
        SelectionType::Simple,
        Point { line: Line(2), column: Column(0) },
        Side::Left,
    ));
    if let Some(s) = term.selection.as_mut() {
        s.update(Point { line: Line(3), column: Column(4) }, Side::Right);
    }
    assert_eq!(term.selection_to_string(), Some(String::from(" aaa  aaa\"")));
}

#[test]
fn semantic_selection_works() {
    let size = TermSize::new(5, 3);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let mut grid: Grid<Cell> = Grid::new(3, 5, 0);
    for i in 0..5 {
        for j in 0..2 {
            grid[Line(j)].cell_mut(Column(i)).c = 'a';
        }
    }
    grid[Line(0)].cell_mut(Column(0)).c = '"';
    grid[Line(0)].cell_mut(Column(3)).c = '"';
    grid[Line(1)].cell_mut(Column(2)).c = '"';
    grid[Line(0)].cell_mut(Column(4)).flags.insert(Flags::WRAPLINE);

    let mut escape_chars = String::from("\"");

    mem::swap(&mut term.grid, &mut grid);
    mem::swap(&mut term.config.semantic_escape_chars, &mut escape_chars);

    {
        term.selection = Some(Selection::new(
            SelectionType::Semantic,
            Point { line: Line(0), column: Column(1) },
            Side::Left,
        ));
        assert_eq!(term.selection_to_string(), Some(String::from("aa")));
    }

    {
        term.selection = Some(Selection::new(
            SelectionType::Semantic,
            Point { line: Line(0), column: Column(4) },
            Side::Left,
        ));
        assert_eq!(term.selection_to_string(), Some(String::from("aaa")));
    }

    {
        term.selection = Some(Selection::new(
            SelectionType::Semantic,
            Point { line: Line(1), column: Column(1) },
            Side::Left,
        ));
        assert_eq!(term.selection_to_string(), Some(String::from("aaa")));
    }
}

#[test]
fn line_selection_works() {
    let size = TermSize::new(5, 1);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let mut grid: Grid<Cell> = Grid::new(1, 5, 0);
    for i in 0..5 {
        grid[Line(0)].cell_mut(Column(i)).c = 'a';
    }
    grid[Line(0)].cell_mut(Column(0)).c = '"';
    grid[Line(0)].cell_mut(Column(3)).c = '"';

    mem::swap(&mut term.grid, &mut grid);

    term.selection = Some(Selection::new(
        SelectionType::Lines,
        Point { line: Line(0), column: Column(3) },
        Side::Left,
    ));
    assert_eq!(term.selection_to_string(), Some(String::from("\"aa\"a\n")));
}

#[test]
fn block_selection_works() {
    let size = TermSize::new(5, 5);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let grid = term.grid_mut();
    for i in 1..4 {
        grid[Line(i)].cell_mut(Column(0)).c = '"';

        for j in 1..4 {
            grid[Line(i)].cell_mut(Column(j)).c = 'a';
        }

        grid[Line(i)].cell_mut(Column(4)).c = '"';
    }
    grid[Line(2)].cell_mut(Column(2)).c = ' ';
    grid[Line(2)].cell_mut(Column(4)).flags.insert(Flags::WRAPLINE);
    grid[Line(3)].cell_mut(Column(4)).c = ' ';

    term.selection = Some(Selection::new(
        SelectionType::Block,
        Point { line: Line(0), column: Column(3) },
        Side::Left,
    ));

    // The same column.
    if let Some(s) = term.selection.as_mut() {
        s.update(Point { line: Line(3), column: Column(3) }, Side::Right);
    }
    assert_eq!(term.selection_to_string(), Some(String::from("\na\na\na")));

    // The first column.
    if let Some(s) = term.selection.as_mut() {
        s.update(Point { line: Line(3), column: Column(0) }, Side::Left);
    }
    assert_eq!(term.selection_to_string(), Some(String::from("\n\"aa\n\"a\n\"aa")));

    // The last column.
    if let Some(s) = term.selection.as_mut() {
        s.update(Point { line: Line(3), column: Column(4) }, Side::Right);
    }
    assert_eq!(term.selection_to_string(), Some(String::from("\na\"\na\"\na")));
}

/// Check that the grid can be serialized back and forth losslessly.
///
/// This test is in the term module as opposed to the grid since we want to
/// test this property with a T=Cell.
#[test]
#[cfg(feature = "serde")]
fn grid_serde() {
    let grid: Grid<Cell> = Grid::new(24, 80, 0);
    let serialized = serde_json::to_string(&grid).expect("ser");
    let deserialized = serde_json::from_str::<Grid<Cell>>(&serialized).expect("de");

    assert_eq!(deserialized, grid);
}

#[test]
fn input_line_drawing_character() {
    let size = TermSize::new(7, 17);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let cursor = Point::new(Line(0), Column(0));
    term.configure_charset(CharsetIndex::G0, StandardCharset::SpecialCharacterAndLineDrawing);
    term.input('a');

    assert_eq!(term.grid().cell(cursor).c, '▒');
}

#[test]
fn clearing_viewport_keeps_history_position() {
    let size = TermSize::new(10, 20);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 10 lines of scrollback.
    for _ in 0..29 {
        term.newline();
    }

    // Change the display area.
    term.scroll_display(Scroll::Top);

    assert_eq!(term.grid.display_offset(), 10);

    // Clear the viewport.
    term.clear_screen(ansi::ClearMode::All);

    assert_eq!(term.grid.display_offset(), 10);
}

#[test]
fn clearing_viewport_with_vi_mode_keeps_history_position() {
    let size = TermSize::new(10, 20);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 10 lines of scrollback.
    for _ in 0..29 {
        term.newline();
    }

    // Enable vi mode.
    term.toggle_vi_mode();

    // Change the display area and the vi cursor position.
    term.scroll_display(Scroll::Top);
    term.vi_mode_cursor.point = Point::new(Line(-5), Column(3));

    assert_eq!(term.grid.display_offset(), 10);

    // Clear the viewport.
    term.clear_screen(ansi::ClearMode::All);

    assert_eq!(term.grid.display_offset(), 10);
    assert_eq!(term.vi_mode_cursor.point, Point::new(Line(-5), Column(3)));
}

#[test]
fn clearing_scrollback_resets_display_offset() {
    let size = TermSize::new(10, 20);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 10 lines of scrollback.
    for _ in 0..29 {
        term.newline();
    }

    // Change the display area.
    term.scroll_display(Scroll::Top);

    assert_eq!(term.grid.display_offset(), 10);

    // Clear the scrollback buffer.
    term.clear_screen(ansi::ClearMode::Saved);

    assert_eq!(term.grid.display_offset(), 0);
}

#[test]
fn clearing_scrollback_sets_vi_cursor_into_viewport() {
    let size = TermSize::new(10, 20);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 10 lines of scrollback.
    for _ in 0..29 {
        term.newline();
    }

    // Enable vi mode.
    term.toggle_vi_mode();

    // Change the display area and the vi cursor position.
    term.scroll_display(Scroll::Top);
    term.vi_mode_cursor.point = Point::new(Line(-5), Column(3));

    assert_eq!(term.grid.display_offset(), 10);

    // Clear the scrollback buffer.
    term.clear_screen(ansi::ClearMode::Saved);

    assert_eq!(term.grid.display_offset(), 0);
    assert_eq!(term.vi_mode_cursor.point, Point::new(Line(0), Column(3)));
}

#[test]
fn clear_saved_lines() {
    let size = TermSize::new(7, 17);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Add one line of scrollback.
    term.grid.scroll_up(&(Line(0)..Line(1)), 1);

    // Clear the history.
    term.clear_screen(ansi::ClearMode::Saved);

    // Make sure that scrolling does not change the grid.
    let mut scrolled_grid = term.grid.clone();
    scrolled_grid.scroll_display(Scroll::Top);

    // Truncate grids for comparison.
    scrolled_grid.truncate();
    term.grid.truncate();

    assert_eq!(term.grid, scrolled_grid);
}

#[test]
fn vi_cursor_keep_pos_on_scrollback_buffer() {
    let size = TermSize::new(5, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 11 lines of scrollback.
    for _ in 0..20 {
        term.newline();
    }

    // Enable vi mode.
    term.toggle_vi_mode();

    term.scroll_display(Scroll::Top);
    term.vi_mode_cursor.point.line = Line(-11);

    term.linefeed();
    assert_eq!(term.vi_mode_cursor.point.line, Line(-12));
}

#[test]
fn grow_lines_keeps_conpty_prompt_at_the_row_addressed_by_psreadline() {
    let config = Config { conpty: true, ..Config::default() };
    let mut term = Term::new(config, &TermSize::new(90, 20), VoidListener);
    let mut parser = crate::TerminalParser::new();
    for n in 1..=100 {
        parser.advance(&mut term, format!("{n:03}:output\r\n").as_bytes());
    }
    parser.advance(&mut term, b"O1039>abc");

    // ConPTY sends no repaint on growth. PSReadLine addresses the old input row
    // until a smaller viewport forces the prompt up to the new bottom.
    for (cols, rows, prompt, redraw, expected) in [
        (160, 42, 20, "\x1b[20;7Habcdef", "O1039>abcdef"),
        (75, 14, 14, "\x1b[14;7Habcdefghi", "O1039>abcdefghi"),
        (160, 42, 14, "\x1b[14;7Habcdefghijkl", "O1039>abcdefghijkl"),
        (90, 20, 14, "\x1b[14;7Habcdefghijklmno", "O1039>abcdefghijklmno"),
    ] {
        term.resize(TermSize::new(cols, rows));
        assert_eq!(term.grid.cursor.point.line, Line(prompt - 1));
        parser.advance(&mut term, redraw.as_bytes());
        let row = |y| term.bounds_to_string(
            Point::new(Line(y), Column(0)), Point::new(Line(y), term.last_column()),
        );
        assert_eq!(row(prompt - 2), "100:output");
        assert_eq!(row(prompt - 1), expected);
        assert_eq!(row(term.topmost_line().0), "001:output");
        if rows > prompt as usize {
            assert_eq!(row(rows as i32 - 1), "");
        }
    }

    // A full-screen program can own the alternate screen during a window change.
    parser.advance(&mut term, b"\x1b[?1049h");
    term.resize(TermSize::new(90, 42));
    parser.advance(&mut term, b"\x1b[?1049l!");
    assert_eq!(
        term.bounds_to_string(Point::new(Line(13), Column(0)), Point::new(Line(13), term.last_column())),
        "O1039>abcdefghijklmno!",
    );
}

#[test]
fn grow_lines_updates_active_cursor_pos() {
    let mut size = TermSize::new(100, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 10 lines of scrollback.
    for _ in 0..19 {
        term.newline();
    }
    assert_eq!(term.history_size(), 10);
    assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

    // Increase visible lines.
    size.screen_lines = 30;
    term.resize(size);

    assert_eq!(term.history_size(), 0);
    assert_eq!(term.grid.cursor.point, Point::new(Line(19), Column(0)));
}

#[test]
fn grow_lines_updates_inactive_cursor_pos() {
    let mut size = TermSize::new(100, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 10 lines of scrollback.
    for _ in 0..19 {
        term.newline();
    }
    assert_eq!(term.history_size(), 10);
    assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

    // Enter alt screen.
    term.set_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

    // Increase visible lines.
    size.screen_lines = 30;
    term.resize(size);

    // Leave alt screen.
    term.unset_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

    assert_eq!(term.history_size(), 0);
    assert_eq!(term.grid.cursor.point, Point::new(Line(19), Column(0)));
}

#[test]
fn shrink_lines_updates_active_cursor_pos() {
    let mut size = TermSize::new(100, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 10 lines of scrollback.
    for _ in 0..19 {
        term.newline();
    }
    assert_eq!(term.history_size(), 10);
    assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

    // Increase visible lines.
    size.screen_lines = 5;
    term.resize(size);

    assert_eq!(term.history_size(), 15);
    assert_eq!(term.grid.cursor.point, Point::new(Line(4), Column(0)));
}

#[test]
fn shrink_lines_updates_inactive_cursor_pos() {
    let mut size = TermSize::new(100, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Create 10 lines of scrollback.
    for _ in 0..19 {
        term.newline();
    }
    assert_eq!(term.history_size(), 10);
    assert_eq!(term.grid.cursor.point, Point::new(Line(9), Column(0)));

    // Enter alt screen.
    term.set_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

    // Increase visible lines.
    size.screen_lines = 5;
    term.resize(size);

    // Leave alt screen.
    term.unset_private_mode(NamedPrivateMode::SwapScreenAndSetRestoreCursor.into());

    assert_eq!(term.history_size(), 15);
    assert_eq!(term.grid.cursor.point, Point::new(Line(4), Column(0)));
}

#[test]
fn damage_public_usage() {
    let size = TermSize::new(10, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    // Reset terminal for partial damage tests since it's initialized as fully damaged.
    term.reset_damage();

    // Test that we damage input form [`Term::input`].

    let left = term.grid.cursor.point.column.0;
    term.input('d');
    term.input('a');
    term.input('m');
    term.input('a');
    term.input('g');
    term.input('e');
    let right = term.grid.cursor.point.column.0;

    let mut damaged_lines = match term.damage() {
        TermDamage::Full => panic!("Expected partial damage, however got Full"),
        TermDamage::ScrollUp { .. } => {
            panic!("Expected partial damage, however got scrolling damage")
        },
        TermDamage::Partial(damaged_lines) => damaged_lines,
    };
    assert_eq!(damaged_lines.next(), Some(LineDamageBounds { line: 0, left, right }));
    assert_eq!(damaged_lines.next(), None);
    term.reset_damage();

    // Create scrollback.
    for _ in 0..20 {
        term.newline();
    }

    match term.damage() {
        TermDamage::Full => (),
        TermDamage::ScrollUp { .. } => {
            panic!("Expected Full damage, however got scrolling damage")
        },
        TermDamage::Partial(_) => panic!("Expected Full damage, however got Partial "),
    };
    term.reset_damage();

    term.scroll_display(Scroll::Delta(10));
    term.reset_damage();

    // Damage on live rows below the scrolled viewport is reported at
    // display-offset-shifted rows; consumers drop rows outside their
    // visible window.
    for idx in 0..term.columns() {
        term.goto(idx as i32, idx);
    }
    let display_offset = term.grid().display_offset();
    let mut damaged_lines = match term.damage() {
        TermDamage::Full => panic!("Expected partial damage, however got Full"),
        TermDamage::ScrollUp { .. } => {
            panic!("Expected partial damage, however got scrolling damage")
        },
        TermDamage::Partial(damaged_lines) => damaged_lines,
    };
    let mut off_screen_writes = 0;
    for bounds in &mut damaged_lines {
        assert!(bounds.line >= display_offset);
        off_screen_writes += 1;
    }
    assert!(off_screen_writes > 0);

    // Scroll back into the viewport, so we have 2 visible lines which terminal can write
    // to.
    term.scroll_display(Scroll::Delta(-2));
    term.reset_damage();

    term.goto(0, 0);
    term.goto(1, 0);
    term.goto(2, 0);
    let display_offset = term.grid().display_offset();
    let mut damaged_lines = match term.damage() {
        TermDamage::Full => panic!("Expected partial damage, however got Full"),
        TermDamage::ScrollUp { .. } => {
            panic!("Expected partial damage, however got scrolling damage")
        },
        TermDamage::Partial(damaged_lines) => damaged_lines,
    };
    assert_eq!(
        damaged_lines.next(),
        Some(LineDamageBounds { line: display_offset, left: 0, right: 0 })
    );
    assert_eq!(
        damaged_lines.next(),
        Some(LineDamageBounds { line: display_offset + 1, left: 0, right: 0 })
    );
    // The write past the visible window is reported as well.
    assert_eq!(
        damaged_lines.next(),
        Some(LineDamageBounds { line: display_offset + 2, left: 0, right: 0 })
    );
    // The repaint mark the cursor left behind on its pre-move row.
    assert_eq!(
        damaged_lines.next(),
        Some(LineDamageBounds { line: display_offset + 9, left: 9, right: 9 })
    );
    assert_eq!(damaged_lines.next(), None);
}

#[test]
fn damage_cursor_movements() {
    let size = TermSize::new(10, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    let num_cols = term.columns();
    // Reset terminal for partial damage tests since it's initialized as fully damaged.
    term.reset_damage();

    term.goto(1, 1);

    // NOTE While we can use `[Term::damage]` to access terminal damage information, in the
    // following tests we will be accessing `term.damage.lines` directly to avoid adding extra
    // damage information (like cursor and Vi cursor), which we're not testing.

    assert_eq!(term.damage.lines[0], LineDamageBounds { line: 0, left: 0, right: 0 });
    assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 1 });
    term.damage.reset(num_cols);

    term.move_forward(3);
    assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 4 });
    term.damage.reset(num_cols);

    term.move_backward(8);
    assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 0, right: 4 });
    term.goto(5, 5);
    term.damage.reset(num_cols);

    term.backspace();
    term.backspace();
    assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 5 });
    term.damage.reset(num_cols);

    term.move_up(1);
    assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 3 });
    assert_eq!(term.damage.lines[4], LineDamageBounds { line: 4, left: 3, right: 3 });
    term.damage.reset(num_cols);

    term.move_down(1);
    term.move_down(1);
    assert_eq!(term.damage.lines[4], LineDamageBounds { line: 4, left: 3, right: 3 });
    assert_eq!(term.damage.lines[5], LineDamageBounds { line: 5, left: 3, right: 3 });
    assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
    term.damage.reset(num_cols);

    term.wrapline();
    assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 0 });
    term.move_forward(3);
    term.move_up(1);
    term.damage.reset(num_cols);

    term.linefeed();
    assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 3, right: 3 });
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 3, right: 3 });
    term.damage.reset(num_cols);

    term.carriage_return();
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 3 });
    term.damage.reset(num_cols);

    term.erase_chars(5);
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 5 });
    term.damage.reset(num_cols);

    term.delete_chars(3);
    let right = term.columns() - 1;
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right });
    term.move_forward(term.columns());
    term.damage.reset(num_cols);

    term.move_backward_tabs(1);
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right });
    term.save_cursor_position();
    term.goto(1, 1);
    term.damage.reset(num_cols);

    term.restore_cursor_position();
    assert_eq!(term.damage.lines[1], LineDamageBounds { line: 1, left: 1, right: 1 });
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right: 8 });
    term.damage.reset(num_cols);

    term.clear_line(ansi::LineClearMode::All);
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right });
    term.damage.reset(num_cols);

    term.clear_line(ansi::LineClearMode::Left);
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 0, right: 8 });
    term.damage.reset(num_cols);

    term.clear_line(ansi::LineClearMode::Right);
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right });
    term.damage.reset(num_cols);

    term.reverse_index();
    assert_eq!(term.damage.lines[7], LineDamageBounds { line: 7, left: 8, right: 8 });
    assert_eq!(term.damage.lines[6], LineDamageBounds { line: 6, left: 8, right: 8 });
}

#[test]
fn full_viewport_scroll_damage_accumulates_until_an_incompatible_change() {
    let size = TermSize::new(10, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);
    term.goto(9, 0);
    term.reset_damage();

    term.newline();
    term.newline();
    match term.damage() {
        TermDamage::ScrollUp { lines, .. } => assert_eq!(lines, 2),
        _ => panic!("Expected accumulated full-viewport scrolling damage"),
    }

    term.set_color(1, Rgb::default());
    assert!(matches!(term.damage(), TermDamage::Full));
}

#[test]
fn full_damage() {
    let size = TermSize::new(100, 10);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    assert!(term.damage.full);
    for _ in 0..20 {
        term.newline();
    }
    term.reset_damage();

    term.clear_screen(ansi::ClearMode::Above);
    assert!(term.damage.full);
    term.reset_damage();

    term.scroll_display(Scroll::Top);
    assert!(term.damage.full);
    term.reset_damage();

    // Sequential call to scroll display without doing anything shouldn't damage.
    term.scroll_display(Scroll::Top);
    assert!(!term.damage.full);
    term.reset_damage();

    term.set_options(Config::default());
    assert!(term.damage.full);
    term.reset_damage();

    term.scroll_down_relative(Line(5), 2);
    assert!(term.damage.full);
    term.reset_damage();

    term.scroll_up_relative(Line(3), 2);
    assert!(term.damage.full);
    term.reset_damage();

    term.deccolm();
    assert!(term.damage.full);
    term.reset_damage();

    term.decaln();
    assert!(term.damage.full);
    term.reset_damage();

    term.set_mode(NamedMode::Insert.into());
    // Just setting `Insert` mode shouldn't mark terminal as damaged.
    assert!(!term.damage.full);
    term.reset_damage();

    let color_index = 257;
    term.set_color(color_index, Rgb::default());
    assert!(term.damage.full);
    term.reset_damage();

    // Setting the same color once again shouldn't trigger full damage.
    term.set_color(color_index, Rgb::default());
    assert!(!term.damage.full);

    term.reset_color(color_index);
    assert!(term.damage.full);
    term.reset_damage();

    // A stationary cursor still needs repainting, but not a full grid invalidation.
    let before = term.display_stamp();
    term.set_color(NamedColor::Cursor as usize, Rgb::default());
    assert!(!term.damage.full);
    assert!(before != term.display_stamp());

    let before = term.display_stamp();
    term.kitty_colors(&[b"cursor="], true);
    assert!(term.colors.dynamic(NamedColor::Cursor as usize));
    assert!(!term.damage.full);
    assert!(before != term.display_stamp());

    let before = term.display_stamp();
    term.reset_color(NamedColor::Cursor as usize);
    assert!(!term.colors.dynamic(NamedColor::Cursor as usize));
    assert!(!term.damage.full);
    assert!(before != term.display_stamp());

    // However requesting terminal damage should mark terminal as fully damaged in `Insert`
    // mode.
    let _ = term.damage();
    assert!(term.damage.full);
    term.reset_damage();

    term.unset_mode(NamedMode::Insert.into());
    assert!(term.damage.full);
    term.reset_damage();

    // Keep this as a last check, so we don't have to deal with restoring from alt-screen.
    term.swap_alt();
    assert!(term.damage.full);
    term.reset_damage();

    let size = TermSize::new(10, 10);
    term.resize(size);
    assert!(term.damage.full);
}

#[test]
fn window_title() {
    let size = TermSize::new(7, 17);
    let mut term = Term::new(Config::default(), &size, VoidListener);

    // Title None by default.
    assert_eq!(term.title, None);

    // Title can be set.
    term.set_title(Some("Test".into()));
    assert_eq!(term.title, Some("Test".into()));

    // Title can be pushed onto stack.
    term.push_title();
    term.set_title(Some("Next".into()));
    assert_eq!(term.title, Some("Next".into()));
    assert_eq!(term.title_stack.first().unwrap(), &Some("Test".into()));

    // Title can be popped from stack and set as the window title.
    term.pop_title();
    assert_eq!(term.title, Some("Test".into()));
    assert!(term.title_stack.is_empty());

    // Title stack doesn't grow infinitely.
    for _ in 0..4097 {
        term.push_title();
    }
    assert_eq!(term.title_stack.len(), 4096);

    // Title and title stack reset when terminal state is reset.
    term.push_title();
    term.reset_state();
    assert_eq!(term.title, None);
    assert!(term.title_stack.is_empty());

    // Title stack pops back to default.
    term.title = None;
    term.push_title();
    term.set_title(Some("Test".into()));
    term.pop_title();
    assert_eq!(term.title, None);

    // Title can be reset to default.
    term.title = Some("Test".into());
    term.set_title(None);
    assert_eq!(term.title, None);
}

#[test]
fn parse_cargo_version() {
    assert!(version_number(DA2_COMPAT_VERSION) >= 10_01);
    assert_eq!(version_number("0.0.1-dev"), 1);
    assert_eq!(version_number("0.1.2-dev"), 1_02);
    assert_eq!(version_number("1.2.3-dev"), 1_02_03);
    assert_eq!(version_number("999.99.99"), 9_99_99_99);
}

#[test]
fn set_emulation_mode_switches_vt52_and_da1_level_without_clearing_grid() {
    use std::cell::RefCell;

    #[derive(Default)]
    struct Capture(RefCell<Vec<String>>);
    impl EventListener for Capture {
        fn send_event(&self, event: Event) {
            if let Event::PtyWrite(text) = event {
                self.0.borrow_mut().push(text);
            }
        }
    }

    let size = TermSize::new(20, 4);
    let mut term = Term::new(Config::default(), &size, Capture::default());
    let mut parser: ansi::Processor = ansi::Processor::new();
    parser.advance(&mut term, b"KEEP");

    term.set_emulation_mode(TerminalEmulationMode::Vt100);
    assert_eq!(term.emulation_mode(), TerminalEmulationMode::Vt100);
    parser.advance(&mut term, b"\x1b[c");
    assert_eq!(term.event_proxy.0.borrow_mut().pop().as_deref(), Some("\x1b[?1;2c"));

    term.set_emulation_mode(TerminalEmulationMode::Vt220);
    assert_eq!(term.emulation_mode(), TerminalEmulationMode::Vt220);
    parser.advance(&mut term, b"\x1b[c");
    assert_eq!(term.event_proxy.0.borrow_mut().pop().as_deref(), Some("\x1b[?62;6;22c"));

    term.set_emulation_mode(TerminalEmulationMode::Vt320);
    assert_eq!(term.emulation_mode(), TerminalEmulationMode::Vt320);
    parser.advance(&mut term, b"\x1b[c");
    assert_eq!(term.event_proxy.0.borrow_mut().pop().as_deref(), Some("\x1b[?63;6;22c"));

    term.set_emulation_mode(TerminalEmulationMode::Xterm);
    assert_eq!(term.emulation_mode(), TerminalEmulationMode::Xterm);
    parser.advance(&mut term, b"\x1b[c");
    assert_eq!(term.event_proxy.0.borrow_mut().pop().as_deref(), Some("\x1b[?64;6;22;28c"));

    term.set_emulation_mode(TerminalEmulationMode::Vt52);
    assert_eq!(term.emulation_mode(), TerminalEmulationMode::Vt52);
    assert!(term.mode().contains(TermMode::VT52));
    parser.advance(&mut term, b"\x1bZ");
    assert_eq!(term.event_proxy.0.borrow_mut().pop().as_deref(), Some("\x1b/Z"));

    term.set_emulation_mode(TerminalEmulationMode::Auto);
    assert_eq!(term.emulation_mode(), TerminalEmulationMode::Auto);
    assert!(!term.mode().contains(TermMode::VT52));

    let first_four: String = (0..4)
        .map(|c| term.grid[Line(0)].cell(Column(c)).c)
        .collect();
    assert_eq!(first_four, "KEEP");
}

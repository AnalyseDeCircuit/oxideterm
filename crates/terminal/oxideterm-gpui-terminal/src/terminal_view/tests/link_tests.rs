use super::*;

#[test]
fn link_styling_respects_explicit_links_application_colors_and_hover() {
    let mut explicit = selection_snapshot("click");
    for cell in &mut explicit.lines[0].cells_mut()[..5] {
        cell.bg = TerminalColor::rgb(0x61, 0xaf, 0xef);
        cell.set_hyperlink(Some("https://example.com/osc8".to_string()));
    }
    explicit.lines[0].refresh_signature();
    let mut suggestion = selection_snapshot("https://example.com");
    for cell in &mut suggestion.lines[0].cells_mut()[..19] {
        cell.fg = TerminalColor::rgb(0x68, 0x70, 0x78);
        cell.style_origin = oxideterm_terminal::TerminalStyleOrigin::new(true, false);
    }
    suggestion.lines[0].active_input = true;
    suggestion.lines[0].refresh_signature();
    let mut prompt = selection_snapshot("~/Documents/OxideTerm");
    for cell in &mut prompt.lines[0].cells_mut()[..21] {
        cell.bg = TerminalColor::rgb(0x61, 0xaf, 0xef);
        cell.fg = TerminalColor::rgb(0xff, 0xff, 0xff);
    }
    prompt.lines[0].refresh_signature();
    let path = selection_snapshot("open ./crates/oxideterm-gpui-app/src/main.rs");
    let path_hover = display_link_ranges_with_path_detection(&path, true)
        .into_iter()
        .next()
        .expect("path link");
    assert_eq!(
        (path_hover.row, path_hover.start_col, path_hover.end_col),
        (0, 5, 44)
    );

    // Unstyled ASCII words share a run across the space. A real link
    // decoration must start at column 5, leaving "open" undecorated.
    for (case, snapshot, hover, paths_enabled, col, text, color, underline) in [
        (
            "OSC8 on color",
            explicit,
            false,
            false,
            0,
            "click",
            None,
            true,
        ),
        (
            "detected URL",
            selection_snapshot("open https://example.com"),
            false,
            false,
            5,
            "https://example.com",
            None,
            true,
        ),
        (
            "application foreground",
            suggestion,
            false,
            true,
            0,
            "https://example.com",
            Some(0x687078),
            false,
        ),
        (
            "path without hover",
            path.clone(),
            false,
            true,
            0,
            "open ./crates/oxideterm-gpui-app/src/main.rs",
            None,
            false,
        ),
        (
            "hovered path",
            path.clone(),
            true,
            true,
            5,
            "./crates/oxideterm-gpui-app/src/main.rs",
            None,
            true,
        ),
        (
            "path disabled after hover",
            path,
            true,
            false,
            0,
            "open ./crates/oxideterm-gpui-app/src/main.rs",
            None,
            false,
        ),
        (
            "row changed after hover",
            selection_snapshot("open ./crates/oxideterm-gpui-app/src/test.rs"),
            true,
            true,
            0,
            "open ./crates/oxideterm-gpui-app/src/test.rs",
            None,
            false,
        ),
        (
            "painted prompt",
            prompt,
            false,
            true,
            0,
            "~/Documents/OxideTerm",
            Some(0xffffff),
            false,
        ),
    ] {
        let hovered = hover.then(|| path_hover.clone());
        let layout = TerminalElement::new(
            snapshot,
            None,
            test_metrics(),
            true,
            None,
            None,
            Vec::new(),
            None,
            hovered,
            None,
        )
        .detect_file_paths_as_links(paths_enabled)
        .layout();
        let run = match layout.text_runs.as_slice() {
            [run] if col == 0 => run,
            [prefix, run] if col == 5 => {
                assert_eq!(prefix.text, "open", "{case}");
                assert_eq!((prefix.row, prefix.col, prefix.cells), (0, 0, 4), "{case}");
                assert!(prefix.style.underline.is_none(), "{case}");
                run
            }
            runs => panic!("{case}: unexpected layout with {} runs", runs.len()),
        };
        assert_eq!(run.text, text, "{case}");
        assert_eq!(
            (run.row, run.col, run.cells),
            (0, col, text.len()),
            "{case}"
        );
        assert_eq!(run.style.underline.is_some(), underline, "{case}");
        if let Some(color) = color {
            assert_eq!(run.style.color, rgb(color).into(), "{case}");
        }
    }
}

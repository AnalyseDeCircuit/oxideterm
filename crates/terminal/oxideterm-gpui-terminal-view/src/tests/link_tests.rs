use super::snapshot::*;
use crate::links::*;

fn is_archive_path(path: &str) -> bool {
    path.to_ascii_lowercase().ends_with(".tar.gz")
}

#[test]
fn link_ranges_preserve_wide_combining_and_quoted_archive_columns() {
    let mut snapshot = selection_snapshot("");
    snapshot.lines = vec![row_from_text_with_wide_spacers(
        "e 中文 https://example.com/文). '报告 备份.TAR.GZ' noise",
    )]
    .into();
    snapshot.cols = snapshot.lines[0].cells.len();
    snapshot.lines[0].cells_mut()[0].set_zerowidth("\u{301}".into());
    snapshot.lines[0].refresh_signature();
    let links =
        display_link_ranges_for_rows(&snapshot, 0..snapshot.lines.len(), Some(is_archive_path));
    assert_eq!(
        links
            .iter()
            .map(|link| (
                link.start_col,
                link.end_col,
                link.kind,
                link.target.as_str()
            ))
            .collect::<Vec<_>>(),
        [
            (7, 29, TerminalLinkKind::Url, "https://example.com/文"),
            (32, 50, TerminalLinkKind::Path, "'报告 备份.TAR.GZ'"),
        ]
    );
}

#[test]
fn link_detection_preserves_ranges_and_prefers_explicit_targets() {
    for (source, explicit, kind, start, end, target) in [
        (
            "open https://example.com/docs).",
            None,
            TerminalLinkKind::Url,
            5,
            29,
            "https://example.com/docs",
        ),
        (
            "open http://[::1]:8080/",
            None,
            TerminalLinkKind::Url,
            5,
            23,
            "http://[::1]:8080/",
        ),
        (
            "URL=https://[::1]:65535/docs.",
            None,
            TerminalLinkKind::Url,
            4,
            28,
            "https://[::1]:65535/docs",
        ),
        (
            "http://[::1]:1/",
            None,
            TerminalLinkKind::Url,
            0,
            15,
            "http://[::1]:1/",
        ),
        (
            "[http://[::1]]",
            None,
            TerminalLinkKind::Url,
            1,
            13,
            "http://[::1]",
        ),
        (
            "[docs](https://example.org/wiki/Foo_(bar)).",
            None,
            TerminalLinkKind::Url,
            7,
            41,
            "https://example.org/wiki/Foo_(bar)",
        ),
        (
            "http://[bad] https://ok.test.",
            None,
            TerminalLinkKind::Url,
            13,
            28,
            "https://ok.test",
        ),
        (
            "http://[::1]suffix https://ok.test.",
            None,
            TerminalLinkKind::Url,
            19,
            34,
            "https://ok.test",
        ),
        (
            "http://[::1]:80suffix https://ok.test.",
            None,
            TerminalLinkKind::Url,
            22,
            37,
            "https://ok.test",
        ),
        (
            "(http://[::1]:8080).",
            None,
            TerminalLinkKind::Url,
            1,
            18,
            "http://[::1]:8080",
        ),
        (
            "http://[::1]?q=1#here.",
            None,
            TerminalLinkKind::Url,
            0,
            21,
            "http://[::1]?q=1#here",
        ),
        (
            "https://[::1]",
            Some("https://example.com/osc8"),
            TerminalLinkKind::Url,
            0,
            13,
            "https://example.com/osc8",
        ),
        (
            "see ./crates/oxideterm-gpui-app/src/main.rs",
            None,
            TerminalLinkKind::Path,
            4,
            43,
            "./crates/oxideterm-gpui-app/src/main.rs",
        ),
        (
            "click",
            Some("https://example.com/osc8"),
            TerminalLinkKind::Url,
            0,
            5,
            "https://example.com/osc8",
        ),
        (
            "https://example.com",
            Some("https://example.com/osc8"),
            TerminalLinkKind::Url,
            0,
            19,
            "https://example.com/osc8",
        ),
    ] {
        let mut snapshot = selection_snapshot(source);
        if let Some(uri) = explicit {
            for cell in &mut snapshot.lines[0].cells_mut()[..source.len()] {
                cell.set_hyperlink(Some(uri.to_string()));
            }
            snapshot.lines[0].refresh_signature();
        }
        let links =
            detect_link_ranges_for_rows(&snapshot, 0..snapshot.lines.len(), Some(is_archive_path));
        assert_eq!(
            links
                .iter()
                .map(|link| (
                    link.row,
                    link.kind,
                    link.start_col,
                    link.end_col,
                    link.target.as_ref(),
                    link.explicit,
                ))
                .collect::<Vec<_>>(),
            [(0, kind, start, end, target, explicit.is_some())],
            "{source}"
        );
    }

    for port in ["0", "65536", "99999", "+80", "-1", ""] {
        let text = format!("http://[::1]:{port}/ https://ok.test");
        let snapshot = selection_snapshot(&text);
        let links = detect_link_ranges_for_rows(&snapshot, 0..1, None);
        assert_eq!(
            links
                .iter()
                .map(|link| link.target.as_str())
                .collect::<Vec<_>>(),
            ["https://ok.test"],
            "{text}"
        );
    }

    let adjacent = selection_snapshot("[https://a.test](https://b.test)");
    let links = detect_link_ranges_for_rows(&adjacent, 0..1, None);
    assert_eq!(
        links
            .iter()
            .map(|link| (link.start_col, link.end_col, link.target.as_str()))
            .collect::<Vec<_>>(),
        [(1, 15, "https://a.test"), (17, 31, "https://b.test")]
    );
}

#[test]
fn disabling_path_detection_preserves_urls_and_osc8_links() {
    let source = "./logs/server.log https://example.com/docs click";
    let osc_start = source.find("click").unwrap();
    let mut snapshot = selection_snapshot(source);
    for cell in &mut snapshot.lines[0].cells_mut()[osc_start..osc_start + "click".len()] {
        cell.set_hyperlink(Some("file:///tmp/report.txt".to_string()));
    }
    snapshot.lines[0].refresh_signature();

    let links = display_link_ranges_for_rows(&snapshot, 0..snapshot.lines.len(), None);

    assert_eq!(links.len(), 2);
    assert!(
        links
            .iter()
            .any(|link| link.target == "https://example.com/docs")
    );
    assert!(
        links
            .iter()
            .any(|link| link.target == "file:///tmp/report.txt")
    );
    assert!(!links.iter().any(|link| link.target == "./logs/server.log"));
}

#[test]
fn active_input_paths_are_hidden_while_completed_output_paths_remain_visible() {
    let mut snapshot = multirow_snapshot(&["cd ../", "echo ./src/", "main.rs", "./completed.log"]);
    for row in &mut snapshot.lines[..3] {
        row.active_input = true;
        row.refresh_signature();
    }
    let links =
        detect_link_ranges_for_rows(&snapshot, 0..snapshot.lines.len(), Some(is_archive_path));
    assert_eq!(
        links
            .iter()
            .map(|link| (link.row, link.target.as_ref()))
            .collect::<Vec<_>>(),
        vec![(0, "../"), (1, "./src/"), (3, "./completed.log")]
    );
    let displayed =
        display_link_ranges_for_rows(&snapshot, 0..snapshot.lines.len(), Some(is_archive_path));
    assert_eq!(
        displayed
            .iter()
            .map(|link| (link.row, link.target.as_ref()))
            .collect::<Vec<_>>(),
        vec![(3, "./completed.log")]
    );
    let mut cache = crate::element::TerminalLayoutCache::default();
    assert!(
        cache
            .link_at(&snapshot, 0, 4, Some(is_archive_path))
            .is_none()
    );
    assert!(cache.link_at(&snapshot, 3, 2, None).is_none());
    assert_eq!(
        cache
            .link_at(&snapshot, 3, 2, Some(is_archive_path))
            .unwrap()
            .target
            .as_ref(),
        "./completed.log"
    );
    snapshot.lines[3].active_input = true;
    assert!(
        cache
            .link_at(&snapshot, 3, 2, Some(is_archive_path))
            .is_none()
    );
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn path_links_resolve_and_percent_encode_file_urls() {
    use std::path::Path;

    #[cfg(windows)]
    let (base_dir, cases) = (
        Path::new(r"C:\tmp\Oxide Term"),
        vec![
            ("./src/main.rs", "file:///C:/tmp/Oxide%20Term/src/main.rs"),
            (r".\src\main.rs", "file:///C:/tmp/Oxide%20Term/src/main.rs"),
            (r"D:\a b\中文.rs", "file:///D:/a%20b/%E4%B8%AD%E6%96%87.rs"),
            ("/tmp/report.txt", "file:///C:/tmp/report.txt"),
            (
                r"\\server\share\a b\中文.rs",
                "file://server/share/a%20b/%E4%B8%AD%E6%96%87.rs",
            ),
            (r"\\?\C:\tmp\report.txt", "file:///C:/tmp/report.txt"),
            (
                "'./100%#report.txt'",
                "file:///C:/tmp/Oxide%20Term/100%25%23report.txt",
            ),
        ],
    );
    #[cfg(not(windows))]
    let (base_dir, cases) = (
        Path::new("/tmp/Oxide Term"),
        vec![
            ("./src/main.rs", "file:///tmp/Oxide%20Term/src/main.rs"),
            (
                "/tmp/a b/中文.rs",
                "file:///tmp/a%20b/%E4%B8%AD%E6%96%87.rs",
            ),
            (
                "'./100%#report.txt'",
                "file:///tmp/Oxide%20Term/100%25%23report.txt",
            ),
            (r"./a\b.txt", "file:///tmp/Oxide%20Term/a%5Cb.txt"),
        ],
    );
    for (path, expected) in cases {
        assert_eq!(
            path_link_to_file_url(path, base_dir).as_deref(),
            Some(expected),
            "{path}"
        );
    }
    assert_eq!(
        path_link_to_file_url("./src/main.rs", Path::new("relative")),
        None
    );
}

#[test]
fn wrapped_urls_and_paths_resolve_full_target_across_rows_without_merging_hard_breaks() {
    let mut split = multirow_snapshot(&["htt", "ps:", "//a"]);
    split.cols = 3;
    for row in 0..2 {
        split.lines[row].wrapped = true;
        split.lines[row].refresh_signature();
    }
    let links = persistent_link_ranges_for_rows(&split, 1..2);
    assert_eq!(
        links
            .iter()
            .map(|l| (l.row, l.start_col, l.end_col, l.target.as_ref()))
            .collect::<Vec<_>>(),
        [(1, 0, 3, "https://a")]
    );

    // A conflict on the final row cancels the already mapped prefix too.
    split.lines[2].cells_mut()[2].set_hyperlink(Some("https://explicit".to_owned()));
    split.lines[2].refresh_signature();
    let links = persistent_link_ranges_for_rows(&split, 0..3);
    assert_eq!(
        links
            .iter()
            .map(|l| (l.row, l.start_col, l.end_col, l.target.as_ref()))
            .collect::<Vec<_>>(),
        [(2, 2, 3, "https://explicit")]
    );

    let mut wrapped_url =
        multirow_snapshot(&["'https://example.com", "/very/long/path?a=1&", "b=2'"]);
    wrapped_url.cols = 20;
    wrapped_url.lines[0].wrapped = true;
    wrapped_url.lines[1].wrapped = true;
    wrapped_url.lines[0].refresh_signature();
    wrapped_url.lines[1].refresh_signature();
    let expected_url = "https://example.com/very/long/path?a=1&b=2";

    let all_rows = display_link_ranges_for_rows(&wrapped_url, 0..3, Some(is_archive_path));
    assert_eq!(
        all_rows
            .iter()
            .map(|link| (
                link.row,
                link.start_col,
                link.end_col,
                link.kind,
                link.target.as_ref()
            ))
            .collect::<Vec<_>>(),
        vec![
            (0, 1, 20, TerminalLinkKind::Url, expected_url),
            (1, 0, 20, TerminalLinkKind::Url, expected_url),
            (2, 0, 3, TerminalLinkKind::Url, expected_url),
        ]
    );

    // Single-row hover queries on continuation rows must still reconstruct the full URL.
    let middle_row = display_link_ranges_for_rows(&wrapped_url, 1..2, Some(is_archive_path));
    assert_eq!(
        middle_row
            .iter()
            .map(|link| (link.row, link.start_col, link.end_col, link.target.as_ref()))
            .collect::<Vec<_>>(),
        vec![(1, 0, 20, expected_url)]
    );

    let mut wrapped_path = multirow_snapshot(&["see ./crates/oxideterm", "/src/links.rs done"]);
    wrapped_path.cols = 22;
    wrapped_path.lines[0].wrapped = true;
    wrapped_path.lines[0].refresh_signature();
    let path_links = display_link_ranges_for_rows(&wrapped_path, 0..2, Some(is_archive_path));
    assert_eq!(
        path_links
            .iter()
            .map(|link| (
                link.row,
                link.start_col,
                link.end_col,
                link.kind,
                link.target.as_ref(),
                link.detected_path_row_signature,
            ))
            .collect::<Vec<_>>(),
        vec![
            (
                0,
                4,
                22,
                TerminalLinkKind::Path,
                "./crates/oxideterm/src/links.rs",
                Some(wrapped_path.lines[0].signature),
            ),
            (
                1,
                0,
                13,
                TerminalLinkKind::Path,
                "./crates/oxideterm/src/links.rs",
                Some(wrapped_path.lines[1].signature),
            ),
        ]
    );

    let hard_break = multirow_snapshot(&["https://example.com/one", "two"]);
    let hard_links = display_link_ranges_for_rows(&hard_break, 0..2, None);
    assert_eq!(
        hard_links
            .iter()
            .map(|link| (link.row, link.start_col, link.end_col, link.target.as_ref()))
            .collect::<Vec<_>>(),
        vec![(0, 0, 23, "https://example.com/one")]
    );
}

#[test]
fn wrapped_url_after_resize_and_viewport_scroll_preserves_full_target_and_cache_coherency() {
    use crate::element::{TerminalElement, TerminalLayoutCache};
    use oxideterm_terminal_emulator::TerminalSize;

    let expected_url = "https://example.com/docs/中文/very-long-url-tail";
    let mut terminal = crate::tests::emulator(64, 8);
    let _ = terminal.feed_bytes(format!("{expected_url}\r\nDONE\r\n").as_bytes());
    // Narrow the terminal after printing so the URL reflows across a CJK wrap boundary.
    terminal.resize(TerminalSize {
        cols: 26,
        rows: 8,
        cell_width: 8,
        cell_height: 10,
    });
    // Reflow pushes the leading wrapped row into scrollback; the visible continuation row
    // must still reconstruct the complete URL through `logical_context`.
    let scrolled = terminal.snapshot();
    assert!(
        !scrolled.lines[0].text().starts_with("https://"),
        "top row should be a wrapped continuation: {:?}",
        scrolled.lines[0].text()
    );
    let scrolled_links = persistent_link_ranges_for_rows(&scrolled, 0..1);
    assert_eq!(
        scrolled_links
            .iter()
            .map(|link| (link.row, link.start_col, link.end_col, link.target.as_ref()))
            .collect::<Vec<_>>(),
        vec![(0, 0, 23, expected_url)]
    );

    // Scrolling up brings both wrapped rows into the viewport; every segment resolves the full URL.
    terminal.scroll_display(1);
    let resized = terminal.snapshot();
    let links = persistent_link_ranges_for_rows(&resized, 0..resized.lines.len());
    assert_eq!(
        links
            .iter()
            .map(|link| (link.row, link.start_col, link.end_col, link.target.as_ref()))
            .collect::<Vec<_>>(),
        vec![(0, 0, 25, expected_url), (1, 0, 23, expected_url)]
    );

    // Breaking the scheme on row 0 without touching row 1's own cells must drop
    // row 1's cached URL underline when reusing the same layout cache.
    let cache = std::rc::Rc::new(std::cell::RefCell::new(TerminalLayoutCache::default()));
    let before_layout = TerminalElement::<()>::new(
        resized.clone(),
        None,
        crate::tests::test_metrics(),
        false,
        None,
        None,
        Vec::new(),
        None,
        None,
        None,
    )
    .layout_cache(cache.clone())
    .layout();
    assert!(
        before_layout
            .text_runs
            .iter()
            .any(|run| run.row == 1 && run.style.underline.is_some()),
        "continuation row of wrapped URL should be underlined"
    );

    assert_eq!(
        cache
            .borrow_mut()
            .link_at(&resized, 1, 3, None)
            .unwrap()
            .target
            .as_ref(),
        expected_url
    );
    let mut broken = resized;
    broken.lines[0].cells_mut()[0].ch = 'x';
    broken.lines[0].refresh_signature();
    broken.logical_context.clear();
    assert!(cache.borrow_mut().link_at(&broken, 1, 3, None).is_none());
    let after_layout = TerminalElement::<()>::new(
        broken,
        None,
        crate::tests::test_metrics(),
        false,
        None,
        None,
        Vec::new(),
        None,
        None,
        None,
    )
    .layout_cache(cache)
    .layout();
    assert!(
        after_layout
            .text_runs
            .iter()
            .filter(|run| run.row == 1)
            .all(|run| run.style.underline.is_none()),
        "breaking row 0's URL scheme must invalidate row 1's cached link underline"
    );
}

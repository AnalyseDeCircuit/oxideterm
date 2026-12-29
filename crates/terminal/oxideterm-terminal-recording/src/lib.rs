use std::time::{Duration, Instant};

mod reader;
mod search;
mod writer;
pub use reader::{IndexedCast, valid_size};
pub use writer::{PendingCast, RecordedCast, RecordingFeed, TerminalRecorder};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalRecordingState {
    Idle,
    Recording,
    Paused,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TerminalRecordingStatus {
    pub state: TerminalRecordingState,
    pub elapsed: Duration,
    pub event_count: usize,
}

impl Default for TerminalRecordingStatus {
    fn default() -> Self {
        Self {
            state: TerminalRecordingState::Idle,
            elapsed: Duration::ZERO,
            event_count: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TerminalRecordingOptions {
    pub title: Option<String>,
    pub capture_input: bool,
    pub theme: Option<TerminalRecordingTheme>,
}

#[derive(Clone, Debug)]
pub struct TerminalRecordingTheme {
    pub fg: String,
    pub bg: String,
    pub palette: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AsciicastEventKind {
    Output,
    Input,
    Resize,
}

impl AsciicastEventKind {
    pub fn as_char(&self) -> char {
        match self {
            Self::Output => 'o',
            Self::Input => 'i',
            Self::Resize => 'r',
        }
    }
}

#[derive(Clone, Debug)]
pub struct AsciicastEvent {
    pub at: f64,
    pub kind: AsciicastEventKind,
    pub data: String,
}

#[derive(Clone)]
pub struct AsciicastMarker {
    pub at: f64,
    pub label: String,
}

#[derive(Clone)]
pub struct AsciicastRecording {
    pub file_name: String,
    pub width: usize,
    pub height: usize,
    pub duration: f64,
    pub events: Vec<AsciicastEvent>,
    // Keep metadata out of the terminal replay and output search paths.
    pub markers: Vec<AsciicastMarker>,
    pub exit_status: Option<i32>,
}

impl std::fmt::Debug for AsciicastRecording {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AsciicastRecording")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("duration", &self.duration)
            .field("event_count", &self.events.len())
            .field("marker_count", &self.markers.len())
            .field("exit_status", &self.exit_status)
            .finish_non_exhaustive()
    }
}

impl AsciicastRecording {
    pub fn search_content(
        content: &str,
        query: &str,
        cancelled: impl Fn() -> bool,
    ) -> Result<Vec<TerminalRecordingSearchResult>, String> {
        let mut search = search::Search::new(query);
        let mut searching = true;
        reader::parse(
            String::new(),
            std::io::Cursor::new(content),
            cancelled,
            |event| {
                // Keep validating the rest of the recording after the snippet limit.
                if searching {
                    searching = search.push(&event);
                }
                Ok(())
            },
        )?;
        Ok(search.finish())
    }

    pub fn parse(file_name: impl Into<String>, content: &str) -> Result<Self, String> {
        let mut events = Vec::new();
        let mut recording = reader::parse(
            file_name.into(),
            std::io::Cursor::new(content),
            || false,
            |event| {
                events.push(event);
                Ok(())
            },
        )?;
        recording.events = events;
        Ok(recording)
    }
}

#[derive(Clone, Debug)]
pub struct TerminalRecordingSearchResult {
    pub at: f64,
    pub snippet: String,
}

#[derive(Clone, Debug)]
pub struct TerminalRecordingPlayback {
    recording: AsciicastRecording,
    position: f64,
    speed: f64,
    playing: bool,
    last_tick: Option<Instant>,
    replayed_event_index: usize,
}

impl TerminalRecordingPlayback {
    pub fn new(recording: AsciicastRecording) -> Self {
        Self {
            recording,
            position: 0.0,
            speed: 1.0,
            playing: false,
            last_tick: None,
            replayed_event_index: 0,
        }
    }

    pub fn recording(&self) -> &AsciicastRecording {
        &self.recording
    }

    pub fn position(&self) -> f64 {
        self.position
    }

    pub fn speed(&self) -> f64 {
        self.speed
    }

    pub fn playing(&self) -> bool {
        self.playing
    }

    pub fn toggle_playing(&mut self) {
        if self.playing {
            self.advance_to_now();
            self.playing = false;
        } else {
            if self.position >= self.recording.duration {
                self.seek_ratio(0.);
            }
            self.playing = true;
        }
        self.last_tick = self.playing.then(Instant::now);
    }

    pub fn set_speed(&mut self, speed: f64) {
        if !speed.is_finite() || speed <= 0. {
            return;
        }
        self.advance_to_now();
        self.speed = speed;
    }

    pub fn advance_to_now(&mut self) {
        if !self.playing {
            return;
        }
        let now = Instant::now();
        let Some(last_tick) = self.last_tick.replace(now) else {
            return;
        };
        self.position = (self.position + now.duration_since(last_tick).as_secs_f64() * self.speed)
            .min(self.recording.duration.max(0.0));
        if self.position >= self.recording.duration {
            self.playing = false;
            self.last_tick = None;
        }
    }

    pub fn seek_ratio(&mut self, ratio: f64) {
        self.last_tick = self.playing.then(Instant::now);
        self.position = (self.recording.duration * ratio.clamp(0.0, 1.0)).max(0.0);
        self.replayed_event_index = 0;
    }

    pub fn seek_time(&mut self, seconds: f64) {
        let to = seconds.clamp(0., self.recording.duration);
        if to < self.position {
            self.reset_replay();
        }
        self.position = to;
        self.last_tick = self.playing.then(Instant::now);
    }

    pub fn reset_replay(&mut self) {
        self.replayed_event_index = 0;
    }

    pub fn take_due_events(&mut self) -> Vec<AsciicastEvent> {
        self.take_due_slice().to_vec()
    }

    /// A long occlusion may leave most of a recording due at once. Borrow it
    /// for synchronous playback rather than duplicating all pending payloads.
    pub fn take_due_slice(&mut self) -> &[AsciicastEvent] {
        let start = self.replayed_event_index;
        let mut end = start;
        while end < self.recording.events.len() && self.recording.events[end].at <= self.position {
            end += 1;
        }
        self.replayed_event_index = end;
        &self.recording.events[start..end]
    }

    pub fn search(&self, query: &str) -> Vec<TerminalRecordingSearchResult> {
        let mut search = search::Search::new(query);
        for event in &self.recording.events {
            if !search.push(event) {
                break;
            }
        }
        search.finish()
    }
}

pub fn format_recording_elapsed(duration: Duration) -> String {
    let total = duration.as_secs();
    format!("{:02}:{:02}", total / 60, total % 60)
}

pub fn format_cast_time(seconds: f64) -> String {
    let total = seconds.max(0.0) as u64;
    format!("{:02}:{:02}", total / 60, total % 60)
}

pub fn parse_cast_resize(value: &str) -> Option<(usize, usize)> {
    let (cols, rows) = value.split_once('x')?;
    let (cols, rows) = (cols.parse().ok()?, rows.parse().ok()?);
    valid_size(cols, rows).then_some((cols, rows))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_asciicast_v2_output() {
        let palette = [
            "#000000", "#800000", "#008000", "#808000", "#000080", "#800080", "#008080", "#c0c0c0",
            "#808080", "#ff0000", "#00ff00", "#ffff00", "#0000ff", "#ff00ff", "#00ffff", "#ffffff",
        ]
        .join(":");
        let mut recorder = TerminalRecorder::start(
            80,
            24,
            TerminalRecordingOptions {
                title: Some("demo".into()),
                capture_input: false,
                theme: Some(TerminalRecordingTheme {
                    fg: "#c0c0c0".into(),
                    bg: "#000000".into(),
                    palette: palette.clone(),
                }),
            },
        );

        recorder.record_output(b"he");
        recorder.record_output(b"llo");
        recorder.record_input("secret");
        recorder.record_resize(100, 30);
        let cast = recorder.stop();

        let header: serde_json::Value = serde_json::from_str(cast.lines().next().unwrap()).unwrap();
        assert_eq!(header["version"], 2);
        assert_eq!(
            (header["width"].as_u64(), header["height"].as_u64()),
            (Some(80), Some(24))
        );
        assert_eq!(header["theme"]["fg"], "#c0c0c0");
        assert_eq!(header["theme"]["bg"], "#000000");
        assert_eq!(header["theme"]["palette"], palette);
        assert!(cast.contains("\"hello\""));
        assert!(!cast.contains("secret"));
        assert!(cast.contains("\"r\",\"100x30\""));
    }

    #[test]
    fn producer_boundaries_preserve_utf8_resize_and_retryable_export() {
        let recorder = TerminalRecorder::try_live(
            80,
            24,
            TerminalRecordingOptions {
                title: None,
                capture_input: false,
                theme: None,
            },
        )
        .unwrap();
        let mut feed = None;
        RecordingFeed::install(&mut feed, Some(recorder.feed()), 80, 24);
        let mut block = vec![b'x'; 65535];
        block.push(0xf0);
        feed.as_mut().unwrap().output(&block);
        feed.as_mut().unwrap().output(&[0x9f, 0x99, 0x82]);
        RecordingFeed::install(&mut feed, None, 80, 24);
        RecordingFeed::install(&mut feed, Some(recorder.feed()), 100, 32);
        feed.as_mut().unwrap().resize(100, 32);
        let pending = recorder.finish();
        // Output already ahead of the stop barrier still belongs to the recording.
        feed.as_mut().unwrap().output_owned(b"tail".to_vec());
        drop(feed);
        let mut file = pending.wait().unwrap();
        let dir = tempfile::tempdir().unwrap();
        assert!(file.save(dir.path()).is_err());
        let path = dir.path().join("retry.cast");
        file.save(&path).unwrap();
        let recording =
            AsciicastRecording::parse("retry", &std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!((recording.width, recording.height), (80, 24));
        let changes: Vec<_> = recording
            .events
            .iter()
            .filter(|e| e.kind == AsciicastEventKind::Resize)
            .map(|e| e.data.as_str())
            .collect();
        assert_eq!(changes, ["100x32"]);
        let output: String = recording
            .events
            .iter()
            .filter(|e| e.kind == AsciicastEventKind::Output)
            .map(|e| e.data.as_str())
            .collect();
        assert_eq!(output, format!("{}🙂tail", "x".repeat(65535)));
        assert_eq!(recording.events.last().unwrap().data, "tail");
    }

    #[test]
    fn indexed_search_tracks_original_unicode_across_control_and_page_boundaries() {
        let cast = format!(
            "{{\"version\":2,\"width\":80,\"height\":24,\"duration\":0.1}}\n[0.1,\"o\",\"{}İ中con\\u001b]0;private\"]\n[0.2,\"o\",\" title\\u0007nec\\u001b[3\"]\n[0.3,\"o\",\"1mtion\"]\n",
            "x".repeat(65536)
        );
        let streamed = AsciicastRecording::search_content(&cast, "中connection", || false).unwrap();
        assert_eq!(streamed[0].at, 0.3);
        assert!(streamed[0].snippet.ends_with("İ中connection"));
        let (meta, source) =
            IndexedCast::read("x".into(), std::io::Cursor::new(cast), || false).unwrap();
        assert_eq!(meta.duration, 0.3);
        assert!(source.search("private", || false).unwrap().is_empty());
        let hits = source.search("中connection", || false).unwrap();
        assert_eq!(hits[0].at, 0.3);
        assert!(hits[0].snippet.ends_with("İ中connection"));
        let mut playback = TerminalRecordingPlayback::new(meta);
        playback.seek_time(0.2);
        assert_eq!(playback.position(), 0.2);
        playback.seek_ratio(1.);
        playback.toggle_playing();
        assert_eq!(playback.position(), 0.);
        assert!(playback.playing());
    }

    #[test]
    fn invalid_cast_dimensions_clocks_and_versions_are_rejected() {
        for invalid in [
            "{\"version\":4}",
            "{\"version\":2,\"width\":999999999}",
            "{\"version\":3,\"term\":{\"cols\":65535,\"rows\":65535}}",
            "{\"version\":2}\n[0,\"r\",\"0x100\"]",
            "{\"version\":2}\n[0,\"r\",\"3000x3000\"]",
            "{\"version\":2}\n[-1,\"o\",\"abc\"]",
            "{\"version\":2}\n[1,\"o\",\"a\"]\n[0.5,\"o\",\"b\"]",
        ] {
            assert!(
                AsciicastRecording::parse("invalid", invalid).is_err(),
                "{invalid}"
            );
        }
    }

    #[test]
    fn parses_and_searches_asciicast_playback() {
        let cast = concat!(
            "{\"version\":2,\"width\":80,\"height\":24,\"duration\":2.0}\n",
            "[0.25,\"m\",\"chapter one\"]\n",
            "[0.5,\"o\",\"hello world\"]\n",
            "[0.75,\"other\",\"not terminal output\"]\n",
            "[1.0,\"r\",\"100x30\"]\n"
        );
        let recording = AsciicastRecording::parse("demo.cast", cast).unwrap();
        assert_eq!(recording.file_name, "demo.cast");
        assert_eq!(recording.width, 80);
        assert_eq!(recording.height, 24);
        assert_eq!(recording.markers[0].at, 0.25);
        assert_eq!(recording.markers[0].label, "chapter one");

        let mut playback = TerminalRecordingPlayback::new(recording);
        assert_eq!(playback.search("world")[0].at, 0.5);
        assert!(playback.search("chapter").is_empty());
        playback.seek_ratio(0.5);
        let events = playback.take_due_events();
        assert_eq!(events.len(), 2);
        assert!(matches!(events[0].kind, AsciicastEventKind::Output));
        assert_eq!(parse_cast_resize(&events[1].data), Some((100, 30)));
    }

    #[test]
    fn asciicast_v3_seek_counts_non_rendered_intervals_and_exit() {
        let cast = r##"{"version":3,"term":{"cols":132,"rows":43,"type":"xterm-256color"}}
# No comment or blank line consumes an interval.
[0.1,"o","first"]
[0.2,"i","hidden input"]

[0.1,"m","hidden chapter"]
[0.1,"other","hidden extension"]
[0.25,"r","110x33"]
[0.25,"o","# 结果"]
[0.5,"x","7"]
"##;
        let recording = AsciicastRecording::parse("demo.cast", cast).unwrap();
        assert_eq!((recording.width, recording.height), (132, 43));
        assert_eq!(recording.markers[0].at, 0.4);
        assert_eq!(recording.markers[0].label, "hidden chapter");
        assert_eq!(recording.exit_status, Some(7));
        assert_eq!(recording.duration, 1.5);

        let mut playback = TerminalRecordingPlayback::new(recording);
        assert!(playback.search("hidden").is_empty());
        assert_eq!(playback.search("结果")[0].at, 1.0);
        playback.seek_ratio(1.0);
        let events = playback.take_due_slice();
        assert_eq!(
            events
                .iter()
                .map(|e| (e.at, e.kind.as_char(), e.data.as_str()))
                .collect::<Vec<_>>(),
            [
                (0.1, 'o', "first"),
                (0.3, 'i', "hidden input"),
                (0.75, 'r', "110x33"),
                (1.0, 'o', "# 结果")
            ]
        );
        playback.seek_ratio(0.5);
        let events = playback.take_due_slice();
        assert_eq!(events.len(), 3);
        assert_eq!(parse_cast_resize(&events[2].data), Some((110, 33)));
    }
}

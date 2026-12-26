use super::*;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::Arc,
};

/// Owned by one visible Markdown segment. Positions are measured independently
/// because a turn can contain several code fences separated by tool cards.
#[derive(Default, Clone)]
pub struct CodeWindows {
    entries: Rc<RefCell<HashMap<String, Fence>>>,
    pub viewport: Option<(f32, f32)>,
    pub owner: u64,
    pub revision: u64,
}
impl std::fmt::Debug for CodeWindows {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CodeWindows")
    }
}
struct Fence {
    source: Arc<str>,
    revision: u64,
    style: (String, String, bool),
    starts: Vec<usize>,
    line_runs: Vec<usize>,
    runs: Vec<TextRun>,
    highlighter: Option<HighlightLines<'static>>,
    top: Rc<Cell<f32>>,
}
pub(crate) struct CodeSlice {
    pub source: Arc<str>,
    pub text: SharedString,
    pub runs: Option<Vec<TextRun>>,
    pub before: f32,
    pub after: f32,
    pub top: Rc<Cell<f32>>,
}
impl CodeWindows {
    pub(crate) fn render(
        &self,
        path: &str,
        language: Option<&str>,
        source: &str,
        tokens: &ThemeTokens,
        opts: &MarkdownOptions,
    ) -> CodeSlice {
        let light = style::is_light_surface(tokens.ui.bg_panel);
        let style = (
            language.unwrap_or_default().to_owned(),
            opts.code_font_family.clone(),
            light,
        );
        let mut entries = self.entries.borrow_mut();
        let fence = entries
            .entry(path.to_owned())
            .or_insert_with(|| Fence::new(style.clone()));
        if fence.style != style {
            *fence = Fence::new(style);
        }
        if fence.revision != self.revision || fence.source.len() != source.len() {
            fence.update(source, self.revision, opts);
        }
        let display = source
            .strip_suffix("\r\n")
            .or_else(|| source.strip_suffix('\n'))
            .unwrap_or(source);
        let count = fence.starts.len();
        let line_height = (opts.base_font_size * opts.code_font_scale * 1.5).max(1.);
        let (first, last) = if let Some((_, height)) = self.viewport {
            let start = (fence.top.get() / line_height) as usize;
            let rows = (height / line_height).ceil() as usize;
            let start = start.min(count.saturating_sub(rows));
            (start.saturating_sub(16), count.min(start + rows + 16))
        } else {
            (0, count)
        };
        let from = fence.starts[first];
        let to = if last == count {
            display.len()
        } else {
            let end = fence.starts[last] - 1;
            end - usize::from(display[..end].ends_with('\r'))
        };
        let slice = &display[from..to];
        let runs = if fence.highlighter.is_some() {
            let mut runs = fence.runs[fence.line_runs[first]
                ..fence
                    .line_runs
                    .get(last)
                    .copied()
                    .unwrap_or(fence.runs.len())]
                .to_vec();
            let mut trim = fence.starts.get(last).copied().unwrap_or(display.len()) - to;
            while trim > 0 {
                let Some(tail) = runs.last_mut() else { break };
                if tail.len > trim {
                    tail.len -= trim;
                    break;
                }
                trim -= tail.len;
                runs.pop();
            }
            Some(runs)
        } else {
            None
        };
        CodeSlice {
            source: fence.source.clone(),
            text: slice.to_owned().into(),
            runs,
            before: first as f32 * line_height,
            after: (count - last) as f32 * line_height,
            top: fence.top.clone(),
        }
    }
}
fn theme(light: bool) -> Option<&'static syntect::highlighting::Theme> {
    let themes = &theme_set().themes;
    if light {
        themes
            .get(SYNTECT_LIGHT_THEME)
            .or_else(|| themes.get(SYNTECT_LIGHT_FALLBACK))
    } else {
        themes.get(SYNTECT_DARK_THEME)
    }
}
impl Fence {
    fn new(style: (String, String, bool)) -> Self {
        let highlighter = syntax_for_tauri_language(syntax_set(), &style.0)
            .zip(theme(style.2))
            .map(|(syntax, theme)| HighlightLines::new(syntax, theme));
        Self {
            style,
            highlighter,
            revision: u64::MAX,
            source: Arc::from(""),
            runs: Vec::new(),
            starts: Vec::new(),
            line_runs: Vec::new(),
            top: Default::default(),
        }
    }
    fn update(&mut self, source: &str, revision: u64, opts: &MarkdownOptions) {
        if !source.starts_with(self.source.as_ref()) {
            *self = Self::new(self.style.clone());
        }
        self.source = Arc::from(source);
        self.revision = revision;
        // The last displayed line is provisional, even if the parser supplied
        // the newline before a closing fence. Commit it once a new line arrives.
        let start = self.starts.pop().unwrap_or(0);
        self.runs.truncate(self.line_runs.pop().unwrap_or(0));
        let display = source
            .strip_suffix("\r\n")
            .or_else(|| source.strip_suffix('\n'))
            .unwrap_or(source);
        let mut offset = start;
        for line in display[start..].split_inclusive('\n') {
            self.starts.push(offset);
            self.line_runs.push(self.runs.len());
            offset += line.len();
            let Some(mut highlighter) = self.highlighter.take() else {
                continue;
            };
            let provisional = !line.ends_with('\n');
            if provisional {
                let (h, p) = highlighter.state();
                let theme = theme(self.style.2).unwrap();
                self.highlighter = Some(HighlightLines::from_state(theme, h.clone(), p.clone()));
                highlighter = HighlightLines::from_state(theme, h, p);
            }
            if let Ok(spans) = highlighter.highlight_line(line, syntax_set()) {
                for (style, text) in spans {
                    if text.is_empty() {
                        continue;
                    }
                    self.runs.push(TextRun {
                        len: text.len(),
                        font: syntect_font(style, opts),
                        color: syntect_color_to_hsla(style),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                        letter_spacing: None,
                    });
                }
                if !provisional {
                    self.highlighter = Some(highlighter);
                }
            } else {
                self.highlighter = None;
            }
        }
        if display.ends_with('\n') || display.is_empty() {
            self.starts.push(display.len());
            self.line_runs.push(self.runs.len());
        }
    }
}

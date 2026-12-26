#[derive(Default)]
struct TranscriptMarkdown {
    groups: HashMap<String, (u64, u64, Rc<[(oxideterm_ai::agent::AgentRunId, String)]>)>,
    conversation: Option<String>,
    entries: HashMap<String, MarkdownSegment>,
    cards: HashMap<String, (u64, u64, Rc<ToolDetails>)>,
    frame: u64,
}

struct MarkdownSegment {
    seen: u64,
    stable: u64,
    parsed: Option<(u64, usize)>,
    scanned: usize,
    suggestion: Option<usize>,
    document: MarkdownDocument,
    code: oxideterm_gpui_markdown::highlight::CodeWindows,
    layout: oxideterm_gpui_markdown::layout::MarkdownMeasurements,
    top: Rc<std::cell::Cell<Option<f32>>>,
    worker: Option<gpui::Task<()>>,
}

impl TranscriptMarkdown {
    fn begin(&mut self, conversation: Option<&str>) {
        if self.conversation.as_deref() != conversation {
            self.conversation = conversation.map(str::to_owned);
            self.groups.clear();
            self.entries.clear();
            self.cards.clear();
        }
        // List measurement can visit an overscan row before the next paint.
        self.entries
            .retain(|_, entry| entry.seen.saturating_add(1) >= self.frame);
        self.cards
            .retain(|_, (seen, _, _)| seen.saturating_add(1) >= self.frame);
        self.groups
            .retain(|_, (seen, _, _)| seen.saturating_add(1) >= self.frame);
        self.frame = self.frame.wrapping_add(1);
    }
}

impl MarkdownSegment {
    fn visible<'a>(&mut self, source: &'a str) -> &'a str {
        // A delimiter can start in the previous delivery and finish in this one.
        let start = self
            .scanned
            .saturating_sub("<suggestions>".len())
            .min(source.len());
        let start = source.floor_char_boundary(start);
        if self.suggestion.is_none() {
            self.suggestion = source[start..].find("<suggestions>").map(|i| i + start);
        }
        self.scanned = source.len();
        if let Some(i) = self.suggestion {
            let tail = &source[i..];
            if oxideterm_ai::ai_visible_suggestion_content(tail).is_empty() {
                return source[..i].trim_end();
            }
        }
        source
    }
}

impl AiAssistantSidebarView {
    fn cached_ai_markdown_document(
        &self,
        key: &str,
        owner: &str,
        source: &str,
        streaming: bool,
        main: bool,
        opts: &mut MarkdownOptions,
        cx: &Context<Self>,
    ) -> (
        MarkdownDocument,
        oxideterm_gpui_markdown::layout::MarkdownMeasurements,
        Rc<std::cell::Cell<Option<f32>>>,
    ) {
        let ai = self.state.read(cx);
        let versions = ai.chat_ui().message_signature_cache.borrow();
        let (stable, version) = if main {
            (
                versions.version(owner, false),
                versions.version(owner, streaming),
            )
        } else {
            // Auxiliary transcripts have independent revision domains.
            let stamp = selectable_text_id("aux-md", source);
            (stamp, stamp)
        };
        let mut cache = self.markdown.borrow_mut();
        let frame = cache.frame;
        let entry = cache
            .entries
            .entry(key.to_owned())
            .or_insert_with(|| MarkdownSegment {
                seen: frame,
                stable,
                parsed: None,
                scanned: 0,
                suggestion: None,
                document: MarkdownDocument {
                    blocks: Default::default(),
                    footnotes: Default::default(),
                },
                code: Default::default(),
                layout: Default::default(),
                top: Default::default(),
                worker: None,
            });
        entry.seen = frame;
        if entry.stable != stable || entry.scanned > source.len() {
            entry.stable = stable;
            entry.scanned = 0;
            entry.code = Default::default();
            entry.suggestion = None;
            entry.worker = None;
            entry.parsed = None;
        }
        let text = entry.visible(source);
        let stamp = (version, text.len());
        if entry.parsed != Some(stamp) && entry.worker.is_none() {
            if streaming && entry.parsed.is_some() {
                let text = text.to_owned();
                let key = key.to_owned();
                let owner = owner.to_owned();
                entry.worker = Some(cx.spawn(async move |weak, cx| {
                    let doc = cx
                        .background_executor()
                        .spawn(async move { markdown_parser::parse(&text) })
                        .await;
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(32))
                        .await;
                    let _ = weak.update(cx, |view, cx| {
                        let mut cache = view.markdown.borrow_mut();
                        if let Some(current) =
                            cache.entries.get_mut(&key).filter(|e| e.stable == stable)
                        {
                            current.worker = None;
                            current.document = doc;
                            current.parsed = Some(stamp);
                            drop(cache);
                            // The last parse may finish after the last stream notification.
                            if let Some(&i) =
                                view.rows.as_ref().and_then(|r| r.positions.get(&owner))
                            {
                                view.state
                                    .read(cx)
                                    .chat_ui()
                                    .message_list_state
                                    .remeasure_items(i..i + 1);
                            }
                            view.body.update(cx, |_, cx| cx.notify());
                        }
                    });
                }));
            } else {
                entry.document = markdown_parser::parse(text);
                entry.parsed = Some(stamp);
            }
        }
        entry.code.revision = entry.parsed.map_or(0, |(version, _)| version);
        opts.code_windows = Some(entry.code.clone());
        (
            entry.document.clone(),
            entry.layout.clone(),
            entry.top.clone(),
        )
    }
}

pub fn time_label(timestamp_ms: i64, today_label: &str, yesterday_label: &str) -> String {
    use chrono::{Local, TimeZone};

    Local
        .timestamp_millis_opt(timestamp_ms)
        .single()
        .map(|time| {
            format_local_time_label(
                time.naive_local(),
                Local::now().naive_local(),
                today_label,
                yesterday_label,
            )
        })
        .unwrap_or_else(|| "--:--".to_string())
}

fn format_local_time_label(
    time: chrono::NaiveDateTime,
    now: chrono::NaiveDateTime,
    today_label: &str,
    yesterday_label: &str,
) -> String {
    use chrono::Datelike;

    let clock = time.format("%H:%M");
    match now.date().signed_duration_since(time.date()).num_days() {
        0 => format!("{today_label} {clock}"),
        1 => format!("{yesterday_label} {clock}"),
        _ if time.year() == now.year() => time.format("%m-%d %H:%M").to_string(),
        _ => time.format("%Y-%m-%d %H:%M").to_string(),
    }
}

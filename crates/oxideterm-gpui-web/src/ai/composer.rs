//! A browser IME commits text independently of keydown. Let the shared editor own the draft
//! selection and composition; publish only committed buffer edits to the chat state.
use super::*;
use gpui::EntityInputHandler;
use oxideterm_gpui_ai::state::sidebar_keys::{AiChatPromptKeyAction, ai_chat_prompt_key_action};
use oxideterm_gpui_editor::{EditorContextMenuLabels, EditorPresentation, TextEditorView};
use std::{cell::Cell, ops::Range};

pub(crate) struct Composer {
    kind: AiEditorKind,
    state: Entity<AiWorkspaceEntity>,
    editor: Entity<TextEditorView>,
    version: u64,
    conversation: Option<String>,
    text: Zeroizing<String>,
    width: f32,
    env: Rc<RefCell<(ThemeTokens, I18n, SharedString)>>,
    _buffer: Subscription,
    _state_observer: Subscription,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    blur: Option<Subscription>,
    dragging: bool,
    send: WeakEntity<Assistant>,
}

impl Composer {
    pub(super) fn new(
        kind: AiEditorKind,
        state: Entity<AiWorkspaceEntity>,
        env: Rc<RefCell<(ThemeTokens, I18n, SharedString)>>,
        send: WeakEntity<Assistant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let snapshot = state.read(cx);
        let (id, draft) = Self::source(kind, snapshot);
        let conversation = id.clone();
        let text = Zeroizing::new(draft.clone());
        let (editor, subscription) = Self::new_editor(&text, &env, cx);
        let version = editor.read(cx).buffer().version();
        // The message is loaded asynchronously. Observe before the first edit
        // so the new focus handle exists before the list measures its row.
        let observer = cx.observe_in(&state, window, |this, _, w, cx| this.sync(w, cx));
        Self {
            bounds: Default::default(),
            blur: None,
            dragging: false,
            kind,
            state,
            editor,
            version,
            conversation,
            text,
            width: 320.,
            env,
            _buffer: subscription,
            _state_observer: observer,
            send,
        }
    }

    fn configure(
        editor: &mut TextEditorView,
        env: &(ThemeTokens, I18n, SharedString),
        cx: &mut Context<TextEditorView>,
    ) {
        let (tokens, i, font) = env;
        editor.set_presentation(EditorPresentation::Inline, cx);
        editor.set_context_menu_labels(EditorContextMenuLabels {
            copy: i.t("menu.copy"),
            cut: i.t("fileManager.cut"),
            paste: i.t("menu.paste"),
            select_all: i.t("fileManager.selectAll"),
        });
        editor.apply_runtime_settings(
            tokens,
            font.to_string(),
            AI_EDITOR_TEXT_SIZE,
            AI_EDITOR_LINE_HEIGHT / AI_EDITOR_TEXT_SIZE,
            true,
            false,
            cx,
        );
    }

    fn new_editor(
        text: &str,
        env: &RefCell<(ThemeTokens, I18n, SharedString)>,
        cx: &mut Context<Self>,
    ) -> (Entity<TextEditorView>, Subscription) {
        let editor = cx.new(|cx| {
            let mut e = TextEditorView::new_verbatim(text.to_owned(), &env.borrow().0, cx);
            Self::configure(&mut e, &env.borrow(), cx);
            e.move_cursor_to_document_end(cx);
            e
        });
        let subscription = cx.observe(&editor, |this, _, cx| {
            this.commit(cx);
            cx.notify();
        });
        (editor, subscription)
    }

    fn source(kind: AiEditorKind, s: &AiWorkspaceEntity) -> (&Option<String>, &String) {
        match kind {
            AiEditorKind::Composer => (
                &s.conversation_state().active_conversation_id,
                &s.chat_ui().draft,
            ),
            AiEditorKind::MessageEdit => (
                &s.chat_ui().editing_message_id,
                &s.chat_ui().editing_message_draft,
            ),
        }
    }

    fn commit(&mut self, cx: &mut Context<Self>) {
        let buffer = self.editor.read(cx).buffer();
        if self.version == buffer.version() {
            return;
        }
        self.version = buffer.version();
        self.text = Zeroizing::new(buffer.text());
        if Self::source(self.kind, self.state.read(cx)).0 != &self.conversation {
            return;
        }
        self.state.update(cx, |s, cx| {
            match self.kind {
                AiEditorKind::Composer => s.set_chat_draft(self.text.to_string()),
                AiEditorKind::MessageEdit => {
                    let end = s.chat_ui().editing_message_draft.encode_utf16().count();
                    s.replace_message_edit(Some(0..end), &self.text);
                }
            }
            cx.notify();
        });
    }

    fn sync(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let ai = self.state.read(cx);
        let (id, next) = Self::source(self.kind, ai);
        let switch = &self.conversation != id;
        if !switch && self.text.as_str() == next {
            return;
        }
        self.conversation = id.clone();
        self.text = Zeroizing::new(next.clone());
        if switch || self.text.is_empty() {
            // A submitted draft or another conversation needs a fresh undo history.
            self.blur = None;
            self.dragging = false;
            let focused = self.focus_handle(cx).is_focused(w);
            (self.editor, self._buffer) = Self::new_editor(&self.text, &self.env, cx);
            if (focused && self.kind == AiEditorKind::Composer)
                || (self.kind == AiEditorKind::MessageEdit && self.conversation.is_some())
            {
                w.focus(&self.focus_handle(cx), cx);
            }
        } else {
            self.editor.update(cx, |e, cx| {
                e.replace_text_external(self.text.to_string(), cx);
                e.move_cursor_to_document_end(cx);
            });
        }
        self.version = self.editor.read(cx).buffer().version();
        cx.notify();
    }

    pub(super) fn appearance(&self, cx: &mut Context<Self>) {
        self.editor
            .update(cx, |e, cx| Self::configure(e, &self.env.borrow(), cx));
        cx.notify();
    }

    pub(super) fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            cx.notify();
        }
    }

    pub(crate) fn handle_prompt_key(
        &mut self,
        event: &KeyDownEvent,
        submit: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        if self
            .editor
            .update(cx, |e, cx| e.marked_text_range(w, cx).is_some())
        {
            // An IME confirmation must neither insert a newline nor submit the draft.
            if matches!(key.key.as_str(), "enter" | "escape") {
                cx.stop_propagation();
            }
            return;
        }
        let action = match self.kind {
            AiEditorKind::Composer => ai_chat_prompt_key_action(key, submit, false, false),
            AiEditorKind::MessageEdit if !key.modifiers.platform => match key.key.as_str() {
                "escape" => {
                    self.state
                        .update(cx, |state, cx| state.cancel_message_edit(cx));
                    cx.stop_propagation();
                    w.prevent_default();
                    return;
                }
                "enter" if key.modifiers.shift => Some(AiChatPromptKeyAction::Newline),
                "enter" => Some(AiChatPromptKeyAction::Submit),
                _ => None,
            },
            _ => None,
        };
        match action {
            Some(AiChatPromptKeyAction::Newline) => {
                self.editor.update(cx, |e, cx| e.insert_text("\n", cx))
            }
            Some(AiChatPromptKeyAction::Submit) => {
                self.commit(cx);
                let _ = self.send.update(cx, |a, cx| match self.kind {
                    AiEditorKind::Composer => a.send(cx),
                    AiEditorKind::MessageEdit => a.start_turn(Turn::Edit, cx),
                });
            }
            _ => return,
        }
        cx.stop_propagation();
        w.prevent_default();
    }

    fn text_width(&self) -> f32 {
        self.kind.text_width(
            self.width,
            self.bounds.get().map(|b| f32::from(b.size.width)),
        )
    }

    fn scroll_y(&self, cx: &App) -> Pixels {
        match self.kind {
            AiEditorKind::Composer => px(0.),
            AiEditorKind::MessageEdit => {
                self.state
                    .read(cx)
                    .chat_ui()
                    .editing_message_scroll
                    .offset()
                    .y
            }
        }
    }

    fn offset(&self, position: Point<Pixels>, w: &Window, cx: &App) -> Option<usize> {
        let bounds = self.bounds.get()?;
        let (tokens, _, font) = &*self.env.borrow();
        let lines =
            self.kind
                .visual_lines(&self.text, self.text_width(), tokens, || font.clone(), cx);
        let row = ((position.y - bounds.top() - self.scroll_y(cx)) / px(AI_EDITOR_LINE_HEIGHT))
            .floor() as usize;
        let line = lines.get(row).or_else(|| lines.last())?;
        Some(line.offset_at_x(position.x - bounds.left(), gpui::font(font.clone()), w))
    }

    fn pointer(&mut self, input: AiEditorInput, w: &mut Window, cx: &mut Context<Self>) {
        let (position, extend, clicks) = match input {
            AiEditorInput::PointerDown(e) => {
                w.focus(&self.focus_handle(cx), cx);
                w.request_virtual_keyboard();
                self.dragging = e.click_count <= 1;
                (e.position, e.modifiers.shift, e.click_count)
            }
            AiEditorInput::Drag(e) => {
                self.dragging &= e.pressed_button == Some(MouseButton::Left);
                if !self.dragging {
                    return;
                }
                (e.position, true, 1)
            }
        };
        if let Some(offset) = self.offset(position, w, cx) {
            self.editor
                .update(cx, |e, cx| e.select_inline(offset, extend, clicks, cx));
        }
    }

    fn preedit(&self, w: &mut Window, cx: &mut Context<Self>) -> Option<String> {
        self.editor.update(cx, |e, cx| {
            e.marked_text_range(w, cx)?;
            e.text_for_range(0..usize::MAX, &mut None, w, cx)
        })
    }
}

impl Focusable for Composer {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.editor.focus_handle(cx)
    }
}

impl Render for Composer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.focus_handle(cx);
        if self.blur.is_none() {
            self.blur = Some(cx.on_blur(&focus, w, |this, w, cx| {
                this.dragging = false;
                this.editor
                    .update(cx, |editor, cx| editor.blur_inline_input(w, cx));
                this.state.update(cx, |s, cx| {
                    match this.kind {
                        AiEditorKind::Composer => s.blur_chat_input(false),
                        AiEditorKind::MessageEdit => s.blur_message_edit(),
                    }
                    cx.notify();
                });
                cx.notify();
            }));
        }
        let focused = focus.is_focused(w);
        let (selected, marked) = self.editor.update(cx, |e, cx| {
            (
                e.selected_text_range(false, w, cx),
                e.marked_text_range(w, cx),
            )
        });
        let composed_text = self.preedit(w, cx);
        let (tokens, i18n, font) = self.env.borrow().clone();
        let owner = cx.entity();
        let frame = AiEditorFrame {
            tokens,
            i18n,
            font,
            width: self.text_width(),
            anchor: TextInputAnchorId(owner.entity_id().as_u64()),
            // Demo responses and the provider setup prompt are both available without a model.
            model_selected: true,
            marked_range: marked,
            active_offset: selected.as_ref().map(|s| {
                if s.reversed {
                    s.range.start
                } else {
                    s.range.end
                }
            }),
            selected_range: selected.filter(|_| focused).map(|s| s.range),
            composed_text,
            caret_visible: focused && self.editor.read(cx).inline_caret_visible(),
        };
        let bounds = self.bounds.clone();
        let editing = self.kind == AiEditorKind::MessageEdit;
        let id = owner.entity_id();
        let field = AiEditorView::render_field(
            self.kind,
            &self.state,
            frame,
            Self::pointer,
            move |a, w, cx| {
                let previous = bounds.replace(Some(a.bounds));
                if editing && previous.map(|b| b.size.width) != Some(a.bounds.size.width) {
                    w.defer(cx, move |_, cx| App::notify(cx, id));
                }
            },
            cx,
        );
        let content = self.editor.update(cx, |e, cx| e.inline_input(field, w, cx));
        content.when(focused, |content| {
            content.child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, w, cx| {
                        w.handle_input(&focus, ElementInputHandler::new(bounds, owner), cx);
                    },
                )
                .absolute()
                .inset_0(),
            )
        })
    }
}

impl EntityInputHandler for Composer {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        self.editor
            .update(cx, |e, cx| e.text_for_range(range, adjusted, w, cx))
    }
    fn selected_text_range(
        &mut self,
        ignore: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.editor
            .update(cx, |e, cx| e.selected_text_range(ignore, w, cx))
    }
    fn marked_text_range(&self, w: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.editor.update(cx, |e, cx| e.marked_text_range(w, cx))
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.unmark_text(w, cx));
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor
            .update(cx, |e, cx| e.replace_text_in_range(range, text, w, cx));
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.editor.update(cx, |e, cx| {
            e.replace_and_mark_text_in_range(range, text, selection, w, cx)
        });
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let preedit = self.preedit(w, cx);
        let text = preedit.as_deref().unwrap_or(&self.text);
        let (tokens, _, font) = &*self.env.borrow();
        let lines = self
            .kind
            .visual_lines(text, self.text_width(), tokens, || font.clone(), cx);
        let row = ai_input_line_index_for_offset(&lines, range.start);
        let x = lines
            .get(row)?
            .x_at_offset(range.start, gpui::font(font.clone()), w);
        let origin = point(
            bounds.left() + x,
            bounds.top() + self.scroll_y(cx) + px(row as f32 * AI_EDITOR_LINE_HEIGHT),
        );
        Some(Bounds::new(
            origin,
            size(
                px(tokens.metrics.form_caret_width),
                px(AI_EDITOR_LINE_HEIGHT),
            ),
        ))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        self.offset(point, w, cx)
    }
}

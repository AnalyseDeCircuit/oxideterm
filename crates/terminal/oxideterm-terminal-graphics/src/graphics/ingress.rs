use oxideterm_terminal_engine_core::ansi::synchronized::{
    SYNC_BEGIN, SYNC_BUFFER_SIZE as SYNC_LIMIT, SYNC_END, SYNC_UPDATE_TIMEOUT as SYNC_TIMEOUT,
};

use oxideterm_terminal_engine_core::stream::{Verbatim, string_end, utf8_continues};

const UPLOAD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(60);

// Sync replay and reconstructed controls can borrow local storage for one
// callback. The proof, when present, describes that exact terminal segment.
type OrderedEmit<'cb> =
    dyn for<'s> FnMut(TerminalGraphicsSegment<'s>, Option<Verbatim<'s>>) + 'cb;

/// Return the length through the next marker and whether it starts a frame.
/// Only a suffix shorter than one marker can straddle the input boundary.
fn sync_marker(buffer: &[u8], bytes: &[u8]) -> Option<(usize, bool)> {
    const LEN: usize = SYNC_BEGIN.len();
    let tail = &buffer[buffer.len().saturating_sub(LEN - 1)..];
    if let Some(pos) = memchr::memrchr(0x1b, tail) {
        let suffix = &tail[pos..];
        if SYNC_BEGIN.starts_with(suffix) {
            let n = suffix.len();
            if bytes.starts_with(&SYNC_BEGIN[n..]) {
                return Some((LEN - n, true));
            }
            if bytes.starts_with(&SYNC_END[n..]) {
                return Some((LEN - n, false));
            }
        }
    }
    for pos in memchr::memchr_iter(0x1b, bytes) {
        let candidate = bytes.get(pos..pos + LEN)?;
        if candidate == SYNC_BEGIN || candidate == SYNC_END {
            return Some((pos + LEN, candidate == SYNC_BEGIN));
        }
    }
    None
}

/// Leave ordinary CSI in the borrowed text span. Partial prefixes must
/// reach the state machine so the next packet can complete a sync marker.
fn terminal_span(bytes: &[u8], pending: u8, utf8: bool) -> usize {
    let mut i = 0;
    while let Some(offset) = if utf8 {
        memchr::memchr3(0x1b, 0x90, 0x9f, &bytes[i..])
    } else {
        memchr::memchr(0x1b, &bytes[i..])
    } {
        i += offset;
        if bytes[i] != 0x1b {
            if !utf8_continues(utf8_tail_pending(&bytes[..i], pending), bytes[i]) {
                return i;
            }
            i += 1;
            continue;
        }
        let suffix = &bytes[i..];
        match suffix.get(1) {
            Some(b'[') => {
                // Preserve the state machine's consumption of the first
                // mismatching byte, even when that byte is another ESC.
                let mut matched = 2;
                while matched < SYNC_BEGIN.len() && suffix.get(matched) == Some(&SYNC_BEGIN[matched]) {
                    matched += 1;
                }
                if matched == SYNC_BEGIN.len() || matched == suffix.len() {
                    return i;
                }
                i += matched;
            }
            None | Some(b']' | b'P' | b'_') => return i,
            _ => i += 1,
        }
    }
    bytes.len()
}

// C1 ST has DCS-specific semantics. Only the canonical
// seven-bit form can be passed through or decoded from the original slice.
fn complete_graphics_string(bytes: &[u8]) -> Option<&[u8]> {
    let body = match bytes {
        [0x1b, b'P' | b'_', rest @ ..] => rest,
        _ => return None,
    };
    let limit = encoded_storage_limit();
    let end = memchr::memchr3(0x18, 0x1a, 0x1b, &body[..body.len().min(limit)])?;
    if end > limit.saturating_sub(2) || !body[end..].starts_with(b"\x1b\\") {
        return None;
    }
    if memchr::memchr(0x9c, &body[..end]).is_some() {
        return None;
    }
    Some(&bytes[..end + 4])
}

struct PlacementOptions {
    cols: Option<usize>,
    rows: Option<usize>,
    source_x: u32,
    source_y: u32,
    source_width: u32,
    source_height: u32,
    z_index: i32,
}

fn terminal_image_data_from_decoded(
    id: TerminalImageId,
    protocol: TerminalImageProtocol,
    decoded: DecodedPixels,
    name: Option<String>,
) -> TerminalImageData {
    let rgba = decoded.rgba;
    let frames: Vec<TerminalImageFrame> = decoded
        .frames
        .into_iter()
        .map(|frame| TerminalImageFrame {
            memory: Some(frame.memory),
            rgba: frame.rgba,
            delay_ms_numerator: frame.delay_ms_numerator,
            delay_ms_denominator: frame.delay_ms_denominator,
            gapless: false,
        })
        .collect();
    let animation = TerminalImageAnimationState {
        running: !frames.is_empty(),
        loading: false,
        current_frame: 0,
        loop_limit: None,
        ..Default::default()
    };
    TerminalImageData {
        memory: Some(decoded.memory),
        id,
        protocol,
        version: 0,
        width: decoded.width,
        height: decoded.height,
        rgba,
        frames: frames.into(),
        animation,
        name,
    }
}

impl GraphicsIngress {
    /// Incomplete escapes and chunked uploads belong to the preceding shell.
    pub fn reset_stream(&mut self) {
        self.options.kitty_file_transmission.reset_session();
        self.clear_pending_stream();
    }

    pub fn end_stream(&mut self) {
        self.options.kitty_file_transmission.close_session();
        self.clear_pending_stream();
    }

    /// Discard partial input on screen replacement without revoking transport permissions.
    pub fn clear_pending_stream(&mut self) {
        self.state = ParserState::Ground;
        self.st_tail = Default::default();
        self.utf8_remaining = 0;
        self.kitty_chunks = None;
        self.iterm_parts = None;
        self.upload_deadline = None;
        self.sync_buffer = None;
        self.sync_deadline = None;
    }

    pub fn new(options: GraphicsOptions) -> Self {
        Self {
            options,
            utf8_wire: true,
            st_tail: Default::default(),
            state: ParserState::Ground,
            utf8_remaining: 0,
            opaque_osc: false,
            next_image_id: u64::from(u32::MAX) + 1,
            kitty_chunks: None,
            iterm_parts: None,
            kitty_images: HashMap::new(),
            kitty_numbers: HashMap::new(),
            kitty_wire_ids: HashMap::new(),
            kitty_placements: Default::default(),
            alternate_anonymous: Default::default(),
            wire_by_image: HashMap::new(),
            next_wire: [1; 2],
            number_by_image: HashMap::new(),
            placeholder_count: 0,
            dirty_rows: Default::default(),
            sixel_spare: Vec::new(),
            sixel_placements: Vec::new(),
            sixel_state: None,
            next_placement_serial: 1,
            grid_events: None,
            alternate_screen: false,
            pages: [0; 2],
            placeholder_rows: HashMap::new(),
            placeholder_rendered: RenderedPlaceholders::default(),
            placeholders_changed: false,
            placeholder_index_incomplete: false,
            image_order: Default::default(),
            storage_bytes: 0,
            sync_buffer: None,
            sync_deadline: None,
            upload_deadline: None,
        }
    }

    pub fn advance(&mut self, bytes: &[u8], cursor: GraphicsCursor) -> GraphicsAdvance {
        let mut result = GraphicsAdvance::default();
        self.advance_ordered(
            bytes,
            |segment| match segment {
                TerminalGraphicsSegment::Terminal(terminal_bytes) => {
                    result.terminal_bytes.extend_from_slice(&terminal_bytes);
                }
                TerminalGraphicsSegment::Event(event) => result.events.push(event),
            },
            || cursor,
        );
        result
    }

    pub fn advance_segments<'a, F>(
        &mut self,
        bytes: &'a [u8],
        mut cursor: F,
    ) -> Vec<TerminalGraphicsSegment<'a>>
    where
        F: FnMut() -> GraphicsCursor,
    {
        let mut segments = Vec::new();
        // Unlike live dispatch, a collected segment outlives the callback.
        // Reborrow slices of the caller's input and own replay/scratch bytes.
        self.advance_ordered(bytes, |segment| {
            segments.push(match segment {
                TerminalGraphicsSegment::Event(event) => TerminalGraphicsSegment::Event(event),
                TerminalGraphicsSegment::Terminal(std::borrow::Cow::Owned(data)) => {
                    TerminalGraphicsSegment::Terminal(data.into())
                }
                TerminalGraphicsSegment::Terminal(std::borrow::Cow::Borrowed(data)) => {
                    let offset = data.as_ptr().addr().wrapping_sub(bytes.as_ptr().addr());
                    let retained = bytes.get(offset..).and_then(|rest| rest.get(..data.len()));
                    TerminalGraphicsSegment::Terminal(match retained {
                        Some(slice) => slice.into(),
                        None => data.to_vec().into(),
                    })
                }
            });
        }, &mut cursor);
        segments
    }

    pub fn advance_with<F, C>(
        &mut self,
        bytes: &[u8],
        mut emit_terminal: F,
        mut cursor: C,
    ) -> Vec<TerminalGraphicsEvent>
    where
        F: FnMut(&[u8]),
        C: FnMut() -> GraphicsCursor,
    {
        let mut events = Vec::new();
        self.advance_ordered(
            bytes,
            |segment| match segment {
                TerminalGraphicsSegment::Terminal(terminal_bytes) => emit_terminal(&terminal_bytes),
                TerminalGraphicsSegment::Event(event) => events.push(event),
            },
            &mut cursor,
        );

        events
    }

    pub fn advance_ordered<F, C>(&mut self, bytes: &[u8], mut emit: F, mut cursor: C)
    where
        F: FnMut(TerminalGraphicsSegment<'_>),
        C: FnMut() -> GraphicsCursor,
    {
        self.advance_ordered_inner(bytes, &mut |segment, _| emit(segment), &mut || cursor().into(), false, false);
    }

    /// Local echo shares placements but must never complete a peer escape or
    /// become part of a delayed peer frame subsequently sent to a recorder.
    pub fn advance_local<C: Into<GraphicsContext>>(
        &mut self, bytes: &[u8], emit: &mut OrderedEmit<'_>, mut cursor: impl FnMut() -> C,
    ) {
        let state = std::mem::replace(&mut self.state, ParserState::Ground);
        let remaining = std::mem::take(&mut self.utf8_remaining);
        let st_tail = std::mem::take(&mut self.st_tail);
        let chunks = self.kitty_chunks.take();
        let iterm = self.iterm_parts.take();
        let opaque = std::mem::take(&mut self.opaque_osc);
        let upload = self.upload_deadline.take();
        let frame = self.sync_buffer.take();
        let deadline = self.sync_deadline.take();
        self.advance_ordered_inner(bytes, emit, &mut || cursor().into(), false, false);
        self.commit_synchronized(emit, &mut cursor);
        self.state = state;
        self.utf8_remaining = remaining;
        self.st_tail = st_tail;
        self.kitty_chunks = chunks;
        self.iterm_parts = iterm;
        self.opaque_osc = opaque;
        self.upload_deadline = upload;
        self.sync_buffer = frame;
        self.sync_deadline = deadline;
    }

    /// A complete UTF-8 block with no graphics or sync introducers leaves
    /// Ground unchanged. Never bypass a continuation held by this stream.
    pub fn accepts_prescanned_text(&self) -> bool {
        self.sync_buffer.is_none() && self.utf8_remaining == 0 && matches!(self.state, ParserState::Ground)
    }

    /// Advance the ingress state for a verbatim text chunk without touching the grid.
    /// On success the caller must apply queued grid changes before and after parsing it.
    pub fn prepare_verbatim<'a>(
        &mut self, bytes: &'a [u8],
    ) -> Option<oxideterm_terminal_engine_core::stream::Verbatim<'a>> {
        if self.sync_buffer.is_some() || bytes.is_empty() || !matches!(self.state, ParserState::Ground) {
            return None;
        }
        let proof = oxideterm_terminal_engine_core::stream::Verbatim::scan(bytes, |i| {
            if !self.options.enabled {
                return false;
            }
            if bytes[i] != 0x1b {
                return self.utf8_wire
                    && !utf8_continues(utf8_tail_pending(&bytes[..i], self.utf8_remaining), bytes[i]);
            }
            let suffix = &bytes[i..];
            match suffix.get(1) {
                Some(b'P' | b'_') => true,
                Some(b'[') => suffix.starts_with(SYNC_BEGIN) || SYNC_BEGIN.starts_with(suffix),
                _ => false,
            }
        })?;
        self.utf8_remaining = utf8_tail_pending(bytes, self.utf8_remaining);
        Some(proof)
    }

    /// Synchronized frames must remain under one guard, including split markers.
    pub fn can_release_grid(&self, bytes: &[u8]) -> bool {
        self.options.enabled
            && self.sync_buffer.is_none()
            && !matches!(self.state, ParserState::SyncStart(_) | ParserState::Esc)
            && sync_marker(&[], bytes).is_none()
    }

    /// A failed preflight left the stream untouched; resume ordered parsing
    /// directly rather than running the same probe again under the grid lock.
    pub fn advance_after_probe<C: Into<GraphicsContext>>(
        &mut self,
        bytes: &[u8],
        emit: &mut OrderedEmit<'_>,
        mut cursor: impl FnMut() -> C,
    ) {
        self.advance_ordered_inner(bytes, emit, &mut || cursor().into(), true, false);
    }

    fn advance_ordered_inner(
        &mut self,
        mut bytes: &[u8],
        emit: &mut OrderedEmit<'_>,
        cursor: &mut dyn FnMut() -> GraphicsContext,
        probed: bool,
        replaying: bool,
    ) {
        self.emit_grid_changes(emit);
        if !self.options.enabled {
            emit(TerminalGraphicsSegment::Terminal(bytes.into()), None);
            return;
        }

        self.expire_upload();
        if self.st_tail.pending() {
            let Some((prefix, len)) = self.st_tail.resume(&mut bytes) else { return };
            self.advance_ordered_inner(&prefix[..len], emit, cursor, true, replaying);
        }
        if self.sync_deadline.is_some_and(|deadline| deadline <= web_time::Instant::now()) {
            self.commit_synchronized(emit, cursor);
        }

        if !probed && let Some(proof) = self.prepare_verbatim(bytes) {
            emit(TerminalGraphicsSegment::Terminal(bytes.into()), Some(proof));
            if self.grid_events.is_some() {
                let _ = cursor();
            }
            self.emit_grid_changes(emit);
            return;
        }

        let mut result = GraphicsAdvance::default();
        let mut index = 0;
        while index < bytes.len() {
            if let Some(buffer) = &mut self.sync_buffer {
                // Never inspect beyond the capacity boundary. A marker ending
                // exactly at the limit wins, as it did in the byte loop.
                let available = (SYNC_LIMIT - buffer.len()).min(bytes.len() - index);
                let chunk = &bytes[index..index + available];
                if let Some((through, begin)) = sync_marker(buffer, chunk) {
                    if begin {
                        // Keep the ESC boundary: on replay it cancels any partial string.
                        buffer.extend_from_slice(&chunk[..through]);
                    } else if through >= SYNC_BEGIN.len() {
                        buffer.extend_from_slice(&chunk[..through - SYNC_BEGIN.len()]);
                    } else {
                        let retained = buffer.len() - (SYNC_BEGIN.len() - through);
                        buffer.truncate(retained);
                    }
                    index += through;
                    if begin && buffer.len() < SYNC_LIMIT {
                        self.sync_deadline = Some(web_time::Instant::now() + SYNC_TIMEOUT);
                    } else {
                        self.commit_synchronized(emit, cursor);
                        self.cancel_partial(emit);
                    }
                } else {
                    buffer.extend_from_slice(chunk);
                    index += available;
                    if buffer.len() == SYNC_LIMIT {
                        self.commit_synchronized(emit, cursor);
                    }
                }
                continue;
            }
            // A non-graphic string streams into the core; a rejected string
            // uses the same framing without retaining or delivering its data.
            if let ParserState::Forward(pending) | ParserState::DiscardString { pending, .. } = self.state {
                let forward = matches!(self.state, ParserState::Forward(_));
                let osc = matches!(self.state, ParserState::DiscardString { osc: true, .. });
                let tail = &bytes[index..];
                let mut end = memchr::memchr3(0x18, 0x1a, 0x1b, tail).unwrap_or(tail.len());
                if osc {
                    end = memchr::memchr(7, &tail[..end]).unwrap_or(end);
                }
                if self.utf8_wire && cursor().c1 {
                    end = string_end(tail, end, pending, cursor().legacy, &mut self.st_tail);
                    if self.st_tail.pending() {
                        if forward && end != 0 {
                            emit(TerminalGraphicsSegment::Terminal(tail[..end].into()), None);
                        }
                        let pending = utf8_tail_pending(&tail[..end], pending);
                        self.state = if forward { ParserState::Forward(pending) }
                            else { ParserState::DiscardString { osc, pending } };
                        break;
                    }
                }
                let escape = tail.get(end) == Some(&0x1b);
                let len = end + usize::from(end < tail.len() && !escape);
                if forward && len > 0 {
                    emit(TerminalGraphicsSegment::Terminal(tail[..len].into()), None);
                } else if osc && tail.get(end) == Some(&0x1a) && cursor().substitute {
                    emit(TerminalGraphicsSegment::Terminal(tail[end..=end].into()), None);
                }
                self.state = if escape {
                    if forward { ParserState::ForwardEsc } else { ParserState::DiscardEsc }
                } else if end == tail.len() {
                    let pending = utf8_tail_pending(tail, pending);
                    if forward { ParserState::Forward(pending) } else { ParserState::DiscardString { osc, pending } }
                } else {
                    ParserState::Ground
                };
                index += len + usize::from(escape);
                continue;
            }
            if matches!(self.state, ParserState::Osc(_) | ParserState::Dcs(_))
                || matches!(&self.state, ParserState::Apc(data) if !data.is_empty())
            {
                let remaining = encoded_storage_limit()
                    .saturating_sub(2)
                    .saturating_sub(parser_state_len(&self.state));
                let run = &bytes[index..index + remaining.min(bytes.len() - index)];
                let osc = matches!(self.state, ParserState::Osc(_));
                let data = match &mut self.state {
                    ParserState::Osc(data) => &mut **data,
                    ParserState::Apc(data) | ParserState::Dcs(data) => data,
                    _ => unreachable!(),
                };
                let mut end = memchr::memchr3(0x18, 0x1a, 0x1b, run).unwrap_or(run.len());
                if osc {
                    end = memchr::memchr(7, &run[..end]).unwrap_or(end);
                }
                let len = if self.utf8_wire && cursor().c1 && !(osc && self.opaque_osc) {
                    if osc && !cursor().legacy {
                        raw_st(&run[..end], utf8_tail_pending(data, 0)).unwrap_or(end)
                    } else {
                        string_end(&bytes[index..], end, utf8_tail_pending(data, 0), cursor().legacy, &mut self.st_tail)
                    }
                } else { end };
                if self.st_tail.pending() && len == 0 { break; }
                if len != 0 {
                    // Check the header once, before a malformed command can
                    // allocate an image-sized buffer. The leading G is not a field.
                    if !osc && data.first() == Some(&b'G')
                        && data.len() <= KITTY_HEADER_LIMIT + 1
                        && data.len() + len > KITTY_HEADER_LIMIT + 1
                        && !data.contains(&b';')
                        && !run[..KITTY_HEADER_LIMIT + 2 - data.len()].contains(&b';')
                    {
                        self.kitty_chunks = None;
                        self.state = ParserState::DiscardString {
                            osc: false, pending: utf8_tail_pending(&run[..len], 0),
                        };
                        index += len;
                        emit(TerminalGraphicsSegment::Event(TerminalGraphicsEvent::Error(
                            GraphicsError::InvalidCommand.to_string(),
                        )), None);
                        if self.st_tail.pending() { break; }
                        continue;
                    }
                    data.extend_from_slice(&run[..len]);
                    if self.st_tail.pending() { break; }
                    index += len;
                    continue;
                }
            }
            if matches!(self.state, ParserState::Ground) {
                let remaining = &bytes[index..];
                let len = terminal_span(remaining, self.utf8_remaining, self.utf8_wire);
                if len != 0 {
                    emit(TerminalGraphicsSegment::Terminal(remaining[..len].into()), None);
                    index += len;
                }
                if len == remaining.len() {
                    self.utf8_remaining = utf8_tail_pending(remaining, self.utf8_remaining);
                    break;
                }
                self.utf8_remaining = 0;
                let tail = &bytes[index..];
                // Without a live DEC mode, a trailing ESC needs no cursor
                // sample until we know that the next packet contains an image.
                if tail == [0x1b] && self.grid_events.is_none() {
                    self.state = ParserState::Esc;
                    break;
                }
                let context = cursor();
                if context.vt52 || (tail[0] != 0x1b && !context.c1) {
                    let n = if tail[0] == 0x1b { tail.len().min(2) } else { 1 };
                    emit(TerminalGraphicsSegment::Terminal(tail[..n].into()), None);
                    index += n;
                    continue;
                }
                if let Some(wire) = complete_graphics_string(tail) {
                    self.emit_grid_changes(emit);
                    let data = &wire[2..wire.len() - 2];
                    if wire[1] == b'P' && self.options.sixel && looks_like_sixel(data) {
                        self.emit_sixel(wire, context.cursor, &mut result);
                    } else if wire[1] == b'_' && self.options.kitty && data.starts_with(b"G") {
                        self.dispatch_kitty(&data[1..], context.cursor, &mut result);
                    } else {
                        emit(TerminalGraphicsSegment::Terminal(wire.into()), None);
                    }
                    index += wire.len();
                    self.emit_result(&mut result, emit);
                    continue;
                }
                if let Some(frame) = Verbatim::scan_osc(tail)
                    && !(context.legacy && context.c1 && self.utf8_wire && frame.bytes().contains(&0x9c))
                    && let Some(payload) = frame.osc_payload()
                    && payload.len() <= encoded_storage_limit().saturating_sub(2)
                {
                    self.emit_grid_changes(emit);
                    self.dispatch_osc(frame, payload, emit, cursor, &mut result);
                    index += frame.bytes().len();
                    self.emit_result(&mut result, emit);
                    continue;
                }
            }

            if matches!(
                (&self.state, bytes[index]),
                (
                    ParserState::DcsEsc(_) | ParserState::ApcEsc(_) | ParserState::OscEsc(_),
                    b'\\'
                ) | (ParserState::Dcs(_) | ParserState::Osc(_) | ParserState::Apc(_), 0x9c)
                    | (ParserState::Osc(_), 0x07)
            ) {
                // Apply the preceding grid changes before the command creates new
                // resources. A queued reset must never erase that command's anchors.
                let _ = cursor();
                self.emit_grid_changes(emit);
            }
            self.advance_byte(bytes[index], cursor, &mut result, emit, replaying);
            self.emit_result(&mut result, emit);
            index += 1;
        }

        if !bytes.is_empty() && matches!(self.state, ParserState::Apc(_) | ParserState::ApcEsc(_)) {
            self.upload_deadline = Some(web_time::Instant::now() + UPLOAD_TIMEOUT);
        } else if self.kitty_chunks.is_none() && !matches!(self.state, ParserState::Apc(_) | ParserState::ApcEsc(_)) {
            self.upload_deadline = None;
        }

        if self.grid_events.is_some() {
            // The final text segment can change placeholders without another graphics command.
            let _ = cursor();
        }
        self.emit_grid_changes(emit);
    }

    fn emit_result(&mut self, result: &mut GraphicsAdvance, emit: &mut OrderedEmit<'_>) {
        if !result.terminal_bytes.is_empty() {
            emit(TerminalGraphicsSegment::Terminal(result.terminal_bytes.as_slice().into()), None);
            result.terminal_bytes.clear();
        }
        if result.events.is_empty() {
            return;
        }
        // Apply the complete command before eviction so a removed image
        // cannot be placed again by another event from the same command.
        for event in result.events.drain(..) {
            self.account_image_event(&event);
            emit(TerminalGraphicsSegment::Event(event), None);
        }
        for id in self.evict_images_over_budget() {
            emit(TerminalGraphicsSegment::Event(TerminalGraphicsEvent::Delete { id: Some(id) }), None);
        }
        self.cascade_missing_parents(&mut result.events);
        for event in result.events.drain(..) {
            self.account_image_event(&event);
            emit(TerminalGraphicsSegment::Event(event), None);
        }
    }

    pub fn options(&self) -> &GraphicsOptions {
        &self.options
    }

    pub fn set_limits(&mut self, limits: GraphicsLimits) -> Vec<TerminalGraphicsEvent> {
        let shrink_pixels = limits.pixel_limit < self.options.pixel_limit;
        let shrink_storage = limits.storage_limit_mb < self.options.storage_limit_mb;
        self.options.set_limits(limits);
        if shrink_storage || shrink_pixels {
            self.iterm_parts = None;
        }
        if !shrink_pixels && !shrink_storage {
            return Vec::new();
        }
        if limits.storage_limit_mb == 0 {
            // Retain the header until the final chunk so the reply uses the original ID.
            if let Some(chunks) = &mut self.kitty_chunks {
                chunks.decoded = None;
            }
            if self.image_order.len() == 0 {
                return Vec::new();
            }
            let clear = TerminalGraphicsEvent::Delete { id: None };
            self.account_image_event(&clear);
            return vec![clear];
        }
        let mut events = Vec::new();
        if shrink_pixels {
            let oversized: Vec<_> = self.image_order.by_id.iter()
                .filter_map(|(&id, &(_, _, pixels))| (pixels > limits.pixel_limit as usize).then_some(id))
                .collect();
            for id in oversized {
                let delete = TerminalGraphicsEvent::Delete { id: Some(id) };
                self.account_image_event(&delete);
                events.push(delete);
            }
        }
        for id in self.evict_images_over_budget() {
            events.push(TerminalGraphicsEvent::Delete { id: Some(id) });
        }
        self.cascade_missing_parents(&mut events);
        events
    }

    pub fn set_utf8_wire(&mut self, utf8: bool) {
        self.utf8_wire = utf8;
    }

    pub fn sync_deadline(&self) -> Option<web_time::Instant> {
        self.sync_deadline.into_iter().chain(self.upload_deadline)
            .chain(self.iterm_parts.as_ref().map(|(_, deadline)| *deadline)).min()
    }

    pub fn expire_upload(&mut self) -> bool {
        if self.upload_deadline.is_none() && self.iterm_parts.is_none() { return false; }
        let now = web_time::Instant::now();
        let retired = self.iterm_parts.take_if(|(_, deadline)| *deadline <= now).is_some();
        if !self.upload_deadline.is_some_and(|d| d <= now) {
            return retired;
        }
        self.upload_deadline = None;
        self.kitty_chunks = None;
        // Do not expose the remainder of a timed-out payload as shell input.
        match &self.state {
            ParserState::Apc(data) => {
                self.state = ParserState::DiscardString { osc: false, pending: utf8_tail_pending(data, 0) };
            }
            ParserState::ApcEsc(_) => self.state = ParserState::DiscardEsc,
            _ => (),
        }
        true
    }

    fn account_image_event(&mut self, event: &TerminalGraphicsEvent) {
        match event {
            TerminalGraphicsEvent::DeletePlacement { serial } => {
                if let Some(grid) = &self.grid_events {
                    grid.set_anchor(false, *serial, None);
                    grid.set_anchor(true, *serial, None);
                }
            }
            TerminalGraphicsEvent::ImageReady(image)
            | TerminalGraphicsEvent::ImageUpdated(image) => {
                // All decoded animation frames use the full image canvas.
                let bytes = image.rgba.len().saturating_mul(image.frames.len().max(1));
                self.storage_bytes -= self.image_order.update(
                    image.id,
                    bytes,
                    image.rgba.len() / 4,
                    matches!(event, TerminalGraphicsEvent::ImageReady(_)),
                );
                self.storage_bytes += bytes;
                if image.protocol == TerminalImageProtocol::Kitty {
                    self.kitty_placements.changed.insert(image.id);
                }
            }
            TerminalGraphicsEvent::Delete { id: Some(id) } => {
                self.storage_bytes -= self.image_order.remove(*id);
                self.forget_image(*id);
            }
            TerminalGraphicsEvent::Delete { id: None } => {
                if let Some(grid) = &self.grid_events {
                    for p in &self.sixel_placements {
                        grid.set_anchor(p.alternate_screen, p.sixel.as_ref().unwrap().serial, None);
                    }
                }
                self.sixel_placements.clear();
                self.track_sixel_screens();
                self.image_order.clear();
                self.clear_image_indexes();
                self.storage_bytes = 0;
                self.kitty_images.clear();
                self.kitty_placements.clear();
                self.kitty_numbers.clear();
                self.kitty_wire_ids.clear();
            }
            _ => {}
        }
    }

    fn clear_image_indexes(&mut self) {
        self.next_wire = [1; 2];
        self.alternate_anonymous.clear();
        self.number_by_image.clear();
        self.wire_by_image.clear();
        self.placeholder_rendered.clear();
        self.dirty_rows.clear();
        self.placeholder_count = self.placeholder_rows.values().map(Vec::len).sum();
    }
    fn forget_image(&mut self, id: TerminalImageId) {
        self.kitty_images.remove(&id);
        if let Some((screen, wire)) = self.wire_by_image.remove(&id) {
            self.kitty_wire_ids.remove(&(screen, wire));
            let next = &mut self.next_wire[screen as usize];
            *next = (*next).min(wire);
        }
        self.alternate_anonymous.remove(&id);
        self.forget_number(id);
        self.forget_placements(id);
    }

    fn forget_number(&mut self, id: TerminalImageId) {
        if let Some(number) = self.number_by_image.remove(&id)
            && let Some(ids) = self.kitty_numbers.get_mut(&number)
        {
            ids.retain(|entry| *entry != id);
            if ids.is_empty() {
                self.kitty_numbers.remove(&number);
            }
        }
    }

    fn forget_placements(&mut self, id: TerminalImageId) {
        if self.kitty_placements.counts.contains_key(&id) {
            self.kitty_placements.retain(|p| {
                if p.id == id
                    && let Some(grid) = &self.grid_events
                {
                    grid.set_anchor(p.alternate_screen, p.kitty.as_ref().unwrap().serial, None);
                }
                p.id != id
            });
        }
        self.placeholder_rendered.forget_image(id);
        if !self.sixel_placements.is_empty() {
            self.sixel_placements.retain(|p| {
                if p.id == id
                    && let Some(grid) = &self.grid_events
                {
                    grid.set_anchor(p.alternate_screen, p.sixel.as_ref().unwrap().serial, None);
                }
                p.id != id
            });
            self.track_sixel_screens();
        }
    }
    fn evict_images_over_budget(&mut self) -> Vec<TerminalImageId> {
        let limit = (self.options.storage_limit_mb as usize).saturating_mul(1024 * 1024);
        let mut evicted = Vec::new();
        for id in self.kitty_placements.changed.drain() {
            if let Some(&(slot, _, _)) = self.image_order.by_id.get(&id) {
                if self.kitty_placements.counts.contains_key(&id) {
                    self.image_order.unplaced.remove(&slot);
                } else {
                    self.image_order.unplaced.insert(slot, id);
                }
            }
        }
        while self.storage_bytes > limit
            || self
                .sixel_placements
                .len()
                .saturating_add(self.kitty_placements.len())
                .saturating_mul(std::mem::size_of::<TerminalImagePlacement>() * 2)
                > MAX_GRAPHICS_METADATA_MB as usize * 1024 * 1024
            || self
                .image_order
                .len()
                .saturating_mul(std::mem::size_of::<TerminalImageData>() * 2)
                > MAX_GRAPHICS_METADATA_MB as usize * 1024 * 1024
        {
            let Some(id) = self
                .image_order
                .unplaced
                .first_key_value()
                .map(|(_, id)| *id)
                .or_else(|| self.image_order.oldest.first_key_value().map(|(_, id)| *id))
            else {
                break;
            };
            self.storage_bytes -= self.image_order.remove(id);
            self.forget_image(id);
            evicted.push(id);
        }
        evicted
    }

    /// Commit a pending frame in wire order when the stream ends or its deadline expires.
    pub fn commit_synchronized<C: Into<GraphicsContext>>(
        &mut self,
        emit: &mut OrderedEmit<'_>,
        cursor: &mut dyn FnMut() -> C,
    ) {
        self.sync_deadline = None;
        if let Some(buffer) = self.sync_buffer.take() {
            // The scoped callback cannot retain a reference beyond this replay.
            self.advance_ordered_inner(&buffer, emit, &mut || cursor().into(), false, true);
        }
    }

    fn cancel_partial(&mut self, emit: &mut OrderedEmit<'_>) {
        self.st_tail = Default::default();
        match std::mem::replace(&mut self.state, ParserState::Ground) {
            ParserState::Apc(_) | ParserState::ApcEsc(_) => {
                self.kitty_chunks = None;
                self.upload_deadline = None;
            }
            ParserState::Osc(_) | ParserState::OscEsc(_) => self.iterm_parts = None,
            ParserState::Forward(_) | ParserState::ForwardEsc => {
                emit(TerminalGraphicsSegment::Terminal(b"\x18".as_slice().into()), None);
            }
            _ => (),
        }
        self.utf8_remaining = 0;
    }

    fn advance_byte(
        &mut self, byte: u8, cursor: &mut dyn FnMut() -> GraphicsContext,
        result: &mut GraphicsAdvance, emit: &mut OrderedEmit<'_>, replaying: bool,
    ) {
        let state = std::mem::replace(&mut self.state, ParserState::Ground);
        let c1_st = byte == 0x9c && self.utf8_wire && cursor().c1 && match &state {
            ParserState::Osc(data) if !cursor().legacy => {
                if !self.opaque_osc { self.opaque_osc = std::str::from_utf8(data).is_err(); }
                !self.opaque_osc
            }
            // Runs already checked the complete scalar before stopping at ST.
            _ => true,
        };
        let osc = matches!(state, ParserState::Osc(_));
        if matches!(state, ParserState::Dcs(_) | ParserState::Apc(_) | ParserState::DcsHeader(_) | ParserState::Osc(_)) {
            if matches!(byte, 0x18 | 0x1a) {
                if matches!(state, ParserState::Apc(_)) { self.kitty_chunks = None; }
                if osc { self.iterm_parts = None; }
                if osc && byte == 0x1a && cursor().substitute { result.terminal_bytes.push(byte); }
                return;
            }
            // At the limit the next byte can still be a legal terminator.
            if parser_state_len(&state) >= encoded_storage_limit().saturating_sub(2)
                && byte != 0x1b && !c1_st && !(osc && byte == 7)
            {
                if matches!(state, ParserState::Apc(_)) { self.kitty_chunks = None; }
                if osc { self.iterm_parts = None; }
                self.state = ParserState::DiscardString {
                    osc, pending: utf8_tail_pending(&[byte], 0),
                };
                result.events.push(TerminalGraphicsEvent::Error(
                    GraphicsError::StorageLimitExceeded.to_string(),
                ));
                return;
            }
        }
        match state {
            ParserState::Ground => match byte {
                0x1b => self.state = ParserState::Esc,
                0x90 => self.state = ParserState::DcsHeader(b"\x1bP".to_vec()),
                0x9f => self.state = ParserState::Apc(Vec::new()),
                _ => result.terminal_bytes.push(byte),
            },
            ParserState::Esc => match byte {
                b'[' => self.state = ParserState::SyncStart(2),
                b']' => {
                    self.opaque_osc = false;
                    self.state = ParserState::Osc(Zeroizing::new(b"\x1b]".to_vec()));
                }
                b'P' => self.state = ParserState::DcsHeader(b"\x1bP".to_vec()),
                b'_' => self.state = ParserState::Apc(Vec::new()),
                0x1b => self.state = ParserState::Esc,
                _ => emit(TerminalGraphicsSegment::Terminal([0x1b, byte].as_slice().into()), None),
            },
            ParserState::SyncStart(matched) => {
                if byte != SYNC_BEGIN[matched] {
                    if byte == 0x1b {
                        self.state = ParserState::Esc;
                    } else {
                        let mut prefix = [0; SYNC_BEGIN.len()];
                        prefix[..matched].copy_from_slice(&SYNC_BEGIN[..matched]);
                        prefix[matched] = byte;
                        emit(TerminalGraphicsSegment::Terminal(prefix[..=matched].into()), None);
                    }
                } else if matched + 1 == SYNC_BEGIN.len() {
                    if !replaying {
                        self.sync_buffer = Some(Zeroizing::new(Vec::new()));
                        self.sync_deadline = Some(web_time::Instant::now() + SYNC_TIMEOUT);
                    }
                } else {
                    self.state = ParserState::SyncStart(matched + 1);
                }
            }
            ParserState::Osc(mut data) => match byte {
                0x07 => self.finish_osc(data, b"\x07", emit, cursor, result),
                0x9c if c1_st => {
                    self.finish_osc(data, b"\x1b\\", emit, cursor, result);
                }
                0x1b => self.state = ParserState::OscEsc(data),
                _ => {
                    data.push(byte);
                    self.state = ParserState::Osc(data);
                }
            },
            ParserState::DcsHeader(mut data) => {
                if byte == 0x1b {
                    self.state = ParserState::Esc;
                } else if !c1_st {
                    data.push(byte);
                    if self.options.sixel && byte == b'q' {
                        self.state = ParserState::Dcs(data);
                    } else if self.options.sixel && (byte.is_ascii_digit() || byte == b';') && data.len() < SIXEL_HEADER_LIMIT + 2 {
                        self.state = ParserState::DcsHeader(data);
                    } else {
                        emit(TerminalGraphicsSegment::Terminal(data.as_slice().into()), None);
                        self.state = ParserState::Forward(utf8_tail_pending(&data, 0));
                    }
                }
            }
            ParserState::Dcs(mut data) => match byte {
                0x9c if c1_st => self.dispatch_dcs(data, cursor().cursor, result),
                0x1b => self.state = ParserState::DcsEsc(data),
                _ => {
                    data.push(byte);
                    self.state = ParserState::Dcs(data);
                }
            },
            ParserState::Apc(mut data) => match byte {
                0x9c if c1_st => self.dispatch_apc(data, cursor().cursor, result),
                0x1b => self.state = ParserState::ApcEsc(data),
                _ if data.is_empty() && (!self.options.kitty || byte != b'G') => {
                    emit(TerminalGraphicsSegment::Terminal([0x1b, b'_', byte].as_slice().into()), None);
                    self.state = ParserState::Forward(utf8_tail_pending(&[byte], 0));
                }
                _ => {
                    data.push(byte);
                    self.state = ParserState::Apc(data);
                }
            },
            ParserState::Forward(_) | ParserState::DiscardString { .. } => unreachable!(),
            ParserState::OscEsc(data) if byte == b'\\' => self.finish_osc(data, b"\x1b\\", emit, cursor, result),
            ParserState::DcsEsc(data) if byte == b'\\' => self.dispatch_dcs(data, cursor().cursor, result),
            ParserState::ApcEsc(data) if byte == b'\\' => self.dispatch_apc(data, cursor().cursor, result),
            ParserState::ForwardEsc if byte == b'\\' => {
                emit(TerminalGraphicsSegment::Terminal(b"\x1b\\".as_slice().into()), None);
            }
            ParserState::DiscardEsc if byte == b'\\' => (),
            ParserState::OscEsc(_) | ParserState::DcsEsc(_) | ParserState::ApcEsc(_)
            | ParserState::ForwardEsc | ParserState::DiscardEsc => {
                self.state = state;
                self.cancel_partial(emit);
                self.state = ParserState::Esc;
                self.advance_byte(byte, cursor, result, emit, replaying);
            }
        }
    }

    fn next_id(&mut self) -> TerminalImageId {
        let id = TerminalImageId(self.next_image_id);
        self.next_image_id += 1;
        id
    }

    fn finish_osc(
        &mut self,
        mut data: Zeroizing<Vec<u8>>,
        terminator: &[u8],
        emit: &mut OrderedEmit<'_>,
        cursor: &mut dyn FnMut() -> GraphicsContext,
        result: &mut GraphicsAdvance,
    ) {
        let end = data.len();
        data.extend_from_slice(terminator);
        if let Some(frame) = Verbatim::scan_osc(&data) {
            self.dispatch_osc(frame, &data[2..end], emit, cursor, result);
        } else {
            emit(TerminalGraphicsSegment::Terminal(data.as_slice().into()), None);
        }
    }

    fn dispatch_osc(
        &mut self,
        frame: Verbatim<'_>,
        data: &[u8],
        emit: &mut OrderedEmit<'_>,
        cursor: &mut dyn FnMut() -> GraphicsContext,
        result: &mut GraphicsAdvance,
    ) {
        if !self.options.iterm2_inline || !data.starts_with(b"1337;") {
            emit(
                TerminalGraphicsSegment::Terminal(frame.bytes().into()),
                Some(frame),
            );
            return;
        }
        let data = &data[5..];
        let completed;
        let file = if let Some(file) = data.strip_prefix(b"File=") {
            self.iterm_parts = None;
            file
        } else if let Some(header) = data.strip_prefix(b"MultipartFile=") {
            self.iterm_parts = None;
            if self.options.storage_limit_mb != 0 && inline_header(header) {
                let mut parts = Zeroizing::new(header.to_vec());
                parts.push(b':');
                self.iterm_parts = Some((parts, web_time::Instant::now() + UPLOAD_TIMEOUT));
            }
            return;
        } else if let Some(part) = data.strip_prefix(b"FilePart=") {
            if let Some((parts, deadline)) = &mut self.iterm_parts {
                let limit = encoded_storage_limit()
                    .min((self.options.storage_limit_mb as usize).saturating_mul(2 * 1024 * 1024));
                if parts.len().saturating_add(part.len()) > limit {
                    self.iterm_parts = None;
                    result.events.push(TerminalGraphicsEvent::Error(
                        GraphicsError::StorageLimitExceeded.to_string(),
                    ));
                } else {
                    parts.extend_from_slice(part);
                    *deadline = web_time::Instant::now() + UPLOAD_TIMEOUT;
                }
            }
            return;
        } else if data == b"FileEnd" {
            let Some((parts, _)) = self.iterm_parts.take() else {
                return;
            };
            completed = parts;
            &completed[..]
        } else {
            emit(
                TerminalGraphicsSegment::Terminal(frame.bytes().into()),
                Some(frame),
            );
            return;
        };
        // A missing inline flag requests a download, never an automatic write.
        if self.options.storage_limit_mb == 0
            || !memchr::memchr(b':', file).is_some_and(|end| inline_header(&file[..end]))
        {
            return;
        }
        match self.decode_iterm2(file, cursor().cursor) {
            Ok((image, placement, move_cursor)) => {
                let (cols, rows) = (placement.cols, placement.rows);
                result.events.push(TerminalGraphicsEvent::ImageReady(image));
                result.events.push(TerminalGraphicsEvent::Place(placement));
                if move_cursor {
                    if self.grid_events.is_some() {
                        result.events.push(TerminalGraphicsEvent::MoveCursor { cols, rows: rows - 1 });
                    } else {
                        // Byte-only consumers have no grid on which to apply movement.
                        let pos = cursor().cursor;
                        result.terminal_bytes.extend(advance_bytes(pos.col, cols, rows, pos.cols));
                    }
                }
            }
            Err(error) => result
                .events
                .push(TerminalGraphicsEvent::Error(error.to_string())),
        }
    }

    fn dispatch_dcs(&mut self, mut wire: Vec<u8>, cursor: GraphicsCursor, result: &mut GraphicsAdvance) {
        wire.extend_from_slice(b"\x1b\\");
        self.emit_sixel(&wire, cursor, result);
    }

    fn emit_sixel(&mut self, sequence: &[u8], cursor: GraphicsCursor, result: &mut GraphicsAdvance) {
        if self.options.storage_limit_mb == 0 {
            return;
        }
        match self.decode_sixel(sequence, cursor) {
            Ok((image, placement, advance)) => {
                result.events.push(TerminalGraphicsEvent::ImageReady(image));
                result.events.push(TerminalGraphicsEvent::Place(placement));
                if let Some(advance) = advance {
                    result.events.push(advance);
                }
            }
            Err(error) => result
                .events
                .push(TerminalGraphicsEvent::Error(error.to_string())),
        }
    }

    fn dispatch_apc(
        &mut self,
        data: Vec<u8>,
        cursor: GraphicsCursor,
        result: &mut GraphicsAdvance,
    ) {
        if !self.options.kitty || !data.starts_with(b"G") {
            result.terminal_bytes.extend_from_slice(b"\x1b_");
            result.terminal_bytes.extend_from_slice(&data);
            result.terminal_bytes.extend_from_slice(b"\x1b\\");
            return;
        }
        self.dispatch_kitty(&data[1..], cursor, result);
    }

    fn decode_iterm2(
        &mut self,
        data: &[u8],
        cursor: GraphicsCursor,
    ) -> Result<(TerminalImageData, TerminalImagePlacement, bool), GraphicsError> {
        let Some(separator) = memchr::memchr(b':', data) else {
            return Err(GraphicsError::UnsupportedImage);
        };
        let params = parse_semicolon_params(&data[..separator]);
        let payload = BASE64
            .decode(&data[separator + 1..])
            .map_err(|_| GraphicsError::InvalidBase64)?;
        enforce_storage_limit(payload.len(), MAX_TRANSFER_MB)?;
        let name = params
            .get("name")
            .and_then(|value| BASE64.decode(value).ok())
            .and_then(|bytes| String::from_utf8(bytes).ok());
        let decoded = decode_image_bytes(
            &payload,
            self.options.pixel_limit,
            self.options.storage_limit_mb,
        )?;
        let sizing = ItermSizing::parse(&params)?;
        let (width, height) = sizing.resolve(cursor, decoded.width, decoded.height)?;
        let image = terminal_image_data_from_decoded(
            self.next_id(),
            TerminalImageProtocol::Iterm2,
            decoded,
            name,
        );
        let (cols, rows) = cursor.image_cells(width, height);
        let do_not_move = params
            .get("doNotMoveCursor")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        let mut placement = self.placement_for_image(
            image.id,
            image.protocol,
            width,
            height,
            cursor,
            PlacementOptions {
                cols: Some(cols),
                rows: Some(rows),
                source_x: 0,
                source_y: 0,
                source_width: image.width,
                source_height: image.height,
                z_index: 0,
            },
        );
        placement.sixel = Some(SixelPlacement {
            page: self.pages[self.alternate_screen as usize],
            serial: self.next_placement_serial,
            fixed: false, clip_top: 0, clip_bottom: 0, clip_left: 0, clip_right: 0,
            column_offset: 0, background: None, sizing: Some(sizing),
        });
        self.register_raster(&placement)?;
        Ok((image, placement, !do_not_move))
    }

    fn register_raster(&mut self, placement: &TerminalImagePlacement) -> Result<(), GraphicsError> {
        enforce_storage_limit(
            (self.sixel_placements.len() + 1)
                .saturating_mul(std::mem::size_of::<TerminalImagePlacement>() * 2),
            MAX_GRAPHICS_METADATA_MB,
        )?;
        self.next_placement_serial += 1;
        if let Some(grid) = &self.grid_events {
            register_sixel_anchor(grid, placement);
            grid.note_raster(placement.alternate_screen, placement.sixel.as_ref().unwrap().fixed);
        }
        self.sixel_placements.push(placement.clone());
        Ok(())
    }

    fn decode_sixel(
        &mut self,
        sequence: &[u8],
        cursor: GraphicsCursor,
    ) -> Result<
        (
            TerminalImageData,
            TerminalImagePlacement,
            Option<TerminalGraphicsEvent>,
        ),
        GraphicsError,
    > {
        use std::fmt::Write;
        enforce_storage_limit(sequence.len(), MAX_TRANSFER_MB)?;
        let state = self.sixel_state.get_or_insert_with(Default::default);
        let (color_count, size) = self
            .grid_events
            .as_ref()
            .map(|g| g.sixel_limits())
            .unwrap_or((SIXEL_COLORS, [SIXEL_DIMENSION; 2]));
        let scan = scan_sixel(
            sequence,
            self.options.pixel_limit,
            self.options.storage_limit_mb,
            color_count,
        )?;
        if scan.width > size[0] || scan.height > size[1] {
            return Err(GraphicsError::PixelLimitExceeded);
        }
        let bytes = decoded_rgba_bytes(
            scan.width,
            scan.height,
            self.options.pixel_limit,
            self.options.storage_limit_mb,
        )?;
        let memory = reserve_pixels(bytes)?;
        let private = self.grid_events.as_ref().and_then(|g| g.sixel_mode(1070)).unwrap_or(true);
        let payload = &sequence[scan.payload..sequence.len() - 2];
        // Keep the validated canvas prefix for streams that would otherwise
        // grow and recopy their pixel buffer on every width/height increase.
        let direct = private && scan.initial_canvas == [scan.width as usize, scan.height as usize];
        let extra = if direct { 0 } else { payload.len() + 16 * 1024 };
        let _workspace = reserve_decode_workspace(bytes.saturating_add(extra))?;
        let mut prepared;
        let body = if direct {
            payload
        } else {
            let mut header = String::with_capacity(extra);
            if !private {
                for (index, color) in state.colors.iter().enumerate() {
                    if let Some([space, a, b, c]) = color {
                        let _ = write!(header, "#{index};{space};{a};{b};{c}");
                    }
                }
            }
            let _ = write!(header, "#0\"1;1;{};{}", scan.width, scan.height);
            prepared = header.into_bytes();
            prepared.extend_from_slice(payload);
            prepared.as_slice()
        };
        let decoded = icy_sixel::SixelImage::decode_from_dcs(
            body, icy_sixel::DcsSettings::new(Some(9), Some(1), None),
        ).map_err(|error| GraphicsError::Decode(error.to_string()))?;
        let width = decoded.width as u32;
        let height = decoded.height as u32;
        if !private {
            for (old, new) in state.colors.iter_mut().zip(scan.colors) {
                if new.is_some() {
                    *old = new;
                }
            }
        }
        let display_height = (height as usize)
            .checked_mul(scan.aspect[0])
            .map(|n| n.div_ceil(scan.aspect[1]))
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n <= SIXEL_DIMENSION)
            .ok_or(GraphicsError::PixelLimitExceeded)?;
        let fixed = self
            .grid_events
            .as_ref()
            .and_then(|g| g.sixel_mode(80))
            .unwrap_or(false);
        let right = self
            .grid_events
            .as_ref()
            .and_then(|g| g.sixel_mode(8452))
            .unwrap_or(false);
        let cursor_y = scan
            .cursor_y
            .checked_mul(scan.aspect[0])
            .map(|n| n.div_ceil(scan.aspect[1]))
            .filter(|n| *n <= SIXEL_DIMENSION as usize)
            .ok_or(GraphicsError::PixelLimitExceeded)?;
        let mut image_cursor = cursor;
        if fixed {
            image_cursor.line = 0;
            image_cursor.row = 0;
            image_cursor.col = 0;
        }
        let image = TerminalImageData {
            memory: Some(memory),
            id: self.next_id(),
            protocol: TerminalImageProtocol::Sixel,
            version: 0,
            width,
            height,
            rgba: decoded.pixels.into(),
            frames: Default::default(),
            animation: TerminalImageAnimationState::default(),
            name: None,
        };
        let mut placement = self.placement_for_image(
            image.id,
            image.protocol,
            width,
            display_height,
            image_cursor,
            PlacementOptions {
                cols: None,
                rows: None,
                source_x: 0,
                source_y: 0,
                source_width: width,
                source_height: height,
                z_index: 0,
            },
        );
        placement.cols = (width as usize).div_ceil(usize::from(cursor.cell_width.max(1)));
        placement.rows = (display_height as usize).div_ceil(usize::from(cursor.cell_height.max(1)));
        placement.sixel = Some(SixelPlacement {
            page: self.pages[self.alternate_screen as usize],
            serial: self.next_placement_serial,
            fixed,
            sizing: None,
            clip_top: 0,
            clip_bottom: 0,
            clip_left: 0,
            clip_right: 0,
            column_offset: 0,
            background: (!scan.transparent).then(|| {
                self.grid_events
                    .as_ref()
                    .map(|g| g.sixel_background())
                    .unwrap_or(oxideterm_terminal_engine_core::attributes::Color::Named(
                        oxideterm_terminal_engine_core::attributes::NamedColor::Background,
                    ))
            }),
        });
        self.register_raster(&placement)?;
        let advance = (!fixed).then_some(TerminalGraphicsEvent::SixelCursor {
            rows: cursor_y.max(display_height as usize - 1)
                / usize::from(cursor.cell_height.max(1)),
            column: cursor
                .col
                .saturating_add(if right { placement.cols } else { 0 }),
        });
        Ok((image, placement, advance))
    }

    fn add_kitty_animation_frame(
        &mut self,
        params: &HashMap<String, String>,
        decoded: DecodedPixels,
    ) -> Result<TerminalImageData, GraphicsError> {
        let image_id = kitty_image_id(params)?;
        let image = self
            .kitty_images
            .get_mut(&image_id)
            .ok_or(GraphicsError::UnsupportedImage)?;
        let target_frame = parse_kitty_frame_index(params.get("r"));
        let count = image.frames.len().max(1);
        if target_frame.is_some_and(|frame| frame >= count)
            || parse_kitty_frame_index(params.get("c")).is_some_and(|frame| frame >= count)
        {
            return Err(GraphicsError::ImageNotFound);
        }
        let dest_x = parse_u32(params.get("x")).unwrap_or_default();
        let dest_y = parse_u32(params.get("y")).unwrap_or_default();
        if dest_x.saturating_add(decoded.width) > image.width
            || dest_y.saturating_add(decoded.height) > image.height
        {
            return Err(GraphicsError::InvalidCommand);
        }
        if target_frame.is_none() {
            enforce_storage_limit(
                (count + 1).saturating_mul(std::mem::size_of::<TerminalImageFrame>()),
                MAX_GRAPHICS_METADATA_MB,
            )?;
            enforce_storage_limit(
                (count + 1).saturating_mul(
                    image.width as usize * image.height as usize * 4
                        + std::mem::size_of::<TerminalImageFrame>(),
                ),
                self.options.storage_limit_mb,
            )?;
        }
        let canvas_bytes = image.width as usize * image.height as usize * 4;
        ensure_kitty_animation_root(image);
        let gap = parse_kitty_frame_gap(params.get("z"));
        let replace = params.get("X").is_some_and(|value| value == "1");
        let width = image.width;
        let paint = |canvas: &mut [u8]| {
            blend_protocol_rgba_rect(
                canvas,
                width,
                &decoded.rgba,
                decoded.width,
                decoded.height,
                dest_x,
                dest_y,
                replace,
            )
        };
        let frame_index = if let Some(target_frame) = target_frame {
            let frame = writable_frame(image, target_frame)?;
            paint(Arc::make_mut(&mut frame.rgba));
            if let Some((delay_ms, gapless)) = gap {
                frame.delay_ms_numerator = delay_ms;
                frame.delay_ms_denominator = 1;
                frame.gapless = gapless;
            }
            target_frame
        } else {
            let memory = reserve_pixels(canvas_bytes)?;
            let mut canvas: Arc<[u8]> = if let Some(base) = parse_kitty_frame_index(params.get("c"))
            {
                image.frames[base].rgba.clone()
            } else if let Some(color) = parse_kitty_rgba_color(params.get("Y")) {
                filled_rgba_canvas(image.width, image.height, color).into()
            } else {
                vec![0; canvas_bytes].into()
            };
            paint(Arc::make_mut(&mut canvas));
            let (delay_ms, gapless) = gap.unwrap_or((40, false));
            image.frames.push(TerminalImageFrame {
                memory: Some(memory),
                rgba: canvas,
                delay_ms_numerator: delay_ms,
                delay_ms_denominator: 1,
                gapless,
            });
            image.frames.len() - 1
        };
        if frame_index == 0 {
            image.rgba = image.frames[0].rgba.clone();
            image.memory = image.frames[0].memory.clone();
        }
        image.animation.current_frame = image
            .animation
            .current_frame
            .min(image.frames.len().saturating_sub(1));
        Ok(image.clone())
    }

    fn control_kitty_animation(
        &mut self,
        params: &HashMap<String, String>,
    ) -> Result<TerminalImageData, GraphicsError> {
        let image_id = kitty_image_id(params)?;
        let image = self
            .kitty_images
            .get_mut(&image_id)
            .ok_or(GraphicsError::UnsupportedImage)?;
        let count = image.frames.len().max(1);
        let state = parse_u32(params.get("s")).unwrap_or(0);
        let seek = parse_kitty_frame_index(params.get("c"));
        let affected = parse_kitty_frame_index(params.get("r"))
            .unwrap_or(seek.unwrap_or(image.animation.current_frame));
        if state > 3
            || seek.is_some_and(|frame| frame >= count)
            || (parse_kitty_frame_gap(params.get("z")).is_some() && affected >= count)
        {
            return Err(GraphicsError::InvalidCommand);
        }
        ensure_kitty_animation_root(image);
        image.animation.control_serial = image.animation.control_serial.wrapping_add(1);
        image.animation.seek = None;
        image.animation.reset_loops = params.get("s").is_some_and(|s| s == "1");

        if let Some(current_frame) = parse_kitty_frame_index(params.get("c")) {
            image.animation.current_frame = current_frame;
            image.animation.seek = Some(current_frame);
        }
        if let Some((delay_ms, gapless)) = parse_kitty_frame_gap(params.get("z")) {
            let frame_index =
                parse_kitty_frame_index(params.get("r")).unwrap_or(image.animation.current_frame);
            if let Some(frame) = image.frames.get_mut(frame_index) {
                frame.delay_ms_numerator = delay_ms;
                frame.delay_ms_denominator = 1;
                frame.gapless = gapless;
            }
        }
        if let Some(state) = params.get("s").and_then(|value| value.parse::<u32>().ok()) {
            match state {
                1 => {
                    image.animation.running = false;
                    image.animation.loading = false;
                }
                2 => {
                    image.animation.running = true;
                    image.animation.loading = true;
                }
                3 => {
                    image.animation.running = true;
                    image.animation.loading = false;
                }
                0 => {}
                _ => unreachable!(),
            }
        }
        if parse_u32(params.get("v")).is_some_and(|v| v > 0) {
            image.animation.loop_limit = kitty_loop_limit(params.get("v"));
        }
        Ok(image.clone())
    }

    fn compose_kitty_animation_frame(
        &mut self,
        params: &HashMap<String, String>,
    ) -> Result<TerminalImageData, GraphicsError> {
        let image_id = kitty_image_id(params)?;
        let image = self
            .kitty_images
            .get_mut(&image_id)
            .ok_or(GraphicsError::UnsupportedImage)?;
        let source_frame =
            parse_kitty_frame_index(params.get("r")).ok_or(GraphicsError::UnsupportedImage)?;
        let dest_frame =
            parse_kitty_frame_index(params.get("c")).ok_or(GraphicsError::UnsupportedImage)?;
        if source_frame >= image.frames.len().max(1) || dest_frame >= image.frames.len().max(1) {
            return Err(GraphicsError::ImageNotFound);
        }

        let width = parse_u32(params.get("w"))
            .filter(|width| *width > 0)
            .unwrap_or(image.width);
        let height = parse_u32(params.get("h"))
            .filter(|height| *height > 0)
            .unwrap_or(image.height);
        let source_x = parse_u32(params.get("X")).unwrap_or_default();
        let source_y = parse_u32(params.get("Y")).unwrap_or_default();
        let dest_x = parse_u32(params.get("x")).unwrap_or_default();
        let dest_y = parse_u32(params.get("y")).unwrap_or_default();
        if source_x.saturating_add(width) > image.width
            || source_y.saturating_add(height) > image.height
            || dest_x.saturating_add(width) > image.width
            || dest_y.saturating_add(height) > image.height
            || (source_frame == dest_frame
                && rects_overlap(source_x, source_y, dest_x, dest_y, width, height))
        {
            return Err(GraphicsError::UnsupportedImage);
        }

        let _workspace = reserve_decode_workspace(width as usize * height as usize * 4)?;
        ensure_kitty_animation_root(image);
        let source_rect = copy_protocol_rgba_rect(
            &image.frames[source_frame].rgba,
            image.width,
            source_x,
            source_y,
            width,
            height,
        );
        let replace = params.get("C").is_some_and(|value| value == "1");
        let dest_width = image.width;
        let dest = writable_frame(image, dest_frame)?;
        blend_protocol_rgba_rect(
            Arc::make_mut(&mut dest.rgba),
            dest_width,
            &source_rect,
            width,
            height,
            dest_x,
            dest_y,
            replace,
        );
        if dest_frame == 0 {
            image.rgba = image.frames[0].rgba.clone();
            image.memory = image.frames[0].memory.clone();
        }
        Ok(image.clone())
    }

    fn place_kitty_image(
        &self,
        params: &HashMap<String, String>,
        cursor: GraphicsCursor,
        image_id: TerminalImageId,
        (width, height): (u32, u32),
    ) -> Result<TerminalImagePlacement, GraphicsError> {
        if parse_u32(params.get("X")).unwrap_or(0) >= u32::from(cursor.cell_width.max(1))
            || parse_u32(params.get("Y")).unwrap_or(0) >= u32::from(cursor.cell_height.max(1))
            || parse_u32(params.get("x")).unwrap_or(0) >= width
            || parse_u32(params.get("y")).unwrap_or(0) >= height
        {
            return Err(GraphicsError::InvalidCommand);
        }
        let placement_options =
            kitty_placement_options(params, width, height, cursor);
        // Screen placement is independent of decoded pixel admission. Bound
        // explicit geometry before it can drive scrolling or layout arithmetic.
        let limit = usize::from(u16::MAX);
        if placement_options.cols.is_some_and(|n| n > limit)
            || placement_options.rows.is_some_and(|n| n > limit)
        {
            return Err(GraphicsError::InvalidCommand);
        }
        Ok(self.placement_for_image(
            image_id,
            TerminalImageProtocol::Kitty,
            width,
            height,
            cursor,
            placement_options,
        ))
    }

    fn placement_for_image(
        &self,
        id: TerminalImageId,
        protocol: TerminalImageProtocol,
        pixel_width: u32,
        pixel_height: u32,
        cursor: GraphicsCursor,
        options: PlacementOptions,
    ) -> TerminalImagePlacement {
        let (cols, rows) = if protocol == TerminalImageProtocol::Kitty {
            (
                options
                    .cols
                    .unwrap_or(
                        options
                            .source_width
                            .div_ceil(u32::from(cursor.cell_width).max(1))
                            as usize,
                    )
                    .max(1),
                options
                    .rows
                    .unwrap_or(
                        options
                            .source_height
                            .div_ceil(u32::from(cursor.cell_height).max(1))
                            as usize,
                    )
                    .max(1),
            )
        } else {
            let (default_cols, default_rows) =
                cursor.image_cells(options.source_width, options.source_height);
            (
                options
                    .cols
                    .unwrap_or(default_cols)
                    .clamp(1, cursor.cols.max(1)),
                options
                    .rows
                    .unwrap_or(default_rows)
                    .clamp(1, cursor.rows.max(1)),
            )
        };
        TerminalImagePlacement {
            id,
            protocol,
            line: cursor.line,
            row: cursor.row,
            col: cursor.col,
            cols,
            rows,
            pixel_width,
            pixel_height,
            source_x: options.source_x,
            source_y: options.source_y,
            source_width: options.source_width,
            source_height: options.source_height,
            z_index: options.z_index,
            placeholder: self.options.show_placeholder,
            kitty: None,
            sixel: None,
            alternate_screen: self.alternate_screen,
        }
    }
}

fn kitty_placement_options(
    params: &HashMap<String, String>,
    image_width: u32,
    image_height: u32,
    cursor: GraphicsCursor,
) -> PlacementOptions {
    let source = kitty_source_rect(params, image_width, image_height);
    let cols = parse_positive_usize(params.get("c"));
    let rows = parse_positive_usize(params.get("r"));
    let offsets = (parse_u32(params.get("X")).unwrap_or(0), parse_u32(params.get("Y")).unwrap_or(0));
    let (cols, rows) = complete_kitty_display_cells(cols, rows, source.2, source.3, offsets, cursor);
    PlacementOptions {
        cols: Some(cols),
        rows: Some(rows),
        source_x: source.0,
        source_y: source.1,
        source_width: source.2,
        source_height: source.3,
        z_index: params
            .get("z")
            .and_then(|value| value.parse::<i32>().ok())
            .unwrap_or_default(),
    }
}

fn kitty_source_rect(
    params: &HashMap<String, String>,
    image_width: u32,
    image_height: u32,
) -> (u32, u32, u32, u32) {
    let source_x = parse_u32(params.get("x"))
        .unwrap_or_default()
        .min(image_width.saturating_sub(1));
    let source_y = parse_u32(params.get("y"))
        .unwrap_or_default()
        .min(image_height.saturating_sub(1));
    let max_width = image_width.saturating_sub(source_x);
    let max_height = image_height.saturating_sub(source_y);
    let source_width = parse_u32(params.get("w"))
        .filter(|width| *width > 0)
        .unwrap_or(max_width)
        .min(max_width)
        .max(1);
    let source_height = parse_u32(params.get("h"))
        .filter(|height| *height > 0)
        .unwrap_or(max_height)
        .min(max_height)
        .max(1);
    (source_x, source_y, source_width, source_height)
}

fn complete_kitty_display_cells(
    cols: Option<usize>,
    rows: Option<usize>,
    source_width: u32,
    source_height: u32,
    (x, y): (u32, u32),
    cursor: GraphicsCursor,
) -> (usize, usize) {
    let cw = u64::from(cursor.cell_width.max(1));
    let ch = u64::from(cursor.cell_height.max(1));
    let w = u64::from(source_width.max(1));
    let h = u64::from(source_height.max(1));
    let x = u64::from(x);
    let y = u64::from(y);
    let cells = |n: u64, d: u64| n.div_ceil(d).clamp(1, u64::from(u16::MAX) + 1) as usize;
    // Explicit bounds include the cell offset. Round an inferred dimension
    // only once, after converting the full source ratio into cells.
    match (cols, rows) {
        (Some(cols), None) => {
            let width = (cols as u64 * cw).saturating_sub(x);
            (
                cols,
                cells(width.saturating_mul(h).saturating_add(y * w), w * ch),
            )
        }
        (None, Some(rows)) => {
            let height = (rows as u64 * ch).saturating_sub(y);
            (
                cells(height.saturating_mul(w).saturating_add(x * h), h * cw),
                rows,
            )
        }
        (Some(cols), Some(rows)) => (cols, rows),
        (None, None) => (cells(w + x, cw), cells(h + y, ch)),
    }
}

fn parse_positive_usize(value: Option<&String>) -> Option<usize> {
    value
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
}

fn parse_u32(value: Option<&String>) -> Option<u32> {
    value.and_then(|value| value.parse::<u32>().ok())
}

fn kitty_image_id(params: &HashMap<String, String>) -> Result<TerminalImageId, GraphicsError> {
    params
        .get("i")
        .and_then(|value| value.parse::<u64>().ok())
        .map(TerminalImageId)
        .ok_or(GraphicsError::UnsupportedImage)
}

fn parse_kitty_frame_index(value: Option<&String>) -> Option<usize> {
    value
        .and_then(|value| value.parse::<usize>().ok())
        .filter(|value| *value > 0)
        .map(|value| value - 1)
}

fn parse_kitty_frame_gap(value: Option<&String>) -> Option<(u32, bool)> {
    let gap = value.and_then(|value| value.parse::<i32>().ok())?;
    match gap.cmp(&0) {
        std::cmp::Ordering::Less => Some((0, true)),
        std::cmp::Ordering::Equal => None,
        std::cmp::Ordering::Greater => Some((gap as u32, false)),
    }
}

fn kitty_loop_limit(value: Option<&String>) -> Option<u32> {
    match value.and_then(|value| value.parse::<u32>().ok()) {
        Some(0) | Some(1) | None => None,
        Some(limit) => Some(limit - 1),
    }
}

// Root pixels are also referenced by the static view. Release that alias
// before copy-on-write and admit a second canvas only for external readers.
fn writable_frame(
    image: &mut TerminalImageData,
    index: usize,
) -> Result<&mut TerminalImageFrame, GraphicsError> {
    let frame = image
        .frames
        .get_mut(index)
        .ok_or(GraphicsError::ImageNotFound)?;
    let root = index == 0 && Arc::ptr_eq(&frame.rgba, &image.rgba);
    if Arc::strong_count(&frame.rgba) > 1 + usize::from(root) {
        frame.memory = Some(reserve_pixels(frame.rgba.len())?);
    }
    if root {
        image.rgba = Arc::default();
    }
    Ok(frame)
}
fn ensure_kitty_animation_root(image: &mut TerminalImageData) {
    if image.frames.is_empty() {
        image.frames.push(TerminalImageFrame {
            memory: image.memory.clone(),
            rgba: image.rgba.clone(),
            delay_ms_numerator: 0,
            delay_ms_denominator: 1,
            gapless: true,
        });
    }
}

fn parse_kitty_rgba_color(value: Option<&String>) -> Option<[u8; 4]> {
    let color = value.and_then(|value| value.parse::<u32>().ok())?;
    Some([
        ((color >> 24) & 0xff) as u8,
        ((color >> 16) & 0xff) as u8,
        ((color >> 8) & 0xff) as u8,
        (color & 0xff) as u8,
    ])
}

fn filled_rgba_canvas(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for _ in 0..width.saturating_mul(height) {
        pixels.extend_from_slice(&color);
    }
    pixels
}

fn copy_protocol_rgba_rect(
    pixels: &[u8],
    source_width: u32,
    source_x: u32,
    source_y: u32,
    width: u32,
    height: u32,
) -> Vec<u8> {
    let row_bytes = width as usize * 4;
    let stride = source_width as usize * 4;
    let mut copied = Vec::with_capacity(row_bytes * height as usize);
    for row in source_y..source_y + height {
        let start = row as usize * stride + source_x as usize * 4;
        copied.extend_from_slice(&pixels[start..start + row_bytes]);
    }
    copied
}

fn blend_protocol_rgba_rect(
    dest: &mut [u8],
    dest_width: u32,
    source: &[u8],
    source_width: u32,
    source_height: u32,
    dest_x: u32,
    dest_y: u32,
    replace: bool,
) {
    for source_row in 0..source_height {
        for source_col in 0..source_width {
            let source_index =
                (source_row as usize * source_width as usize + source_col as usize) * 4;
            let dest_index = ((dest_y + source_row) as usize * dest_width as usize
                + (dest_x + source_col) as usize)
                * 4;
            if replace {
                dest[dest_index..dest_index + 4]
                    .copy_from_slice(&source[source_index..source_index + 4]);
            } else {
                alpha_blend_protocol_rgba(
                    &mut dest[dest_index..dest_index + 4],
                    &source[source_index..source_index + 4],
                );
            }
        }
    }
}

fn alpha_blend_protocol_rgba(dest: &mut [u8], source: &[u8]) {
    let source_alpha = u32::from(source[3]);
    if source_alpha == 255 {
        dest.copy_from_slice(source);
        return;
    }
    if source_alpha == 0 {
        return;
    }
    let dest_alpha = u32::from(dest[3]);
    let inverse_source_alpha = 255 - source_alpha;
    // Keep alpha in 1/255² units until the final division. Rounding the
    // denominator first can turn a white channel into 256 before narrowing.
    let src_weight = source_alpha * 255;
    let dst_weight = dest_alpha * inverse_source_alpha;
    let alpha = src_weight + dst_weight;
    for channel in 0..3 {
        let color = u32::from(source[channel]) * src_weight + u32::from(dest[channel]) * dst_weight;
        dest[channel] = ((color + alpha / 2) / alpha) as u8;
    }
    dest[3] = ((alpha + 127) / 255) as u8;
}

fn rects_overlap(ax: u32, ay: u32, bx: u32, by: u32, width: u32, height: u32) -> bool {
    let a_right = ax.saturating_add(width);
    let a_bottom = ay.saturating_add(height);
    let b_right = bx.saturating_add(width);
    let b_bottom = by.saturating_add(height);
    ax < b_right && bx < a_right && ay < b_bottom && by < a_bottom
}

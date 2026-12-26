use oxideterm_terminal_engine_core::ansi::synchronized::{
    SYNC_BEGIN, SYNC_BUFFER_SIZE as SYNC_LIMIT, SYNC_END, SYNC_UPDATE_TIMEOUT as SYNC_TIMEOUT,
};

use oxideterm_terminal_engine_core::stream::Verbatim;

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
fn terminal_span(bytes: &[u8], pending: u8) -> usize {
    let mut i = 0;
    while let Some(offset) = memchr::memchr3(0x1b, 0x90, 0x9f, &bytes[i..]) {
        i += offset;
        if bytes[i] != 0x1b {
            if utf8_tail_pending(&bytes[..i], pending) == 0 {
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
                i += matched + 1;
            }
            None | Some(b']' | b'P' | b'_') => return i,
            _ => i += 2,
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
    move_cursor: bool,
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
        self.utf8_remaining = 0;
        self.kitty_chunks = None;
        self.sync_buffer = None;
        self.sync_deadline = None;
    }

    pub fn new(options: GraphicsOptions) -> Self {
        Self {
            options,
            state: ParserState::Ground,
            utf8_remaining: 0,
            opaque_osc: false,
            next_image_id: u64::from(u32::MAX) + 1,
            kitty_chunks: None,
            kitty_images: HashMap::new(),
            kitty_numbers: HashMap::new(),
            kitty_wire_ids: HashMap::new(),
            kitty_placements: Default::default(),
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
            placeholder_rows: HashMap::new(),
            placeholder_rendered: RenderedPlaceholders::default(),
            placeholders_changed: false,
            placeholder_index_incomplete: false,
            image_order: Default::default(),
            storage_bytes: 0,
            sync_buffer: None,
            sync_deadline: None,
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
        self.advance_ordered_inner(bytes, &mut |segment, _| emit(segment), &mut cursor, false);
    }

    /// Local echo shares placements but must never complete a peer escape or
    /// become part of a delayed peer frame subsequently sent to a recorder.
    pub fn advance_local(
        &mut self, bytes: &[u8], emit: &mut OrderedEmit<'_>, mut cursor: impl FnMut() -> GraphicsCursor,
    ) {
        let state = std::mem::replace(&mut self.state, ParserState::Ground);
        let remaining = std::mem::take(&mut self.utf8_remaining);
        let chunks = std::mem::take(&mut self.kitty_chunks);
        let frame = self.sync_buffer.take();
        let deadline = self.sync_deadline.take();
        self.advance_ordered_inner(bytes, emit, &mut cursor, false);
        self.commit_synchronized(emit, &mut cursor);
        self.state = state;
        self.utf8_remaining = remaining;
        self.kitty_chunks = chunks;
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
                return utf8_tail_pending(&bytes[..i], self.utf8_remaining) == 0;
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
    pub fn advance_after_probe(
        &mut self,
        bytes: &[u8],
        emit: &mut OrderedEmit<'_>,
        mut cursor: impl FnMut() -> GraphicsCursor,
    ) {
        self.advance_ordered_inner(bytes, emit, &mut cursor, true);
    }

    fn advance_ordered_inner(
        &mut self,
        bytes: &[u8],
        emit: &mut OrderedEmit<'_>,
        mut cursor: &mut dyn FnMut() -> GraphicsCursor,
        probed: bool,
    ) {
        self.emit_grid_changes(emit);
        if !self.options.enabled {
            emit(TerminalGraphicsSegment::Terminal(bytes.into()), None);
            return;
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
                    if through >= SYNC_BEGIN.len() {
                        buffer.extend_from_slice(&chunk[..through - SYNC_BEGIN.len()]);
                    } else {
                        let retained = buffer.len() - (SYNC_BEGIN.len() - through);
                        buffer.truncate(retained);
                    }
                    index += through;
                    if begin {
                        self.sync_deadline = Some(web_time::Instant::now() + SYNC_TIMEOUT);
                    } else {
                        self.commit_synchronized(emit, cursor);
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
            // Leave the first control and the byte that crosses the admission
            // limit to advance_byte. Each string kind has its own stop set.
            if matches!(self.state, ParserState::Osc(_) | ParserState::Apc(_) | ParserState::Dcs(_)) {
                let remaining = encoded_storage_limit()
                    .saturating_sub(1)
                    .saturating_sub(parser_state_len(&self.state));
                let run = &bytes[index..index + remaining.min(bytes.len() - index)];
                let osc = matches!(self.state, ParserState::Osc(_));
                let (data, stop): (&mut Vec<u8>, _) = match &mut self.state {
                    ParserState::Osc(data) => (data, memchr::memchr2(7, 0x1b, run)),
                    ParserState::Apc(data) => (data, memchr::memchr3(0x18, 0x1a, 0x1b, run)),
                    ParserState::Dcs(data) => {
                        let esc = memchr::memchr(0x1b, run);
                        let before = &run[..esc.unwrap_or(run.len())];
                        (data, memchr::memchr3(0x18, 0x1a, 0x9c, before).or(esc))
                    }
                    _ => unreachable!(),
                };
                let end = stop.unwrap_or(run.len());
                let len = if osc && self.opaque_osc {
                    end
                } else {
                    raw_st(&run[..end], utf8_tail_pending(data, 0)).unwrap_or(end)
                };
                if len != 0 {
                    data.extend_from_slice(&run[..len]);
                    index += len;
                    continue;
                }
            }
            if matches!(self.state, ParserState::Ground) {
                let remaining = &bytes[index..];
                let len = terminal_span(remaining, self.utf8_remaining);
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
                if let Some(wire) = complete_graphics_string(tail) {
                    self.emit_grid_changes(emit);
                    let data = &wire[2..wire.len() - 2];
                    if wire[1] == b'P' && self.options.sixel && looks_like_sixel(data) {
                        self.emit_sixel(wire, cursor(), &mut result);
                    } else if wire[1] == b'_' && self.options.kitty && data.starts_with(b"G") {
                        self.dispatch_kitty(&data[1..], cursor(), &mut result);
                    } else {
                        emit(TerminalGraphicsSegment::Terminal(wire.into()), None);
                    }
                    index += wire.len();
                    self.emit_result(&mut result, emit);
                    continue;
                }
                if let Some(frame) = Verbatim::scan_osc(tail)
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
            self.advance_byte(bytes[index], &mut cursor, &mut result, emit);
            self.emit_result(&mut result, emit);
            index += 1;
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

    pub fn sync_deadline(&self) -> Option<web_time::Instant> {
        self.sync_deadline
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
        if let Some(number) = self.number_by_image.remove(&id)
            && let Some(ids) = self.kitty_numbers.get_mut(&number)
        {
            ids.retain(|entry| *entry != id);
            if ids.is_empty() {
                self.kitty_numbers.remove(&number);
            }
        }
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
    pub fn commit_synchronized(
        &mut self,
        emit: &mut OrderedEmit<'_>,
        cursor: &mut dyn FnMut() -> GraphicsCursor,
    ) {
        self.sync_deadline = None;
        if let Some(buffer) = self.sync_buffer.take() {
            // The scoped callback cannot retain a reference beyond this replay.
            self.advance_ordered_inner(&buffer, emit, cursor, false);
        }
    }

    fn advance_byte<C>(
        &mut self, byte: u8, cursor: &mut C, result: &mut GraphicsAdvance, emit: &mut OrderedEmit<'_>,
    )
    where
        C: FnMut() -> GraphicsCursor,
    {
        let state = std::mem::replace(&mut self.state, ParserState::Ground);
        // Reject before a full buffer's next push doubles its allocation.
        if parser_state_len(&state) > encoded_storage_limit().saturating_sub(2) {
            self.state = ParserState::DiscardString {
                osc: matches!(state, ParserState::Osc(_) | ParserState::OscEsc(_)),
                escape: byte == 0x1b,
            };
            result.events.push(TerminalGraphicsEvent::Error(
                GraphicsError::StorageLimitExceeded.to_string(),
            ));
            return;
        }
        match state {
            ParserState::Ground => match byte {
                0x1b => self.state = ParserState::Esc,
                0x90 => self.state = ParserState::Dcs(Vec::new()),
                0x9f => self.state = ParserState::Apc(Vec::new()),
                _ => result.terminal_bytes.push(byte),
            },
            ParserState::Esc => match byte {
                b'[' => self.state = ParserState::SyncStart(2),
                b']' => {
                    self.opaque_osc = false;
                    self.state = ParserState::Osc(Zeroizing::new(b"\x1b]".to_vec()));
                }
                b'P' => self.state = ParserState::Dcs(Vec::new()),
                b'_' => self.state = ParserState::Apc(Vec::new()),
                _ => {
                    result.terminal_bytes.push(0x1b);
                    result.terminal_bytes.push(byte);
                }
            },
            ParserState::SyncStart(matched) => {
                if byte != SYNC_BEGIN[matched] {
                    let mut prefix = [0; SYNC_BEGIN.len()];
                    prefix[..matched].copy_from_slice(&SYNC_BEGIN[..matched]);
                    prefix[matched] = byte;
                    emit(TerminalGraphicsSegment::Terminal(prefix[..=matched].into()), None);
                } else if matched + 1 == SYNC_BEGIN.len() {
                    self.sync_buffer = Some(Zeroizing::new(Vec::new()));
                    self.sync_deadline = Some(web_time::Instant::now() + SYNC_TIMEOUT);
                } else {
                    self.state = ParserState::SyncStart(matched + 1);
                }
            }
            ParserState::Osc(mut data) => match byte {
                // Binary OSC owners retain their original framing. Classify
                // once, even when the payload contains thousands of C1 bytes.
                0x9c if std::str::from_utf8(&data).is_err() => {
                    self.opaque_osc = true;
                    data.push(byte);
                    self.state = self.parser_state_or_size_error(ParserState::Osc(data), result);
                }
                0x07 | 0x9c => self.finish_osc(data, emit, cursor, result),
                0x1b => self.state = ParserState::OscEsc(data),
                _ => {
                    data.push(byte);
                    self.state = self.parser_state_or_size_error(ParserState::Osc(data), result);
                }
            },
            ParserState::OscEsc(mut data) => match byte {
                b'\\' => self.finish_osc(data, emit, cursor, result),
                _ => {
                    data.extend_from_slice(&[0x1b, byte]);
                    emit(TerminalGraphicsSegment::Terminal(data.as_slice().into()), None);
                }
            },
            ParserState::Dcs(mut data) => match byte {
                0x18 | 0x1a => {}
                0x9c => self.dispatch_dcs(data, cursor(), result),
                0x1b => self.state = ParserState::DcsEsc(data),
                _ => {
                    data.push(byte);
                    self.state = self.parser_state_or_size_error(ParserState::Dcs(data), result);
                }
            },
            ParserState::DcsEsc(data) => match byte {
                b'\\' => self.dispatch_dcs(data, cursor(), result),
                _ => {
                    // ESC starts a new control sequence when it is not the string terminator.
                    self.state = ParserState::Esc;
                    self.advance_byte(byte, cursor, result, emit);
                }
            },
            ParserState::Apc(mut data) => match byte {
                0x9c => self.dispatch_apc(data, cursor(), result),
                0x18 | 0x1a => {}
                0x1b => self.state = ParserState::ApcEsc(data),
                _ => {
                    data.push(byte);
                    self.state = self.parser_state_or_size_error(ParserState::Apc(data), result);
                }
            },
            ParserState::ApcEsc(data) => match byte {
                b'\\' => self.dispatch_apc(data, cursor(), result),
                _ => {
                    // A new escape cancels the partial command, just as in
                    // the byte parser. Never feed its suffix to Kitty.
                    self.state = ParserState::Esc;
                    self.advance_byte(byte, cursor, result, emit);
                }
            },
            ParserState::DiscardString { osc, escape } => {
                if !matches!(byte, 0x18 | 0x1a | 0x9c)
                    && !(osc && byte == 0x07)
                    && !(escape && byte == b'\\')
                {
                    self.state = ParserState::DiscardString {
                        osc,
                        escape: byte == 0x1b,
                    };
                }
            }
        }
    }

    fn parser_state_or_size_error(
        &self,
        state: ParserState,
        result: &mut GraphicsAdvance,
    ) -> ParserState {
        if parser_state_len(&state) <= encoded_storage_limit() {
            state
        } else {
            result.events.push(TerminalGraphicsEvent::Error(
                GraphicsError::StorageLimitExceeded.to_string(),
            ));
            ParserState::Ground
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
        emit: &mut OrderedEmit<'_>,
        cursor: &mut dyn FnMut() -> GraphicsCursor,
        result: &mut GraphicsAdvance,
    ) {
        data.push(7);
        if let Some(frame) = Verbatim::scan_osc(&data) {
            self.dispatch_osc(frame, &data[2..data.len() - 1], emit, cursor, result);
        } else {
            emit(TerminalGraphicsSegment::Terminal(data.as_slice().into()), None);
        }
    }

    fn dispatch_osc(
        &mut self,
        frame: Verbatim<'_>,
        data: &[u8],
        emit: &mut OrderedEmit<'_>,
        cursor: &mut dyn FnMut() -> GraphicsCursor,
        result: &mut GraphicsAdvance,
    ) {
        if !self.options.iterm2_inline || !data.starts_with(b"1337;File=") {
            if frame.bytes().ends_with(b"\x07") {
                emit(TerminalGraphicsSegment::Terminal(frame.bytes().into()), Some(frame));
            } else {
                // Forwarding through graphics historically normalizes ST to BEL.
                let mut wire = Zeroizing::new(Vec::with_capacity(data.len() + 3));
                wire.extend_from_slice(&frame.bytes()[..data.len() + 2]);
                wire.push(7);
                emit(TerminalGraphicsSegment::Terminal(wire.as_slice().into()), Verbatim::scan_osc(&wire));
            }
            return;
        }

        if self.options.storage_limit_mb == 0 {
            return;
        }
        match self.decode_iterm2(&data[b"1337;File=".len()..], cursor()) {
            Ok((image, placement, advance)) => {
                result.events.push(TerminalGraphicsEvent::ImageReady(image));
                result.events.push(TerminalGraphicsEvent::Place(placement));
                result.terminal_bytes.extend(advance);
            }
            Err(error) => result
                .events
                .push(TerminalGraphicsEvent::Error(error.to_string())),
        }
    }

    fn dispatch_dcs(
        &mut self,
        data: Vec<u8>,
        cursor: GraphicsCursor,
        result: &mut GraphicsAdvance,
    ) {
        if !self.options.sixel || !looks_like_sixel(&data) {
            result.terminal_bytes.extend_from_slice(b"\x1bP");
            result.terminal_bytes.extend_from_slice(&data);
            result.terminal_bytes.extend_from_slice(b"\x1b\\");
            return;
        }

        let mut sequence = Vec::with_capacity(data.len() + 4);
        sequence.extend_from_slice(b"\x1bP");
        sequence.extend_from_slice(&data);
        sequence.extend_from_slice(b"\x1b\\");

        self.emit_sixel(&sequence, cursor, result);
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
    ) -> Result<(TerminalImageData, TerminalImagePlacement, Vec<u8>), GraphicsError> {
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
        let width = params
            .get("width")
            .and_then(|value| parse_pixel_size(value, decoded.width));
        let height = params
            .get("height")
            .and_then(|value| parse_pixel_size(value, decoded.height));
        let mut image = terminal_image_data_from_decoded(
            self.next_id(),
            TerminalImageProtocol::Iterm2,
            decoded,
            name,
        );
        image.width = width.unwrap_or(image.width);
        image.height = height.unwrap_or(image.height);
        let do_not_move = params
            .get("doNotMoveCursor")
            .is_some_and(|value| value == "1" || value.eq_ignore_ascii_case("true"));
        let (placement, advance) = self.placement_for_image(
            image.id,
            image.protocol,
            image.width,
            image.height,
            cursor,
            PlacementOptions {
                move_cursor: !do_not_move,
                cols: None,
                rows: None,
                source_x: 0,
                source_y: 0,
                source_width: image.width,
                source_height: image.height,
                z_index: 0,
            },
        );
        Ok((image, placement, advance))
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
        // Preallocate the validated canvas once. The dependency otherwise reallocates
        // and copies the entire canvas on every horizontal or vertical expansion.
        let _workspace = reserve_decode_workspace(
            bytes
                .saturating_add(sequence.len())
                .saturating_add(16 * 1024),
        )?;
        let private = self
            .grid_events
            .as_ref()
            .and_then(|g| g.sixel_mode(1070))
            .unwrap_or(true);
        let mut prepared = String::from("\x1bP9;1q");
        if !private {
            for (index, color) in state.colors.iter().enumerate() {
                if let Some([space, a, b, c]) = color {
                    let _ = write!(prepared, "#{index};{space};{a};{b};{c}");
                }
            }
        }
        let _ = write!(prepared, "#0\"1;1;{};{}", scan.width, scan.height);
        let mut prepared = prepared.into_bytes();
        prepared.extend_from_slice(&sequence[scan.payload..]);
        let decoded = icy_sixel::SixelImage::decode(&prepared)
            .map_err(|error| GraphicsError::Decode(error.to_string()))?;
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
        let (mut placement, _) = self.placement_for_image(
            image.id,
            image.protocol,
            width,
            display_height,
            image_cursor,
            PlacementOptions {
                move_cursor: false,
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
            serial: self.next_placement_serial,
            fixed,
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
        self.next_placement_serial += 1;
        enforce_storage_limit(
            (self.sixel_placements.len() + 1)
                .saturating_mul(std::mem::size_of::<TerminalImagePlacement>() * 2),
            MAX_GRAPHICS_METADATA_MB,
        )?;
        if let Some(grid) = &self.grid_events
            && !fixed
        {
            grid.set_anchor(
                self.alternate_screen,
                placement.sixel.as_ref().unwrap().serial,
                Some(oxideterm_terminal_engine_core::index::Point::new(
                    oxideterm_terminal_engine_core::index::Line(placement.line),
                    oxideterm_terminal_engine_core::index::Column(placement.col),
                )),
            );
        }
        self.sixel_placements.push(placement.clone());
        self.track_sixel_screens();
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
    ) -> Result<(TerminalImagePlacement, Vec<u8>), GraphicsError> {
        let image_id = params
            .get("i")
            .and_then(|value| value.parse::<u64>().ok())
            .map(TerminalImageId)
            .ok_or(GraphicsError::UnsupportedImage)?;
        let image = self
            .kitty_images
            .get(&image_id)
            .ok_or(GraphicsError::UnsupportedImage)?;
        if parse_u32(params.get("X")).unwrap_or(0) >= u32::from(cursor.cell_width.max(1))
            || parse_u32(params.get("Y")).unwrap_or(0) >= u32::from(cursor.cell_height.max(1))
            || parse_u32(params.get("x")).unwrap_or(0) >= image.width
            || parse_u32(params.get("y")).unwrap_or(0) >= image.height
        {
            return Err(GraphicsError::InvalidCommand);
        }
        let mut placement_options =
            kitty_placement_options(params, image.width, image.height, cursor);
        placement_options.move_cursor = false;
        Ok(self.placement_for_image(
            image_id,
            TerminalImageProtocol::Kitty,
            image.width,
            image.height,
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
    ) -> (TerminalImagePlacement, Vec<u8>) {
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
        let placement = TerminalImagePlacement {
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
        };
        let advance = if options.move_cursor {
            advance_bytes(cursor.col, cols, rows, cursor.cols)
        } else {
            Vec::new()
        };
        (placement, advance)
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
    let (cols, rows) = complete_kitty_display_cells(cols, rows, source.2, source.3, cursor);
    PlacementOptions {
        move_cursor: !params.get("C").is_some_and(|value| value == "1"),
        cols,
        rows,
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
    cursor: GraphicsCursor,
) -> (Option<usize>, Option<usize>) {
    match (cols, rows) {
        (Some(cols), None) => {
            let pixel_width = cols as u64 * u64::from(cursor.cell_width.max(1));
            let pixel_height = pixel_width.saturating_mul(u64::from(source_height))
                / u64::from(source_width.max(1));
            let rows = pixel_height
                .div_ceil(u64::from(cursor.cell_height.max(1)))
                .max(1) as usize;
            (Some(cols), Some(rows))
        }
        (None, Some(rows)) => {
            let pixel_height = rows as u64 * u64::from(cursor.cell_height.max(1));
            let pixel_width = pixel_height.saturating_mul(u64::from(source_width))
                / u64::from(source_height.max(1));
            let cols = pixel_width
                .div_ceil(u64::from(cursor.cell_width.max(1)))
                .max(1) as usize;
            (Some(cols), Some(rows))
        }
        both => both,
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
    let out_alpha = source_alpha + dest_alpha * inverse_source_alpha / 255;
    if out_alpha == 0 {
        dest.copy_from_slice(&[0, 0, 0, 0]);
        return;
    }
    for channel in 0..3 {
        let source_premultiplied = u32::from(source[channel]) * source_alpha;
        let dest_premultiplied = u32::from(dest[channel]) * dest_alpha * inverse_source_alpha / 255;
        dest[channel] = ((source_premultiplied + dest_premultiplied) / out_alpha) as u8;
    }
    dest[3] = out_alpha as u8;
}

fn rects_overlap(ax: u32, ay: u32, bx: u32, by: u32, width: u32, height: u32) -> bool {
    let a_right = ax.saturating_add(width);
    let a_bottom = ay.saturating_add(height);
    let b_right = bx.saturating_add(width);
    let b_bottom = by.saturating_add(height);
    ax < b_right && bx < a_right && ay < b_bottom && by < a_bottom
}

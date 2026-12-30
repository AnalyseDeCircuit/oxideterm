pub const DEFAULT_PIXEL_LIMIT: u32 = 16_777_216;
pub const DEFAULT_STORAGE_LIMIT_MB: u32 = 256;
// Growing the cache must not grow protocol buffers or codec workspaces with it.
const MAX_TRANSFER_MB: u32 = 64;
const MAX_DECODE_BYTES: usize = 64 * 1024 * 1024;
const MAX_DECODE_WORKSPACE_BYTES: usize = 256 * 1024 * 1024;
const MAX_GRAPHICS_METADATA_MB: u32 = 16;

/// Per-session authority for Kitty's local-file transmission modes.
#[derive(Clone)]
pub struct KittyFileTransmissionControl {
    inner: Arc<Mutex<KittyFileTransmissionSession>>,
}

struct KittyFileTransmissionSession {
    generation: u64,
    state: KittyFileTransmissionState,
}

enum KittyFileTransmissionState {
    AwaitingDecision { request_pending: bool },
    Denied,
    Trusted,
    Closed,
}

/// A confirmation can only change the authority of the session that opened it.
#[derive(Clone, PartialEq, Eq)]
pub struct KittyFileTransmissionPrompt {
    control: KittyFileTransmissionControl,
    generation: u64,
}

impl KittyFileTransmissionPrompt {
    pub fn resolve(&self, allow: bool) -> std::io::Result<bool> {
        let mut session = self
            .control
            .inner
            .lock()
            .map_err(|_| std::io::Error::other("Kitty file authorization is unavailable"))?;
        if session.generation != self.generation
            || matches!(session.state, KittyFileTransmissionState::Closed)
        {
            return Ok(false);
        }
        session.state = if allow {
            KittyFileTransmissionState::Trusted
        } else {
            KittyFileTransmissionState::Denied
        };
        Ok(true)
    }
}

impl KittyFileTransmissionControl {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(Mutex::new(KittyFileTransmissionSession {
                generation: 0,
                state: KittyFileTransmissionState::AwaitingDecision {
                    request_pending: false,
                },
            })),
        }
    }

    pub fn authorization_prompt(&self) -> Option<KittyFileTransmissionPrompt> {
        let session = self.inner.lock().ok()?;
        (!matches!(session.state, KittyFileTransmissionState::Closed)).then(|| {
            KittyFileTransmissionPrompt {
                control: self.clone(),
                generation: session.generation,
            }
        })
    }

    pub fn pending_authorization_prompt(&self) -> Option<KittyFileTransmissionPrompt> {
        let session = self.inner.lock().ok()?;
        matches!(
            session.state,
            KittyFileTransmissionState::AwaitingDecision {
                request_pending: true
            }
        )
        .then(|| KittyFileTransmissionPrompt {
            control: self.clone(),
            generation: session.generation,
        })
    }

    fn reset_session(&self) {
        if let Ok(mut session) = self.inner.lock() {
            session.generation = session.generation.wrapping_add(1);
            session.state = KittyFileTransmissionState::AwaitingDecision {
                request_pending: false,
            };
        }
    }

    pub fn close_session(&self) {
        if let Ok(mut session) = self.inner.lock() {
            session.state = KittyFileTransmissionState::Closed;
        }
    }

    pub fn request_authorization(&self) {
        self.note_authorization_request();
    }

    fn note_authorization_request(&self) {
        if let Ok(mut session) = self.inner.lock()
            && let KittyFileTransmissionState::AwaitingDecision { request_pending } =
                &mut session.state
        {
            *request_pending = true;
        }
    }

    fn is_authorized(&self) -> bool {
        self.inner
            .lock()
            .is_ok_and(|session| matches!(session.state, KittyFileTransmissionState::Trusted))
    }
}

impl Default for KittyFileTransmissionControl {
    fn default() -> Self {
        Self::new()
    }
}

impl std::fmt::Debug for KittyFileTransmissionControl {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let decision = self
            .inner
            .lock()
            .map(|session| match session.state {
                KittyFileTransmissionState::AwaitingDecision { .. } => "awaiting-decision",
                KittyFileTransmissionState::Denied => "denied",
                KittyFileTransmissionState::Trusted => "trusted",
                KittyFileTransmissionState::Closed => "closed",
            })
            .unwrap_or("unavailable");
        formatter
            .debug_struct("KittyFileTransmissionControl")
            .field("decision", &decision)
            .finish()
    }
}

impl PartialEq for KittyFileTransmissionControl {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.inner, &other.inner)
    }
}

impl Eq for KittyFileTransmissionControl {}

/// Live resource limits are independent of transport capabilities and file grants.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GraphicsLimits {
    pub pixel_limit: u32,
    /// Zero consumes the protocols without decoding payloads.
    pub storage_limit_mb: u32,
}

#[derive(Clone, Debug)]
pub struct GraphicsOptions {
    pub enabled: bool,
    pub sixel: bool,
    pub iterm2_inline: bool,
    pub kitty: bool,
    pub pixel_limit: u32,
    pub storage_limit_mb: u32,
    pub show_placeholder: bool,
    pub kitty_file_transmission: KittyFileTransmissionControl,
}

impl GraphicsOptions {
    pub fn set_limits(&mut self, limits: GraphicsLimits) {
        self.pixel_limit = limits.pixel_limit;
        self.storage_limit_mb = limits.storage_limit_mb;
    }
}

impl PartialEq for GraphicsOptions {
    fn eq(&self, other: &Self) -> bool {
        // The session capability is runtime state, not a graphics preference.
        self.enabled == other.enabled
            && self.sixel == other.sixel
            && self.iterm2_inline == other.iterm2_inline
            && self.kitty == other.kitty
            && self.pixel_limit == other.pixel_limit
            && self.storage_limit_mb == other.storage_limit_mb
            && self.show_placeholder == other.show_placeholder
    }
}

impl Eq for GraphicsOptions {}

impl Default for GraphicsOptions {
    fn default() -> Self {
        Self {
            enabled: true,
            sixel: true,
            iterm2_inline: true,
            kitty: true,
            pixel_limit: DEFAULT_PIXEL_LIMIT,
            storage_limit_mb: DEFAULT_STORAGE_LIMIT_MB,
            show_placeholder: true,
            kitty_file_transmission: KittyFileTransmissionControl::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct TerminalImageId(pub u64);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TerminalImageProtocol {
    Iterm2,
    Kitty,
    Sixel,
}

#[derive(Clone, Debug)]
pub struct TerminalImageData {
    pub id: TerminalImageId,
    pub protocol: TerminalImageProtocol,
    pub version: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
    /// Shares the admission with every snapshot and renderer retaining these pixels.
    pub memory: Option<ImageMemoryLease>,
    pub frames: TerminalImageFrames,
    pub animation: TerminalImageAnimationState,
    pub name: Option<String>,
}

// Admission ownership does not change the pixels or protocol state of a snapshot.
impl PartialEq for TerminalImageData {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.protocol == other.protocol
            && self.version == other.version
            && self.width == other.width
            && self.height == other.height
            && self.rgba == other.rgba
            && self.frames == other.frames
            && self.animation == other.animation
            && self.name == other.name
    }
}
impl Eq for TerminalImageData {}

/// Completed blocks are immutable across snapshots. Appending a frame only
/// copies the right spine and the last small block, never the full animation.
#[derive(Clone, Debug, Default)]
pub struct TerminalImageFrames {
    root: Option<Arc<FrameBlock>>,
    len: usize,
}

#[derive(Clone, Debug)]
enum FrameBlock {
    Leaf(Vec<TerminalImageFrame>),
    Branch(TerminalImageFrames, TerminalImageFrames),
}

impl TerminalImageFrames {
    pub fn len(&self) -> usize { self.len }
    pub fn is_empty(&self) -> bool { self.len == 0 }

    pub fn capacity(&self) -> usize {
        match self.root.as_deref() {
            None => 0,
            Some(FrameBlock::Leaf(v)) => v.capacity(),
            Some(FrameBlock::Branch(left, right)) => left.capacity() + right.capacity(),
        }
    }

    pub fn push(&mut self, frame: TerminalImageFrame) {
        const BLOCK: usize = 32;
        if self.len >= BLOCK && self.len.is_power_of_two() {
            let full = std::mem::take(self);
            self.len = full.len;
            self.root = Some(Arc::new(FrameBlock::Branch(full, Self::default())));
        }
        let root = self.root.get_or_insert_with(|| Arc::new(FrameBlock::Leaf(Vec::new())));
        match Arc::make_mut(root) {
            FrameBlock::Leaf(v) => v.push(frame),
            FrameBlock::Branch(_, right) => right.push(frame),
        }
        self.len += 1;
    }

    fn slice_at(&self, i: usize) -> &[TerminalImageFrame] {
        if i >= self.len { return &[]; }
        match self.root.as_deref().unwrap() {
            FrameBlock::Leaf(v) => &v[i..],
            FrameBlock::Branch(left, right) => {
                if i < left.len { left.slice_at(i) } else { right.slice_at(i - left.len) }
            }
        }
    }

    pub fn get(&self, i: usize) -> Option<&TerminalImageFrame> {
        self.slice_at(i).first()
    }

    pub fn get_mut(&mut self, i: usize) -> Option<&mut TerminalImageFrame> {
        if i >= self.len { return None; }
        match Arc::make_mut(self.root.as_mut()?) {
            FrameBlock::Leaf(v) => v.get_mut(i),
            FrameBlock::Branch(left, right) => {
                if i < left.len { left.get_mut(i) } else { right.get_mut(i - left.len) }
            }
        }
    }

    pub fn remove(&mut self, i: usize) -> TerminalImageFrame {
        // Deletion renumbers subsequent frames. Keep earlier snapshots intact.
        let mut frames: Vec<_> = self.iter().cloned().collect();
        let removed = frames.remove(i);
        *self = frames.into();
        removed
    }

    pub fn iter(&self) -> TerminalFrameIter<'_> {
        TerminalFrameIter { frames: self, next: 0, tail: &[] }
    }
}

impl PartialEq for TerminalImageFrames {
    fn eq(&self, other: &Self) -> bool {
        self.len == other.len && self.iter().eq(other.iter())
    }
}
impl Eq for TerminalImageFrames {}

impl std::ops::Index<usize> for TerminalImageFrames {
    type Output = TerminalImageFrame;
    fn index(&self, i: usize) -> &Self::Output { self.get(i).unwrap() }
}
impl std::ops::IndexMut<usize> for TerminalImageFrames {
    fn index_mut(&mut self, i: usize) -> &mut Self::Output { self.get_mut(i).unwrap() }
}
impl From<Vec<TerminalImageFrame>> for TerminalImageFrames {
    fn from(v: Vec<TerminalImageFrame>) -> Self {
        if v.len() <= 32 {
            Self { len: v.len(), root: (!v.is_empty()).then(|| Arc::new(FrameBlock::Leaf(v))) }
        } else {
            v.into_iter().collect()
        }
    }
}
impl FromIterator<TerminalImageFrame> for TerminalImageFrames {
    fn from_iter<I: IntoIterator<Item = TerminalImageFrame>>(it: I) -> Self {
        let mut frames = Self::default();
        for frame in it { frames.push(frame); }
        frames
    }
}

pub struct TerminalFrameIter<'a> {
    frames: &'a TerminalImageFrames,
    next: usize,
    tail: &'a [TerminalImageFrame],
}

impl<'a> Iterator for TerminalFrameIter<'a> {
    type Item = &'a TerminalImageFrame;
    fn next(&mut self) -> Option<Self::Item> {
        if self.tail.is_empty() { self.tail = self.frames.slice_at(self.next); }
        let (frame, tail) = self.tail.split_first()?;
        self.tail = tail;
        self.next += 1;
        Some(frame)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.frames.len - self.next;
        (remaining, Some(remaining))
    }
}
impl ExactSizeIterator for TerminalFrameIter<'_> {}
impl<'a> IntoIterator for &'a TerminalImageFrames {
    type Item = &'a TerminalImageFrame;
    type IntoIter = TerminalFrameIter<'a>;
    fn into_iter(self) -> Self::IntoIter { self.iter() }
}

#[derive(Clone, Debug)]
pub struct TerminalImageFrame {
    pub rgba: Arc<[u8]>,
    pub memory: Option<ImageMemoryLease>,
    pub delay_ms_numerator: u32,
    pub delay_ms_denominator: u32,
    pub gapless: bool,
}

impl PartialEq for TerminalImageFrame {
    fn eq(&self, other: &Self) -> bool {
        self.rgba == other.rgba
            && self.delay_ms_numerator == other.delay_ms_numerator
            && self.delay_ms_denominator == other.delay_ms_denominator
            && self.gapless == other.gapless
    }
}
impl Eq for TerminalImageFrame {}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TerminalImageAnimationState {
    pub running: bool,
    pub loading: bool,
    pub current_frame: usize,
    pub loop_limit: Option<u32>,
    pub control_serial: u64,
    pub seek: Option<usize>,
    pub reset_loops: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalImagePlacement {
    pub id: TerminalImageId,
    pub protocol: TerminalImageProtocol,
    pub line: i32,
    pub row: usize,
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
    pub pixel_width: u32,
    pub pixel_height: u32,
    pub source_x: u32,
    pub source_y: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub z_index: i32,
    pub placeholder: bool,
    pub kitty: Option<KittyPlacement>,
    pub sixel: Option<SixelPlacement>,
    pub alternate_screen: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SixelPlacement {
    sizing: Option<ItermSizing>,
    // Sixel and inline iTerm images share cell-aligned raster damage and anchors.
    pub page: usize,
    pub serial: u64,
    pub fixed: bool,
    pub clip_top: usize,
    pub clip_bottom: usize,
    pub clip_left: usize,
    pub clip_right: usize,
    pub column_offset: i64,
    /// Opaque Sixel backgrounds are resolved against the terminal palette in snapshots.
    pub background: Option<oxideterm_terminal_engine_core::attributes::Color>,
}

impl SixelPlacement {
    pub fn background_rgb(&self) -> Option<[u8; 3]> {
        match self.background {
            Some(oxideterm_terminal_engine_core::attributes::Color::Spec(rgb)) => Some([rgb.r, rgb.g, rgb.b]),
            _ => None,
        }
    }
}

/// Protocol placement identity is independent of the shared pixel resource.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KittyPlacement {
    explicit_cols: bool,
    explicit_rows: bool,
    pub page: usize,
    pub serial: u64,
    pub id: u32,
    pub offset_x: u32,
    pub offset_y: u32,
    pub clip_left: usize,
    pub clip_right: usize,
    pub scaled: bool,
    pub virtual_placement: bool,
    pub parent: Option<(TerminalImageId, u32, i32, i32)>,
    pub clip_top: usize,
    pub clip_bottom: usize,
    pub image_id: u32,
    pub column_offset: i64,
    pub hidden: bool,
    pub unicode: Option<KittyPlaceholderRegion>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct KittyPlaceholderRegion {
    pub row: usize,
    pub col: usize,
    pub cols: usize,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TerminalGraphicsEvent {
    ImageReady(TerminalImageData),
    ImageUpdated(TerminalImageData),
    Place(TerminalImagePlacement),
    Delete { id: Option<TerminalImageId> },
    DeletePlacements { id: Option<TerminalImageId> },
    DeletePlacement { serial: u64 },
    Screen { alternate: bool },
    MoveCursor { cols: usize, rows: usize },
    SixelCursor { rows: usize, column: usize },
    Batch(Vec<TerminalGraphicsEvent>),
    Respond(Vec<u8>),
    Error(String),
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct GraphicsAdvance {
    pub terminal_bytes: Vec<u8>,
    pub events: Vec<TerminalGraphicsEvent>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TerminalGraphicsSegment<'a> {
    Terminal(std::borrow::Cow<'a, [u8]>),
    Event(TerminalGraphicsEvent),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct GraphicsCursor {
    pub line: i32,
    pub row: usize,
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
    pub cell_width: u16,
    pub cell_height: u16,
}

impl GraphicsCursor {
    pub fn image_cells(self, pixel_width: u32, pixel_height: u32) -> (usize, usize) {
        let cell_width = u32::from(self.cell_width).max(1);
        let cell_height = u32::from(self.cell_height).max(1);
        let cols = pixel_width.div_ceil(cell_width).max(1) as usize;
        let rows = pixel_height.div_ceil(cell_height).max(1) as usize;
        (cols.min(self.cols.max(1)), rows.min(self.rows.max(1)))
    }
}

#[derive(Debug, Error)]
pub enum GraphicsError {
    #[error("ENOPARENT:Parent placement not found")]
    ParentNotFound,
    #[error("ECYCLE:Relative placement cycle")]
    PlacementCycle,
    #[error("ETOODEEP:Relative placement depth exceeded")]
    PlacementDepth,
    #[error("EINVAL:Invalid graphics command")]
    InvalidCommand,
    #[error("ENOENT:Image or placement not found")]
    ImageNotFound,
    #[error("image is larger than the configured pixel limit")]
    PixelLimitExceeded,
    #[error("invalid base64 image payload")]
    InvalidBase64,
    #[error("unsupported image payload")]
    UnsupportedImage,
    #[error("Kitty local file transmission is disabled")]
    LocalFileTransmissionDisabled,
    #[error("Kitty local file transmission path is not allowed")]
    InvalidLocalFileTransmissionPath,
    #[error("Kitty local file transmission could not read the approved file")]
    LocalFileTransmissionAccessFailed,
    #[error("image payload is larger than the configured storage limit")]
    StorageLimitExceeded,
    #[error("{0}")]
    Decode(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum ParserState {
    DcsHeader(Vec<u8>),
    Forward(u8),
    ForwardEsc,
    Ground,
    Esc,
    SyncStart(usize),
    Osc(Zeroizing<Vec<u8>>),
    OscEsc(Zeroizing<Vec<u8>>),
    Dcs(Vec<u8>),
    DcsEsc(Vec<u8>),
    Apc(Vec<u8>),
    ApcEsc(Vec<u8>),
    DiscardString { osc: bool, pending: u8 },
    DiscardEsc,
}

/// Sampled after the preceding terminal span has updated DEC modes.
#[derive(Clone, Copy)]
pub struct GraphicsContext {
    pub cursor: GraphicsCursor,
    pub c1: bool,
    pub legacy: bool,
    pub vt52: bool,
    pub substitute: bool,
}

impl From<GraphicsCursor> for GraphicsContext {
    fn from(cursor: GraphicsCursor) -> Self {
        // Standalone graphics consumers have no display to render SUB.
        Self { cursor, c1: true, legacy: false, vt52: false, substitute: false }
    }
}

pub struct GraphicsIngress {
    utf8_wire: bool,
    st_tail: oxideterm_terminal_engine_core::stream::StTail,
    options: GraphicsOptions,
    state: ParserState,
    utf8_remaining: u8,
    opaque_osc: bool,
    next_image_id: u64,
    // Continuations have no stream ID; only one transfer can be pending.
    kitty_chunks: Option<Box<KittyChunkAssembly>>,
    // iTerm2 parts have no transaction ID and are local to this stream.
    iterm_parts: Option<(Zeroizing<Vec<u8>>, web_time::Instant)>,
    kitty_images: HashMap<TerminalImageId, TerminalImageData>,
    kitty_numbers: HashMap<(bool, u32), Vec<TerminalImageId>>,
    kitty_wire_ids: HashMap<(bool, u32), TerminalImageId>,
    kitty_placements: KittyPlacements,
    alternate_anonymous: std::collections::HashSet<TerminalImageId>,
    wire_by_image: HashMap<TerminalImageId, (bool, u32)>,
    next_wire: [u32; 2],
    number_by_image: HashMap<TerminalImageId, (bool, u32)>,
    placeholder_count: usize,
    dirty_rows: std::collections::HashSet<(bool, usize, i32)>,
    sixel_spare: Vec<TerminalImagePlacement>,
    sixel_placements: Vec<TerminalImagePlacement>,
    sixel_state: Option<Box<SixelState>>,
    next_placement_serial: u64,
    grid_events: Option<oxideterm_terminal_engine_core::screen::graphics::GraphicsGridEvents>,
    alternate_screen: bool,
    pages: [usize; 2],
    placeholder_rows: HashMap<(bool, usize, i32), Vec<IndexedPlaceholder>>,
    placeholder_rendered: RenderedPlaceholders,
    placeholders_changed: bool,
    placeholder_index_incomplete: bool,
    image_order: ImageOrder,
    storage_bytes: usize,
    sync_buffer: Option<Zeroizing<Vec<u8>>>,
    sync_deadline: Option<web_time::Instant>,
    upload_deadline: Option<web_time::Instant>,
}

struct KittyChunkAssembly {
    action: KittyAction,
    params: HashMap<String, String>,
    encoded_len: usize,
    tail: Zeroizing<[u8; 4]>,
    // Defer invalid Base64 to the final command so validation and replies
    // follow the original protocol order, even on cancelled transfers.
    decoded: Option<Zeroizing<Vec<u8>>>,
}

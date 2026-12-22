//! A group begins with a primary value and includes all its colon subparameters.
//! The wire limit counts values, not groups; empty fields occupy a slot too.

pub(super) const MAX_PARAMS: usize = 32;

pub struct Params<'a> {
    values: &'a [u16],
    widths: &'a [u8],
}

impl<'a> Params<'a> {
    #[inline]
    pub(super) fn new((values, widths): (&'a [u16], &'a [u8])) -> Self {
        debug_assert_eq!(values.len(), widths.len());
        debug_assert!(values.len() <= MAX_PARAMS);
        Self { values, widths }
    }

    #[inline]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    #[inline]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    #[inline]
    pub fn iter(&self) -> ParamsIter<'_> {
        ParamsIter { params: self, index: 0 }
    }
}

pub struct ParamsIter<'a> {
    params: &'a Params<'a>,
    index: usize,
}

impl<'a> Iterator for ParamsIter<'a> {
    type Item = &'a [u16];

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        let start = self.index;
        let width = *self.params.widths.get(start)? as usize;
        debug_assert_ne!(width, 0);
        self.index += width;
        Some(&self.params.values[start..self.index])
    }
}

/// Reused across speculative records. Widths inside a group need no clearing:
/// only the start of a completed group is ever read.
#[derive(Default)]
pub struct ParamBuffer {
    values: [u16; MAX_PARAMS],
    widths: [u8; MAX_PARAMS],
    start: usize,
    len: usize,
}

impl ParamBuffer {
    #[inline]
    pub(super) fn clear(&mut self) {
        self.start = 0;
        self.len = 0;
    }

    #[inline]
    pub(super) fn is_full(&self) -> bool {
        self.len == MAX_PARAMS
    }

    #[inline]
    pub(super) fn push(&mut self, value: u16, continues: bool) {
        self.values[self.len] = value;
        self.len += 1;
        // Only finished groups can be observed by the speculative reader.
        if !continues {
            self.widths[self.start] = (self.len - self.start) as u8;
            self.start = self.len;
        }
    }

    #[inline]
    pub(super) fn completed(&self) -> Params<'_> {
        debug_assert_eq!(self.start, self.len);
        Params::new((&self.values[..self.len], &self.widths[..self.len]))
    }
}

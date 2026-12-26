//! Each slot holds one value, including empty fields. A set bit joins that
//! slot to the next one. Plain semicolon lists need no per-group metadata.

pub(super) const MAX_PARAMS: usize = u32::BITS as usize;

pub struct Params<'a> {
    values: &'a [u16],
    joins: u32,
}

impl<'a> Params<'a> {
    #[inline]
    pub(crate) fn first(&self) -> u16 {
        self.values.first().copied().unwrap_or(0)
    }

    #[inline]
    pub(crate) fn plain(&self) -> Option<&'a [u16]> {
        (self.joins == 0).then_some(self.values)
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
    pub fn iter(&self) -> ParamsIter<'a> {
        ParamsIter { rest: self.values, joins: self.joins }
    }
}

pub struct ParamsIter<'a> {
    rest: &'a [u16],
    joins: u32,
}

impl<'a> Iterator for ParamsIter<'a> {
    type Item = &'a [u16];

    #[inline]
    fn next(&mut self) -> Option<Self::Item> {
        if self.rest.is_empty() {
            return None;
        }
        let width = if self.joins == 0 {
            1
        } else {
            let width = self.joins.trailing_ones() + 1;
            // A colon group can fill all 32 slots.
            self.joins = self.joins.checked_shr(width).unwrap_or(0);
            width as usize
        };
        let (group, rest) = self.rest.split_at(width);
        self.rest = rest;
        Some(group)
    }
}

/// Reused by the stream parser and by the speculative record cursor.
#[derive(Clone, Default)]
pub struct ParamBuffer {
    values: [u16; MAX_PARAMS],
    joins: u32,
    len: usize,
}

impl ParamBuffer {
    #[inline]
    pub(super) fn finish<'a>(&'a mut self, value: &'a u16) -> Params<'a> {
        if self.len == 0 {
            Params { values: std::slice::from_ref(value), joins: 0 }
        } else {
            self.push(*value, false);
            self.completed()
        }
    }

    #[inline]
    pub(super) fn clear(&mut self) {
        self.joins = 0;
        self.len = 0;
    }

    #[inline]
    pub(super) fn is_full(&self) -> bool {
        self.len == MAX_PARAMS
    }

    #[inline]
    pub(super) fn push(&mut self, value: u16, continues: bool) {
        self.values[self.len] = value;
        if continues {
            self.joins |= 1 << self.len;
        }
        self.len += 1;
    }

    #[inline]
    pub(super) fn completed(&self) -> Params<'_> {
        // An overflow after a trailing colon still reports the truncated
        // group to observers, with the ignore flag set by the parser.
        Params { values: &self.values[..self.len], joins: self.joins & (u32::MAX >> 1) }
    }
}

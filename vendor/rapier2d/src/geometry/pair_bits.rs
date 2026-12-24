use super::ColliderHandle;
use crate::alloc_prelude::Vec;

/// One bit per unordered pair of arena slots. The caller controls the
/// lifetime of the bits and handles pairs outside the bounded table.
#[derive(Clone, Default)]
pub(crate) struct PairBits(Vec<u64>);

impl PairBits {
    // At most 65,472 bytes, even for a sparse arena.
    const SLOT_LIMIT: u32 = 1024;

    #[inline]
    pub(crate) fn in_bounds_raw(a: u32, b: u32) -> bool {
        let hi = a.max(b);
        hi < Self::SLOT_LIMIT && a != b
    }

    #[inline]
    fn location_raw(a: u32, b: u32) -> Option<(usize, u64)> {
        let (lo, hi) = (a.min(b), a.max(b));
        if hi >= Self::SLOT_LIMIT || lo == hi {
            return None;
        }

        // Row hi contains exactly the hi partners in 0..hi.
        let bit = (hi * (hi - 1) / 2 + lo) as usize;
        Some((bit / 64, 1 << (bit % 64)))
    }

    #[inline]
    pub(crate) fn clear_all(&mut self) {
        self.0.fill(0);
    }

    #[inline]
    pub(crate) fn clear_and_match_len(&mut self, other: &Self) {
        self.0.fill(0);
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
    }

    /// Fast query for ordered slots `lo < hi` when `hi < SLOT_LIMIT` is checked.
    #[inline]
    pub(crate) fn contains_ordered_raw(&self, lo: u32, hi: u32) -> Option<bool> {
        if hi >= Self::SLOT_LIMIT {
            return None;
        }
        let bit = (hi * (hi - 1) / 2 + lo) as usize;
        let word = bit >> 6;
        Some(word < self.0.len() && (self.0[word] & (1u64 << (bit & 63))) != 0)
    }

    #[inline]
    pub(crate) fn set_if_capacity_raw(&mut self, a: u32, b: u32) {
        let (lo, hi) = if a < b { (a, b) } else { (b, a) };
        let bit = (hi * (hi - 1) / 2 + lo) as usize;
        let word = bit >> 6;
        if word < self.0.len() {
            self.0[word] |= 1u64 << (bit & 63);
        } else {
            let rows = (hi as usize + 1).next_power_of_two();
            self.0.resize((rows * (rows - 1) / 2).div_ceil(64), 0);
            self.0[word] |= 1u64 << (bit & 63);
        }
    }

    #[inline]
    pub(crate) fn contains_raw(&self, a: u32, b: u32) -> Option<bool> {
        let (word, mask) = Self::location_raw(a, b)?;
        Some(word < self.0.len() && (self.0[word] & mask) != 0)
    }

    /// Some(true) for a first visit, Some(false) for a repeat.
    #[inline]
    pub(crate) fn insert_raw(&mut self, a: u32, b: u32) -> Option<bool> {
        let (word, mask) = Self::location_raw(a, b)?;
        if word >= self.0.len() {
            let hi = a.max(b);
            let rows = (hi as usize + 1).next_power_of_two();
            self.0.resize((rows * (rows - 1) / 2).div_ceil(64), 0);
        }
        let first = self.0[word] & mask == 0;
        self.0[word] |= mask;
        Some(first)
    }

    /// Some(true) for a first visit, Some(false) for a repeat.
    #[inline]
    pub(crate) fn insert(&mut self, a: ColliderHandle, b: ColliderHandle) -> Option<bool> {
        self.insert_raw(a.into_raw_parts().0, b.into_raw_parts().0)
    }

    #[inline]
    pub(crate) fn remove_raw(&mut self, a: u32, b: u32) {
        if let Some((word, mask)) = Self::location_raw(a, b)
            && word < self.0.len()
        {
            self.0[word] &= !mask;
        }
    }

    #[inline]
    pub(crate) fn remove(&mut self, a: ColliderHandle, b: ColliderHandle) {
        self.remove_raw(a.into_raw_parts().0, b.into_raw_parts().0);
    }
}

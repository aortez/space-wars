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
    fn location(a: ColliderHandle, b: ColliderHandle) -> Option<(usize, u64)> {
        let a = a.into_raw_parts().0;
        let b = b.into_raw_parts().0;
        let (lo, hi) = (a.min(b), a.max(b));
        if hi >= Self::SLOT_LIMIT || lo == hi {
            return None;
        }

        // Row hi contains exactly the hi partners in 0..hi.
        let bit = (hi * (hi - 1) / 2 + lo) as usize;
        Some((bit / 64, 1 << (bit % 64)))
    }

    /// Some(true) for a first visit, Some(false) for a repeat.
    #[inline]
    pub(crate) fn insert(&mut self, a: ColliderHandle, b: ColliderHandle) -> Option<bool> {
        let (word, mask) = Self::location(a, b)?;
        if word >= self.0.len() {
            let hi = a.into_raw_parts().0.max(b.into_raw_parts().0);
            let rows = (hi as usize + 1).next_power_of_two();
            self.0.resize((rows * (rows - 1) / 2).div_ceil(64), 0);
        }
        let first = self.0[word] & mask == 0;
        self.0[word] |= mask;
        Some(first)
    }

    #[inline]
    pub(crate) fn remove(&mut self, a: ColliderHandle, b: ColliderHandle) {
        if let Some((word, mask)) = Self::location(a, b) {
            self.0[word] &= !mask;
        }
    }
}

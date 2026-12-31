/// Chances out of 1000, decided by a seed, so that a test fails again in the same way.
#[derive(Clone, Default)]
pub struct Faults {
    /// The request never arrives.
    pub refuse: u32,
    /// The server answers that it is busy.
    pub busy: u32,
    /// The request works and its answer is lost.
    pub lose: u32,
    /// The answer stops in the middle.
    pub cut: u32,
    /// A request that changes something arrives twice, and the second answer is the one sent.
    pub repeat: u32,
    /// The change feed lists its changes in another order, some of them twice.
    pub shuffle: u32,
    /// Before a request the owner removes the old versions and the deleted files.
    pub clean: u32,
    pub seed: u64,
}

impl Faults {
    pub(crate) fn happens(&mut self, chance: impl Fn(&Self) -> u32) -> bool {
        let chance = chance(self);
        chance > 0 && self.next() % 1000 < u64::from(chance)
    }

    pub(crate) fn below(&mut self, limit: usize) -> usize {
        usize::try_from(self.next()).unwrap_or(usize::MAX) % limit.max(1)
    }

    /// SplitMix64.
    fn next(&mut self) -> u64 {
        self.seed = self.seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut mixed = self.seed;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (mixed ^ (mixed >> 31)) >> 1
    }
}

//! Deterministic random numbers (same generators as PIC, so seeds give the same layouts).

pub fn next_unit(state: &mut u64) -> f32 {
    *state = state.wrapping_mul(2862933555777941757).wrapping_add(3037000493);
    ((*state >> 11) as f64 / ((1u64 << 53) - 1) as f64) as f32
}

pub fn mixed_seed(seed: u64, index: u64) -> u64 {
    let mut v = seed ^ index.wrapping_mul(0x9e3779b97f4a7c15);
    v ^= v >> 30;
    v = v.wrapping_mul(0xbf58476d1ce4e5b9);
    v ^= v >> 27;
    v = v.wrapping_mul(0x94d049bb133111eb);
    v ^ (v >> 31)
}

pub fn random_index(state: &mut u64, count: usize) -> usize {
    ((next_unit(state) * count as f32) as usize).min(count.saturating_sub(1))
}

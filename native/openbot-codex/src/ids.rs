use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};

fn random_bits() -> u64 {
    RandomState::new().build_hasher().finish()
}

pub fn mint() -> String {
    let (first, last) = (random_bits(), random_bits());
    format!(
        "{:08x}-{:04x}-4{:03x}-{:04x}-{:012x}",
        first >> 32,
        (first >> 16) & 0xffff,
        first & 0x0fff,
        0x8000 | ((last >> 48) & 0x3fff),
        last & 0xffff_ffff_ffff,
    )
}

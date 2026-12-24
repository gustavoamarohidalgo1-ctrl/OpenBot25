use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const LAST_SEQUENCE: u16 = 0x0fff;

struct Clock {
    last_ms: u64,
    sequence: u16,
}

static CLOCK: Mutex<Clock> = Mutex::new(Clock {
    last_ms: 0,
    sequence: 0,
});

fn next_tick() -> (u64, u16) {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    let mut clock = crate::lock(&CLOCK);
    if now > clock.last_ms {
        clock.last_ms = now;
        clock.sequence = 0;
    } else if clock.sequence < LAST_SEQUENCE {
        clock.sequence += 1;
    } else {
        clock.last_ms += 1;
        clock.sequence = 0;
    }
    (clock.last_ms, clock.sequence)
}

fn random_bits() -> u64 {
    RandomState::new().build_hasher().finish()
}

pub fn mint() -> String {
    let (milliseconds, sequence) = next_tick();
    let variant = 0x8000 | (random_bits() & 0x3fff);
    format!(
        "{:08x}-{:04x}-7{sequence:03x}-{variant:04x}-{:012x}",
        (milliseconds >> 16) & 0xffff_ffff,
        milliseconds & 0xffff,
        random_bits() & 0xffff_ffff_ffff,
    )
}

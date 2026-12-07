//! Exponential backoff for automatic reconnection.

use std::time::Duration;

/// Maximum number of automatic reconnect attempts before giving up.
pub const MAX_RECONNECT_ATTEMPTS: u8 = 5;

#[cfg_attr(
    not(test),
    expect(dead_code, reason = "used by Wi-Fi reconnect in step d")
)]
/// Delay before attempt `n` (1-based): 1, 2, 4, 8, 16 s.
pub fn reconnect_delay(attempt: u8) -> Duration {
    let exp = u32::from(attempt.clamp(1, MAX_RECONNECT_ATTEMPTS)) - 1;
    Duration::from_secs(1u64 << exp)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_double_and_cap() {
        let d: Vec<u64> = (1..=5).map(|n| reconnect_delay(n).as_secs()).collect();
        assert_eq!(d, vec![1, 2, 4, 8, 16]);
        assert_eq!(reconnect_delay(0).as_secs(), 1);
        assert_eq!(reconnect_delay(200).as_secs(), 16);
    }
}

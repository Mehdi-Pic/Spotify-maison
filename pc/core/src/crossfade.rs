//! Crossfade: how long two songs overlap, and how loud each one is meanwhile.

/// The longest setting, in seconds.
pub const MAX_SECS: u8 = 12;

/// Gains of the song that leaves and the one that comes in, `done` frames into a fade of
/// `total`. Equal power: the squares add up to 1, so the level does not dip in the middle.
pub fn gains(done: u64, total: u64) -> (f32, f32) {
    if done >= total {
        return (0.0, 1.0);
    }
    let x = done as f64 / total as f64 * std::f64::consts::FRAC_PI_2;
    (x.cos() as f32, x.sin() as f32)
}

/// How long the song that ends and the next one overlap (0: one after the other, no gap).
/// `album_follows`: the next song follows this one on their album (a live or mixed album must
/// stay whole). `same`: the song plays again (repeat one).
pub fn overlap_ms(setting_secs: u8, out_ms: i64, in_ms: i64, album_follows: bool, same: bool) -> u64 {
    if album_follows || same {
        return 0;
    }
    // At most a third of either song: a fade is over before the next one starts, and a short song
    // is still heard long enough to count as a play (half of it).
    let longest = out_ms.min(in_ms).max(0) as u64 / 3;
    (setting_secs.min(MAX_SECS) as u64 * 1000).min(longest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::needed_ms;

    #[test]
    fn the_power_stays_the_same_all_along() {
        let n = 48_000 * 6;
        for i in (0..=n).step_by(997) {
            let (o, c) = gains(i, n);
            assert!((o * o + c * c - 1.0).abs() < 1e-5, "{i}: {o} {c}");
        }
        assert_eq!((1.0, 0.0), gains(0, n));
        assert_eq!((0.0, 1.0), gains(n, n));
        assert_eq!((0.0, 1.0), gains(5, 0), "no division by zero");
        let (o, c) = gains(n / 2, n);
        assert!((o - 0.70711).abs() < 1e-4 && (c - 0.70711).abs() < 1e-4);
        let steps: Vec<_> = (0..=100).map(|i| gains(i, 100)).collect();
        assert!(steps.windows(2).all(|w| w[1].0 <= w[0].0 && w[1].1 >= w[0].1), "one falls, the other rises");
    }

    #[test]
    fn overlap_rules() {
        assert_eq!(0, overlap_ms(0, 200_000, 200_000, false, false));
        assert_eq!(6_000, overlap_ms(6, 200_000, 200_000, false, false));
        assert_eq!(12_000, overlap_ms(99, 200_000, 200_000, false, false), "12 s at most");
        assert_eq!(0, overlap_ms(6, 200_000, 200_000, true, false), "album in order");
        assert_eq!(0, overlap_ms(6, 200_000, 200_000, false, true), "repeat one");
        assert_eq!(5_000, overlap_ms(12, 200_000, 15_000, false, false), "short next song");
        assert_eq!(0, overlap_ms(12, 200_000, 0, false, false), "unknown length");
    }

    #[test]
    fn a_song_that_fades_out_still_counts_as_a_play() {
        for d in (10_000..400_000).step_by(1_000) {
            let heard = d - overlap_ms(MAX_SECS, d, d, false, false) as i64;
            assert!(heard >= needed_ms(d), "{d} ms");
        }
    }
}

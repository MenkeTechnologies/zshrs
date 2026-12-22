//! fish's `random` (fish 4.10 `src/builtins/random.rs`), with fish's generator: a seed
//! gives the numbers it gives in fish.

use super::getopt::getopt;
use std::sync::Mutex;

/// xoshiro256++ as the `rand` crate's `SmallRng` seeds and samples it.
struct Rng([u64; 4]);

static RNG: Mutex<Option<Rng>> = Mutex::new(None);

impl Rng {
    fn seeded(mut state: u64) -> Rng {
        Rng(std::array::from_fn(|_| {
            state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
            let z = (state ^ (state >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
            let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
            z ^ (z >> 31)
        }))
    }

    fn next(&mut self) -> u64 {
        let s = &mut self.0;
        let out = s[0].wrapping_add(s[3]).rotate_left(23).wrapping_add(s[0]);
        let t = s[1] << 17;
        s[2] ^= s[0];
        s[3] ^= s[1];
        s[1] ^= s[2];
        s[0] ^= s[3];
        s[2] ^= t;
        s[3] = s[3].rotate_left(45);
        out
    }

    /// A number in `0..=max`, by widening multiplication with one bias correction.
    fn up_to(&mut self, max: u64) -> u64 {
        let Some(range) = max.checked_add(1) else { return self.next() };
        let wide = |r: u64| u128::from(r) * u128::from(range);
        let first = wide(self.next());
        let (high, low) = ((first >> 64) as u64, first as u64);
        if low <= range.wrapping_neg() {
            return high;
        }
        let carry = low.checked_add((wide(self.next()) >> 64) as u64).is_none();
        high + u64::from(carry)
    }

    /// An index below `len`: drawn from 32 bits, as `rand` draws a `usize` that fits.
    fn index(&mut self, len: usize) -> usize {
        let range = len as u64;
        let mut draw = || (self.next() >> 32) * range;
        let first = draw();
        let (high, low) = (first >> 32, first as u32);
        if low <= (len as u32).wrapping_neg() {
            return high as usize;
        }
        let carry = low.checked_add((draw() >> 32) as u32).is_none();
        high as usize + usize::from(carry)
    }
}

fn seed_from_system() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    // (RandomState's keys come from the system's random source)
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

/// fish `fish_wcstol`/`fish_wcstoul`: decimal, a sign, blanks on either side.
fn number<T: std::str::FromStr>(s: &str) -> Result<T, String> {
    s.trim().parse().map_err(|_| format!("{s}: invalid integer"))
}

pub fn run(args: &[String]) -> i32 {
    match random(args) {
        Ok(Some(line)) => {
            println!("{line}");
            0
        }
        Ok(None) => 0,
        Err((status, msg)) => {
            eprintln!("random: {msg}");
            status
        }
    }
}

fn random(args: &[String]) -> Result<Option<String>, (i32, String)> {
    let usage = |msg: String| (2, msg);
    let args = getopt(args, "", &[], false, |_, _, _| Ok(true)).map_err(usage)?;
    let mut rng = RNG.lock().unwrap_or_else(|e| e.into_inner());
    if let [first, items @ ..] = &args[..] {
        if first == "choice" {
            if items.is_empty() {
                return Err(usage("nothing to choose from".into()));
            }
            let rng = rng.get_or_insert_with(|| Rng::seeded(seed_from_system()));
            return Ok(Some(items[rng.index(items.len())].clone()));
        }
    }
    let (start, step, end) = match &args[..] {
        [] => (0, 1, 32767),
        [seed] => {
            *rng = Some(Rng::seeded(number::<i64>(seed).map_err(usage)? as u64));
            return Ok(None);
        }
        [start, end] => (number(start).map_err(usage)?, 1, number(end).map_err(usage)?),
        [start, step, end] => {
            let start: i64 = number(start).map_err(usage)?;
            let step: u64 = number(step).map_err(usage)?;
            if step == 0 {
                return Err(usage("STEP must be a positive integer".into()));
            }
            (start, step, number(end).map_err(usage)?)
        }
        _ => return Err((1, "too many arguments".into())),
    };
    let (low, high) = (start.min(end), start.max(end));
    let rng = rng.get_or_insert_with(|| Rng::seeded(seed_from_system()));
    let steps = rng.up_to(high.abs_diff(low) / step);
    Ok(Some(low.wrapping_add_unsigned(steps * step).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Values printed by fish 4.10 for `random 5; random; random; random 1 6; …`.
    #[test]
    fn a_seed_gives_fishs_sequence() {
        let run = |line: &str| random(&line.split(' ').filter(|w| !w.is_empty()).map(str::to_string).collect::<Vec<_>>());
        let drawn = |line| run(line).unwrap().unwrap();
        assert_eq!(run("5"), Ok(None));
        assert_eq!(drawn(""), "9569");
        assert_eq!(drawn(""), "20035");
        assert_eq!(drawn("1 6"), "1");
        assert_eq!(drawn("1 100000000000"), "5861120225");
        assert_eq!(drawn("5 7 100"), "54");
        assert_eq!(drawn("choice a b c d e"), "d");
        assert_eq!(drawn("choice a b c d e"), "c");
        assert_eq!(drawn("-- -9223372036854775807 9223372036854775807"), "-7969160243439575605");
        assert_eq!(run("1 -1 3"), Err((2, "-1: invalid integer".into())));
        assert_eq!(run("-5"), Err((2, "-5: unknown option".into())));
    }
}

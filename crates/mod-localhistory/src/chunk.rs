//! Cuts content into pieces at places that the content itself decides, so
//! that a change in a large file makes new only the pieces around it.

/// Smaller content is one piece.
const WHOLE: usize = 64 * 1024;
const LEAST: usize = 4 * 1024;
const MOST: usize = 64 * 1024;
/// One place in 16 Ki is a cut, on average.
const MASK: u64 = (16 * 1024 - 1) << 40;

const fn gear() -> [u64; 256] {
    let mut out = [0; 256];
    let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
    let mut i = 0;
    while i < 256 {
        seed = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = seed;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        out[i] = z ^ (z >> 31);
        i += 1;
    }
    out
}
// Part of the format: another table would cut old content elsewhere.
static GEAR: [u64; 256] = gear();

/// The pieces, in order; together they are the content.
pub(crate) fn pieces(mut rest: &[u8]) -> Vec<&[u8]> {
    let mut out = Vec::new();
    if rest.len() < WHOLE {
        out.push(rest);
        return out;
    }
    while !rest.is_empty() {
        let mut hash = 0u64;
        let cut = rest
            .iter()
            .take(MOST)
            .enumerate()
            .position(|(i, b)| {
                hash = (hash << 1).wrapping_add(GEAR[usize::from(*b)]);
                i >= LEAST && hash & MASK == 0
            })
            .map_or(rest.len().min(MOST), |i| i + 1);
        let (piece, more) = rest.split_at(cut);
        out.push(piece);
        rest = more;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(lines: usize) -> Vec<u8> {
        (0..lines)
            .flat_map(|i| format!("line {i} says {}\n", i * 7919 % 1013).into_bytes())
            .collect()
    }

    #[test]
    fn small_is_whole_and_large_comes_back() {
        assert_eq!(pieces(b"").len(), 1);
        assert_eq!(pieces(&text(100)).len(), 1);
        let big = text(40_000);
        let p = pieces(&big);
        assert!(p.len() > 20, "{}", p.len());
        assert!(p.iter().all(|x| x.len() <= MOST));
        assert_eq!(p.concat(), big);
    }

    #[test]
    fn a_change_touches_few_pieces() {
        let old = text(40_000);
        let mut new = old.clone();
        new.splice(300_000..300_000, b"one more line\n".iter().copied());
        let before: std::collections::HashSet<&[u8]> = pieces(&old).into_iter().collect();
        let fresh = pieces(&new)
            .into_iter()
            .filter(|p| !before.contains(p))
            .count();
        assert!(fresh <= 3, "{fresh}");
    }
}

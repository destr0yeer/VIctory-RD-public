type Ranges = Vec<(usize, usize)>;

pub(super) fn original(mut ranges: Ranges) -> Ranges {
    // (The sort that finds what is in order already: they come as a few
    // stretches of tens of thousands in order, put behind one another.)
    ranges.sort();
    let mut out: Ranges = Vec::with_capacity(ranges.len());
    for (from, to) in ranges {
        match out.last_mut() {
            Some(last) if from <= last.1 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    out
}

/// Coalescing from gingerninja85, fxceless/victory-fork PR #1431,
/// head 7b78ca3b63da560a5000d5f43ad1bd090a157a83.
pub(super) fn inplace(mut ranges: Ranges) -> Ranges {
    ranges.sort();
    ranges.dedup_by(|next, previous| {
        if next.0 > previous.1 {
            return false;
        }
        previous.1 = previous.1.max(next.1);
        true
    });
    ranges
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_the_same_ranges_as_the_baseline() {
        let cases: &[(&[(usize, usize)], &[(usize, usize)])] = &[
            (&[], &[]),
            (&[(1, 4)], &[(1, 4)]),
            (&[(8, 12), (0, 1)], &[(0, 1), (8, 12)]),
            (&[(4, 8), (4, 8), (4, 8)], &[(4, 8)]),
            (&[(4, 6), (1, 9), (5, 7)], &[(1, 9)]),
            (&[(3, 4), (1, 3), (4, 4)], &[(1, 4)]),
            (&[(3, 7), (1, 4), (6, 8)], &[(1, 8)]),
            (
                &[
                    (usize::MAX - 3, usize::MAX),
                    (usize::MAX - 9, usize::MAX - 3),
                ],
                &[(usize::MAX - 9, usize::MAX)],
            ),
        ];
        for &(input, expected) in cases {
            assert_eq!(original(input.to_vec()), expected);
            assert_eq!(inplace(input.to_vec()), expected);
        }
    }

    #[test]
    fn coalescing_matches_for_deterministic_random_sets() {
        let mut state = 0x517c_c1b7_2722_0a95u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state as usize
        };
        for case in 0..4096 {
            let len = if case % 128 == 0 { 8192 } else { next() % 256 };
            let base = if case % 2 == 0 { usize::MAX - 65536 } else { 0 };
            let modulus = [32, 4096, 60000][case % 3];
            let input: Ranges = (0..len)
                .map(|_| {
                    let start = base + next() % modulus;
                    (start, start + next() % 128)
                })
                .collect();
            assert_eq!(inplace(input.clone()), original(input), "case {case}");
        }
    }

    #[test]
    fn keeps_the_input_allocation_and_capacity() {
        let mut input = Vec::with_capacity(32);
        input.extend([(4, 9), (1, 5), (usize::MAX, usize::MAX)]);
        let (address, capacity) = (input.as_ptr(), input.capacity());
        let merged = inplace(input);
        assert_eq!(merged, [(1, 9), (usize::MAX, usize::MAX)]);
        assert_eq!(merged.as_ptr(), address);
        assert_eq!(merged.capacity(), capacity);
    }
}

// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The last word of a kit, tried exhaustively: it carries three bits of
//! the secret and the eight-bit checksum, so of the whole list exactly
//! eight words complete any 23, one for each value of the three bits.

use isonomic_words::{check, index, words, Problem, KIT_WORDS};

/// A fixed sequence of list positions: no randomness, the same every run.
fn positions(seed: u64) -> impl Iterator<Item = usize> {
    let mut state = seed;
    std::iter::repeat_with(move || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (state >> 40) as usize % 2048
    })
}

#[test]
fn of_the_whole_list_exactly_eight_words_complete_any_23() {
    let list = words();
    let mut starts: Vec<Vec<&str>> = (1..=12u64)
        .map(|seed| {
            positions(seed)
                .take(KIT_WORDS - 1)
                .map(|at| list[at])
                .collect()
        })
        .collect();
    // The edges of the list too: its first word and its last, 23 times.
    starts.push(vec![list[0]; KIT_WORDS - 1]);
    starts.push(vec![list[2047]; KIT_WORDS - 1]);
    for start in starts {
        let mut entry = start.clone();
        entry.push(list[0]);
        let mut completes = Vec::new();
        for word in list {
            entry[KIT_WORDS - 1] = word;
            match check(&entry) {
                Ok(()) => completes.push(index(word).unwrap()),
                Err(problem) => assert_eq!(problem, Problem::Checksum),
            }
        }
        assert_eq!(completes.len(), 8, "{completes:?}");
        // One for each value of the three bits the last word carries.
        let bits: Vec<usize> = completes.iter().map(|at| at >> 8).collect();
        assert_eq!(bits, [0, 1, 2, 3, 4, 5, 6, 7]);
    }
}

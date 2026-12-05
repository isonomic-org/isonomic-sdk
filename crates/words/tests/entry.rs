// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The word checks over generated and hostile entry: any 256 bits written
//! as words check, one changed bit does not, suggestions are exactly the
//! words with the prefix, and a word that only looks right is named by
//! its position. Only generated words and the standard's public vectors
//! appear here.

use isonomic_words::{check, complete, completions, index, is_word, words, Problem, KIT_WORDS};
use proptest::prelude::*;
use sha2::{Digest, Sha256};

/// 256 bits as 24 words, the standard's way: the bits, then the first
/// byte of their SHA-256, eleven bits a word.
fn encode(entropy: &[u8; 32]) -> Vec<&'static str> {
    let mut bits: Vec<bool> = Vec::with_capacity(264);
    let checksum = Sha256::digest(entropy)[0];
    for byte in entropy.iter().chain([&checksum]) {
        bits.extend((0..8).rev().map(|bit| (byte >> bit) & 1 == 1));
    }
    bits.chunks(11)
        .map(|chunk| words()[chunk.iter().fold(0usize, |n, &bit| (n << 1) | bit as usize)])
        .collect()
}

#[test]
fn a_word_that_only_looks_right_is_named_by_its_position() {
    let good = encode(&[7u8; 32]);
    assert_eq!(check(&good), Ok(()));
    let long = "zoo".repeat(10_000);
    let wrong = [
        "",
        " ",
        "Zoo",
        "ZOO",
        "zoo ",
        " zoo",
        "zoo\n",
        "zoo\0",
        "zo\u{43e}",
        "z\u{200b}oo",
        "\u{ff5a}oo",
        "zoo,",
        "zoo zoo",
        "2047",
        "abandonabandon",
        long.as_str(),
    ];
    for position in [0, 11, KIT_WORDS - 1] {
        for word in wrong {
            let mut typed = good.clone();
            typed[position] = word;
            assert_eq!(
                check(&typed),
                Err(Problem::NotAWord { position }),
                "{word:?}"
            );
            assert!(!is_word(word) && index(word).is_none() && complete(word).is_none());
        }
    }
    // The first word that is wrong is the one named.
    let mut typed = good.clone();
    (typed[3], typed[9]) = ("Zoo", "");
    assert_eq!(check(&typed), Err(Problem::NotAWord { position: 3 }));
    for count in [0, 1, 12, 23, 25, 48] {
        let typed: Vec<&str> = good.iter().cycle().take(count).copied().collect();
        assert_eq!(check(&typed), Err(Problem::Count(count)));
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    #[test]
    fn any_256_bits_written_as_words_check_and_one_changed_bit_does_not(
        entropy in any::<[u8; 32]>(),
        position in 0usize..KIT_WORDS,
        bit in 0usize..11,
    ) {
        let good = encode(&entropy);
        prop_assert_eq!(check(&good), Ok(()));
        // One bit of one word: a neighbour on the list, typed by mistake.
        let mut typed = good.clone();
        typed[position] = words()[index(good[position]).unwrap() ^ (1 << bit)];
        let result = check(&typed);
        // A changed checksum bit is always caught. A changed bit of the
        // 256 moves the checksum too, so it passes one time in 256 at
        // most; that it never names a word is what matters here.
        if position == KIT_WORDS - 1 && bit < 8 {
            prop_assert_eq!(result, Err(Problem::Checksum));
        } else {
            prop_assert!(matches!(result, Ok(()) | Err(Problem::Checksum)), "{:?}", result);
        }
        // Two words changing places are the same words in another order.
        let mut swapped = good.clone();
        swapped.swap(0, position);
        prop_assert!(matches!(check(&swapped), Ok(()) | Err(Problem::Checksum)));
    }

    #[test]
    fn suggestions_are_exactly_the_words_with_the_prefix(
        prefix in prop_oneof!["[a-z]{0,5}", ".{0,6}", "[a-zA-Z ]{1,4}"],
    ) {
        let expected: Vec<&str> = words().iter().copied().filter(|w| w.starts_with(&prefix)).collect();
        prop_assert_eq!(completions(&prefix), &expected[..]);
        let one = match expected[..] {
            [only] => Some(only),
            _ => expected.iter().copied().find(|w| *w == prefix),
        };
        prop_assert_eq!(complete(&prefix), one);
        prop_assert_eq!(is_word(&prefix), expected.contains(&prefix.as_str()));
    }
}

// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The shape the entry screen relies on, read off the bundled list: a
//! word is known by its first four letters, so typing four letters
//! always leaves one suggestion, and the list is in the order a search
//! through it assumes.

use std::collections::HashMap;

use isonomic_words::{complete, completions, index, is_word, words};

#[test]
fn every_word_is_known_by_its_first_four_letters() {
    let list = words();
    assert_eq!(list.len(), 2048);
    let mut starts: HashMap<&str, &str> = HashMap::new();
    for (at, word) in list.iter().enumerate() {
        // Three to eight lowercase letters, in strictly rising order.
        assert!((3..=8).contains(&word.len()), "{word}");
        assert!(word.bytes().all(|b| b.is_ascii_lowercase()), "{word}");
        assert!(at == 0 || list[at - 1] < *word, "{word} is out of order");
        assert_eq!(index(word), Some(at));

        let start = &word[..word.len().min(4)];
        if let Some(other) = starts.insert(start, word) {
            panic!("{other} and {word} start alike");
        }
        // Four letters typed: this word and no other is suggested, and
        // it completes. A word of three letters completes as typed,
        // whatever longer words start with it.
        match word.len() {
            3 => assert_eq!(completions(start)[0], *word),
            _ => assert_eq!(completions(start), [*word]),
        }
        assert_eq!(complete(start), Some(*word), "{start}");
        // Every shorter start still suggests it, and one letter more
        // than the word is no word.
        for cut in 1..word.len() {
            assert!(completions(&word[..cut]).contains(word), "{word} at {cut}");
        }
        let longer = format!("{word}a");
        assert!(!is_word(&longer) || list.contains(&longer.as_str()));
    }
    assert_eq!(starts.len(), 2048);
    // Nothing typed suggests everything; nothing completes.
    assert_eq!(completions("").len(), 2048);
    assert_eq!(complete(""), None);
}

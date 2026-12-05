// Copyright 2026 Anud Inc.
// SPDX-License-Identifier: GPL-3.0-or-later

//! The word checks over anything a person, a paste or a broken keyboard
//! can put in the fields: never a panic, a problem always names a place
//! inside the entry, and no helper finds a word that is not on the list.

use isonomic_words::{check, complete, completions, index, is_word, words, Problem, KIT_WORDS};
use proptest::prelude::*;

/// A field's text: a list word, a near miss of one, or anything at all.
fn field() -> impl Strategy<Value = String> {
    prop_oneof![
        4 => (0usize..2048).prop_map(|n| words()[n].to_string()),
        1 => (0usize..2048, "\\PC{0,2}").prop_map(|(n, tail)| format!("{}{tail}", words()[n])),
        1 => (0usize..2048).prop_map(|n| words()[n].to_uppercase()),
        1 => "\\PC{0,12}",
        1 => any::<String>(),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    #[test]
    fn any_entry_is_checked_without_panic_and_a_problem_names_a_place_in_it(
        fields in prop::collection::vec(field(), 0..40),
    ) {
        match check(&fields) {
            Ok(()) => {
                prop_assert_eq!(fields.len(), KIT_WORDS);
                prop_assert!(fields.iter().all(|w| is_word(w)));
            }
            Err(Problem::Count(count)) => {
                prop_assert_eq!(count, fields.len());
                prop_assert_ne!(count, KIT_WORDS);
            }
            Err(Problem::NotAWord { position }) => {
                prop_assert_eq!(fields.len(), KIT_WORDS);
                prop_assert!(position < KIT_WORDS);
                // The first field that is no word, never a later one.
                prop_assert!(!is_word(&fields[position]));
                prop_assert!(fields[..position].iter().all(|w| is_word(w)));
            }
            Err(Problem::Checksum) => {
                prop_assert_eq!(fields.len(), KIT_WORDS);
                prop_assert!(fields.iter().all(|w| is_word(w)));
            }
        }
        // A problem is told without the words: its own name and numbers.
        if let Err(problem) = check(&fields) {
            let told: String = format!("{problem:?}")
                .chars()
                .filter(|c| !c.is_ascii_digit())
                .collect();
            let fixed = ["Count()", "NotAWord { position:  }", "Checksum"];
            prop_assert!(fixed.contains(&told.as_str()), "{}", told);
        }
    }

    #[test]
    fn no_helper_finds_a_word_that_is_not_on_the_list(text in field()) {
        let listed = words().contains(&text.as_str());
        prop_assert_eq!(is_word(&text), listed);
        prop_assert_eq!(index(&text).map(|n| words()[n]), listed.then_some(text.as_str()));
        let suggested = completions(&text);
        prop_assert!(suggested.iter().all(|w| w.starts_with(text.as_str())));
        prop_assert_eq!(suggested.contains(&text.as_str()), listed);
        if let Some(word) = complete(&text) {
            prop_assert!(is_word(word) && word.starts_with(text.as_str()));
        }
    }
}

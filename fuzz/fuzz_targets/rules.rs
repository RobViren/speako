#![no_main]

use libfuzzer_sys::fuzz_target;
use speako::rules::{At, Rules};

fuzz_target!(|x: (&str, u8, &str)| {
    let (text, i, sentence) = x;
    let (rules, _) = Rules::parse(text);
    let words: Vec<String> = sentence.split_whitespace().map(str::to_lowercase).collect();
    if let Some(w) = words.get(i as usize) {
        rules.find(w, &At { words: &words, i: i as usize, tag: "VBD", line: sentence });
    }
    for w in &words {
        rules.handles(w, "NN", sentence);
    }
});

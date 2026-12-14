#![no_main]

use libfuzzer_sys::fuzz_target;
use speako::rules::Rules;

fuzz_target!(|x: (&str, u8, &str)| {
    let (text, i, sentence) = x;
    let (rules, _) = Rules::parse(text);
    let words: Vec<String> = sentence.split_whitespace().map(str::to_lowercase).collect();
    rules.find(&words, i as usize, "VBD");
});

//! Tests that need the model files, all #[ignore]: cargo test --release -- --ignored. They use SPEAKO_MODEL_DIR or the
//! config's weights_dir, else HearAndSpeak's cache (same layout), and fail when none holds every file.

#![cfg(target_arch = "x86_64")]

use speako::tts::FILES;
use speako::{Config, Pool, Tts, Voice, Weights};
use std::path::{Path, PathBuf};

fn weights_dir() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    [Config::load().weights_dir, home.join(".local/share/hearandspeak")]
        .into_iter()
        .find(|d| Weights::at(d.clone()).missing().is_empty())
        .expect("no complete weights dir; run `speako say hi` once to download them")
}

fn load(dir: &Path) -> Tts {
    let f = |i: usize| dir.join(FILES[i]);
    Tts::from_files(&f(0), &f(1), &f(2), &f(3), &f(4), &f(5), Pool::new(4)).unwrap()
}

fn temp(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("speako-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn phonemes_of(tts: &Tts, text: &str, word: &str) -> Vec<(String, String)> {
    tts.words(text).into_iter().filter(|w| w.text.eq_ignore_ascii_case(word)).map(|w| (w.phonemes, w.source)).collect()
}

#[test]
#[ignore]
fn g2p_rules_parity_and_log() {
    let dir = weights_dir();
    let tmp = temp("g2p");
    let mut tts = load(&dir);

    let lines = std::fs::read_to_string("tests/data/parity.txt").unwrap();
    let want = std::fs::read_to_string("tests/data/parity.hearandspeak.txt").unwrap();
    for (line, want) in lines.lines().zip(want.lines()) {
        assert_eq!(tts.phonemize(line).join("\t"), want, "{line}");
    }

    let read_it = "I read it last week.";
    let already = "I already read that file.";
    assert_eq!(phonemes_of(&tts, read_it, "read")[0].0, "ɹˈid", "the tagger's call this test fixes");
    assert_eq!(phonemes_of(&tts, already, "read")[0].0, "ɹˈid");

    let rules = tmp.join("rules.tsv");
    std::fs::write(
        &rules,
        "word\tipa\twhen\tnote\n\
         # past tense read\n\
         read\tɹˈɛd\tnext3=last week, yesterday\tpast\n\
         read\tɹˈɛd\tprev=already\n\
         read\tbad®\n\
         kubectl\tkjˈub kəntɹˌOl\n",
    )
    .unwrap();
    tts = tts.with_rules(Some(rules.clone()));
    assert_eq!(phonemes_of(&tts, read_it, "read"), [("ɹˈɛd".into(), "rule:3".into())]);
    assert_eq!(phonemes_of(&tts, already, "read"), [("ɹˈɛd".into(), "rule:4".into())]);
    assert_eq!(phonemes_of(&tts, "I will read it tomorrow.", "read")[0].0, "ɹˈid");
    assert_eq!(phonemes_of(&tts, "Run KUBECTL now.", "kubectl"), [("kjˈub kəntɹˌOl".into(), "rule:6".into())]);
    assert_eq!(tts.phonemize("I already read it."), ["I ɔlɹˈɛdi ɹˈɛd ɪt."]);
    assert!(
        phonemes_of(&tts, "Last week. Read it.", "read")[0].1.starts_with("variant"),
        "context stops at a sentence end"
    );

    std::fs::write(&rules, "read\tɹˈɛd\tprev=i\n").unwrap();
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    std::fs::File::options().write(true).open(&rules).unwrap().set_modified(later).unwrap();
    assert_eq!(phonemes_of(&tts, already, "read")[0].1, "variant+VBP", "rules reread when the file changes");
    assert_eq!(phonemes_of(&tts, read_it, "read")[0].1, "rule:1");
    std::fs::remove_file(&rules).unwrap();
    assert!(tts.rules().is_empty(), "a deleted rules file means no rules");

    let log = tmp.join("state/decisions.tsv");
    tts = tts.with_log(Some(log.clone()));
    tts.phonemize("I read it last week.\nZxqvbn florbination\twas weird.");
    let text = std::fs::read_to_string(&log).unwrap();
    let rows: Vec<Vec<&str>> = text.lines().map(|l| l.split('\t').collect()).collect();
    assert_eq!(rows[0].join("\t"), speako::log::HEADER);
    assert!(rows.iter().all(|r| r.len() == 8), "{text}");
    let read = rows.iter().find(|r| r[2] == "read").unwrap();
    assert_eq!(&read[1..6], ["tagger", "read", "VBP", "ɹˈid", "ɹˈid|ɹˈɛd"]);
    assert!(read[6].parse::<i32>().unwrap() > 0);
    assert_eq!(read[7], "I read it last week.");
    let guess = rows.iter().find(|r| r[2] == "Zxqvbn").unwrap();
    assert_eq!((guess[1], guess[5], guess[6]), ("guesser", "", ""));
    assert_eq!(guess[7], "Zxqvbn florbination was weird.");
    assert!(!rows.iter().any(|r| r[2] == "week" || r[2] == "I"), "plain lexicon hits are not logged");

    let before = std::fs::read_to_string(&log).unwrap();
    tts.phonemize("I read it last week.\nZxqvbn florbination was weird.");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), before, "a logged word and reading is not logged again");

    std::fs::write(&rules, "live\tlˈɪv\n").unwrap();
    tts.reload_rules();
    tts.phonemize("They live here.");
    assert_eq!(std::fs::read_to_string(&log).unwrap(), before, "rule hits are not logged");

    let kept = "The content of NNq is close. We live here, Glorbix.";
    tts = tts.with_rules(None).with_log(None);
    let plain = tts.phonemize(kept);
    std::fs::write(&rules, "content\tkeep\ttag=NN\nglorbix\tkeep\nre:^[a-z]{1,2}$\tkeep\nre:^[^aeiouy]+$\tkeep\n")
        .unwrap();
    tts = tts.with_rules(Some(rules.clone())).with_log(Some(log.clone()));
    assert_eq!(tts.phonemize(kept), plain, "keep rules leave the phonemes alone");
    let text = std::fs::read_to_string(&log).unwrap();
    let new: Vec<&str> = text.lines().skip(before.lines().count()).map(|l| l.split('\t').nth(2).unwrap()).collect();
    assert_eq!(new, ["close", "live"], "content, the NNq parts and Glorbix are kept; {text}");
    let words = tts.words(kept);
    assert_eq!(words.iter().find(|w| w.text == "Nq").unwrap().keep, Some(4));
    assert_eq!(words.iter().find(|w| w.text == "content").unwrap().keep, Some(1));

    tts = tts.with_log(Some(PathBuf::from("/proc/speako/decisions.tsv"))).with_rules(None);
    assert_eq!(tts.phonemize("I read it."), ["I ɹˈid ɪt."]);
    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
#[ignore]
fn speaks_finite_audio() {
    let dir = weights_dir();
    let tmp = temp("synth");
    let rules = tmp.join("rules.tsv");
    std::fs::write(&rules, "read\tɹˈɛd\tprev=already\nbroken line\n").unwrap();
    let tts = load(&dir).with_rules(Some(rules)).with_log(None);
    let voice = Voice::builtin("af_heart").unwrap();
    let audio: Vec<f32> = tts.speak("I already read it. Then I slept.", &voice, 1.0).flatten().collect();
    assert!(audio.len() > speako::SAMPLE_RATE / 2, "{} samples", audio.len());
    assert!(audio.iter().all(|v| v.is_finite()));
    assert!(audio.iter().any(|v| v.abs() > 0.01));
    std::fs::remove_dir_all(&tmp).unwrap();
}

#[test]
fn pool_survives_panics() {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    let pool = Pool::new(4);
    for bad in [0, 3] {
        assert!(catch_unwind(AssertUnwindSafe(|| pool.run(|i| assert!(i != bad)))).is_err());
    }
    let hits = std::sync::atomic::AtomicUsize::new(0);
    pool.run(|_| {
        hits.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    });
    assert_eq!(hits.into_inner(), pool.n);
}

/// Hostile inputs: nothing may panic or hang, and output stays finite.
#[test]
#[ignore]
fn tts_gross() {
    let dir = weights_dir();
    let tts = load(&dir);
    let voice = Voice::builtin("af_heart").unwrap();
    assert!(Voice::from_bytes(&[0; 10]).is_err());
    assert!(Voice::from_bytes(&[0xff; 510 * 256 * 4]).is_err());
    let giant = "a".repeat(3000);
    let long = "The quick brown fox jumps over the lazy dog. ".repeat(100);
    let texts =
        ["", "   \n\t ", "?!...;;--", &giant, &long, "\u{0}\u{1b}[31m\u{202e}", "\u{1F600}\u{1F468}\u{200D}\u{1F469}"];
    for t in texts {
        for speed in [1.0, 0.0, -1.0, f32::NAN, f32::INFINITY, 1e9] {
            let audio: Vec<f32> = tts.speak(t, &voice, speed).flatten().collect();
            assert!(audio.iter().all(|v| v.is_finite()));
        }
    }
    let ps = "ðə kwˈɪk bɹˈWn fˈɑks ".repeat(60);
    for p in ["", "XYZ123", "\u{0}", ps.as_str(), "ə"] {
        assert!(tts.synthesize(p, &voice, 1.0).iter().all(|v| v.is_finite()));
    }
}

#[test]
#[ignore]
fn embedded_vocab_matches_model() {
    let dir = weights_dir();
    let tsv = std::fs::read_to_string(dir.join("kokoro/vocab.tsv")).unwrap();
    let mut model: Vec<char> =
        tsv.lines().filter_map(|l| char::from_u32(l.split_whitespace().next()?.parse().ok()?)).collect();
    let mut ours: Vec<char> = speako::rules::KOKORO_VOCAB.chars().collect();
    model.sort();
    ours.sort();
    assert_eq!(ours, model);
}

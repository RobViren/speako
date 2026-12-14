//! Text to speech with Kokoro-82M and kokoallovero's English G2P (American English), with user rules consulted
//! before the lexicon and judgment calls written to the decision log.

mod g2p;
mod model;
mod ops;
mod rng;

use crate::config::Config;
use crate::log::DecisionLog;
use crate::pool::Pool;
use crate::rules::Rules;
use crate::weights::Weights;
use g2p::G2p;
pub use g2p::Word;
pub use model::SAMPLE_RATE;
use model::{Model, Noise};
use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Files a `Weights` directory must hold for TTS, laid out as in the HF repo: the names of `weights::FILES`.
pub const FILES: [&str; 6] = {
    let mut names = [""; 6];
    let mut i = 0;
    while i < 6 {
        names[i] = crate::weights::FILES[i].0;
        i += 1;
    }
    names
};

const BUILTIN: [(&str, &[u8]); 3] = [
    ("af_heart", include_bytes!("../../voices/af_heart.bin")),
    ("am_michael", include_bytes!("../../voices/am_michael.bin")),
    ("bf_emma", include_bytes!("../../voices/bf_emma.bin")),
];

/// Silence between chunks of one text, as kokoallovero's CLI puts it.
const GAP_SECONDS: f32 = 0.15;

/// A Kokoro voice pack: 510 style vectors of 256 floats, one per phoneme count (hexgrad's voices/*.pt as raw f32).
#[derive(Clone)]
pub struct Voice(Vec<f32>);

impl Voice {
    /// af_heart, am_michael and bf_emma are built in.
    pub fn builtin(name: &str) -> Option<Voice> {
        BUILTIN.iter().find(|(n, _)| *n == name).and_then(|(_, b)| Voice::from_bytes(b).ok())
    }
    pub fn builtin_names() -> impl Iterator<Item = &'static str> {
        BUILTIN.iter().map(|(n, _)| *n)
    }
    /// Raw little-endian f32 [510][1][256] (522240 bytes), all finite.
    pub fn from_bytes(b: &[u8]) -> io::Result<Voice> {
        if b.len() != 510 * 256 * 4 {
            return Err(crate::bad(format!("voice pack is {} bytes, expected {}", b.len(), 510 * 256 * 4)));
        }
        let v: Vec<f32> = b.as_chunks::<4>().0.iter().map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        if !v.iter().all(|x| x.is_finite()) {
            return Err(crate::bad("voice pack holds non-finite values"));
        }
        Ok(Voice(v))
    }
    pub fn from_file(path: &Path) -> io::Result<Voice> {
        Voice::from_bytes(&std::fs::read(path)?)
    }
    fn style(&self, phonemes: usize) -> &[f32] {
        let i = phonemes.clamp(1, 510) - 1;
        &self.0[i * 256..(i + 1) * 256]
    }
}

pub struct Tts {
    model: Model,
    g2p: G2p,
    vocab: HashMap<char, usize>,
    pool: Arc<Pool>,
    rules: Mutex<RulesFile>,
    log: Option<DecisionLog>,
}

/// The rules file and the mtime it was read at; reread when the mtime changes.
#[derive(Default)]
struct RulesFile {
    path: Option<PathBuf>,
    mtime: Option<SystemTime>,
    rules: Arc<Rules>,
}

fn mtime(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

impl Tts {
    /// Loads from `weights`, downloading missing files first (with the `download` feature). Rules and the decision
    /// log come from the config file (`Config::load`), so a missing config gives the default paths.
    pub fn new(weights: &Weights, pool: Arc<Pool>) -> io::Result<Tts> {
        let c = Config::load();
        Ok(Tts::from_weights(weights, pool)?.with_rules(Some(c.rules.clone())).with_log(c.log_path()))
    }

    /// Weights, rules and log all from `config`.
    pub fn from_config(config: &Config, pool: Arc<Pool>) -> io::Result<Tts> {
        Ok(Tts::from_weights(&config.weights(), pool)?
            .with_rules(Some(config.rules.clone()))
            .with_log(config.log_path()))
    }

    fn from_weights(weights: &Weights, pool: Arc<Pool>) -> io::Result<Tts> {
        let f = FILES.map(|n| weights.file(n));
        let [bin, tsv, vocab, lex, tag, guess] = f;
        Tts::from_files(&bin?, &tsv?, &vocab?, &lex?, &tag?, &guess?, pool)
    }

    /// No rules and no decision log; add them with `with_rules` and `with_log`.
    pub fn from_files(
        bin: &Path,
        tsv: &Path,
        vocab: &Path,
        lexicon: &Path,
        tagger: &Path,
        guesser: &Path,
        pool: Arc<Pool>,
    ) -> io::Result<Tts> {
        if !crate::simd::supported() {
            return Err(io::Error::new(io::ErrorKind::Unsupported, "needs a CPU with AVX2, FMA and F16C"));
        }
        let vocab = std::fs::read_to_string(vocab)?
            .lines()
            .filter_map(|l| {
                let mut p = l.split_whitespace();
                Some((char::from_u32(p.next()?.parse().ok()?)?, p.next()?.parse().ok()?))
            })
            .collect();
        let g2p = G2p::load(std::fs::read(lexicon)?, &std::fs::read(tagger)?, &std::fs::read(guesser)?)?;
        Ok(Tts {
            model: Model::new(model::Weights::load(bin, tsv)?),
            g2p,
            vocab,
            pool,
            rules: Mutex::new(RulesFile::default()),
            log: None,
        })
    }

    /// Reads rules from `path` now and again whenever its mtime changes. A missing file is no rules; bad lines are
    /// skipped with a warning. None turns rules off.
    pub fn with_rules(self, path: Option<PathBuf>) -> Tts {
        *self.rules.lock().unwrap_or_else(|e| e.into_inner()) = RulesFile { path, ..RulesFile::default() };
        self.reload_rules();
        self
    }

    /// Appends judgment calls to the decision log at `path`; None turns logging off.
    pub fn with_log(mut self, path: Option<PathBuf>) -> Tts {
        self.log = path.map(DecisionLog::new);
        self
    }

    /// Rereads the rules file now and returns how many rules are in use.
    pub fn reload_rules(&self) -> usize {
        let mut f = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        f.mtime = f.path.as_deref().and_then(mtime);
        f.rules = Arc::new(f.path.as_deref().map(Rules::load).unwrap_or_default());
        f.rules.list.len()
    }

    /// The rules in use, reread first if the file changed since the last read.
    pub fn rules(&self) -> Arc<Rules> {
        let mut f = self.rules.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = f.path.clone() {
            let m = mtime(&p);
            if m != f.mtime {
                f.mtime = m;
                f.rules = Arc::new(Rules::load(&p));
            }
        }
        f.rules.clone()
    }

    /// Kokoro phoneme chunks for English text, each at most 510 symbols. Judgment calls go to the decision log.
    pub fn phonemize(&self, text: &str) -> Vec<String> {
        let mut decisions = Vec::new();
        let chunks = self.g2p.phonemize(text, &self.rules(), &mut decisions);
        if let Some(log) = &self.log {
            log.write(&decisions);
        }
        chunks
    }

    /// Each word with its phonemes and where they came from, for checking pronunciations without audio. Not logged.
    pub fn words(&self, text: &str) -> Vec<Word> {
        self.g2p.words(text, &self.rules())
    }

    /// The text's normalized form (numbers, abbreviations, paths and symbols spelled out) before tokenizing.
    pub fn normalize(&self, text: &str) -> String {
        g2p::normalize(&self.g2p, text)
    }

    /// One chunk of Kokoro phonemes to 24 kHz mono audio. Symbols outside Kokoro's vocabulary are skipped and only
    /// the first 510 known ones are spoken; none gives empty audio. Speed is clamped to [0.25, 4], and a
    /// non-positive or NaN speed means 1.
    pub fn synthesize(&self, phonemes: &str, voice: &Voice, speed: f32) -> Vec<f32> {
        let n = phonemes.chars().count();
        let mut ids = vec![0];
        ids.extend(phonemes.chars().filter_map(|c| self.vocab.get(&c).copied()).take(510));
        if ids.len() == 1 {
            return Vec::new();
        }
        ids.push(0);
        let speed = if speed > 0.0 { speed.clamp(0.25, 4.0) } else { 1.0 };
        let mut noise = Noise { initial_phase: Vec::new(), randn: Vec::new(), seed: 0 };
        model::synthesize(&self.model, &self.pool, &ids, voice.style(n), speed, &mut noise)
    }

    /// Streams text as audio: chunks are split at sentence boundaries (the first sentence alone, so it plays
    /// sooner) and each is rendered only when the iterator reaches it. Chunks after the first start with 0.15 s
    /// of silence.
    pub fn speak<'a>(&'a self, text: &str, voice: &'a Voice, speed: f32) -> impl Iterator<Item = Vec<f32>> + 'a {
        self.phonemize(text).into_iter().enumerate().map(move |(i, ps)| {
            let mut audio = if i > 0 { vec![0.0; (GAP_SECONDS * SAMPLE_RATE as f32) as usize] } else { Vec::new() };
            audio.extend(self.synthesize(&ps, voice, speed));
            audio
        })
    }
}

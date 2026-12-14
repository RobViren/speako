# speako

Text to speech on the CPU in pure Rust: Kokoro-82M plus an American English G2P (lexicon, POS tagger, fallback guesser for unknown words). It is the TTS half of HearAndSpeak split into its own crate, so TTS and ASR can be swapped independently, plus two things HearAndSpeak lacks: a user pronunciation rules file and a log of the G2P's judgment calls.

## Hardware

- **x86-64 with AVX2, FMA and F16C** (Intel Haswell, AMD Zen and later), Linux. Without them `Tts::new` returns an `Unsupported` error instead of crashing.
- No build flags needed: kernels enable AVX2 per function and check the CPU at run time. The SIMD layer keeps HearAndSpeak's NEON path, but the model kernels are x86-64 only.
- American English. The voices include `bf_emma`, but the G2P is American.

## Numbers

`bench/sentences.txt`: 10 lines of agent readback, from "Done." to a four sentence paragraph, 75 s of audio, voice `af_heart`. i7-14700F, quiet CPU, best of 3 per line.

| threads              | real time factor | first audio, median | first audio, worst |
|----------------------|------------------|---------------------|--------------------|
| 8, pinned to P-cores | 0.064            | 0.30 s              | 0.52 s             |
| 4                    | 0.100            | 0.48 s              | 0.77 s             |

A minute of speech takes about 4 seconds. First audio is the time from calling `speak` to the first chunk, G2P included; a paragraph's first sentence is rendered alone, so it starts as fast as a short line. Load takes 0.5 s from a warm disk. A loaded engine with nothing to say uses no CPU: the pool spins briefly after each call and then sleeps.

## Weights

Not bundled. On first use the model and G2P files (347 MB) download from [rodbiren/kokoro_parakeet_aio_models](https://huggingface.co/rodbiren/kokoro_parakeet_aio_models) at a pinned revision, in the same layout HearAndSpeak uses. Each file streams to a temporary name, is checked by size and SHA-256, and is renamed into place only if both match. A file already there is used if its size matches and downloaded again if not. Three voices (`af_heart`, `am_michael`, `bf_emma`) are built in.

The model folder, first match wins:

1. An explicit folder: `-m DIR` on the command line, or `Weights::at(dir)` in the library.
2. `SPEAKO_MODEL_DIR`.
3. `weights_dir` in the config file.
4. `$XDG_DATA_HOME/speako`, else `~/.local/share/speako`.

`Weights::tts()` and `Config::load().weights()` follow 2 to 4. An existing HearAndSpeak download works as it is: point any of these at `~/.local/share/hearandspeak`. Turn off the `download` feature to drop the HTTP client; missing files are then an error, and `Tts::from_files` loads files from anywhere.

## Config

Optional, at `$XDG_CONFIG_HOME/speako/config.toml`, else `~/.config/speako/config.toml`. A missing file means defaults. Flat `key = "value"` or `key = true|false` lines and `#` comments; `~/` expands. A line that does not parse warns on stderr and is ignored.

```toml
weights_dir = "~/.local/share/hearandspeak"   # default $XDG_DATA_HOME/speako; SPEAKO_MODEL_DIR and -m beat it
rules = "~/.config/speako/rules.tsv"           # default $XDG_CONFIG_HOME/speako/rules.tsv
log = "~/.local/state/speako/decisions.tsv"    # default $XDG_STATE_HOME/speako/decisions.tsv
log_enabled = true
```

`speako paths` prints the resolved paths, which rule chose the model folder, and whether the config file was read. In the library, `Config::default()` is the defaults without reading anything, `Config::load()` reads the file, and every path is a public field.

## Rules file

`rules.tsv` overrides how a word is said. Columns are separated by tabs only: words and phonemes never contain tabs, so there is no quoting. `#` lines are comments, blank lines are ignored.

```
word	ipa	when	note
read	ɹˈɛd	next3=last week, yesterday, ago	past tense before a time phrase
read	ɹˈɛd	prev=already, just, have, had, never	past participle
read	ɹˈɛd	tag=VBD,VBN
kubectl	kjˈub kəntɹˌOl		name override
```

- `word`: one token as the tokenizer sees it, case-insensitive (letters, digits, `'` and `-`). Matching happens after normalization, so numbers are already words; `speako say --g2p` shows the tokens.
- `ipa`: Kokoro phonemes, the alphabet the lexicon emits (`ˈ` primary stress before the vowel, `A I O W Y` for the diphthongs eɪ aɪ oʊ aʊ ɔɪ, `ɹ`, `ʤ`, `ʧ`). Every symbol must be in Kokoro's vocab. Spaces are allowed.
- `when`: optional. Clauses separated by `;`, all must hold. Items within a clause are separated by `,` and may be phrases.
  - `prev=a,b` one of these ends right before the word; `prevN=...` one lies wholly within the N words before.
  - `next=a,b` one starts right after the word; `nextN=...` one lies wholly within the N words after.
  - `tag=VBD,VBN` the tagger's tag for the word (spaCy tags: VB VBD VBG VBN VBP VBZ NN NNS NNP JJ RB ...).
  - Context is the words of the same sentence; punctuation is skipped and `. ! ?` end the sentence.
- `note`: free text, ignored.

Rules are read top to bottom and the first matching rule for a word wins; a word with no matching rule goes through the lexicon, tagger and guesser unchanged. A bad line (wrong column count, empty word, a symbol outside the vocab, an unparseable `when`, or a rule hidden by an earlier unconditional one for the same word) is skipped with one stderr warning naming the line; the voice never fails because of a rule. The file is read when the `Tts` is built and again whenever its mtime changes; `Tts::reload_rules` forces it.

```sh
speako rules add read ɹˈɛd "prev=already" "past participle"   # validates, appends, creates the file with header
speako rules check                                            # lints; exit 1 and one line per problem
```

## Decision log

When enabled, every judgment call the G2P makes is appended to `decisions.tsv`: a word whose lexicon entry has several readings (the tagger's tag picked one) and a word the guesser made up. Lexicon hits with one reading and user rule hits are not logged. Columns:

```
time	source	word	tag	ipa	alternatives	margin	sentence
2026-12-14T14:27:47Z	tagger	read	VBP	ɹˈid	ɹˈid|ɹˈɛd	2320	I read it last week.
2026-12-14T14:27:47Z	guesser	CHANGELOG	NNP	ʧˈAnʤlˌɔɡ			Read the README.md and the CHANGELOG before you commit.
```

`margin` is the tagger's best minus second best perceptron score for that word; small means the tag was a near thing. Tabs and newlines in the sentence become spaces and it is cut at 300 characters. Over 2 MB the file rotates to `decisions.tsv.1`. A failed write warns once and is otherwise silent.

## Command line

```sh
speako say "Text to say" -o out.wav          # stdin when no text; -v voice, -s speed, -t threads, -m model folder
speako say -p "hˈɛlO wˈɜɹld" -o out.wav      # Kokoro phonemes directly
speako say --g2p "I read it last week."      # per word: word, tag, source, detail, phonemes, alternatives; then chunks
speako g2p < lines.txt                       # phoneme chunks per input line, tab separated
speako rules check | speako rules add ... | speako paths
speako bench bench/sentences.txt             # first audio and real time factor per line, then idle CPU
```

`--g2p` sources: `lexicon`, `tagger` (the entry has several readings, listed in the last column), `guesser`, `rule` (detail `rule:LINE`). It does not write the log.

## Library, and the mapping from hearandspeak

```rust
use speako::{Pool, Tts, Voice, Weights};

let tts = Tts::new(&Weights::tts(), Pool::new(0))?;   // rules and log from the config file
let voice = Voice::builtin("af_heart").unwrap();
for chunk in tts.speak("Hello there. This is a test.", &voice, 1.0) {
    // chunk: Vec<f32> mono PCM at 24 kHz
}
```

| hearandspeak | speako |
|---|---|
| `hearandspeak::tts::{Tts, Voice, SAMPLE_RATE, FILES}` | `speako::tts::...` or `speako::{Tts, Voice, SAMPLE_RATE}` |
| `hearandspeak::{Pool, Weights}` | `speako::{Pool, Weights}` |
| `Weights::tts()` (dir `hearandspeak`) | `Weights::tts()`: `SPEAKO_MODEL_DIR`, the config's `weights_dir`, else dir `speako` |
| `Tts::new(&weights, pool)` | same; also reads the config for rules and log |
| `Tts::from_files(...)` | same arguments; no rules or log until `.with_rules(Some(path))` / `.with_log(Some(path))` |
| `speak`, `synthesize`, `phonemize`, `normalize` | same signatures; `phonemize` applies rules and logs |
| | `Tts::from_config(&Config, pool)`, `Tts::words(text)`, `Tts::reload_rules()`, `Tts::rules()` |

## Tests

`cargo test --release` runs the parsing, matching and pool tests, which need no weights. `cargo test --release -- --ignored` runs the tests that need a complete weights folder (`SPEAKO_MODEL_DIR` or the config's `weights_dir`, else `~/.local/share/hearandspeak`) and fails without one: G2P parity with HearAndSpeak on `tests/data/parity.txt`, the rules and log end to end, a synthesis smoke test and hostile input. `fuzz/` holds cargo-fuzz targets for the G2P, synthesis and the rules parser; the first two read the weights folder the same way.

`bench/run.sh` waits for a quiet CPU (`bench/quiet.sh`), runs `speako bench` on the fixed set in `bench/sentences.txt` and appends the summary to `bench/perf.txt`.

## License and credits

Apache-2.0. The model is [hexgrad/Kokoro-82M](https://huggingface.co/hexgrad/Kokoro-82M) by hexgrad, Apache-2.0, and the built-in voices are three of its voice packs; the weights are downloaded, not bundled. The G2P is a port of kokoallovero's (a C++ Kokoro engine), with spaCy's `en_core_web_sm` tokenizer rules and tag set (MIT) and a lexicon baked from ipa_everywhere. The kernels, G2P and thread pool come from [hearandspeak](https://github.com/RobViren/hearandspeak).

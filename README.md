# speako

Text to speech on the CPU in pure Rust: Kokoro-82M plus an American English G2P (lexicon, POS tagger, fallback guesser for unknown words). It is the TTS half of HearAndSpeak split into its own crate, so TTS and ASR can be swapped independently, plus two things HearAndSpeak lacks: a user pronunciation rules file and a log of the G2P's judgment calls.

Requires x86-64 with AVX2, FMA and F16C. The SIMD layer keeps HearAndSpeak's NEON path, but the model kernels are x86-64 only.

## Weights

Not bundled. On first use the model and G2P files download from [rodbiren/kokoro_parakeet_aio_models](https://huggingface.co/rodbiren/kokoro_parakeet_aio_models) (the same repo and layout HearAndSpeak uses) into `$XDG_DATA_HOME/speako`, else `~/.local/share/speako`. To reuse an existing HearAndSpeak download, set `weights_dir` to `~/.local/share/hearandspeak` in the config. Turn off the `download` feature to drop the HTTP client and load files with `Tts::from_files`. Three voices (`af_heart`, `am_michael`, `bf_emma`) are built in.

## Config

Optional, at `$XDG_CONFIG_HOME/speako/config.toml`, else `~/.config/speako/config.toml`. A missing file means defaults. Flat `key = "value"` or `key = true|false` lines and `#` comments; `~/` expands. A line that does not parse warns on stderr and is ignored.

```toml
weights_dir = "~/.local/share/hearandspeak"   # default $XDG_DATA_HOME/speako
rules = "~/.config/speako/rules.tsv"           # default $XDG_CONFIG_HOME/speako/rules.tsv
log = "~/.local/state/speako/decisions.tsv"    # default $XDG_STATE_HOME/speako/decisions.tsv
log_enabled = true
```

`speako paths` prints the resolved paths and whether the config file was read. In the library, `Config::default()` is the defaults without reading anything, `Config::load()` reads the file, and every path is a public field.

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
speako say "Text to say" -o out.wav          # stdin when no text; -v voice, -s speed, -t threads, -w weights dir
speako say -p "hˈɛlO wˈɜɹld" -o out.wav      # Kokoro phonemes directly
speako say --g2p "I read it last week."      # per word: word, tag, source, detail, phonemes, alternatives; then chunks
speako g2p < lines.txt                       # phoneme chunks per input line, tab separated
speako rules check | speako rules add ... | speako paths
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
| `Weights::tts()` (dir `hearandspeak`) | `Weights::tts()` (dir `speako`), or `Config::load().weights()` to honor `weights_dir` |
| `Tts::new(&weights, pool)` | same; also reads the config for rules and log |
| `Tts::from_files(...)` | same arguments; no rules or log until `.with_rules(Some(path))` / `.with_log(Some(path))` |
| `speak`, `synthesize`, `phonemize`, `normalize` | same signatures; `phonemize` applies rules and logs |
| | `Tts::from_config(&Config, pool)`, `Tts::words(text)`, `Tts::reload_rules()`, `Tts::rules()` |

## Tests

`cargo test --release` runs the parsing and matching unit tests and, when a complete weights dir exists (the config's, else `~/.local/share/hearandspeak`), G2P parity with HearAndSpeak on `tests/data/parity.txt`, the rules and log end to end, and a synthesis smoke test. `cargo test --release -- --ignored` adds the hostile input test. `fuzz/` holds cargo-fuzz targets for the G2P, synthesis and the rules parser.

## License

Code is Apache-2.0. Kokoro-82M is Apache-2.0.

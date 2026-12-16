# Speako notes

## What it is

HearAndSpeak's TTS module (Kokoro-82M, kokoallovero's G2P port, pool, SIMD) moved into its own crate, unchanged where it could be, plus user rules, a decision log and a word-level G2P check. With no rules file the phonemes are byte-identical to HearAndSpeak on `tests/data/parity.txt` (reference written by `cargo run -q --release --example tts -- --g2p` in HearAndSpeak at 0.1.2).

## Decisions

- Copied, not shared. `simd` keeps the x86 and NEON paths as they were; `has_dot` and other ASR-only helpers stay as dead code rather than diverge. `st.rs`, `json.rs` and `resample.rs` were left out: TTS used only `st::bad`, now `crate::bad`.
- Same Hugging Face repo and file layout (`kokoro/...`, `hearandspeak/g2p/lexicon.bin`), so any HearAndSpeak cache works as the model folder as is. Own default dir (`speako`) to keep the crates independent.
- Downloads are pinned to one revision of that repo and checked by size and SHA-256, as cohearme does. The temporary name carries pid and nanos so two processes never write one file, and the rename happens only after both checks pass. A file already present is checked by size only: hashing 330 MB on every load costs more than it catches, and a wrong size is downloaded again.
- Model folder order: explicit (`-m`, `Weights::at`), then `SPEAKO_MODEL_DIR`, then the config's `weights_dir`, then the XDG default. `Weights::tts()` reads the config so RantCoding's existing call honors it. `-m` and `-t` match cohearme; `-w` stays as an undocumented alias.
- Public API mirrors `hearandspeak::tts` so the RantCoding port is a rename. `Tts::new` reads the config for rules and log, because that is what RantCoding will call; `from_files` stays pure and takes `with_rules` / `with_log`.
- Config is a hand-written flat parser: three paths and a bool do not justify a TOML crate. Only XDG_* variables and `SPEAKO_MODEL_DIR` are read from the environment.
- Rules are matched on the TOKEN-regex word (the unit the G2P resolves), lowercased, after normalization, before `resolve`. A rule hit bypasses the function-word destressing, so the IPA is spoken exactly as written. Context is the words of the same sentence (`. ! ? ...` end it) because a heteronym's cue across a full stop is noise.
- `prev`/`next` mean adjacent, `prevN`/`nextN` mean the whole phrase lies within N words. Adjacent phrases matter (`prev=have already`); windows cover the "read it last week" shape.
- A rule after an unconditional rule for the same word can never fire, so the parser treats it as a bad line and `rules add` refuses it. Silent dead rules are the likeliest agent mistake.
- IPA is validated against Kokoro's vocab, embedded as a constant so `rules check` and `rules add` work without weights; a test keeps it equal to `vocab.tsv`.
- Accepting a reading is a rule with ipa `keep` in the same file, so one file, one parser, the same `when` conditions and the same unreachable-rule check cover fixes and acceptances. The reading is untouched; the word is only marked handled (`Word::keep`) and skipped by the log. What is acceptable is per-user data: nothing is filtered in code and no default rules ship; AGENTS.md carries a starter block to propose.
- Junk is caught by `re:` pattern rules, allowed only with `keep` so a pattern never changes what is said. They use fancy-regex, already the G2P's regex crate (now a dependency on every target, since rules also build on aarch64). Patterns match the lowercased token, and keep rules also match each part the G2P splits a token into (`NNq` gives `N`, `Nq`), with the token's context, because the log records parts.
- `context=symbolic` is a `when` clause rather than a filter: the line is mostly non-letters, or every chunk holding the word has a digit or symbol inside it after wrapping punctuation is trimmed. It is computed from the raw input line, which is also the logged sentence, so the voice and `log summary` agree.
- A pattern after an unconditional pattern is not checked for reachability (that would need regex inclusion); a word rule after an unconditional pattern that matches the word is refused.
- The log writes a (source, lowercased word, ipa) once per file. The seen set is seeded from the file and reseeded whenever the file's length differs from what this process last left, which covers other writers, `log clear` and rotation without a watcher.
- `log summary` rechecks each row against the current rules only, with a plain split of the logged sentence, so it works without weights and costs nothing. It can misjudge a context rule whose cue depends on normalization; the voice is the authority.
- The fuzz targets turn the log off. In 0.1 they built `Tts::new`, which reads the config, and one fuzz session wrote 1623 of the first 1987 rows in the real log.
- Rules reload on mtime change, checked once per `phonemize` (one stat). Cheaper than a watcher and an editing agent's fix is live on the next sentence.
- The log calls a word a judgment call when its lexicon row has two or more distinct readings after mapping to Kokoro phonemes (contextual rows, settled by the tag, and ambiguous rows, settled by suffix rules under the tag or the default), or when the guesser produced it. Both are logged as `tagger` / `guesser`. Weak/strong function words are not: the choice is mechanical.
- Tagger margin is free: the perceptron already sums every class score, so best minus second best costs one pass over ~50 scores. Units are the model's fixed point weights; compare margins with each other, not with a threshold from elsewhere.
- Log time is UTC ISO seconds rather than delta seconds: rows from many sessions share one file. Alternatives are joined with `|`, which is not a Kokoro symbol.
- Fuzz corpora were not copied (4.5 MB, regenerated by running the targets). A `rules` target was added; it found a panic on a `when` key with a multibyte character in its first four bytes.
- The pool spins 3000 pause instructions, then parks. With the engine loaded and nothing to say it uses 0.00% of a core over 5 s (`speako bench` measures it), so it was left as is. One pool per crate is accepted: a process with speako and cohearme has two.
- Tests that need weights are `#[ignore]` and fail without them. Passing with a note when the weights were missing looked like coverage that never ran.
- Benchmark: `bench/sentences.txt` is fixed (agent readback: short replies, numbers and paths, a paragraph). Best of 3 per line after one warm-up. First audio is the time until `speak` yields its first chunk, so it includes the G2P of the whole text. `bench/run.sh` waits for `quiet.sh` and appends to `bench/perf.txt`.
- The package holds only `src`, `tests`, `voices` (built in with `include_bytes!`), README and LICENSE. `bench` and `fuzz` live in the repo only.
- Remotes as cohearme: `origin` is Catbox (`robviren@catbox:/mnt/data/git/speako.git`), `github` is the public copy. Fast-forward pushes only, never force.

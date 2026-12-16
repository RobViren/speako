# Fixing a pronunciation in speako

Rob hears a word said wrong. Fix it with a rule, not code.

1. `speako paths` shows the rules file and the decision log.
2. Find the word. `grep -i 'WORD' <log>` shows the judgment calls: `time source word tag ipa alternatives margin sentence`. `tagger` rows list the lexicon's readings in `alternatives`, so the right IPA is often already there; a small `margin` means the tag was a near thing. `guesser` rows are words the lexicon lacks.
3. See what happens now: `speako say --g2p "the sentence"`. Columns: `word tag source detail phonemes alternatives`.
4. Add a rule. Prefer the narrowest one that fixes the case:
   - a name or term that is always wrong: `speako rules add kubectl "kjˈub kəntɹˌOl" "" "name"`
   - a heteronym in context: `speako rules add read ɹˈɛd "prev=already, have, had" "past participle"`
   - other conditions: `next=`, `prevN=` / `nextN=` (phrase within N words, e.g. `next3=last week`), `tag=VBD,VBN`, `context=symbolic`; join with `;`.
   IPA is Kokoro phonemes: copy the style of the `phonemes` column (stress mark before the vowel, `A I O W Y` diphthongs, `ɹ`, `ʤ`, `ʧ`). `rules add` rejects symbols Kokoro does not know and rules an earlier unconditional rule would hide.
5. Verify: `speako say --g2p "the sentence"` must show `rule` with `rule:LINE` and the new phonemes. Check a sentence where the old reading was right still gets it.
6. `speako rules check` must exit 0. A running voice picks the file up on its next sentence (it rereads on mtime change).

Rules match the token after normalization, case-insensitive, first match wins, context is the same sentence. Full format: README.md.

# Auditing the decision log

The log should hold only decisions nobody has looked at. Each word, source and reading is logged once per file.

1. `speako log summary`: one row per source and word with a count, the readings, the smallest margin and a sample sentence. Rows the current rules already handle are left out.
2. For each row, decide:
   - wrong: fix it with a rule as above.
   - right: `speako rules accept WORD [WHEN] [NOTE]` writes `WORD keep`, which keeps the pipeline's reading and stops logging it. Narrow heteronyms with `tag=` (`content keep tag=NN` accepts the noun and still logs the adjective).
   - junk (fragments of code, paths or symbol soup): a pattern rule, `re:PATTERN keep`, at the end of the file.
3. Rerun `speako log summary` until what is left needs Rob's ear, then `speako log clear`.

What is acceptable is Rob's call, so none of this is built in. A starter block for the end of rules.tsv, to propose rather than install:

```
re:^[a-z]{1,3}$	keep	context=symbolic	short fragments glued to digits or symbols (&un, 7ve)
re:^[a-z]{1,2}$	keep		two-letter fragments
re:(.)\1\1	keep		letter runs like xxx, rrrr
re:^[^aeiouy]+$	keep		no vowel: the guesser spells it out
```

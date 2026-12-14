# Fixing a pronunciation in speako

Rob hears a word said wrong. Fix it with a rule, not code.

1. `speako paths` shows the rules file and the decision log.
2. Find the word. `grep -i 'WORD' <log>` shows recent judgment calls: `time source word tag ipa alternatives margin sentence`. `tagger` rows list the lexicon's readings in `alternatives`, so the right IPA is often already there; a small `margin` means the tag was a near thing. `guesser` rows are words the lexicon lacks.
3. See what happens now: `speako say --g2p "the sentence"`. Columns: `word tag source detail phonemes alternatives`.
4. Add a rule. Prefer the narrowest one that fixes the case:
   - a name or term that is always wrong: `speako rules add kubectl "kjˈub kəntɹˌOl" "" "name"`
   - a heteronym in context: `speako rules add read ɹˈɛd "prev=already, have, had" "past participle"`
   - other conditions: `next=`, `prevN=` / `nextN=` (phrase within N words, e.g. `next3=last week`), `tag=VBD,VBN`; join with `;`.
   IPA is Kokoro phonemes: copy the style of the `phonemes` column (stress mark before the vowel, `A I O W Y` diphthongs, `ɹ`, `ʤ`, `ʧ`). `rules add` rejects symbols Kokoro does not know and rules an earlier unconditional rule would hide.
5. Verify: `speako say --g2p "the sentence"` must show `rule` with `rule:LINE` and the new phonemes. Check a sentence where the old reading was right still gets it.
6. `speako rules check` must exit 0. A running voice picks the file up on its next sentence (it rereads on mtime change).

Rules match the token after normalization, case-insensitive, first match wins, context is the same sentence. Full format: README.md.

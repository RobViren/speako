//! rules.tsv: user pronunciations consulted before the lexicon. Columns `word ipa when note`, tab separated, `#`
//! comments, blank lines ignored, first matching rule for a word wins. A bad line is skipped with a reason, never
//! fatal. `when` is `;`-separated clauses that must all hold: prev=, prevN=, next=, nextN= (comma-separated words
//! or phrases), tag= (comma-separated tagger tags) and context=symbolic. Matching is case-insensitive.
//! ipa `keep` accepts the pipeline's own reading and marks the word handled, so it is not logged. A word starting
//! `re:` is a pattern on the lowercased word, allowed only with `keep`.

use std::fmt;
use std::io::Write;
use std::path::Path;

pub const HEADER: &str = "word\tipa\twhen\tnote";

/// Every symbol Kokoro's vocab.tsv knows; a rule's ipa may use only these.
pub const KOKORO_VOCAB: &str = ";:,.!?\u{2014}…\"()“” \u{303}ʣʥʦʨᵝꭧAIOQSTWYᵊabcdefhijklmnopqrstuvwxyzɑɐɒæβɔɕçɖðʤəɚɛɜɟɡɥɨɪʝɯɰŋɳɲɴøɸθœɹɾɻʁɽʂʃʈʧʊʋʌɣɤχʎʒʔˈˌːʰʲ↓→↗↘ᵻ";

/// The ipa value that keeps the pipeline's reading and marks the word handled.
pub const KEEP: &str = "keep";

const MAX_WINDOW: usize = 50;

/// Punctuation that may wrap a word without making it symbolic.
const EDGE: &str = ".,;:!?'\"()[]*_“”‘’";

#[derive(Clone, Debug, PartialEq)]
pub enum Cond {
    /// One of the phrases ends right before the word (`within: None`) or lies wholly in the `within` words before.
    Prev {
        within: Option<usize>,
        phrases: Vec<Vec<String>>,
    },
    /// One of the phrases starts right after the word, or lies wholly in the `within` words after.
    Next {
        within: Option<usize>,
        phrases: Vec<Vec<String>>,
    },
    Tag(Vec<String>),
    /// The line is mostly non-letters, or every whitespace-separated chunk holding the word has a digit or symbol
    /// inside it once wrapping punctuation is trimmed (`&un`, `7ve`, `af_heart`).
    Symbolic,
}

#[derive(Clone, Debug)]
pub struct Pattern(fancy_regex::Regex);

impl PartialEq for Pattern {
    fn eq(&self, o: &Pattern) -> bool {
        self.0.as_str() == o.0.as_str()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub line: usize,
    /// Lowercased word, or `re:PATTERN` as written.
    pub word: String,
    pub ipa: String,
    pub when: Vec<Cond>,
    pub pattern: Option<Pattern>,
}

impl Rule {
    pub fn keep(&self) -> bool {
        self.ipa == KEEP
    }

    /// `w` is lowercased.
    pub fn matches(&self, w: &str) -> bool {
        match &self.pattern {
            Some(p) => p.0.is_match(w).unwrap_or(false),
            None => self.word == w,
        }
    }

    /// An earlier unconditional rule that leaves `later` no chance to fire.
    fn hides(&self, later: &Rule) -> bool {
        self.when.is_empty() && (self.word == later.word || later.pattern.is_none() && self.matches(&later.word))
    }
}

/// Where a word sits: the lowercased words of its sentence, its index, its tag and the raw input line.
pub struct At<'a> {
    pub words: &'a [String],
    pub i: usize,
    pub tag: &'a str,
    pub line: &'a str,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub line: usize,
    pub reason: String,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "line {}: {}", self.line, self.reason)
    }
}

#[derive(Clone, Debug, Default)]
pub struct Rules {
    pub list: Vec<Rule>,
}

impl Rules {
    /// Valid rules plus one problem per skipped line.
    pub fn parse(text: &str) -> (Rules, Vec<Problem>) {
        let mut list: Vec<Rule> = Vec::new();
        let mut problems = Vec::new();
        for (i, raw) in text.lines().enumerate() {
            let line = i + 1;
            match parse_line(line, raw) {
                Ok(None) => {}
                Ok(Some(r)) => match list.iter().find(|o| o.hides(&r)) {
                    Some(o) => problems.push(Problem {
                        line,
                        reason: format!(
                            "never used: line {} ({}) already matches {:?} with no conditions",
                            o.line, o.word, r.word
                        ),
                    }),
                    None => list.push(r),
                },
                Err(reason) => problems.push(Problem { line, reason }),
            }
        }
        (Rules { list }, problems)
    }

    /// A missing file is no rules. Skipped lines are reported on stderr, one line each.
    pub fn load(path: &Path) -> Rules {
        let text = match std::fs::read(path) {
            Ok(b) => String::from_utf8_lossy(&b).into_owned(),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Rules::default(),
            Err(e) => {
                eprintln!("speako: {}: {e}; no rules", path.display());
                return Rules::default();
            }
        };
        let (rules, problems) = Rules::parse(&text);
        for p in problems {
            eprintln!("speako: {} {p}, skipped", path.display());
        }
        rules
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// First rule for the lowercased word `w` at `at` whose conditions hold.
    pub fn find(&self, w: &str, at: &At) -> Option<&Rule> {
        self.list.iter().find(|r| r.matches(w) && r.when.iter().all(|c| c.holds(w, at)))
    }

    /// First `keep` rule for `w` at `at`. Used for the parts the G2P splits a token into.
    pub fn keeps(&self, w: &str, at: &At) -> Option<&Rule> {
        self.list.iter().find(|r| r.keep() && r.matches(w) && r.when.iter().all(|c| c.holds(w, at)))
    }

    /// The rule that handles a logged word now, rerun on its logged sentence without the G2P: the sentence is split
    /// at `. ! ?` into words of letters, digits, ' and -. Any rule on a token equal to the word counts, and so does
    /// a keep rule for the word inside a token that contains it. A word not found in the sentence (normalization
    /// made it) is tried with no context.
    pub fn handles(&self, word: &str, tag: &str, sentence: &str) -> Option<&Rule> {
        let w = word.to_lowercase();
        let mut sentences: Vec<Vec<String>> = vec![Vec::new()];
        for piece in sentence.split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '-' || ".!?".contains(c))) {
            for (k, tok) in piece.split(['.', '!', '?']).enumerate() {
                if k > 0 && !sentences.last().unwrap().is_empty() {
                    sentences.push(Vec::new());
                }
                let tok = tok.trim_matches(['\'', '-']);
                if !tok.is_empty() {
                    sentences.last_mut().unwrap().push(tok.to_lowercase());
                }
            }
        }
        let mut found = false;
        for words in &sentences {
            for (i, t) in words.iter().enumerate() {
                let at = At { words, i, tag, line: sentence };
                if *t == w {
                    found = true;
                    if let Some(r) = self.find(&w, &at) {
                        return Some(r);
                    }
                } else if t.contains(&w) {
                    found = true;
                    if let Some(r) = self.find(t, &at).or_else(|| self.keeps(&w, &at)) {
                        return Some(r);
                    }
                }
            }
        }
        if found {
            return None;
        }
        let words = [w.clone()];
        self.find(&w, &At { words: &words, i: 0, tag, line: sentence })
    }
}

fn symbolic(w: &str, line: &str) -> bool {
    let (mut letters, mut other) = (0, 0);
    for c in line.chars().filter(|c| !c.is_whitespace()) {
        if c.is_alphabetic() { letters += 1 } else { other += 1 }
    }
    if other > letters {
        return true;
    }
    let mut chunks = line.split_whitespace().filter(|c| c.to_lowercase().contains(w)).peekable();
    chunks.peek().is_some()
        && chunks.all(|c| {
            c.trim_matches(|ch| EDGE.contains(ch)).chars().any(|ch| !(ch.is_alphabetic() || "'-’".contains(ch)))
        })
}

impl Cond {
    fn holds(&self, w: &str, place: &At) -> bool {
        let (words, i) = (place.words, place.i);
        let at = |s: usize, p: &[String]| words.get(s..s + p.len()).is_some_and(|w| w == p);
        match self {
            Cond::Symbolic => symbolic(w, place.line),
            Cond::Tag(tags) => tags.iter().any(|t| t.eq_ignore_ascii_case(place.tag)),
            Cond::Prev { within: None, phrases } => phrases.iter().any(|p| i >= p.len() && at(i - p.len(), p)),
            Cond::Prev { within: Some(n), phrases } => phrases
                .iter()
                .any(|p| p.len() <= i && (i.saturating_sub(*n)..=i - p.len()).any(|s| p.len() <= *n && at(s, p))),
            Cond::Next { within: None, phrases } => phrases.iter().any(|p| at(i + 1, p)),
            Cond::Next { within: Some(n), phrases } => {
                phrases.iter().any(|p| p.len() <= *n && (i + 1..=i + 1 + n - p.len()).any(|s| at(s, p)))
            }
        }
    }
}

/// None for blank, comment and header lines.
pub fn parse_line(line: usize, raw: &str) -> Result<Option<Rule>, String> {
    let raw = raw.trim_end_matches('\r');
    if raw.trim().is_empty() || raw.trim_start().starts_with('#') || raw == HEADER {
        return Ok(None);
    }
    let cols: Vec<&str> = raw.split('\t').map(str::trim).collect();
    if cols.len() < 2 {
        return Err("needs at least word<TAB>ipa (columns are separated by tabs only)".into());
    }
    if cols.len() > 4 {
        return Err(format!("{} columns, at most 4 (word, ipa, when, note)", cols.len()));
    }
    let ipa = cols[1];
    if ipa.is_empty() {
        return Err("empty ipa".into());
    }
    let (word, pattern) = match cols[0].strip_prefix("re:") {
        Some(p) if ipa != KEEP => return Err(format!("pattern re:{p} needs ipa {KEEP}")),
        Some(p) => match fancy_regex::Regex::new(p) {
            Ok(re) => (cols[0].to_string(), Some(Pattern(re))),
            Err(e) => return Err(format!("pattern re:{p}: {e}")),
        },
        None => (check_word(cols[0])?, None),
    };
    if ipa != KEEP
        && let Some(c) = ipa.chars().find(|&c| !KOKORO_VOCAB.contains(c))
    {
        return Err(format!("ipa {ipa:?} has {c:?} (U+{:04X}), which is not in the Kokoro vocab", c as u32));
    }
    let when = parse_when(cols.get(2).copied().unwrap_or(""))?;
    Ok(Some(Rule { line, word, ipa: ipa.into(), when, pattern }))
}

fn check_word(w: &str) -> Result<String, String> {
    if w.is_empty() {
        return Err("empty word".into());
    }
    if !w.chars().all(|c| c.is_alphanumeric() || c == '\'' || c == '-') {
        return Err(format!("word {w:?} must be one token: letters, digits, ' and - only"));
    }
    if w.starts_with(['\'', '-']) || w.ends_with(['\'', '-']) {
        return Err(format!("word {w:?} starts or ends with ' or -, which the tokenizer strips"));
    }
    Ok(w.to_lowercase())
}

pub fn parse_when(s: &str) -> Result<Vec<Cond>, String> {
    let mut out = Vec::new();
    for clause in s.split(';').map(str::trim).filter(|c| !c.is_empty()) {
        let (key, val) = clause.split_once('=').ok_or_else(|| format!("clause {clause:?} is not key=values"))?;
        let key = key.trim().to_lowercase();
        let items: Vec<&str> = val.split(',').map(str::trim).collect();
        if items.iter().any(|i| i.is_empty()) {
            return Err(format!("clause {clause:?} has an empty item"));
        }
        if key == "tag" {
            out.push(Cond::Tag(items.iter().map(|t| t.to_uppercase()).collect()));
            continue;
        }
        if key == "context" {
            if items != ["symbolic"] {
                return Err(format!("clause {clause:?}: context takes only symbolic"));
            }
            out.push(Cond::Symbolic);
            continue;
        }
        let phrases = items.iter().map(|i| i.split_whitespace().map(str::to_lowercase).collect()).collect();
        let Some((dir, n)) = ["prev", "next"].into_iter().find_map(|d| key.strip_prefix(d).map(|n| (d, n))) else {
            return Err(format!("unknown condition {key:?}; use prev, prevN, next, nextN, tag or context"));
        };
        let within = match n {
            "" => None,
            _ => match n.parse::<usize>() {
                Ok(n) if (1..=MAX_WINDOW).contains(&n) => Some(n),
                _ => return Err(format!("{key:?}: the window must be a number from 1 to {MAX_WINDOW}")),
            },
        };
        out.push(if dir == "prev" { Cond::Prev { within, phrases } } else { Cond::Next { within, phrases } });
    }
    Ok(out)
}

/// Validates and appends one rule, creating the file with its header. Returns the new line number. Refuses a rule
/// that an earlier unconditional rule for the same word would hide.
pub fn add(path: &Path, word: &str, ipa: &str, when: &str, note: &str) -> Result<usize, String> {
    let fields = [word, ipa, when, note];
    if fields.iter().any(|f| f.contains(['\t', '\n', '\r'])) {
        return Err("fields may not contain tabs or newlines".into());
    }
    let existing = match std::fs::read(path) {
        Ok(b) => String::from_utf8_lossy(&b).into_owned(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(format!("{}: {e}", path.display())),
    };
    let mut prefix = String::new();
    if existing.trim().is_empty() {
        prefix = format!("{HEADER}\n");
    } else if !existing.ends_with('\n') {
        prefix.push('\n');
    }
    let line_no = if existing.trim().is_empty() { 2 } else { existing.lines().count() + 1 };
    let text = fields.iter().map(|f| f.trim()).collect::<Vec<_>>().join("\t");
    let rule = parse_line(line_no, &text)?.ok_or("that line would be a comment or blank")?;
    let (rules, _) = Rules::parse(&existing);
    if let Some(o) = rules.list.iter().find(|o| o.hides(&rule)) {
        return Err(format!(
            "line {} ({}) already matches {:?} with no conditions, so this rule would never be used; edit or delete that line",
            o.line, o.word, rule.word
        ));
    }
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d).map_err(|e| format!("{}: {e}", d.display()))?;
    }
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .map_err(|e| format!("{}: {e}", path.display()))?;
    f.write_all(format!("{prefix}{text}\n").as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(line_no)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(s: &str) -> Vec<String> {
        s.split_whitespace().map(str::to_lowercase).collect()
    }

    fn one(when: &str) -> Rules {
        let (r, p) = Rules::parse(&format!("read\tɹˈɛd\t{when}"));
        assert!(p.is_empty(), "{p:?}");
        r
    }

    fn hits(r: &Rules, sentence: &str, tag: &str) -> bool {
        let w = words(sentence);
        let i = w.iter().position(|x| x == "read").unwrap();
        find(r, &w, i, tag).is_some()
    }

    fn find<'a>(r: &'a Rules, words: &[String], i: usize, tag: &str) -> Option<&'a Rule> {
        r.find(&words[i], &At { words, i, tag, line: "" })
    }

    #[test]
    fn good_file() {
        let text = format!(
            "{HEADER}\n# comment\n\n  # indented comment\nKubectl\tkjˈubkəntɹˌOl\nread\tɹˈɛd\tprev=already, have\tpast\n\
             read\tɹˈɛd\tnext3=last week; tag=VBD,vbn\r\nlive\tlˈIv\t\t\n"
        );
        let (r, p) = Rules::parse(&text);
        assert!(p.is_empty(), "{p:?}");
        assert_eq!(r.list.iter().map(|r| r.line).collect::<Vec<_>>(), [5, 6, 7, 8]);
        assert_eq!(r.list[0].word, "kubectl");
        assert_eq!(r.list[1].when, [Cond::Prev { within: None, phrases: vec![words("already"), words("have")] }]);
        assert_eq!(
            r.list[2].when,
            [
                Cond::Next { within: Some(3), phrases: vec![words("last week")] },
                Cond::Tag(vec!["VBD".into(), "VBN".into()])
            ]
        );
        assert!(r.list[3].when.is_empty());
    }

    #[test]
    fn bad_lines_are_skipped() {
        let bad = [
            "read",
            "read ɹˈɛd",
            "\tɹˈɛd",
            "read\t",
            "read\tɹˈɛd\t\tnote\textra",
            "read\tred®",
            "read\tɹˈɛd\tbefore=x",
            "read\tɹˈɛd\tprev",
            "read\tɹˈɛd\tprev=a,,b",
            "read\tɹˈɛd\tprev0=a",
            "read\tɹˈɛd\tprev99=a",
            "read\tɹˈɛd\tprevx=a",
            "read\tɹˈɛd\tnexû=a",
            "read\tɹˈɛd\tnext=",
            "two words\tɹˈɛd",
            "'tis\tɹˈɛd",
            "a/b\tɹˈɛd",
        ];
        let text = bad.join("\n") + "\nfine\tfˈIn\n";
        let (r, p) = Rules::parse(&text);
        assert_eq!(p.iter().map(|p| p.line).collect::<Vec<_>>(), (1..=bad.len()).collect::<Vec<_>>(), "{p:?}");
        assert_eq!(r.list.len(), 1);
        assert_eq!(r.list[0].line, bad.len() + 1);
    }

    #[test]
    fn shadowed_rule_is_a_problem() {
        let (r, p) = Rules::parse("read\tɹˈid\nread\tɹˈɛd\tprev=i\n");
        assert_eq!(r.list.len(), 1);
        assert_eq!(p.len(), 1);
        assert!(p[0].reason.contains("line 1"));
    }

    #[test]
    fn prev_and_next() {
        let r = one("prev=already");
        assert!(hits(&r, "I already read that file", ""));
        assert!(!hits(&r, "I already have read it", ""));
        assert!(!hits(&r, "read already", ""));
        let r = one("prev=have already");
        assert!(hits(&r, "I have already read it", ""));
        assert!(!hits(&r, "I already read it", ""));
        let r = one("next=it");
        assert!(hits(&r, "I read it", ""));
        assert!(!hits(&r, "I read that", ""));
        assert!(!hits(&r, "it read", ""));
    }

    #[test]
    fn windows_with_phrases() {
        let r = one("next3=last week, yesterday");
        assert!(hits(&r, "I read it last week", ""));
        assert!(hits(&r, "I read it yesterday", ""));
        assert!(hits(&r, "I read last week", ""));
        assert!(!hits(&r, "I read it in last week", ""));
        assert!(!hits(&r, "I read it last", ""));
        assert!(!hits(&r, "I read it in the week", ""));
        let r = one("prev2=last week");
        assert!(hits(&r, "last week read", ""));
        assert!(!hits(&r, "last week I read", ""));
        let r = one("prev3=last week");
        assert!(hits(&r, "last week I read", ""));
        assert!(!hits(&r, "week read", ""));
        let r = one("next1=last week");
        assert!(!hits(&r, "read last week", ""));
    }

    #[test]
    fn tag_and_all_clauses() {
        let r = one("tag=VBD,VBN");
        assert!(hits(&r, "I read", "VBD"));
        assert!(hits(&r, "I read", "vbn"));
        assert!(!hits(&r, "I read", "VBP"));
        let r = one("prev=i; tag=VBD");
        assert!(hits(&r, "I read", "VBD"));
        assert!(!hits(&r, "I read", "VB"));
        assert!(!hits(&r, "we read", "VBD"));
    }

    #[test]
    fn first_match_wins() {
        let (r, p) = Rules::parse("read\tɹˈɛd\tprev=already\nread\tɹˈid\tprev=i\nread\tɹˈɛd\n");
        assert!(p.is_empty());
        let w = words("i already read");
        assert_eq!(find(&r, &w, 2, "").unwrap().line, 1);
        let w = words("i read");
        assert_eq!(find(&r, &w, 1, "").unwrap().line, 2);
        let w = words("you read");
        assert_eq!(find(&r, &w, 1, "").unwrap().line, 3);
        assert!(find(&r, &w, 0, "").is_none());
    }

    #[test]
    fn add_validates_and_appends() {
        let dir = std::env::temp_dir().join(format!("speako-rules-{}", std::process::id()));
        let path = dir.join("sub/rules.tsv");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(add(&path, "read", "ɹˈɛd", "prev=already", "past"), Ok(2));
        assert_eq!(add(&path, "Kubectl", "kjˈubkəntɹˌOl", "", ""), Ok(3));
        assert!(add(&path, "read", "red®", "", "").is_err());
        assert!(add(&path, "read", "ɹˈɛd", "near=x", "").is_err());
        assert!(add(&path, "read", "ɹˈɛd", "", "tab\there").is_err());
        assert!(add(&path, "kubectl", "kˈubsitˌɛl", "prev=the", "").is_err());
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with(HEADER));
        let (r, p) = Rules::parse(&text);
        assert!(p.is_empty() && r.list.len() == 2);
        std::fs::write(&path, text.trim_end()).unwrap();
        assert_eq!(add(&path, "live", "lˈIv", "", ""), Ok(4));
        assert_eq!(Rules::parse(&std::fs::read_to_string(&path).unwrap()).0.list.len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn missing_file_is_no_rules() {
        assert!(Rules::load(Path::new("/nonexistent/speako/rules.tsv")).is_empty());
    }

    #[test]
    fn keep_and_patterns() {
        let (r, p) = Rules::parse(
            "content\tkeep\ttag=NN\nre:^[a-z]{1,2}$\tkeep\ncopysynth\tkeep\t\tfine\n\
             re:^x\tkˈɛks\nre:(\tkeep\nab\tˈAbˈi\nre:^[a-z]{1,2}$\tkeep\tprev=a\n",
        );
        assert_eq!(p.iter().map(|p| p.line).collect::<Vec<_>>(), [4, 5, 6, 7], "{p:?}");
        assert!(p[0].reason.contains("needs ipa keep") && p[2].reason.contains("line 2"));
        assert_eq!(r.list.len(), 3);
        assert!(r.list.iter().all(Rule::keep));
        let w = words("the content is fine");
        assert_eq!(find(&r, &w, 1, "NN").unwrap().line, 1);
        assert!(find(&r, &w, 1, "JJ").is_none());
        assert_eq!(find(&r, &w, 2, "").unwrap().line, 2);
        assert!(find(&r, &w, 3, "").is_none());
        assert_eq!(r.keeps("nq", &At { words: &w, i: 0, tag: "", line: "" }).unwrap().line, 2);
        assert!(Rules::parse("re:[A-Z]\tkeep\n").0.find("x", &At { words: &[], i: 0, tag: "", line: "" }).is_none());
    }

    #[test]
    fn symbolic_context() {
        let (r, p) = Rules::parse("re:^[a-z]{1,3}$\tkeep\tcontext=symbolic\n");
        assert!(p.is_empty(), "{p:?}");
        let sym = |w: &str, line: &str| r.find(w, &At { words: &[], i: 0, tag: "", line }).is_some();
        assert!(sym("un", "Tom &un said"));
        assert!(sym("ve", "it was 7ve..."));
        assert!(sym("af", "Load the af_heart voice."));
        assert!(sym("nq", "#: %^ nq"), "mostly non-letters");
        assert!(!sym("un", "\"un\" is a word, and so is un."));
        assert!(!sym("cat", "The (cat) sat."));
        assert!(!sym("cat", "The cat sat, cat&dog."), "every chunk with the word must be symbolic");
        assert!(!sym("two", "I have 2 cats and a dog."), "a word normalization made is not symbolic");
        assert!(Rules::parse("x\tkeep\tcontext=odd\n").1[0].reason.contains("symbolic"));
    }

    #[test]
    fn handles_rechecks_logged_rows() {
        let (r, _) = Rules::parse("read\tɹˈɛd\tprev=i\ncontent\tkeep\ttag=NN\nre:^[a-z]{1,2}$\tkeep\n");
        assert_eq!(r.handles("read", "VBD", "So I read it. Then we read on.").unwrap().line, 1);
        assert!(r.handles("read", "VBD", "We read it. I slept.").is_none(), "context stops at the full stop");
        assert_eq!(r.handles("Content", "NN", "The Content is fine.").unwrap().line, 2);
        assert!(r.handles("content", "JJ", "I am content.").is_none());
        assert_eq!(r.handles("Nq", "NN", "NNq").unwrap().line, 3, "a keep rule on a part of a token");
        assert!(r.handles("copysynth", "NN", "the copysynth").is_none());
        assert_eq!(r.handles("ab", "NN", "nothing here").unwrap().line, 3, "a word the sentence lacks");
    }

    #[test]
    fn accept_appends_keep_rules() {
        let dir = std::env::temp_dir().join(format!("speako-accept-{}", std::process::id()));
        let path = dir.join("rules.tsv");
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(add(&path, "re:^[a-z]{1,2}$", KEEP, "context=symbolic", "fragments"), Ok(2));
        assert_eq!(add(&path, "copysynth", KEEP, "", ""), Ok(3));
        assert!(add(&path, "re:^x", "kˈɛks", "", "").is_err());
        assert!(add(&path, "re:^[a-z]{1,2}$", KEEP, "", "").is_ok());
        assert!(add(&path, "ok", "ˌOkˈA", "", "").unwrap_err().contains("line 4"), "hidden by the pattern");
        assert!(add(&path, "okay", "ˌOkˈA", "", "").is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

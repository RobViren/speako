//! rules.tsv: user pronunciations consulted before the lexicon. Columns `word ipa when note`, tab separated, `#`
//! comments, blank lines ignored, first matching rule for a word wins. A bad line is skipped with a reason, never
//! fatal. `when` is `;`-separated clauses that must all hold: prev=, prevN=, next=, nextN= (comma-separated words
//! or phrases) and tag= (comma-separated tagger tags). Matching is case-insensitive.

use std::fmt;
use std::io::Write;
use std::path::Path;

pub const HEADER: &str = "word\tipa\twhen\tnote";

/// Every symbol Kokoro's vocab.tsv knows; a rule's ipa may use only these.
pub const KOKORO_VOCAB: &str = ";:,.!?\u{2014}…\"()“” \u{303}ʣʥʦʨᵝꭧAIOQSTWYᵊabcdefhijklmnopqrstuvwxyzɑɐɒæβɔɕçɖðʤəɚɛɜɟɡɥɨɪʝɯɰŋɳɲɴøɸθœɹɾɻʁɽʂʃʈʧʊʋʌɣɤχʎʒʔˈˌːʰʲ↓→↗↘ᵻ";

const MAX_WINDOW: usize = 50;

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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub line: usize,
    pub word: String,
    pub ipa: String,
    pub when: Vec<Cond>,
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
                Ok(Some(r)) => match list.iter().find(|o| o.word == r.word && o.when.is_empty()) {
                    Some(o) => problems.push(Problem {
                        line,
                        reason: format!("never used: line {} already matches {:?} with no conditions", o.line, r.word),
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

    /// First rule for `words[i]` whose conditions hold. `words` are the lowercased words of the sentence.
    pub fn find(&self, words: &[String], i: usize, tag: &str) -> Option<&Rule> {
        let w = words.get(i)?;
        self.list.iter().find(|r| r.word == *w && r.when.iter().all(|c| c.holds(words, i, tag)))
    }
}

impl Cond {
    fn holds(&self, words: &[String], i: usize, tag: &str) -> bool {
        let at = |s: usize, p: &[String]| words.get(s..s + p.len()).is_some_and(|w| w == p);
        match self {
            Cond::Tag(tags) => tags.iter().any(|t| t.eq_ignore_ascii_case(tag)),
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
    let word = check_word(cols[0])?;
    let ipa = cols[1];
    if ipa.is_empty() {
        return Err("empty ipa".into());
    }
    if let Some(c) = ipa.chars().find(|&c| !KOKORO_VOCAB.contains(c)) {
        return Err(format!("ipa {ipa:?} has {c:?} (U+{:04X}), which is not in the Kokoro vocab", c as u32));
    }
    let when = parse_when(cols.get(2).copied().unwrap_or(""))?;
    Ok(Some(Rule { line, word, ipa: ipa.into(), when }))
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
        let phrases = items.iter().map(|i| i.split_whitespace().map(str::to_lowercase).collect()).collect();
        let Some((dir, n)) = ["prev", "next"].into_iter().find_map(|d| key.strip_prefix(d).map(|n| (d, n))) else {
            return Err(format!("unknown condition {key:?}; use prev, prevN, next, nextN or tag"));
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
    if let Some(o) = rules.list.iter().find(|o| o.word == rule.word && o.when.is_empty()) {
        return Err(format!(
            "line {} already matches {:?} with no conditions, so this rule would never be used; edit or delete that line",
            o.line, rule.word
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
        r.find(&w, i, tag).is_some()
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
        assert_eq!(r.find(&w, 2, "").unwrap().line, 1);
        let w = words("i read");
        assert_eq!(r.find(&w, 1, "").unwrap().line, 2);
        let w = words("you read");
        assert_eq!(r.find(&w, 1, "").unwrap().line, 3);
        assert!(r.find(&w, 0, "").is_none());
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
}

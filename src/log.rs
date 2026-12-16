//! decisions.tsv: one row per G2P judgment call (a heteronym the tagger settled, or a word the guesser made up).
//! A given (source, lowercased word, ipa) is written once per file. Appends never fail the caller: the first error
//! warns once on stderr, later ones are silent.

use crate::rules::Rules;
use std::collections::{BTreeMap, HashSet};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

pub const HEADER: &str = "time\tsource\tword\ttag\tipa\talternatives\tmargin\tsentence";
const MAX_BYTES: u64 = 2 << 20;
const MAX_SENTENCE: usize = 300;

#[derive(Clone, Debug, PartialEq)]
pub struct Decision {
    /// "tagger" or "guesser".
    pub source: &'static str,
    pub word: String,
    pub tag: String,
    pub ipa: String,
    pub alternatives: Vec<String>,
    /// Best minus second best perceptron score for this word's tag (tagger rows only).
    pub margin: Option<i32>,
    pub sentence: String,
}

type Key = (String, String, String);

/// The keys already in the file, valid while the file has the length we last saw.
#[derive(Default)]
struct Seen {
    len: Option<u64>,
    keys: HashSet<Key>,
}

pub struct DecisionLog {
    pub path: PathBuf,
    warned: AtomicBool,
    seen: Mutex<Seen>,
}

impl DecisionLog {
    pub fn new(path: PathBuf) -> DecisionLog {
        DecisionLog { path, warned: AtomicBool::new(false), seen: Mutex::new(Seen::default()) }
    }

    pub fn write(&self, rows: &[Decision]) {
        if rows.is_empty() {
            return;
        }
        let mut seen = self.seen.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = append(&self.path, rows, &mut seen)
            && !self.warned.swap(true, Ordering::Relaxed)
        {
            eprintln!("speako: decision log {}: {e}; not logging", self.path.display());
        }
    }
}

fn key(source: &str, word: &str, ipa: &str) -> Key {
    (source.into(), word.to_lowercase(), ipa.into())
}

/// A file length other than the one this process left (another writer, `log clear`, rotation) reseeds the keys.
fn append(path: &Path, rows: &[Decision], seen: &mut Seen) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let mut len = std::fs::metadata(path).map_or(0, |m| m.len());
    if len > MAX_BYTES {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        std::fs::rename(path, old)?;
        len = 0;
    }
    if seen.len != Some(len) {
        let text = if len == 0 { String::new() } else { String::from_utf8_lossy(&std::fs::read(path)?).into_owned() };
        seen.keys = parse(&text).0.iter().map(|r| key(r.source, &r.word, &r.ipa)).collect();
    }
    let time = utc_now();
    let mut out = if len == 0 { format!("{HEADER}\n") } else { String::new() };
    let mut fresh = false;
    for r in rows {
        let (word, ipa) = (clean(&r.word), clean(&r.ipa));
        if !seen.keys.insert(key(r.source, &word, &ipa)) {
            continue;
        }
        fresh = true;
        out += &format!(
            "{time}\t{}\t{word}\t{}\t{ipa}\t{}\t{}\t{}\n",
            r.source,
            clean(&r.tag),
            clean(&r.alternatives.join("|")),
            r.margin.map_or(String::new(), |m| m.to_string()),
            clean(&r.sentence)
        );
    }
    if !fresh {
        seen.len = Some(len);
        return Ok(());
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(out.as_bytes())?;
    seen.len = Some(len + out.len() as u64);
    Ok(())
}

/// Rows of a log file and the count of lines that are not rows (wrong column count, unknown source). The header
/// and blank lines are neither.
pub fn parse(text: &str) -> (Vec<Decision>, usize) {
    let (mut rows, mut bad) = (Vec::new(), 0);
    for l in text.lines().filter(|l| !l.trim().is_empty() && *l != HEADER) {
        let c: Vec<&str> = l.split('\t').collect();
        let source = match c.get(1) {
            Some(&"tagger") => "tagger",
            Some(&"guesser") => "guesser",
            _ => "",
        };
        if c.len() != 8 || source.is_empty() {
            bad += 1;
            continue;
        }
        rows.push(Decision {
            source,
            word: c[2].into(),
            tag: c[3].into(),
            ipa: c[4].into(),
            alternatives: c[5].split('|').filter(|a| !a.is_empty()).map(String::from).collect(),
            margin: c[6].parse().ok(),
            sentence: c[7].into(),
        });
    }
    (rows, bad)
}

/// One summary line: the rows for one (source, lowercased word) that no current rule handles.
#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub count: usize,
    pub source: &'static str,
    pub word: String,
    /// Distinct tags and readings, `|`-joined.
    pub tags: String,
    pub ipas: String,
    pub alternatives: String,
    /// Smallest margin seen (tagger rows).
    pub margin: Option<i32>,
    pub sentence: String,
}

pub struct Summary {
    pub groups: Vec<Group>,
    pub rows: usize,
    pub handled: usize,
    pub bad: usize,
}

/// Groups the log's rows by source and lowercased word, most frequent first, leaving out rows a current rule handles
/// (`Rules::handles` on the row's word, tag and sentence). Sample sentences are cut to `cut` characters.
pub fn summary(text: &str, rules: &Rules, cut: usize) -> Summary {
    let (rows, bad) = parse(text);
    let mut handled = 0;
    let mut by: BTreeMap<(&str, String), Group> = BTreeMap::new();
    let join = |set: &mut String, v: &str| {
        if !v.is_empty() && !set.split('|').any(|x| x == v) {
            if !set.is_empty() {
                set.push('|');
            }
            set.push_str(v);
        }
    };
    for r in &rows {
        if rules.handles(&r.word, &r.tag, &r.sentence).is_some() {
            handled += 1;
            continue;
        }
        let g = by.entry((r.source, r.word.to_lowercase())).or_insert_with(|| Group {
            count: 0,
            source: r.source,
            word: r.word.clone(),
            tags: String::new(),
            ipas: String::new(),
            alternatives: r.alternatives.join("|"),
            margin: None,
            sentence: match r.sentence.char_indices().nth(cut) {
                Some((i, _)) => format!("{}...", &r.sentence[..i]),
                None => r.sentence.clone(),
            },
        });
        g.count += 1;
        join(&mut g.tags, &r.tag);
        join(&mut g.ipas, &r.ipa);
        g.margin = match (g.margin, r.margin) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
    }
    let mut groups: Vec<Group> = by.into_values().collect();
    groups.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.word.to_lowercase().cmp(&b.word.to_lowercase())));
    Summary { groups, rows: rows.len(), handled, bad }
}

/// Empties the log (and its rotated `.1`) after an audit. A missing log is already clear.
pub fn clear(path: &Path) -> std::io::Result<()> {
    let mut old = path.as_os_str().to_owned();
    old.push(".1");
    for p in [path.as_os_str(), &old] {
        match std::fs::remove_file(p) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
    }
    Ok(())
}

/// Control characters (tabs, newlines) become spaces and runs of spaces collapse, so a row stays one row.
pub fn clean(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect();
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    match s.char_indices().nth(MAX_SENTENCE) {
        Some((i, _)) => format!("{}...", &s[..i]),
        None => s,
    }
}

/// YYYY-MM-DDTHH:MM:SSZ.
fn utc_now() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) as i64;
    let (days, secs) = (t.div_euclid(86400), t.rem_euclid(86400));
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + (m <= 2) as i64;
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", secs / 3600, secs / 60 % 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(sentence: &str) -> Decision {
        Decision {
            source: "tagger",
            word: "read".into(),
            tag: "VBD".into(),
            ipa: "ɹˈɛd".into(),
            alternatives: vec!["ɹˈid".into(), "ɹˈɛd".into()],
            margin: Some(1234),
            sentence: sentence.into(),
        }
    }

    #[test]
    fn rows_have_columns_and_rotate() {
        let dir = std::env::temp_dir().join(format!("speako-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let log = DecisionLog::new(dir.join("state/decisions.tsv"));
        log.write(&[row("I\tread it\nyesterday."), Decision { source: "guesser", margin: None, ..row("x") }]);
        let text = std::fs::read_to_string(&log.path).unwrap();
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines[0], HEADER);
        assert_eq!(lines.len(), 3);
        let c: Vec<&str> = lines[1].split('\t').collect();
        assert_eq!(c.len(), 8);
        assert_eq!(&c[1..], ["tagger", "read", "VBD", "ɹˈɛd", "ɹˈid|ɹˈɛd", "1234", "I read it yesterday."]);
        assert!(c[0].len() == 20 && c[0].ends_with('Z'));
        assert_eq!(lines[2].split('\t').nth(6), Some(""));
        std::fs::write(&log.path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        log.write(&[row("after rotation")]);
        assert!(dir.join("state/decisions.tsv.1").exists());
        assert_eq!(std::fs::read_to_string(&log.path).unwrap().lines().count(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn unwritable_dir_does_not_panic() {
        let log = DecisionLog::new(PathBuf::from("/proc/speako/decisions.tsv"));
        log.write(&[row("a")]);
        log.write(&[row("b")]);
        assert!(log.warned.load(Ordering::Relaxed));
    }

    #[test]
    fn long_sentences_are_cut() {
        assert_eq!(clean(&"ab ".repeat(200)).chars().count(), MAX_SENTENCE + 3);
    }

    #[test]
    fn rows_are_written_once_per_file() {
        let dir = std::env::temp_dir().join(format!("speako-dedup-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join("decisions.tsv");
        let rows = |p: &Path| std::fs::read_to_string(p).map_or(0, |t| parse(&t).0.len());
        let log = DecisionLog::new(path.clone());
        log.write(&[row("a"), Decision { word: "READ".into(), ..row("b") }, row("c")]);
        assert_eq!(rows(&path), 1);
        log.write(&[row("d"), Decision { ipa: "ɹˈid".into(), ..row("e") }, Decision { source: "guesser", ..row("f") }]);
        assert_eq!(rows(&path), 3, "another reading or source is new");
        let reopened = DecisionLog::new(path.clone());
        reopened.write(&[row("g"), Decision { word: "live".into(), ..row("h") }]);
        assert_eq!(rows(&path), 4, "seeded from the file");
        clear(&path).unwrap();
        log.write(&[row("i")]);
        assert_eq!(rows(&path), 1, "clearing resets what was seen");
        std::fs::write(&path, vec![b'x'; MAX_BYTES as usize + 1]).unwrap();
        log.write(&[row("j")]);
        assert_eq!(rows(&path), 1, "rotation resets what was seen");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn summary_groups_and_leaves_out_handled_rows() {
        let text = format!(
            "{HEADER}\n\
             t\ttagger\tread\tVBP\tɹˈid\tɹˈid|ɹˈɛd\t900\tYou read it.\n\
             t\ttagger\tRead\tVB\tɹˈid\tɹˈid|ɹˈɛd\t300\tRead it.\n\
             t\ttagger\tread\tVBD\tɹˈɛd\tɹˈid|ɹˈɛd\t50\tI read it.\n\
             t\tguesser\tNq\tNN\tˌɛnkjˈu\t\t\tNNq\n\
             t\tguesser\tcopysynth\tNN\tkˈɑpisˌɪnθ\t\t\tThe copysynth works.\n\
             broken line\n\
             t\tother\tx\tNN\tx\t\t\tx\n\n"
        );
        let (rules, _) = Rules::parse("read\tɹˈɛd\tprev=i\nre:^[a-z]{1,2}$\tkeep\n");
        let s = summary(&text, &rules, 5);
        assert_eq!((s.rows, s.handled, s.bad), (5, 2, 2));
        let g = &s.groups[0];
        assert_eq!((g.count, g.source, g.word.as_str()), (2, "tagger", "read"));
        assert_eq!((g.tags.as_str(), g.ipas.as_str(), g.margin), ("VBP|VB", "ɹˈid", Some(300)));
        assert_eq!((g.alternatives.as_str(), g.sentence.as_str()), ("ɹˈid|ɹˈɛd", "You r..."));
        assert_eq!(s.groups[1].word, "copysynth");
        assert_eq!(s.groups.len(), 2);
    }
}

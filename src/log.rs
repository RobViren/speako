//! decisions.tsv: one row per G2P judgment call (a heteronym the tagger settled, or a word the guesser made up).
//! Appends never fail the caller: the first error warns once on stderr, later ones are silent.

use std::io::Write;
use std::path::{Path, PathBuf};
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

pub struct DecisionLog {
    pub path: PathBuf,
    warned: AtomicBool,
}

impl DecisionLog {
    pub fn new(path: PathBuf) -> DecisionLog {
        DecisionLog { path, warned: AtomicBool::new(false) }
    }

    pub fn write(&self, rows: &[Decision]) {
        if rows.is_empty() {
            return;
        }
        if let Err(e) = append(&self.path, rows)
            && !self.warned.swap(true, Ordering::Relaxed)
        {
            eprintln!("speako: decision log {}: {e}; not logging", self.path.display());
        }
    }
}

fn append(path: &Path, rows: &[Decision]) -> std::io::Result<()> {
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let len = std::fs::metadata(path).map_or(0, |m| m.len());
    if len > MAX_BYTES {
        let mut old = path.as_os_str().to_owned();
        old.push(".1");
        std::fs::rename(path, old)?;
    }
    let fresh = len == 0 || len > MAX_BYTES;
    let time = utc_now();
    let mut out = if fresh { format!("{HEADER}\n") } else { String::new() };
    for r in rows {
        out += &format!(
            "{time}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            r.source,
            clean(&r.word),
            clean(&r.tag),
            clean(&r.ipa),
            clean(&r.alternatives.join("|")),
            r.margin.map_or(String::new(), |m| m.to_string()),
            clean(&r.sentence)
        );
    }
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(out.as_bytes())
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
}

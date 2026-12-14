//! Model files: Kokoro and the G2P from rodbiren/kokoro_parakeet_aio_models at a pinned revision, in that repo's
//! layout, so a HearAndSpeak download works as a weights folder as it is. A file that is missing or the wrong size is
//! downloaded into the folder, checked by size and SHA-256, and only then renamed into place.

use std::io;
use std::path::{Path, PathBuf};

pub const REPO: &str = "rodbiren/kokoro_parakeet_aio_models";
pub const REVISION: &str = "4a34431f8add9da135a5043db7b00792f37e1ec4";
/// (name, bytes, sha256) at REVISION. kokoro/ holds kokoallovero's assets; hearandspeak/g2p/lexicon.bin is the
/// lexicon baked from ipa_everywhere.
pub const FILES: [(&str, u64, &str); 6] = [
    ("kokoro/kokoro.bin", 324563480, "aa0d1b37762b34c4eab8f356a14814721311a03e53f35420c5d04be87aecfb63"),
    ("kokoro/kokoro.tsv", 24928, "99bcbfee5b93303297230f260445228b1de07a8ac222abfbcccc9cc7e18ab2d4"),
    ("kokoro/vocab.tsv", 824, "267917171aadffeac27c617396d82ce33eed2c73d6f99d32bc18df5d796a156d"),
    ("hearandspeak/g2p/lexicon.bin", 9671443, "1a4d09eced631038492abf32835656a26194dd689d1adcda4bbd6dfb6409cc93"),
    ("kokoro/g2p/tagger.bin", 6612088, "28f6f78a50e9e7414f4fb73f4b182145767536c8410d66bfa79cc2cf1a53e9b1"),
    ("kokoro/g2p/guesser.bin", 6041325, "07d8064792eaaf7fd0b50846302942222bb9ef8927699caf46f28abc4011a92f"),
];

/// Overrides the config file's weights_dir; an explicit folder (`Weights::at`, `-m`) overrides this.
pub const MODEL_DIR_VAR: &str = "SPEAKO_MODEL_DIR";

/// A weights folder plus the base URL missing files are fetched from (`url/name`).
#[derive(Clone, Debug)]
pub struct Weights {
    pub dir: PathBuf,
    pub url: String,
}

/// $XDG_DATA_HOME/speako, else ~/.local/share/speako.
pub fn data_dir() -> PathBuf {
    crate::config::xdg("XDG_DATA_HOME", ".local/share").join("speako")
}

impl Weights {
    /// The folder from SPEAKO_MODEL_DIR, else the config file's weights_dir, else `data_dir()`.
    pub fn tts() -> Weights {
        crate::Config::load().weights()
    }

    pub fn at(dir: PathBuf) -> Weights {
        Weights { dir, url: format!("https://huggingface.co/{REPO}/resolve/{REVISION}") }
    }

    /// Path of `name` under dir, downloaded first if it is one of `FILES` and missing or the wrong size.
    pub fn file(&self, name: &str) -> io::Result<PathBuf> {
        let path = self.dir.join(name);
        match FILES.iter().find(|f| f.0 == name) {
            Some(&(_, size, sha)) if !has_size(&path, size) => {
                fetch(&format!("{}/{name}", self.url.trim_end_matches('/')), &path, size, sha)?
            }
            None if !path.exists() => {
                return Err(io::Error::new(io::ErrorKind::NotFound, format!("{} missing", path.display())));
            }
            _ => {}
        }
        Ok(path)
    }

    /// Names in `FILES` that are missing or the wrong size here.
    pub fn missing(&self) -> Vec<&'static str> {
        FILES.iter().filter(|f| !has_size(&self.dir.join(f.0), f.1)).map(|f| f.0).collect()
    }
}

fn has_size(path: &Path, size: u64) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.len() == size)
}

/// Streams to a unique temporary name beside `path`, checks size and sha256, then renames into place, so an
/// interrupted or corrupt download never looks like a cached file.
#[cfg(feature = "download")]
fn fetch(url: &str, path: &Path, size: u64, sha: &str) -> io::Result<()> {
    use std::io::{Read, Write};
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let part = path.with_extension(format!("incomplete.{}.{nanos}", std::process::id()));
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    eprintln!("speako: fetching {url} ({} MB)", size >> 20);
    let resp = ureq::get(url).call().map_err(|e| io::Error::other(format!("{url}: {e}")))?;
    let mut body = resp.into_body().into_reader();
    let mut f = std::fs::File::create(&part)?;
    let (mut hash, mut buf, mut got) = (crate::sha256::Sha256::default(), vec![0u8; 1 << 20], 0u64);
    let copied = (|| -> io::Result<()> {
        loop {
            let n = body.read(&mut buf)?;
            if n == 0 {
                return Ok(());
            }
            hash.update(&buf[..n]);
            f.write_all(&buf[..n])?;
            got += n as u64;
        }
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&part);
        return Err(io::Error::new(e.kind(), format!("{url}: {e}")));
    }
    let digest = hash.hex();
    if got != size || digest != sha {
        let _ = std::fs::remove_file(&part);
        return Err(crate::bad(format!(
            "{url}: got {got} bytes with sha256 {digest}, expected {size} bytes with sha256 {sha}"
        )));
    }
    f.sync_all()?;
    std::fs::rename(&part, path)
}

#[cfg(not(feature = "download"))]
fn fetch(url: &str, path: &Path, _: u64, _: &str) -> io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::NotFound,
        format!("{} missing or the wrong size; get it from {url}", path.display()),
    ))
}

//! Where model files live and where missing ones come from.

use std::io;
use std::path::PathBuf;

/// The Hugging Face repo HearAndSpeak uses. kokoro/ holds kokoallovero's assets; hearandspeak/g2p/lexicon.bin is
/// the lexicon baked from ipa_everywhere. A local weights dir mirrors this layout.
pub const REPO_URL: &str = "https://huggingface.co/rodbiren/kokoro_parakeet_aio_models/resolve/main";

/// A directory of model files plus the base URL missing files are fetched from (`url/name`).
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
    pub fn tts() -> Weights {
        Weights::at(data_dir())
    }

    pub fn at(dir: PathBuf) -> Weights {
        Weights { dir, url: REPO_URL.into() }
    }

    /// Path of `name` under dir, downloaded first if it is missing.
    pub fn file(&self, name: &str) -> io::Result<PathBuf> {
        let path = self.dir.join(name);
        if !path.exists() {
            fetch(&format!("{}/{name}", self.url.trim_end_matches('/')), &path)?;
        }
        Ok(path)
    }
}

#[cfg(feature = "download")]
fn fetch(url: &str, path: &std::path::Path) -> io::Result<()> {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let part = path.with_extension(format!("part.{}.{nanos}", std::process::id()));
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    eprintln!("speako: fetching {url}");
    let resp = ureq::get(url).call().map_err(|e| io::Error::other(format!("{url}: {e}")))?;
    let mut body = resp.into_body();
    let mut reader = body.as_reader();
    let mut f = std::fs::File::create(&part)?;
    io::copy(&mut reader, &mut f)?;
    f.sync_all()?;
    std::fs::rename(&part, path)
}

#[cfg(not(feature = "download"))]
fn fetch(url: &str, path: &std::path::Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::NotFound, format!("{} missing; fetch it from {url}", path.display())))
}

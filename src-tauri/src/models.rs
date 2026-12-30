//! Which tinyasr model has which language, and getting it.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{SocketAddr, ToSocketAddrs};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;

#[derive(Deserialize)]
struct Catalog {
    base: String,
    languages: Vec<Language>,
    files: HashMap<String, Remote>,
}

#[derive(Deserialize, Serialize, Clone)]
pub struct Language {
    pub code: String,
    pub name: String,
    pub file: String,
}

/// The gzipped file in the tinyasr repository, at a fixed commit.
#[derive(Deserialize)]
struct Remote {
    sha256: String,
    bytes: u64,
    /// Its own address, for a file that is not in the tinyasr repository (and not gzipped).
    url: Option<String>,
}

static CATALOG: LazyLock<Catalog> = LazyLock::new(|| serde_json::from_str(include_str!("catalog.json")).expect("catalog.json is valid"));
const VAD: &str = "silero_vad.onnx";
pub const PARAKEET: &str = "parakeet-unified-en.gguf";

fn needs(file: &str) -> Vec<&str> {
    if file == PARAKEET { vec![file] } else { vec![file, VAD] }
}

pub fn languages() -> &'static [Language] {
    &CATALOG.languages
}

pub fn file_for(code: &str) -> Option<&'static str> {
    CATALOG.languages.iter().find(|l| l.code == code).map(|l| l.file.as_str())
}

pub fn installed(dir: &Path, file: &str) -> bool {
    needs(file).iter().all(|f| dir.join(f).is_file())
}

pub fn load(dir: &Path, file: &str) -> Result<tinyasr::Models, String> {
    if !installed(dir, file) {
        return Err("Open Squiggle to get the voice model".into());
    }
    let mut m = tinyasr::Models::load_file(dir.join(file), dir.join(VAD)).map_err(|e| format!("{file}: {e}"))?;
    let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
    m.set_threads((cores / 2).clamp(1, 4));
    Ok(m)
}

/// IPv4 first: where IPv6 is announced but goes nowhere, ureq would wait on each of its addresses in turn.
fn addresses(host: &str) -> std::io::Result<Vec<SocketAddr>> {
    let mut all: Vec<_> = host.to_socket_addrs()?.collect();
    all.sort_by_key(SocketAddr::is_ipv6);
    Ok(all)
}

/// Gets what `file` needs and isn't there. `progress`: 0..1.
pub fn download(dir: &Path, file: &str, progress: impl Fn(f32)) -> Result<(), String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let need: Vec<&str> = needs(file).into_iter().filter(|f| !dir.join(f).is_file()).collect();
    let total: u64 = need.iter().map(|f| CATALOG.files[*f].bytes).sum();
    let agent = ureq::AgentBuilder::new().resolver(addresses).timeout_connect(Duration::from_secs(8)).timeout_read(Duration::from_secs(30)).build();
    let mut before = 0;
    for f in need {
        let remote = &CATALOG.files[f];
        let url = remote.url.clone().unwrap_or_else(|| format!("{}{f}.gz", CATALOG.base));
        let res = agent.get(&url).call().map_err(|e| format!("Download failed: {e}"))?;
        let part = dir.join(format!("{f}.part"));
        let (mut body, mut out) = (res.into_reader().take(remote.bytes + 1), std::fs::File::create(&part).map_err(|e| e.to_string())?);
        let (mut hash, mut got, mut buf) = (Sha256::new(), 0, vec![0u8; 1 << 18]);
        loop {
            let n = body.read(&mut buf).map_err(|e| format!("Download failed: {e}"))?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            out.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            got += n as u64;
            progress((before + got) as f32 / total as f32);
        }
        drop(out);
        if format!("{:x}", hash.finalize()) != remote.sha256 {
            let _ = std::fs::remove_file(&part);
            return Err("The download was damaged; try again".into());
        }
        let done = dir.join(f);
        if remote.url.is_some() {
            std::fs::rename(&part, done).map_err(|e| e.to_string())?;
        } else {
            let plain = dir.join(format!("{f}.unzipped"));
            let unzip = || -> std::io::Result<()> {
                std::io::copy(&mut flate2::read::GzDecoder::new(std::fs::File::open(&part)?), &mut std::fs::File::create(&plain)?)?;
                std::fs::rename(&plain, done)?;
                std::fs::remove_file(&part)
            };
            unzip().map_err(|e| e.to_string())?;
        }
        before += remote.bytes;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_a_file() {
        assert!(languages().len() > 75);
        for l in languages() {
            assert!(CATALOG.files.contains_key(&l.file), "{}", l.code);
        }
        assert!(CATALOG.files.contains_key(VAD));
        assert_eq!(file_for("en"), Some("en-ru-uk.tzf"));
    }

    /// Downloads ~34 MB: `cargo test -- --ignored`
    #[test]
    #[ignore]
    fn downloads_checks_and_loads() {
        let dir = std::env::temp_dir().join(format!("squiggle-test-{}", std::process::id()));
        let file = file_for("ur").unwrap();
        let last = std::cell::Cell::new(0.0);
        download(&dir, file, |p| last.set(p)).unwrap();
        assert!(last.get() > 0.99 && last.get() <= 1.0);
        assert!(load(&dir, file).unwrap().langs().contains(&"ur"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

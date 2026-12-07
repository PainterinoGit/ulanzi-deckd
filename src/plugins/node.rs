//! Node.js for a PC without it: the official zip, one fixed version, checked; only node.exe is kept.
use anyhow::Context;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};

const VERSION: &str = "v24.23.0";
/// Of `node-v24.23.0-win-x64.zip`, from nodejs.org's SHASUMS256.txt.
const SHA256: &str = "7f8cb5585b380e593928948c25f94dedea987f5f5a8d51fbbf3b2a1511cc8772";
const ZIP_MAX: u64 = 80 << 20;
const EXE_MAX: u64 = 200 << 20;

/// Where deckd keeps its own: not a setting, so it stays on this machine.
pub fn own() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join(r"deckd\node\node.exe"))
}

fn unpack(zip: &[u8], sha256: &str, exe: &Path) -> anyhow::Result<()> {
    let sum: String = Sha256::digest(zip).iter().map(|b| format!("{b:02x}")).collect();
    anyhow::ensure!(sum == sha256, "the download is not the expected file (checksum differs)");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip))?;
    let name = zip.file_names().filter_map(Result::ok).find(|n| n.matches('/').count() == 1 && n.ends_with("/node.exe"))
        .map(|n| n.into_owned()).context("no node.exe in the download")?;
    let folder = exe.parent().context("no folder")?;
    std::fs::create_dir_all(folder)?;
    let part = folder.join("node.exe.part");
    let written = std::io::copy(&mut zip.by_name(&name)?.take(EXE_MAX), &mut std::fs::File::create(&part)?)
        .map_err(anyhow::Error::from)
        .and_then(|_| Ok(crate::profile::own::rename_patiently(&part, exe)?));
    if written.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    written
}

pub fn fetch() -> anyhow::Result<()> {
    let url = format!("https://nodejs.org/dist/{VERSION}/node-{VERSION}-win-x64.zip");
    let zip = super::market::get(&url, ZIP_MAX, 300, |u| u.starts_with("https://nodejs.org/"))?;
    unpack(&zip, SHA256, &own().context("no local app data folder")?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::testutil::temp;
    use std::io::Write;

    #[test]
    fn only_the_expected_file_is_unpacked() {
        let mut z = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in [("node-v1-win-x64/node.exe", "exe"), ("node-v1-win-x64/npm", "x")] {
            z.start_file(name, zip::write::SimpleFileOptions::default()).unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        let bytes = z.finish().unwrap().into_inner();
        let sum: String = Sha256::digest(&bytes).iter().map(|b| format!("{b:02x}")).collect();
        let dir = temp("node-unpack");
        let exe = dir.join("node").join("node.exe");
        assert!(unpack(&bytes, SHA256, &exe).is_err());
        assert!(!dir.join("node").exists(), "nothing left");
        unpack(&bytes, &sum, &exe).unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"exe");
        assert_eq!(std::fs::read_dir(dir.join("node")).unwrap().count(), 1);
    }

    #[test]
    #[ignore = "needs the internet and downloads 38 MB: cargo test real_node -- --ignored"]
    fn real_node_has_the_pinned_checksum() {
        let url = format!("https://nodejs.org/dist/{VERSION}/node-{VERSION}-win-x64.zip");
        let zip = super::super::market::get(&url, ZIP_MAX, 300, |u| u.starts_with("https://nodejs.org/")).unwrap();
        let exe = temp("node-real").join("node.exe");
        unpack(&zip, SHA256, &exe).unwrap();
        let out = std::process::Command::new(&exe).arg("--version").output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), VERSION);
    }
}

//! Secrets on disk (Twitch and Discord tokens), encrypted with Windows DPAPI (only this Windows user can read them).
use std::path::Path;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Tokens {
    pub access: String,
    pub refresh: String,
}

use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};

fn dpapi(data: &[u8], protect: bool) -> anyhow::Result<Vec<u8>> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(&input, None, None, None, None, 0, &mut out)?;
        } else {
            CryptUnprotectData(&input, None, None, None, None, 0, &mut out)?;
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(out.pbData as _)));
        Ok(bytes)
    }
}

pub fn save<T: serde::Serialize>(path: &Path, tokens: &T) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, dpapi(&serde_json::to_vec(tokens)?, true)?)?;
    Ok(())
}

/// None when missing, corrupt or encrypted for another user: treated as "not logged in".
pub fn load<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    serde_json::from_slice(&dpapi(&std::fs::read(path).ok()?, false).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("deckd-{name}-{}.bin", std::process::id()))
    }

    #[test]
    fn roundtrip() {
        let p = tmp("rt");
        let t = Tokens { access: "acc-123".into(), refresh: "ref-456".into() };
        save(&p, &t).unwrap();
        assert_eq!(load(&p), Some(t));
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn file_is_not_plaintext() {
        let p = tmp("pt");
        save(&p, &Tokens { access: "very-secret-token".into(), refresh: "r".into() }).unwrap();
        let raw = std::fs::read(&p).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("very-secret-token"));
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn garbage_or_missing_is_none() {
        let p = tmp("gb");
        std::fs::write(&p, b"not dpapi").unwrap();
        assert_eq!(load::<Tokens>(&p), None);
        std::fs::remove_file(&p).unwrap();
        assert_eq!(load::<Tokens>(&p), None);
    }
}

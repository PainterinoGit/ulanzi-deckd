//! Autostart: deckd replaces Ulanzi Studio in HKCU Run; Ulanzi stays installed as the editor.
use std::path::Path;

pub const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const ULANZI: &str = "UlanziDeck";
const DECKD: &str = "deckd";

/// Adds deckd to `run_key` (under HKCU) and removes Ulanzi's entry, saving it to `backup` once.
pub fn install(run_key: &str, exe: &Path, backup: &Path) -> anyhow::Result<()> {
    let (run, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(run_key)?;
    if let Ok(ulanzi) = run.get_value::<String, _>(ULANZI) {
        if !backup.exists() {
            // Saved once: a second install must not overwrite the original with nothing.
            if let Some(dir) = backup.parent() {
                std::fs::create_dir_all(dir)?;
            }
            std::fs::write(backup, &ulanzi)?;
        }
        run.delete_value(ULANZI)?;
    }
    run.set_value(DECKD, &format!("\"{}\" --autostart", exe.display()))?;
    Ok(())
}

/// deckd starts with Windows (its Run entry exists).
pub fn is_installed(run_key: &str) -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(run_key)
        .and_then(|k| k.get_value::<String, _>(DECKD))
        .is_ok()
}

/// Removes deckd and puts Ulanzi's entry back exactly as it was.
pub fn uninstall(run_key: &str, backup: &Path) -> anyhow::Result<()> {
    let (run, _) = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER).create_subkey(run_key)?;
    let _ = run.delete_value(DECKD);
    if let Ok(ulanzi) = std::fs::read_to_string(backup) {
        run.set_value(ULANZI, &ulanzi)?;
        std::fs::remove_file(backup)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    struct TestKey(String, std::path::PathBuf);
    impl TestKey {
        fn new(tag: &str) -> Self {
            let k = format!(r"Software\deckd-test-{}-{tag}\Run", std::process::id());
            let (run, _) = RegKey::predef(HKEY_CURRENT_USER).create_subkey(&k).unwrap();
            run.set_value(ULANZI, &r#"C:\Program Files (x86)\Ulanzi Studio\UlanziDeck.exe --autorun"#.to_string()).unwrap();
            TestKey(k, std::env::temp_dir().join(format!("deckd-ulanzi-run-{}-{tag}.txt", std::process::id())))
        }
        fn get(&self, name: &str) -> Option<String> {
            RegKey::predef(HKEY_CURRENT_USER).open_subkey(&self.0).unwrap().get_value(name).ok()
        }
    }
    impl Drop for TestKey {
        fn drop(&mut self) {
            let parent = self.0.trim_end_matches(r"\Run");
            let _ = RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(parent);
            let _ = std::fs::remove_file(&self.1);
        }
    }

    #[test]
    fn is_installed_follows_install() {
        let t = TestKey::new("d");
        assert!(!is_installed(&t.0));
        install(&t.0, Path::new(r"C:\d\deckd.exe"), &t.1).unwrap();
        assert!(is_installed(&t.0));
        uninstall(&t.0, &t.1).unwrap();
        assert!(!is_installed(&t.0));
    }

    #[test]
    fn install_replaces_ulanzi_autostart() {
        let t = TestKey::new("a");
        install(&t.0, Path::new(r"C:\Users\x\AppData\Local\deckd\deckd.exe"), &t.1).unwrap();
        assert_eq!(t.get(DECKD).as_deref(), Some(r#""C:\Users\x\AppData\Local\deckd\deckd.exe" --autostart"#),
                   "--autostart: a Windows start never opens the setup page");
        assert_eq!(t.get(ULANZI), None);
        assert!(std::fs::read_to_string(&t.1).unwrap().contains("--autorun"));
    }

    #[test]
    fn install_twice_keeps_backup() {
        let t = TestKey::new("b");
        install(&t.0, Path::new(r"C:\d\deckd.exe"), &t.1).unwrap();
        install(&t.0, Path::new(r"C:\d\deckd.exe"), &t.1).unwrap();
        assert!(std::fs::read_to_string(&t.1).unwrap().contains("UlanziDeck.exe --autorun"));
    }

    #[test]
    fn uninstall_restores_ulanzi() {
        let t = TestKey::new("c");
        install(&t.0, Path::new(r"C:\d\deckd.exe"), &t.1).unwrap();
        uninstall(&t.0, &t.1).unwrap();
        assert_eq!(t.get(DECKD), None);
        assert_eq!(t.get(ULANZI).as_deref(), Some(r#"C:\Program Files (x86)\Ulanzi Studio\UlanziDeck.exe --autorun"#));
        assert!(!t.1.exists());
    }
}

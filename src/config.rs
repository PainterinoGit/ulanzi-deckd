//! deckd's own settings (`%APPDATA%\deckd\deckd.toml`): only what the Ulanzi profile has no place for.
use serde::Deserialize;
use std::sync::OnceLock;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct Config {
    pub discord: DiscordCfg,
    pub clock: ClockCfg,
}

#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct DiscordCfg {
    /// The Discord "Set Audio Device" key without a device chosen in Ulanzi cycles through these
    /// outputs (parts of the device names as Discord shows them).
    pub output_devices: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default)]
pub struct ClockCfg {
    /// Title of the folder key the clock display opens (a second press goes back).
    pub folder: String,
}

impl Default for ClockCfg {
    fn default() -> Self {
        ClockCfg { folder: "Dashboard".into() }
    }
}

impl Default for Config {
    fn default() -> Self {
        Config { discord: DiscordCfg::default(), clock: ClockCfg::default() }
    }
}

/// Missing file: defaults. Broken file: defaults plus a warning (deckd must still start).
pub fn load(path: &std::path::Path) -> Config {
    match std::fs::read_to_string(path) {
        Err(_) => Config::default(),
        Ok(text) => toml::from_str(&text).unwrap_or_else(|e| {
            tracing::warn!("{}: {e}; using defaults", path.display());
            Config::default()
        }),
    }
}

static CONFIG: OnceLock<Config> = OnceLock::new();

pub fn set(c: Config) {
    let _ = CONFIG.set(c);
}

/// The loaded settings; defaults until `set` (tests never call it).
pub fn get() -> &'static Config {
    CONFIG.get_or_init(Config::default)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str, text: Option<&str>) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("deckd-cfg-{name}-{}.toml", std::process::id()));
        if let Some(t) = text {
            std::fs::write(&p, t).unwrap();
        }
        p
    }

    #[test]
    fn defaults_without_file() {
        let c = load(&tmp("none", None));
        assert_eq!(c, Config::default());
        assert_eq!(c.clock.folder, "Dashboard");
        assert!(c.discord.output_devices.is_empty());
    }

    #[test]
    fn values_from_file_and_partial_file() {
        let p = tmp("ok", Some("[discord]\noutput_devices = [\"Headphones\", \"Speakers\"]\n"));
        let c = load(&p);
        assert_eq!(c.discord.output_devices, ["Headphones", "Speakers"]);
        assert_eq!(c.clock.folder, "Dashboard", "missing section keeps its default");
        std::fs::remove_file(p).unwrap();
    }

    #[test]
    fn broken_file_gives_defaults() {
        let p = tmp("bad", Some("[discord\noutput_devices = 3"));
        assert_eq!(load(&p), Config::default());
        std::fs::remove_file(p).unwrap();
    }
}

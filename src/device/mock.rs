use super::{Deck, Incoming, KeyView};
use crate::key::KeyId;
use std::collections::VecDeque;
use std::time::Duration;

/// Test double: scripted input, records every page shown.
#[derive(Default)]
pub struct MockDeck {
    pub input: VecDeque<Incoming>,
    pub shown: Vec<Vec<(KeyId, KeyView)>>,
    pub updated: Vec<Vec<(KeyId, KeyView)>>,
    pub brightness: Option<u8>,
    pub display: Vec<String>,
    /// Next read() fails once, like an unplugged deck.
    pub fail_next: bool,
}

impl Deck for MockDeck {
    fn read(&mut self, _timeout: Duration) -> anyhow::Result<Option<Incoming>> {
        if std::mem::take(&mut self.fail_next) {
            anyhow::bail!("mock: device gone");
        }
        Ok(self.input.pop_front())
    }
    fn show_page(&mut self, keys: &[(KeyId, KeyView)]) -> anyhow::Result<()> {
        self.shown.push(keys.to_vec());
        Ok(())
    }
    fn update_keys(&mut self, keys: &[(KeyId, KeyView)]) -> anyhow::Result<()> {
        self.updated.push(keys.to_vec());
        Ok(())
    }
    fn set_brightness(&mut self, percent: u8) -> anyhow::Result<()> {
        self.brightness = Some(percent);
        Ok(())
    }
    fn keep_alive(&mut self, data: &[u8]) -> anyhow::Result<()> {
        self.display.push(String::from_utf8_lossy(data).into_owned());
        Ok(())
    }
}

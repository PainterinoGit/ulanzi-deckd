pub mod hid;
#[cfg(test)]
pub mod mock;
pub mod proto;

pub use proto::{Incoming, KeyView};

use crate::key::KeyId;
use std::time::Duration;

pub trait Deck {
    /// None on timeout. Err = device gone.
    fn read(&mut self, timeout: Duration) -> anyhow::Result<Option<Incoming>>;
    /// Whole page at once (titles and fonts are drawn by the device).
    fn show_page(&mut self, keys: &[(KeyId, KeyView)]) -> anyhow::Result<()>;
    /// Changes only these keys (live state); the rest of the page stays.
    fn update_keys(&mut self, keys: &[(KeyId, KeyView)]) -> anyhow::Result<()>;
    fn set_brightness(&mut self, percent: u8) -> anyhow::Result<()>;
    /// Display data (`proto::small_window`); Ulanzi sends this every ~5 s and after key presses.
    fn keep_alive(&mut self, data: &[u8]) -> anyhow::Result<()>;
}

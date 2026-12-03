//! Device check: one icon on 0_0, print key presses for 30 s. Close Ulanzi Studio first.
//!   cargo run --example hello -- <path-to-png>
#[path = "../src/key.rs"]
mod key;
#[path = "../src/winio.rs"]
mod winio;
#[path = "../src/device/mod.rs"]
mod device;

use device::{Deck, Incoming, KeyView};
use std::time::{Duration, Instant};

fn main() -> anyhow::Result<()> {
    let icon = std::env::args().nth(1).expect("png path");
    let font = serde_json::json!({"Align": "top", "Color": 16777215, "FontName": "Source Han Sans SC", "ShowTitle": true, "Size": 10, "Weight": 80});
    let mut deck = device::hid::open(86, &font)?;
    deck.show_page(&[(key::KeyId { col: 0, row: 0 }, KeyView { text: "Rust".into(), font, icon: Some(("png".into(), std::fs::read(icon)?)) })])?;
    println!("page sent; press keys for 30 s");
    let end = Instant::now() + Duration::from_secs(30);
    let mut alive = Instant::now();
    while Instant::now() < end {
        match deck.read(Duration::from_millis(200))? {
            Some(Incoming::DeviceInfo(s)) => println!("device info: {}", s.replace('\n', " ")),
            Some(e) => println!("{e:?}"),
            None => {}
        }
        if alive.elapsed() > Duration::from_secs(5) {
            deck.keep_alive(&device::proto::small_window(Default::default(), [0; 3], "12:00:00", ""))?;
            alive = Instant::now();
        }
    }
    Ok(())
}

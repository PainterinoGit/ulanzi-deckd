/// "Win+Shift+S" -> [VK_LWIN, VK_SHIFT, 'S']; case-insensitive.
pub fn parse_hotkey(s: &str) -> anyhow::Result<Vec<u16>> {
    s.split('+').map(|t| key_vk(t.trim()).ok_or_else(|| anyhow::anyhow!("unknown key {t:?} in hotkey {s:?}"))).collect()
}

fn key_vk(t: &str) -> Option<u16> {
    let u = t.to_ascii_uppercase();
    Some(match u.as_str() {
        "WIN" => 0x5B,
        "SHIFT" => 0x10,
        "CTRL" | "CONTROL" => 0x11,
        "ALT" => 0x12,
        "TAB" => 0x09,
        "ENTER" | "RETURN" => 0x0D,
        "ESC" | "ESCAPE" => 0x1B,
        "SPACE" => 0x20,
        "." => 0xBE,
        "," => 0xBC,
        "-" => 0xBD,
        _ if u.len() == 1 && u.as_bytes()[0].is_ascii_alphanumeric() => u.as_bytes()[0] as u16,
        _ => match u.strip_prefix('F').and_then(|n| n.parse::<u16>().ok()) {
            Some(n @ 1..=24) => 0x6F + n,
            _ => return None,
        },
    })
}

/// Ulanzi multimedia names (sic: "Volumn") -> virtual key.
pub fn media_vk(name: &str) -> anyhow::Result<u16> {
    Ok(match name {
        "Volumn_Mute" => 0xAD,
        "Volumn_Down" => 0xAE,
        "Volumn_Up" => 0xAF,
        "Next_Track" => 0xB0,
        "Prev_Track" => 0xB1,
        "Play_Pause" => 0xB3,
        _ => anyhow::bail!("unknown multimedia key {name:?}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_parse() {
        assert_eq!(parse_hotkey("Win+Shift+S").unwrap(), vec![0x5B, 0x10, 0x53]);
        assert_eq!(parse_hotkey("Win+.").unwrap(), vec![0x5B, 0xBE]);
        assert_eq!(parse_hotkey("win+alt+g").unwrap(), vec![0x5B, 0x12, 0x47]);
        assert_eq!(parse_hotkey("Ctrl+F5").unwrap(), vec![0x11, 0x74]);
        assert!(parse_hotkey("Win+Foo").is_err());
        assert!(parse_hotkey("").is_err());
    }

    #[test]
    fn media_names() {
        for (n, vk) in [("Volumn_Up", 0xAF), ("Volumn_Down", 0xAE), ("Volumn_Mute", 0xAD),
                        ("Play_Pause", 0xB3), ("Prev_Track", 0xB1), ("Next_Track", 0xB0)] {
            assert_eq!(media_vk(n).unwrap(), vk, "{n}");
        }
        assert!(media_vk("Volume_Up").is_err());
    }
}

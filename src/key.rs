use std::fmt;

/// Key position as Ulanzi writes it: "col_row", 5 columns x 3 rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct KeyId {
    pub col: u8,
    pub row: u8,
}

/// The wide display; never carries an action.
pub const SCREEN: KeyId = KeyId { col: 3, row: 2 };

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeckEvent {
    KeyDown(KeyId),
    KeyUp(KeyId),
}

impl KeyId {
    pub fn parse(s: &str) -> anyhow::Result<KeyId> {
        let (c, r) = s.split_once('_').ok_or_else(|| anyhow::anyhow!("bad key id {s:?}"))?;
        let (col, row): (u8, u8) = (c.parse()?, r.parse()?);
        anyhow::ensure!(col < 5 && row < 3, "key id out of range {s:?}");
        Ok(KeyId { col, row })
    }
}

impl fmt::Display for KeyId {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}_{}", self.col, self.row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_ok() {
        assert_eq!(KeyId::parse("4_1").unwrap(), KeyId { col: 4, row: 1 });
    }

    #[test]
    fn parse_rejects() {
        for bad in ["5_0", "0_3", "a_b", "1", "", "1_1_1"] {
            assert!(KeyId::parse(bad).is_err(), "{bad} accepted");
        }
    }

    #[test]
    fn roundtrip() {
        assert_eq!(KeyId { col: 3, row: 2 }.to_string(), "3_2");
    }
}

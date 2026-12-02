//! What works right now, shared by the device loop, the tray icon and the setup page.
use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "state", content = "text", rename_all = "lowercase")]
pub enum Part {
    Ok,
    #[default]
    Off,
    Problem(String),
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Status {
    /// Name of the active Ulanzi profile; None = none found yet.
    pub profile: Option<String>,
    pub pages: usize,
    pub ulanzi_running: bool,
    pub deck: Part,
    pub firmware: Option<String>,
    pub obs: Part,
    pub discord: Part,
    pub twitch: Part,
    /// No deckd.toml yet: the setup page was never finished.
    pub setup_pending: bool,
}

pub type Shared = std::sync::Arc<std::sync::Mutex<Status>>;

impl Status {
    /// One line for the tray tooltip and the first menu entry.
    pub fn summary(&self) -> String {
        if self.profile.is_none() {
            return "No Ulanzi profile – Set up …".into();
        }
        if self.setup_pending {
            return "Setup not finished – Set up …".into();
        }
        if self.ulanzi_running {
            return "Ulanzi Studio is running – deckd waits".into();
        }
        let mut parts = vec![match &self.deck {
            Part::Ok => "Deck connected".to_string(),
            Part::Off => "Deck not found".to_string(),
            Part::Problem(t) => format!("Deck: {t}"),
        }];
        // Services that are off (not used / not logged in) stay out of the line.
        for (name, p) in [("OBS", &self.obs), ("Discord", &self.discord), ("Twitch", &self.twitch)] {
            match p {
                Part::Ok => parts.push(format!("{name} ✓")),
                Part::Problem(_) => parts.push(format!("{name} ✗")),
                Part::Off => {}
            }
        }
        parts.join(" · ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn summary_no_profile() {
        assert!(Status::default().summary().contains("No Ulanzi profile"));
    }

    #[test]
    fn summary_ulanzi_running() {
        let s = Status { profile: Some("My Deck".into()), ulanzi_running: true, ..Default::default() };
        assert!(s.summary().contains("Ulanzi Studio is running"));
    }

    #[test]
    fn summary_setup_pending() {
        let s = Status { profile: Some("P".into()), deck: Part::Ok, setup_pending: true, ..Default::default() };
        assert!(s.summary().starts_with("Setup not finished"), "{}", s.summary());
    }

    #[test]
    fn summary_all_ok() {
        let s = Status { profile: Some("My Deck".into()), deck: Part::Ok, obs: Part::Ok, discord: Part::Ok, ..Default::default() };
        assert_eq!(s.summary(), "Deck connected · OBS ✓ · Discord ✓");
    }

    #[test]
    fn part_serializes_for_the_page() {
        assert_eq!(serde_json::to_string(&Part::Problem("x".into())).unwrap(), r#"{"state":"problem","text":"x"}"#);
        assert_eq!(serde_json::to_string(&Part::Ok).unwrap(), r#"{"state":"ok"}"#);
    }
}

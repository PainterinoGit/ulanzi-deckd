//! What works right now, shared by the device loop, the tray icon and the setup page.
use crate::profile::Source;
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
    /// Name of the deck profile in use; None = none loaded yet.
    pub profile: Option<String>,
    /// Where it comes from; with `profile` None: Own = the own file is broken.
    pub profile_source: Option<Source>,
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
            if self.profile_source == Some(Source::Own) {
                return "profile.json has an error – see log".into();
            }
            return "No Ulanzi profile – Set up …".into();
        }
        if self.setup_pending {
            return "Setup not finished – Set up …".into();
        }
        if self.ulanzi_running {
            return "Ulanzi Studio is running – deckd waits".into();
        }
        let problem = [&self.deck, &self.obs, &self.discord, &self.twitch].iter().any(|p| matches!(p, Part::Problem(_)));
        if self.profile_source == Some(Source::Ulanzi) && self.deck == Part::Ok && !problem {
            return "Using the Ulanzi Studio profile – take it over to make deckd independent".into();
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
        if self.profile_source == Some(Source::Own) {
            parts.push("own profile".into());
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
    fn summary_ulanzi_source() {
        let mut s = Status { profile: Some("P".into()), deck: Part::Ok, obs: Part::Ok, profile_source: Some(Source::Ulanzi), ..Default::default() };
        assert!(s.summary().contains("take it over"), "{}", s.summary());
        assert!(s.summary().encode_utf16().count() < 120, "fits the tray tooltip");
        s.obs = Part::Problem("x".into());
        assert!(s.summary().contains("OBS ✗"), "problems go first: {}", s.summary());
        s.profile_source = Some(Source::Own);
        s.obs = Part::Ok;
        assert_eq!(s.summary(), "Deck connected · OBS ✓ · own profile");
    }

    #[test]
    fn summary_broken_own_profile() {
        let s = Status { profile_source: Some(Source::Own), ..Default::default() };
        assert!(s.summary().contains("profile.json"), "{}", s.summary());
        assert_eq!(serde_json::to_value(&s).unwrap()["profile_source"], "own");
    }

    #[test]
    fn part_serializes_for_the_page() {
        assert_eq!(serde_json::to_string(&Part::Problem("x".into())).unwrap(), r#"{"state":"problem","text":"x"}"#);
        assert_eq!(serde_json::to_string(&Part::Ok).unwrap(), r#"{"state":"ok"}"#);
    }
}

//! The sequence key: a list of steps (an action, optionally after a pause). It runs them all in order, one
//! of them at random, or one per press in turn (a key with two or more states). A step with no action is
//! a plain pause.
use serde::Deserialize;
use std::time::Duration;

pub const ACTION: &str = "com.deckd.sequence";
/// A longer list or pause is a mistake in the profile, not a wish.
const MAX_STEPS: usize = 20;
const MAX_WAIT_MS: u64 = 600_000;

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Step {
    #[serde(default)]
    pub action: String,
    #[serde(default)]
    pub param: serde_json::Value,
    /// Pause before this step, in ms.
    #[serde(default)]
    pub wait: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    All,
    Random,
    Toggle,
}

pub fn mode_of(param: &serde_json::Value) -> Mode {
    match param["Mode"].as_str() {
        Some("random") => Mode::Random,
        Some("toggle") => Mode::Toggle,
        _ => Mode::All,
    }
}

/// The steps a key's settings name; broken entries and sequences inside a sequence are dropped.
pub fn steps_of(param: &serde_json::Value) -> Vec<Step> {
    let list = param["Steps"].as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().filter_map(|v| serde_json::from_value::<Step>(v.clone()).ok()).filter(|s| s.action != ACTION).take(MAX_STEPS).collect()
}

/// What one press runs, with the time from now each step is due. `turn` counts presses of a toggle key
/// (the caller keeps it); `dice` is any number that changes from press to press.
pub fn plan(param: &serde_json::Value, turn: &mut usize, dice: u64) -> Vec<(Duration, Step)> {
    let steps = steps_of(param);
    if steps.is_empty() {
        return Vec::new();
    }
    let pause = |s: &Step| Duration::from_millis(s.wait.min(MAX_WAIT_MS));
    match mode_of(param) {
        Mode::All => {
            let mut at = Duration::ZERO;
            steps.into_iter().map(|s| { at += pause(&s); (at, s) }).collect()
        }
        Mode::Random => {
            // Not the dice itself: its low bits are the clock's nanoseconds.
            let s = steps[(dice.wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 33) as usize % steps.len()].clone();
            vec![(pause(&s), s)]
        }
        Mode::Toggle => {
            let s = steps[*turn % steps.len()].clone();
            *turn = (*turn + 1) % steps.len();
            vec![(pause(&s), s)]
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn p(mode: &str) -> serde_json::Value {
        json!({"Mode": mode, "Steps": [
            {"action": "a", "param": {}, "wait": 0},
            {"action": "", "wait": 500},
            {"action": "b", "param": {}, "wait": 250},
            {"action": ACTION},
            "junk"
        ]})
    }

    #[test]
    fn all_runs_in_order_with_summed_pauses_and_drops_nesting() {
        let plan = plan(&p("all"), &mut 0, 1);
        assert_eq!(plan.iter().map(|(t, s)| (t.as_millis(), s.action.as_str())).collect::<Vec<_>>(), [(0, "a"), (500, ""), (750, "b")]);
    }

    #[test]
    fn toggle_goes_round_and_random_stays_in_the_list() {
        let (mut turn, param) = (0, p("toggle"));
        let seen: Vec<_> = (0..4).map(|_| super::plan(&param, &mut turn, 0)[0].1.action.clone()).collect();
        assert_eq!(seen, ["a", "", "b", "a"]);
        let param = p("random");
        let mut seen = std::collections::HashSet::new();
        for d in 0..200u64 {
            let got = super::plan(&param, &mut 0, d.wrapping_mul(7919));
            assert_eq!(got.len(), 1);
            seen.insert(got[0].1.action.clone());
        }
        assert_eq!(seen.len(), 3, "every step comes up: {seen:?}");
    }

    #[test]
    fn no_steps_and_long_pauses_are_safe() {
        assert!(plan(&json!({}), &mut 0, 0).is_empty());
        let long = json!({"Mode": "toggle", "Steps": [{"action": "a", "wait": u64::MAX}]});
        assert_eq!(plan(&long, &mut 0, 0)[0].0, Duration::from_millis(MAX_WAIT_MS));
        let many = json!({"Steps": vec![json!({"action": "a"}); 100]});
        assert_eq!(steps_of(&many).len(), MAX_STEPS);
    }
}

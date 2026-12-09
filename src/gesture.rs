//! Double and long press: which of a key's actions a press and release mean. Time comes from the caller.

use crate::key::KeyId;
use crate::profile::{Extra, KeyDef};
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Held this long, a key with a long press runs it, while still held.
pub const LONG: Duration = Duration::from_millis(500);
/// How long a tapped key with a double press waits for the second tap.
pub const DOUBLE: Duration = Duration::from_millis(250);

#[derive(Default)]
pub struct Gestures {
    /// Keys with extras that are down, and since when.
    held: BTreeMap<KeyId, (KeyDef, Instant)>,
    /// A single tap that may still become a double one: key, definition, when it counts as single.
    waiting: Option<(KeyId, KeyDef, Instant)>,
}

/// The key doing what the extra says; picture and title stay.
fn with(normal: KeyDef, extra: Extra) -> KeyDef {
    KeyDef { action: extra.action, param: extra.param, double: None, long: None, ..normal }
}

/// The key doing its normal action only.
fn single(def: KeyDef) -> KeyDef {
    KeyDef { double: None, long: None, ..def }
}

impl Gestures {
    /// A single press waiting on another key than `other`: to fire now, so the order of presses holds.
    pub fn flush(&mut self, other: KeyId) -> Option<KeyDef> {
        let (_, def, _) = self.waiting.take_if(|w| w.0 != other)?;
        Some(single(def))
    }

    /// Returns what to run at once: a plain key's action, or the double press.
    pub fn down(&mut self, id: KeyId, mut def: KeyDef, now: Instant) -> Option<KeyDef> {
        // A hand-edited profile may name what the editor never offers.
        let carries = crate::catalog::carries_extras(&def.action);
        def.double = def.double.filter(|x| carries && crate::catalog::extra_ok(&x.action));
        def.long = def.long.filter(|x| carries && crate::catalog::extra_ok(&x.action));
        if let Some((_, first, _)) = self.waiting.take_if(|w| w.0 == id)
            && let Some(extra) = first.double.clone()
        {
            return Some(with(first, extra));
        }
        if def.double.is_none() && def.long.is_none() {
            return Some(def);
        }
        self.held.insert(id, (def, now));
        None
    }

    pub fn up(&mut self, id: KeyId, now: Instant) -> Option<KeyDef> {
        let (def, since) = self.held.remove(&id)?;
        if now.duration_since(since) >= LONG && let Some(extra) = def.long.clone() {
            return Some(with(def, extra));
        }
        if def.double.is_none() {
            return Some(single(def));
        }
        self.waiting.replace((id, def, now + DOUBLE)).map(|(_, older, _)| single(older))
    }

    /// What became due: long presses of keys still held, and the single tap nobody followed.
    pub fn tick(&mut self, now: Instant) -> Vec<KeyDef> {
        let long: Vec<KeyId> = self.held.iter()
            .filter(|(_, (def, since))| def.long.is_some() && now.duration_since(*since) >= LONG)
            .map(|(id, _)| *id)
            .collect();
        let mut due: Vec<KeyDef> = long.into_iter()
            .filter_map(|id| self.held.remove(&id))
            .filter_map(|(def, _)| def.long.clone().map(|x| with(def, x)))
            .collect();
        due.extend(self.waiting.take_if(|w| now >= w.2).map(|(_, def, _)| single(def)));
        due
    }

    /// When `tick` has something to do next.
    pub fn deadline(&self) -> Option<Instant> {
        let long = self.held.values().filter(|(def, _)| def.long.is_some()).map(|(_, since)| *since + LONG);
        long.chain(self.waiting.as_ref().map(|w| w.2)).min()
    }

    /// The page or the deck changed under the user: forget what was begun.
    pub fn clear(&mut self) {
        self.held.clear();
        self.waiting = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Extra;
    use serde_json::{Value, json};

    const A: KeyId = KeyId { col: 0, row: 0 };
    const B: KeyId = KeyId { col: 1, row: 0 };
    const OPEN: &str = "com.ulanzi.ulanzideck.system.open";

    fn def(action: &str, path: &str) -> KeyDef {
        KeyDef { action: action.into(), param: json!({"Path": path}), title: "t".into(), font: Value::Null, icons: vec![], double: None, long: None }
    }

    fn key(double: bool, long: bool) -> KeyDef {
        let extra = |path: &str| Extra { action: OPEN.into(), param: json!({"Path": path}) };
        KeyDef { double: double.then(|| extra("double")), long: long.then(|| extra("long")), ..def(OPEN, "normal") }
    }

    fn path(d: Option<KeyDef>) -> Option<String> {
        d.map(|d| {
            assert!(d.double.is_none() && d.long.is_none() || d.param["Path"] == "normal");
            d.param["Path"].as_str().unwrap().to_string()
        })
    }

    fn paths(d: Vec<KeyDef>) -> Vec<String> {
        d.into_iter().filter_map(|d| path(Some(d))).collect()
    }

    fn start() -> impl Fn(u64) -> Instant {
        let t0 = Instant::now();
        move |ms| t0 + Duration::from_millis(ms)
    }

    #[test]
    fn plain_key_fires_on_press() {
        let (t, mut g) = (start(), Gestures::default());
        assert_eq!(path(g.down(A, key(false, false), t(0))).as_deref(), Some("normal"));
        assert_eq!(path(g.up(A, t(100))), None);
        assert_eq!(g.deadline(), None);
    }

    #[test]
    fn long_only() {
        let (t, mut g) = (start(), Gestures::default());
        assert_eq!(path(g.down(A, key(false, true), t(0))), None);
        assert_eq!(g.deadline(), Some(t(500)));
        assert_eq!(path(g.up(A, t(100))).as_deref(), Some("normal"));
        g.down(A, key(false, true), t(0));
        assert!(g.tick(t(499)).is_empty());
        assert_eq!(paths(g.tick(t(500))), ["long"]);
        assert_eq!(path(g.up(A, t(900))), None);
    }

    #[test]
    fn late_tick() {
        let (t, mut g) = (start(), Gestures::default());
        g.down(A, key(false, true), t(0));
        assert_eq!(path(g.up(A, t(600))).as_deref(), Some("long"));
    }

    #[test]
    fn double_only() {
        let (t, mut g) = (start(), Gestures::default());
        g.down(A, key(true, false), t(0));
        assert_eq!(path(g.up(A, t(80))), None);
        assert_eq!(g.deadline(), Some(t(330)));
        assert!(g.tick(t(329)).is_empty());
        assert_eq!(paths(g.tick(t(330))), ["normal"]);

        g.down(A, key(true, false), t(0));
        g.up(A, t(80));
        assert_eq!(path(g.down(A, key(true, false), t(200))).as_deref(), Some("double"));
        assert_eq!(path(g.up(A, t(260))), None);
        assert!(g.tick(t(900)).is_empty());
    }

    #[test]
    fn all_three() {
        let (t, mut g) = (start(), Gestures::default());
        g.down(A, key(true, true), t(0));
        assert_eq!(paths(g.tick(t(500))), ["long"]);
        assert_eq!(path(g.up(A, t(600))), None);
        assert!(g.tick(t(900)).is_empty());
    }

    #[test]
    fn other_key_flushes() {
        let (t, mut g) = (start(), Gestures::default());
        g.down(A, key(true, false), t(0));
        g.up(A, t(80));
        assert_eq!(path(g.flush(A)), None);
        assert_eq!(path(g.flush(B)).as_deref(), Some("normal"));
        assert!(g.tick(t(900)).is_empty());
    }

    /// Two keys held at once, both waiting for a second press: the older single press is not lost.
    #[test]
    fn second_wait_releases_the_first() {
        let (t, mut g) = (start(), Gestures::default());
        g.down(A, key(true, false), t(0));
        g.down(B, key(true, false), t(10));
        assert_eq!(path(g.up(A, t(80))), None);
        assert_eq!(path(g.up(B, t(90))).as_deref(), Some("normal"));
        assert_eq!(paths(g.tick(t(900))), ["normal"]);
    }

    #[test]
    fn clear_drops() {
        let (t, mut g) = (start(), Gestures::default());
        g.down(A, key(true, true), t(0));
        g.clear();
        assert!(g.tick(t(900)).is_empty());
        assert_eq!(path(g.up(A, t(950))), None);
    }

    #[test]
    fn forbidden_extras_are_ignored() {
        let (t, mut g) = (start(), Gestures::default());
        let allow = KeyDef { double: Some(Extra { action: "com.deckd.claude.allow".into(), param: json!({}) }), ..def(OPEN, "normal") };
        assert_eq!(path(g.down(A, allow, t(0))).as_deref(), Some("normal"));
        let ptt = KeyDef { long: Some(Extra { action: OPEN.into(), param: json!({}) }), ..def("com.buzs.ulanzideck.discord.pushtotalk", "normal") };
        assert_eq!(path(g.down(B, ptt, t(0))).as_deref(), Some("normal"));
        assert_eq!(g.deadline(), None);
    }
}

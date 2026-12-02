//! Discord and Twitch logins started from the setup page: run in the background, the page polls the state.
use serde::Serialize;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(tag = "state", content = "text", rename_all = "lowercase")]
pub enum LoginState {
    #[default]
    Idle,
    /// Hint for the user ("Click Authorize in Discord", "Enter code … on twitch.tv/activate").
    Waiting(String),
    /// Logged in as this user.
    Done(String),
    Failed(String),
}

/// One background login at a time.
#[derive(Clone, Default)]
pub struct Login {
    state: Arc<Mutex<LoginState>>,
}

impl Login {
    pub fn state(&self) -> LoginState {
        self.state.lock().expect("login lock").clone()
    }

    /// Starts `job` in a thread; false when a login is already waiting. Every text in `redact`
    /// (the secret) is replaced by `***` in what the page can see.
    pub fn start(&self, redact: Vec<String>, job: impl FnOnce(&dyn Fn(LoginState)) -> anyhow::Result<String> + Send + 'static) -> bool {
        {
            let mut st = self.state.lock().expect("login lock");
            if matches!(*st, LoginState::Waiting(_)) {
                return false;
            }
            *st = LoginState::Waiting(String::new());
        }
        let state = self.state.clone();
        let clean = move |t: String| redact.iter().filter(|r| !r.is_empty()).fold(t, |t, r| t.replace(r.as_str(), "***"));
        std::thread::spawn(move || {
            let set = |s: LoginState| *state.lock().expect("login lock") = s;
            let r = job(&|s| set(s));
            set(match r {
                Ok(user) => LoginState::Done(user),
                Err(e) => LoginState::Failed(clean(format!("{e:#}"))),
            });
        });
        true
    }
}

/// Discord's output devices as (id, name).
pub type Outputs = Vec<(String, String)>;

/// Full Discord login: Authorize in Discord, token exchange, save to `save_to`; returns the user and the outputs.
pub fn discord_login(client_id: &str, secret: &str, save_to: &std::path::Path, progress: &dyn Fn(LoginState))
    -> anyhow::Result<(String, Outputs)> {
    use crate::discord::client;
    anyhow::ensure!(!client_id.trim().is_empty() && !secret.trim().is_empty(), "Client ID and Client Secret are required");
    let (client_id, secret) = (client_id.trim(), secret.trim());
    let (r, w) = client::connect_pipe().ok_or_else(|| anyhow::anyhow!("Discord is not running: start it and try again"))?;
    let (tx, rx) = std::sync::mpsc::channel();
    let (etx, _erx) = std::sync::mpsc::channel();
    let rtx = tx.clone();
    std::thread::spawn(move || client::read_frames(1, r, rtx));
    let mut s = client::Session::new(w, &rx, &etx, 1);
    let r = discord_login_on(&mut s, client_id, secret, save_to, progress);
    // Hang up in every case: otherwise the reader thread keeps the pipe (and a Discord connection) open.
    s.close();
    r
}

fn discord_login_on<W: std::io::Write>(s: &mut crate::discord::client::Session<'_, W>, client_id: &str, secret: &str,
    save_to: &std::path::Path, progress: &dyn Fn(LoginState)) -> anyhow::Result<(String, Outputs)> {
    use crate::discord::auth;
    s.handshake(client_id)?;
    progress(LoginState::Waiting("Click Authorize in the Discord window (2 minutes)".into()));
    let code = s.authorize(client_id, "consent", std::time::Duration::from_secs(120))?;
    let (access, refresh) = auth::exchange(auth::API, client_id, secret, &code)?;
    let user = s.authenticate(&access)?;
    crate::twitch::store::save(save_to, &auth::Creds { client_id: client_id.into(), secret: secret.into(), access, refresh })?;
    let v = s.voice_settings().unwrap_or_default();
    let outputs = v["output"]["available_devices"].as_array().into_iter().flatten()
        .filter_map(|d| Some((d["id"].as_str()?.to_string(), d["name"].as_str()?.to_string())))
        .filter(|(id, _)| id != "default")
        .collect();
    Ok((user, outputs))
}

/// Twitch device-code login: shows the code, opens twitch.tv/activate, waits for the confirmation, saves the tokens.
pub fn twitch_login(id_url: &str, client_id: &str, save_to: &std::path::Path, progress: &dyn Fn(LoginState)) -> anyhow::Result<String> {
    let client_id = client_id.trim();
    anyhow::ensure!(!client_id.is_empty(), "Client ID is required");
    let d = crate::twitch::api::device_start(id_url, client_id)?;
    progress(LoginState::Waiting(format!("Enter the code {} on {}", d.user_code, d.verification_uri)));
    super::browser(&d.verification_uri);
    let until = std::time::Instant::now() + std::time::Duration::from_secs(600);
    while std::time::Instant::now() < until {
        std::thread::sleep(std::time::Duration::from_secs(d.interval));
        if let Some(t) = crate::twitch::api::device_poll(id_url, client_id, &d.device_code)? {
            crate::twitch::store::save(save_to, &t)?;
            return Ok("Twitch".into());
        }
    }
    anyhow::bail!("the code was not confirmed within 10 minutes")
}

/// One readable sentence for each way a Discord login fails.
pub fn discord_error_text(e: &anyhow::Error) -> String {
    let m = format!("{e:#}");
    let has = |s: &str| m.to_ascii_lowercase().contains(&s.to_ascii_lowercase());
    if has("not running") {
        "Discord is not running – start it and try again.".into()
    } else if has("invalid client id") || has("closed the connection") {
        "Discord does not know this Client ID – copy it again from the developer portal.".into()
    } else if has("invalid_client") {
        "Discord rejected the Client Secret – create a new one in the developer portal (OAuth2 → Reset Secret) and paste it.".into()
    } else if has("redirect") || has("invalid_grant") {
        "Add http://localhost:30910 as a redirect under OAuth2 in the developer portal, save, then try again.".into()
    } else if has("5000") || has("cancel") || has("denied") || has("authorization error") {
        "The authorization was declined in Discord – try again and click Authorize.".into()
    } else if has("did not answer in time") {
        "No click on Authorize in Discord within 2 minutes – try again.".into()
    } else {
        format!("Discord login failed: {m}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn wait_for(l: &Login, pred: impl Fn(&LoginState) -> bool) -> LoginState {
        let until = std::time::Instant::now() + Duration::from_secs(2);
        loop {
            let s = l.state();
            if pred(&s) || std::time::Instant::now() > until {
                return s;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn login_state_flow() {
        let l = Login::default();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        assert!(l.start(vec![], move |p| {
            p(LoginState::Waiting("Click Authorize".into()));
            rx.recv().unwrap();
            Ok("jane".into())
        }));
        let hint = LoginState::Waiting("Click Authorize".into());
        assert_eq!(wait_for(&l, |s| *s == hint), hint);
        tx.send(()).unwrap();
        assert_eq!(wait_for(&l, |s| matches!(s, LoginState::Done(_))), LoginState::Done("jane".into()));

        let l = Login::default();
        l.start(vec![], |_| anyhow::bail!("boom"));
        assert!(matches!(wait_for(&l, |s| matches!(s, LoginState::Failed(_))), LoginState::Failed(t) if t.contains("boom")));
    }

    #[test]
    fn failed_text_has_no_secret() {
        let l = Login::default();
        l.start(vec!["S3CRET".into()], |_| anyhow::bail!("token request with S3CRET failed"));
        match wait_for(&l, |s| matches!(s, LoginState::Failed(_))) {
            LoginState::Failed(t) => assert!(!t.contains("S3CRET") && t.contains("***"), "{t}"),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn second_start_while_waiting_is_ignored() {
        let l = Login::default();
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        assert!(l.start(vec![], move |p| {
            p(LoginState::Waiting("w".into()));
            rx.recv().unwrap();
            Ok("a".into())
        }));
        wait_for(&l, |s| *s == LoginState::Waiting("w".into()));
        assert!(!l.start(vec![], |_| Ok("b".into())));
        tx.send(()).unwrap();
        assert_eq!(wait_for(&l, |s| matches!(s, LoginState::Done(_))), LoginState::Done("a".into()));
    }

    #[test]
    fn login_error_texts() {
        let cases = [
            ("Discord is not running: start it and try again", "not running"),
            ("Discord closed the connection: Invalid Client ID", "Client ID"),
            ("Discord: OAuth2 Authorization Error (5000)", "declined"),
            ("Discord did not answer in time", "2 minutes"),
            ("Discord token request failed (401): invalid_client ", "Secret"),
            ("Discord token request failed (400): invalid_grant Invalid \"redirect_uri\" in request.", "http://localhost:30910"),
        ];
        for (input, expect) in cases {
            let t = discord_error_text(&anyhow::anyhow!(input));
            assert!(t.contains(expect), "{input} -> {t}");
        }
        assert!(discord_error_text(&anyhow::anyhow!("something else")).contains("something else"));
    }
}

use super::*;
use serde_json::{json, Value};

fn file(tag: &str, content: Option<&str>) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("deckd-claude-settings-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("settings.json");
    if let Some(c) = content {
        std::fs::write(&path, c).unwrap();
    }
    path
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

const EXE: &str = r"C:\Program Files\deckd\deckd.exe";

fn original() -> Value {
    json!({
        "model": "x",
        "hooks": {
            "PermissionRequest": [{"matcher": "Bash", "hooks": [{"type": "command", "command": "other"}]}],
            "PreCompact": []
        },
        "statusLine": {"type": "command", "command": "cd x; show", "padding": 0}
    })
}

#[test]
fn connect_keeps_what_is_there() {
    let path = file("keeps", Some(&original().to_string()));
    assert!(!connected(&path));
    connect(&path, Path::new(EXE)).unwrap();
    assert!(connected(&path));
    let v = read(&path);
    assert_eq!(v["model"], "x");
    let asks = v["hooks"]["PermissionRequest"].as_array().unwrap();
    assert_eq!(asks[0], original()["hooks"]["PermissionRequest"][0]);
    assert_eq!(asks[1]["hooks"][0], json!({"type": "command", "command": "C:/Program Files/deckd/deckd.exe", "args": ["--claude-hook"], "timeout": 600}));
    assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["async"], true);
    assert!(v["hooks"]["SessionEnd"][0]["hooks"][0].get("async").is_none());
    for event in ["SessionStart", "UserPromptSubmit", "PostToolUse"] {
        assert_eq!(v["hooks"][event][0]["hooks"][0]["args"][0], "--claude-hook", "{event}");
    }
    assert_eq!(v["statusLine"]["command"], "\"C:/Program Files/deckd/deckd.exe\" --claude-statusline | { cd x; show\n}");
    assert_eq!(v["statusLine"]["padding"], 0);
    let backup = path.with_file_name("settings.json.deckd-backup");
    assert_eq!(read(&backup), original());
}

#[test]
fn connect_twice_then_disconnect_restores() {
    let mut plain = original();
    plain["statusLine"]["command"] = "show".into();
    for (tag, before) in [("wrapped", original()), ("plain", plain), ("none", json!({"model": "x"})), ("empty", json!({})), ("empty-event", json!({"hooks": {"Stop": []}}))] {
        let path = file(tag, Some(&before.to_string()));
        connect(&path, Path::new(EXE)).unwrap();
        let once = read(&path);
        connect(&path, Path::new(EXE)).unwrap();
        assert_eq!(read(&path), once, "{tag}");
        assert_eq!(read(&path.with_file_name("settings.json.deckd-backup")), before, "{tag}: backup stays the original");
        disconnect(&path).unwrap();
        assert_eq!(read(&path), before, "{tag}");
        assert!(!connected(&path));
    }
}

#[test]
fn a_missing_file_is_created() {
    let path = file("missing", None);
    connect(&path, Path::new(EXE)).unwrap();
    assert_eq!(read(&path)["statusLine"]["command"], "\"C:/Program Files/deckd/deckd.exe\" --claude-statusline --quiet");
    disconnect(&path).unwrap();
    assert_eq!(read(&path), json!({}));
}

#[test]
fn a_broken_file_is_left_alone() {
    for (tag, content) in [("text", "{ nope"), ("list", "[1]"), ("hooks", r#"{"hooks": 5}"#), ("event", r#"{"hooks": {"Stop": {}}}"#)] {
        let path = file(tag, Some(content));
        assert!(connect(&path, Path::new(EXE)).is_err(), "{tag}");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), content, "{tag}");
    }
}

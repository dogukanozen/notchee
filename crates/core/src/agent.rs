//! Claude Code tells the island through its hooks when a turn ends and when it waits on the user; the hooks live in
//! Claude Code's own settings file, which only gets Notchee's entries added or taken out.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// the argument that makes `notchee.exe` read one hook event and exit, and marks the hooks as Notchee's.
pub const HOOK_ARG: &str = "--claude-hook";

/// the events the island listens to, with their matchers; `Stop` takes none.
const EVENTS: [(&str, Option<&str>); 3] =
    [("Stop", None), ("Notification", Some("permission_prompt")), ("PreToolUse", Some("AskUserQuestion"))];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Turn {
    Done,
    /// a question or a permission prompt waits on the user.
    Asks,
}

/// what a hook leaves for the island; nothing Claude wrote or was asked is kept.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Signal {
    pub turn: Turn,
    /// the session's title, or its folder's name before it has one.
    pub name: String,
}

impl Signal {
    pub fn encode(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    pub fn decode(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

/// the signal one hook's stdin carries, if it's one the island shows.
pub fn signal(input: &str) -> Option<Signal> {
    let v: Value = serde_json::from_str(input).ok()?;
    let field = |k: &str| v.get(k).and_then(Value::as_str);
    let turn = match field("hook_event_name")? {
        "Stop" => Turn::Done,
        "Notification" if field("notification_type") == Some("permission_prompt") => Turn::Asks,
        "PreToolUse" if field("tool_name") == Some("AskUserQuestion") => Turn::Asks,
        _ => return None,
    };
    let folder = field("cwd")
        .and_then(|cwd| cwd.split(['/', '\\']).rfind(|p| !p.is_empty()))
        .filter(|p| !p.ends_with(':'))
        .unwrap_or("Claude Code");
    Some(Signal { turn, name: folder.to_owned() })
}

/// the session's transcript, which holds its title.
pub fn transcript(input: &str) -> Option<String> {
    serde_json::from_str::<Value>(input).ok()?.get("transcript_path")?.as_str().map(str::to_owned)
}

/// the title the terminal tab shows: the last one the user gave with `/rename`, else the last one Claude made.
pub fn title(transcript: &str) -> Option<String> {
    let mut made = None;
    for line in transcript.lines().rev().filter(|l| l.contains("-title\"")) {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty());
        match v.get("type").and_then(Value::as_str) {
            Some("custom-title") => {
                if let Some(t) = text("customTitle") {
                    return Some(t.to_owned());
                }
            }
            Some("ai-title") if made.is_none() => made = text("aiTitle").map(str::to_owned),
            _ => {}
        }
    }
    made
}

/// a file name for the session's latest signal; anything but letters, digits and dashes is dropped.
pub fn file_name(input: &str) -> String {
    let session = serde_json::from_str::<Value>(input)
        .ok()
        .and_then(|v| v.get("session_id")?.as_str().map(str::to_owned))
        .unwrap_or_default();
    let safe: String = session.chars().filter(|c| c.is_ascii_alphanumeric() || *c == '-').take(64).collect();
    format!("{}.json", if safe.is_empty() { "claude" } else { &safe })
}

fn ours(handler: &Value) -> bool {
    handler.get("args").and_then(Value::as_array).and_then(|a| a.first()).and_then(Value::as_str) == Some(HOOK_ARG)
}

fn handler(exe: &str) -> Value {
    json!({ "type": "command", "command": exe, "args": [HOOK_ARG], "async": true, "timeout": 10 })
}

/// Notchee's hooks as (event, matcher, handler), in file order.
fn installed(hooks: &Map<String, Value>) -> Vec<(String, Option<String>, Value)> {
    let mut found = Vec::new();
    for (event, groups) in hooks {
        for group in groups.as_array().into_iter().flatten() {
            let matcher = group.get("matcher").and_then(Value::as_str).map(str::to_owned);
            for h in group.get("hooks").and_then(Value::as_array).into_iter().flatten().filter(|h| ours(h)) {
                found.push((event.clone(), matcher.clone(), h.clone()));
            }
        }
    }
    found
}

fn strip(hooks: &mut Map<String, Value>) {
    for groups in hooks.values_mut() {
        let Some(groups) = groups.as_array_mut() else { continue };
        for group in groups.iter_mut() {
            if let Some(list) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                list.retain(|h| !ours(h));
            }
        }
        groups.retain(|g| g.get("hooks").and_then(Value::as_array).is_none_or(|l| !l.is_empty()));
    }
    hooks.retain(|_, groups| groups.as_array().is_none_or(|g| !g.is_empty()));
}

/// Claude Code's settings text with Notchee's hooks pointing at `exe`, or taken out without one; `Ok(None)` when it
/// already is so. Text that isn't a JSON object is left alone.
pub fn set_hooks(text: Option<&str>, exe: Option<&str>) -> Result<Option<String>, String> {
    let text = text.filter(|t| !t.trim().is_empty());
    let mut root: Value = match text {
        Some(t) => serde_json::from_str(t).map_err(|e| e.to_string())?,
        None => Value::Object(Map::new()),
    };
    let Some(settings) = root.as_object_mut() else { return Err("not a JSON object".into()) };
    let empty = Map::new();
    let hooks = match settings.get("hooks") {
        Some(Value::Object(h)) => h,
        Some(_) => return Err("\"hooks\" is not an object".into()),
        None => &empty,
    };
    let wanted: Vec<(String, Option<String>, Value)> = exe
        .map(|exe| EVENTS.iter().map(|(e, m)| (e.to_string(), m.map(str::to_owned), handler(exe))).collect())
        .unwrap_or_default();
    // the order events appear in is the user's: their own hooks for the same events may come first.
    let by_event =
        |h: &(String, Option<String>, Value), k: &(String, Option<String>, Value)| (&h.0, &h.1).cmp(&(&k.0, &k.1));
    let (mut found, mut sorted) = (installed(hooks), wanted.clone());
    found.sort_by(by_event);
    sorted.sort_by(by_event);
    if found == sorted {
        return Ok(None);
    }
    let mut hooks = hooks.clone();
    strip(&mut hooks);
    for (event, matcher, h) in wanted {
        let mut group = Map::new();
        if let Some(m) = matcher {
            group.insert("matcher".into(), m.into());
        }
        group.insert("hooks".into(), json!([h]));
        let groups = hooks.entry(event).or_insert_with(|| json!([]));
        if let Some(list) = groups.as_array_mut() {
            list.push(Value::Object(group));
        }
    }
    if hooks.is_empty() {
        settings.remove("hooks");
    } else {
        settings.insert("hooks".into(), Value::Object(hooks));
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|e| e.to_string())?;
    if text.is_none_or(|t| t.ends_with('\n')) {
        out.push('\n');
    }
    Ok(Some(out))
}

/// Claude Code's settings text without Notchee's hooks when they point at `exe`; `Ok(None)` when they point at another
/// install or aren't there, so uninstalling one channel leaves the other's hooks in place.
pub fn remove_hooks_of(text: Option<&str>, exe: &str) -> Result<Option<String>, String> {
    let ours = text
        .and_then(|t| serde_json::from_str::<Value>(t).ok())
        .and_then(|v| v.get("hooks").and_then(Value::as_object).map(installed))
        .is_some_and(|found| {
            found
                .iter()
                .any(|(_, _, h)| h.get("command").and_then(Value::as_str).is_some_and(|c| c.eq_ignore_ascii_case(exe)))
        });
    if ours { set_hooks(text, None) } else { Ok(None) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXE: &str = r"C:\Apps\Notchee\notchee.exe";

    #[test]
    fn a_turn_end_and_a_wait_on_the_user_are_signals_and_the_rest_is_not() {
        let stop = r#"{"session_id":"a1","cwd":"C:\\repo\\notchee","hook_event_name":"Stop","last_assistant_message":"secret"}"#;
        assert_eq!(signal(stop), Some(Signal { turn: Turn::Done, name: "notchee".into() }));
        let perm =
            r#"{"cwd":"/home/u/site/","hook_event_name":"Notification","notification_type":"permission_prompt"}"#;
        assert_eq!(signal(perm), Some(Signal { turn: Turn::Asks, name: "site".into() }));
        let ask = r#"{"cwd":"D:\\work\\blog","hook_event_name":"PreToolUse","tool_name":"AskUserQuestion"}"#;
        assert_eq!(signal(ask).map(|s| s.turn), Some(Turn::Asks));
        let idle = r#"{"cwd":"D:\\work\\blog","hook_event_name":"Notification","notification_type":"idle_prompt"}"#;
        assert_eq!(signal(idle), None, "the idle reminder repeats the turn's end");
        assert_eq!(signal(r#"{"hook_event_name":"PreToolUse","tool_name":"Bash"}"#), None);
        assert_eq!(signal("not json"), None);
        let root = r#"{"cwd":"C:\\","hook_event_name":"Stop"}"#;
        assert_eq!(signal(root).unwrap().name, "Claude Code", "a drive root has no folder name");
        let text = signal(stop).unwrap().encode();
        assert!(!text.contains("secret") && !text.contains("repo"), "only the folder name is kept: {text}");
        assert_eq!(Signal::decode(&text), signal(stop));
        assert_eq!(Signal::decode("{}"), None);
    }

    #[test]
    fn the_tab_title_comes_from_the_transcript_and_a_rename_wins() {
        let input = r#"{"transcript_path":"C:\\Users\\u\\.claude\\projects\\D--work-blog\\a1.jsonl"}"#;
        assert_eq!(transcript(input).as_deref(), Some(r"C:\Users\u\.claude\projects\D--work-blog\a1.jsonl"));
        let made = |t: &str| format!(r#"{{"type":"ai-title","aiTitle":"{t}","sessionId":"a1"}}"#);
        let lines = [
            made("First guess"),
            r#"{"type":"user","note-title":"not a title"}"#.into(),
            made("Notchee'de Claude Code bildirimi"),
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"ok"}]}}"#.into(),
            r#"{"type":"ai-tit"#.into(),
        ];
        assert_eq!(title(&lines.join("\n")).as_deref(), Some("Notchee'de Claude Code bildirimi"), "the latest one");
        let renamed = [
            r#"{"type":"custom-title","customTitle":"  Release notes ","sessionId":"a1"}"#.to_owned(),
            made("Later guess"),
            r#"{"type":"custom-title","customTitle":"","sessionId":"a1"}"#.to_owned(),
        ];
        assert_eq!(title(&renamed.join("\n")).as_deref(), Some("Release notes"), "the user's name beats Claude's");
        assert_eq!(title(r#"{"type":"user"}"#), None);
    }

    #[test]
    fn a_session_names_its_file_safely() {
        assert_eq!(file_name(r#"{"session_id":"9f1c-22ab"}"#), "9f1c-22ab.json");
        assert_eq!(file_name(r#"{"session_id":"..\\..\\x"}"#), "x.json");
        assert_eq!(file_name("{}"), "claude.json");
    }

    #[test]
    fn hooks_are_added_next_to_the_users_and_taken_out_again() {
        let user = "{\n  \"model\": \"opus\",\n  \"hooks\": {\n    \"Stop\": [\n      {\n        \"hooks\": [\n          { \"type\": \"command\", \"command\": \"say done\" }\n        ]\n      }\n    ]\n  }\n}\n";
        let added = set_hooks(Some(user), Some(EXE)).unwrap().expect("hooks are missing");
        assert!(added.ends_with("}\n") && added.starts_with("{\n  \"model\""), "order and newline kept: {added}");
        let v: Value = serde_json::from_str(&added).unwrap();
        assert_eq!(v["hooks"]["Stop"][0]["hooks"][0]["command"], "say done", "the user's hook stays first");
        assert_eq!(v["hooks"]["Stop"][1]["hooks"][0]["args"][0], HOOK_ARG);
        assert_eq!(v["hooks"]["Stop"][1].get("matcher"), None);
        assert_eq!(v["hooks"]["Notification"][0]["matcher"], "permission_prompt");
        assert_eq!(v["hooks"]["PreToolUse"][0]["matcher"], "AskUserQuestion");
        assert_eq!(v["hooks"]["PreToolUse"][0]["hooks"][0]["command"], EXE);
        assert_eq!(v["hooks"]["PreToolUse"][0]["hooks"][0]["async"], true, "Claude never waits on the island");
        assert_eq!(set_hooks(Some(&added), Some(EXE)), Ok(None), "nothing to write when they're in place");

        let moved = set_hooks(Some(&added), Some(r"D:\notchee.exe")).unwrap().expect("the exe moved");
        let v: Value = serde_json::from_str(&moved).unwrap();
        assert_eq!(v["hooks"]["Stop"].as_array().unwrap().len(), 2, "the old entry is replaced, not doubled");
        assert_eq!(v["hooks"]["Stop"][1]["hooks"][0]["command"], r"D:\notchee.exe");

        let removed: Value = serde_json::from_str(&set_hooks(Some(&moved), None).unwrap().unwrap()).unwrap();
        assert_eq!(removed, serde_json::from_str::<Value>(user).unwrap(), "only Notchee's entries go");
        assert_eq!(set_hooks(Some(user), None), Ok(None));
    }

    #[test]
    fn uninstalling_takes_out_only_the_hooks_of_that_install() {
        let user = r#"{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "say done"}]}]}}"#;
        let added = set_hooks(Some(user), Some(EXE)).unwrap().unwrap();
        assert_eq!(remove_hooks_of(Some(&added), r"D:\Nightly\notchee.exe"), Ok(None), "another install's hooks stay");
        let removed: Value =
            serde_json::from_str(&remove_hooks_of(Some(&added), &EXE.to_uppercase()).unwrap().unwrap()).unwrap();
        assert_eq!(removed, serde_json::from_str::<Value>(user).unwrap(), "paths compare without case");
        assert_eq!(remove_hooks_of(Some(user), EXE), Ok(None));
        assert_eq!(remove_hooks_of(None, EXE), Ok(None));
        assert_eq!(remove_hooks_of(Some("{ broken"), EXE), Ok(None), "a broken file is left alone");
    }

    #[test]
    fn hooks_in_place_after_the_users_own_events_need_no_write() {
        let user = r#"{"hooks": {"Notification": [{"hooks": [{"type": "command", "command": "a"}]}]}}"#;
        let added = set_hooks(Some(user), Some(EXE)).unwrap().expect("hooks are missing");
        assert_eq!(set_hooks(Some(&added), Some(EXE)), Ok(None), "the file is not rewritten on every start");
    }

    #[test]
    fn a_missing_file_gets_only_the_hooks_and_a_broken_one_is_left_alone() {
        let fresh: Value = serde_json::from_str(&set_hooks(None, Some(EXE)).unwrap().unwrap()).unwrap();
        assert_eq!(fresh.as_object().unwrap().keys().collect::<Vec<_>>(), ["hooks"]);
        let gone = set_hooks(Some(&fresh.to_string()), None).unwrap().unwrap();
        assert_eq!(gone.trim(), "{}", "an emptied hooks table goes too");
        assert_eq!(set_hooks(None, None), Ok(None));
        assert_eq!(set_hooks(Some("   "), None), Ok(None));
        assert!(set_hooks(Some("{ \"model\": "), Some(EXE)).is_err());
        assert!(set_hooks(Some("[]"), Some(EXE)).is_err());
        assert!(set_hooks(Some(r#"{"hooks": []}"#), Some(EXE)).is_err());
    }
}

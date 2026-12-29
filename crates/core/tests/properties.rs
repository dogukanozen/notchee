//! rules that must hold for any input, checked against generated cases; a failing case is shrunk to the smallest one.

use std::time::Duration;

use notchee_core::agent;
use notchee_core::clock::timer_ms;
use notchee_core::island::{Island, Metrics, Mode, Presence};
use notchee_core::mixer::{self, ROWS};
use notchee_core::settings::{self, Autohide, Fullscreen, Hotkey, Settings, Shape};
use notchee_core::spring::{SAMPLE_STEP, Spring, SpringParams, ramp};
use notchee_core::usage;
use proptest::prelude::*;
use serde_json::{Map, Value, json};

/// springs as the island makes them: sizes in DIPs settle to a tenth, opacities and fractions to a thousandth.
fn spring_case() -> impl Strategy<Value = (f32, f32, f32, SpringParams)> {
    let params = (0.05f32..1.5, 0.3f32..1.2).prop_map(|(r, d)| SpringParams::new(r, d));
    prop_oneof![
        (0f32..1200.0, 0f32..1200.0, Just(0.1f32), params.clone()),
        (0f32..1.0, 0f32..1.0, Just(0.001f32), params),
    ]
}

#[derive(Clone, Debug)]
enum Op {
    Mode(Mode),
    Locked(bool),
    Pill(Option<f32>),
    Advance(f32),
}

fn mode() -> impl Strategy<Value = Mode> {
    prop_oneof![Just(Mode::Collapsed), Just(Mode::Expanded), Just(Mode::Hud)]
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        mode().prop_map(Op::Mode),
        any::<bool>().prop_map(Op::Locked),
        proptest::option::of(0f32..1000.0).prop_map(Op::Pill),
        (0f32..0.5).prop_map(Op::Advance),
    ]
}

/// lines a hand-edited or older settings file could hold, valid or not.
fn settings_line() -> impl Strategy<Value = String> {
    let table =
        prop_oneof![Just("island"), Just("volume"), Just("pill"), Just("media"), Just("appearance"), Just("future")];
    let key = prop_oneof![Just("hud"), Just("shape"), Just("monitor"), Just("autohide"), Just("x"), Just("pill")];
    let value = prop_oneof![
        any::<bool>().prop_map(|b| b.to_string()),
        any::<i32>().prop_map(|n| n.to_string()),
        "[a-z ]{0,8}".prop_map(|s| format!("{s:?}")),
        Just("{ a = 1 }".to_owned()),
        Just("[1, 2]".to_owned()),
    ];
    prop_oneof![
        table.clone().prop_map(|t| format!("[{t}]")),
        table.prop_map(|t| format!("[[{t}]]")),
        (key, value).prop_map(|(k, v)| format!("{k} = {v}")),
        Just("# a comment".to_owned()),
        Just(String::new()),
        "[^\n]{0,12}",
    ]
}

fn settings_value() -> impl Strategy<Value = Settings> {
    (
        prop_oneof![Just(Fullscreen::Hide), Just(Fullscreen::Alerts), Just(Fullscreen::Show)],
        prop_oneof![Just(Autohide::Off), Just(Autohide::Maximized), Just(Autohide::Always)],
        prop_oneof![Just(Shape::Notch), Just(Shape::Island)],
        0u32..4,
        any::<bool>(),
    )
        .prop_map(|(fullscreen, autohide, shape, monitor, follow_mouse)| {
            let mut s = Settings::default();
            s.island.fullscreen = fullscreen;
            s.island.autohide = autohide;
            s.island.monitor = monitor;
            s.island.follow_mouse = follow_mouse;
            s.appearance.shape = shape;
            s
        })
}

/// a Claude Code settings object with the user's own keys and hooks, none of them Notchee's.
fn claude_settings() -> impl Strategy<Value = Map<String, Value>> {
    let leaf = prop_oneof![
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        "[a-zA-Z0-9 ]{0,10}".prop_map(Value::from),
    ];
    let handler = "[a-z]{1,8}".prop_map(|c| json!({ "type": "command", "command": c }));
    let group = (proptest::option::of("[A-Za-z]{1,8}"), prop::collection::vec(handler, 1..3)).prop_map(|(m, hooks)| {
        let mut g = Map::new();
        if let Some(m) = m {
            g.insert("matcher".into(), m.into());
        }
        g.insert("hooks".into(), hooks.into());
        Value::Object(g)
    });
    let event = prop_oneof![Just("Stop"), Just("Notification"), Just("PreToolUse"), Just("SessionStart")];
    let hooks = prop::collection::btree_map(event, prop::collection::vec(group, 1..3), 0..4);
    let extra = prop::collection::btree_map("[a-z]{1,6}", leaf, 0..5);
    (hooks, extra).prop_map(|(hooks, extra)| {
        let mut root: Map<String, Value> = extra.into_iter().filter(|(k, _)| k != "hooks").collect();
        if !hooks.is_empty() {
            let hooks: Map<String, Value> = hooks.into_iter().map(|(e, g)| (e.to_owned(), g.into())).collect();
            root.insert("hooks".into(), hooks.into());
        }
        root
    })
}

const EXE: &str = r"C:\Program Files\Notchee\notchee.exe";

/// a path that moves ends exactly on `target`; one that starts within `epsilon` of it is already settled and stays.
fn lands(path: &[f32], target: f32, epsilon: f32) -> bool {
    let (first, last) = (path[0], *path.last().unwrap());
    if first == last { (last - target).abs() < epsilon } else { last == target }
}

fn spring_lands(from: f32, to: f32, epsilon: f32, params: SpringParams) -> Result<(), TestCaseError> {
    let mut s = Spring::new(from, params, epsilon);
    s.animate_to(to, params);
    let path = s.trajectory();
    prop_assert_eq!(path[0], from);
    prop_assert!(lands(&path, to, epsilon), "{path:?} -> {to}");
    prop_assert!(path.iter().all(|v| v.is_finite()));
    prop_assert!(path.len() < (20.0 / SAMPLE_STEP) as usize, "{} frames", path.len());
    Ok(())
}

fn hooks_come_and_go(user: Map<String, Value>, newline: bool) -> Result<(), TestCaseError> {
    let mut text = serde_json::to_string_pretty(&Value::Object(user.clone())).unwrap();
    if newline {
        text.push('\n');
    }
    prop_assert_eq!(agent::set_hooks(Some(&text), None), Ok(None), "removing from a file without them is a no-op");

    let installed = agent::set_hooks(Some(&text), Some(EXE)).unwrap().expect("installing changes the file");
    prop_assert_eq!(installed.ends_with('\n'), newline);
    prop_assert_eq!(agent::set_hooks(Some(&installed), Some(EXE)), Ok(None), "installing twice is a no-op");

    let removed = agent::set_hooks(Some(&installed), None).unwrap().expect("removing changes the file");
    prop_assert_eq!(serde_json::from_str::<Value>(&removed).unwrap(), Value::Object(user));
    Ok(())
}

// cases that once failed, kept as plain tests so they still run whatever the generator produces.

#[test]
fn a_fast_bouncy_spring_over_a_tiny_distance_lands() {
    spring_lands(0.038504306, 0.039007854, 0.001, SpringParams::new(0.05, 0.3)).unwrap();
}

#[test]
fn a_hook_group_without_a_matcher_comes_and_goes() {
    let user = json!({ "hooks": { "Notification": [{ "hooks": [{ "type": "command", "command": "a" }] }] } });
    let Value::Object(user) = user else { unreachable!() };
    hooks_come_and_go(user, false).unwrap();
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    #[test]
    fn a_spring_path_is_finite_and_lands_on_target((from, to, epsilon, params) in spring_case()) {
        spring_lands(from, to, epsilon, params)?;
    }

    #[test]
    fn a_ramp_is_straight_and_ends_where_asked(from in -10f32..10.0, to in -10f32..10.0, ms in 0u64..2000) {
        let r = ramp(from, to, Duration::from_millis(ms));
        prop_assert!(r.len() >= 2);
        prop_assert_eq!(r[0], from);
        prop_assert!((r.last().unwrap() - to).abs() < 1e-4);
        let (lo, hi) = (from.min(to) - 1e-4, from.max(to) + 1e-4);
        prop_assert!(r.iter().all(|v| (lo..=hi).contains(v)));
    }

    #[test]
    fn island_paths_end_on_the_shape_of_the_last_mode(ops in prop::collection::vec(op(), 0..12), last in mode()) {
        let m = Metrics::default();
        let mut island = Island::new(m);
        let (mut locked, mut pill) = (false, None);
        for op in ops {
            match op {
                Op::Mode(mode) => island.set_mode(mode),
                Op::Locked(on) => { island.set_locked(on); locked = on; }
                Op::Pill(width) => { island.set_pill(width); pill = width; }
                Op::Advance(seconds) => island.advance(seconds),
            }
        }
        island.set_mode(last);
        let [w, h, r] = island.paths();
        prop_assert!(w.len() == h.len() && h.len() == r.len());
        prop_assert!(w.iter().chain(&h).chain(&r).all(|v| v.is_finite()));
        let (size, radius) = match last {
            Mode::Collapsed => m.rest(locked, pill),
            Mode::Expanded => (m.expanded, m.expanded_radius),
            Mode::Hud => (m.hud, m.hud_radius),
        };
        for (path, target) in [(&w, size.0), (&h, size.1), (&r, radius)] {
            prop_assert!(lands(path, target, 0.1), "{path:?} -> {target}");
        }
    }

    #[test]
    fn presence_ends_fully_in_or_out(toggles in prop::collection::vec((any::<bool>(), 0f32..0.4), 1..8)) {
        let mut p = Presence::new(false);
        for (hidden, seconds) in &toggles {
            p.set_hidden(*hidden);
            p.advance(*seconds);
        }
        let goal = if p.hidden() { 1.0 } else { 0.0 };
        for path in p.paths() {
            prop_assert!(path.iter().all(|v| v.is_finite() && (-0.5..=1.5).contains(v)));
            prop_assert!(lands(&path, goal, 0.001), "{path:?} -> {goal}");
        }
    }

    #[test]
    fn hot_area_never_goes_negative(mode in mode(), rest in (0f32..2000.0, 0f32..100.0), scale in 0.5f32..4.0) {
        for shape in [Shape::Notch, Shape::Island] {
            let (l, t, r, b) = Metrics::for_shape(shape).hot_rect(mode, rest, scale);
            prop_assert!(l >= 0 && t == 0 && r >= l && b > 0);
        }
    }

    #[test]
    fn timers_never_fire_early_or_never(nanos in 0u64..10_000_000_000_000) {
        let d = Duration::from_nanos(nanos);
        let ms = timer_ms(d);
        prop_assert!(ms >= 1);
        prop_assert!(Duration::from_millis(ms as u64) >= d || ms == u32::MAX);
        prop_assert!(timer_ms(d + Duration::from_millis(1)) >= ms);
    }

    #[test]
    fn mixer_scrolls_inside_the_list(first in 0usize..50, apps in 0usize..50, steps in -20i32..20) {
        let first = mixer::scroll(first, apps, steps);
        let rows = mixer::rows(first, apps);
        prop_assert!(rows.end <= apps);
        prop_assert_eq!(rows.len(), apps.min(ROWS), "a scrolled list keeps every row filled");
    }

    #[test]
    fn any_settings_text_reads_without_a_panic(text in "\\PC{0,200}") {
        let _ = settings::parse(&text);
    }

    #[test]
    fn saving_over_any_file_reads_back_what_was_saved(
        lines in prop::collection::vec(settings_line(), 0..12),
        saved in settings_value(),
    ) {
        let text = lines.join("\n");
        let written = settings::write(&text, None, &saved);
        prop_assert_eq!(settings::parse(&written), Ok(saved));
    }

    #[test]
    fn saving_twice_changes_nothing_more(lines in prop::collection::vec(settings_line(), 0..12), saved in settings_value()) {
        let once = settings::write(&lines.join("\n"), None, &saved);
        prop_assert_eq!(settings::write(&once, None, &saved), once.clone());
    }

    #[test]
    fn hotkeys_read_back_as_written(text in "(Ctrl\\+|Alt\\+|Shift\\+|Win\\+){0,4}([A-Z0-9]|F[1-9]|Space|[a-z]{1,6})") {
        if let Ok(key) = text.parse::<Hotkey>() {
            prop_assert_eq!(key.to_string().parse::<Hotkey>(), Ok(key));
        }
    }

    #[test]
    fn claude_hooks_come_and_go_leaving_the_rest_alone(user in claude_settings(), newline in any::<bool>()) {
        hooks_come_and_go(user, newline)?;
    }

    #[test]
    fn foreign_input_never_panics(text in "\\PC{0,300}", now in any::<u64>()) {
        let _ = agent::signal(&text);
        let _ = agent::transcript(&text);
        let _ = agent::title(&text);
        let _ = agent::set_hooks(Some(&text), Some(EXE));
        let _ = usage::parse_claude(&text);
        let _ = usage::parse_claude_desktop(&text, Some(&text), now);
        let _ = usage::claude_org(&text, now);
        let _ = usage::parse_codex(&text, now);
        let _ = usage::parse_antigravity(&text);
        let _ = usage::parse_antigravity_hub(&text);
        let _ = usage::parse_grok(&text);
        let _ = usage::grok_token(&text, now);
        let _ = usage::rpc_id(&text);
        let _ = usage::claude_token(&text, now);
        let _ = usage::parse_kept(&text);
    }

    #[test]
    fn hook_file_names_are_safe(text in "\\PC{0,200}") {
        let name = agent::file_name(&text);
        prop_assert!(name.ends_with(".json"));
        let stem = &name[..name.len() - 5];
        prop_assert!(!stem.is_empty() && stem.len() <= 64);
        prop_assert!(stem.chars().all(|c| c.is_ascii_alphanumeric() || c == '-'));
    }
}

//! how much of an AI tool's usage windows is left, read from the tool's own answer, and the cards it earns.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::content::{Part, Rect};
use crate::notice::Notice;
use crate::settings::{AiUsage, AiWindow, Settings};
use crate::theme::Color;
use crate::tools::Page;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tool {
    Claude,
    Codex,
    Antigravity,
    /// Grok Build and Cursor, which share one account and its quota.
    Grok,
}

impl Tool {
    pub const ALL: [Tool; 4] = [Tool::Claude, Tool::Codex, Tool::Antigravity, Tool::Grok];

    /// its id in the settings file.
    pub fn id(self) -> &'static str {
        match self {
            Tool::Claude => "claude",
            Tool::Codex => "codex",
            Tool::Antigravity => "antigravity",
            Tool::Grok => "grok",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Tool::Claude => "Claude",
            Tool::Codex => "Codex",
            Tool::Antigravity => "Antigravity",
            Tool::Grok => "Grok Build",
        }
    }

    /// the windows it reports: Antigravity keeps a five-hour and a weekly window per model group (Gemini and others),
    /// Grok Build a monthly one for Cursor's own models and one for the others.
    pub fn spans(self) -> &'static [Span] {
        match self {
            Tool::Claude | Tool::Codex => &[Span::FiveHour, Span::Weekly],
            Tool::Antigravity => &[Span::GeminiFiveHour, Span::GeminiWeekly, Span::OtherFiveHour, Span::OtherWeekly],
            Tool::Grok => &[Span::CursorMonthly, Span::OtherMonthly],
        }
    }

    /// the fewest seconds between two reads while the tool is in use: Claude's endpoint turns away reads that come
    /// every minute (measured), a turn's end may still read it after `Refresh::TURN_GAP`.
    pub fn gap(self) -> u64 {
        match self {
            Tool::Claude | Tool::Grok => 120,
            Tool::Codex | Tool::Antigravity => 60,
        }
    }

    /// the tool whose desktop app `exe` is, for an app that leaves no trace in the tool's folder when it's used: the
    /// ChatGPT app spends Codex's windows without writing a session.
    pub fn of_app(exe: &str) -> Option<Tool> {
        let name = exe.rsplit(['\\', '/']).next()?;
        name.eq_ignore_ascii_case("chatgpt.exe").then_some(Tool::Codex)
    }

    /// the one place the tools' colours live; Codex's is measured from its app icon.
    pub fn color(self) -> Color {
        match self {
            Tool::Claude => Color::rgb(0xD9, 0x77, 0x57),
            Tool::Codex => Color::rgb(0x0D, 0x7D, 0xCC),
            Tool::Antigravity => Color::rgb(0x8E, 0x6C, 0xEF),
            Tool::Grok => Color::rgb(0x9A, 0xA3, 0xAD),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Span {
    FiveHour,
    Weekly,
    GeminiFiveHour,
    GeminiWeekly,
    OtherFiveHour,
    OtherWeekly,
    CursorMonthly,
    OtherMonthly,
}

impl Span {
    pub const ALL: [Span; 8] = [
        Self::FiveHour,
        Self::Weekly,
        Self::GeminiFiveHour,
        Self::GeminiWeekly,
        Self::OtherFiveHour,
        Self::OtherWeekly,
        Self::CursorMonthly,
        Self::OtherMonthly,
    ];

    pub fn is_five_hour(self) -> bool {
        matches!(self, Self::FiveHour | Self::GeminiFiveHour | Self::OtherFiveHour)
    }
}

/// one usage window: the share already spent (0..=100) and when it starts over, in unix seconds.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, Serialize)]
pub struct Window {
    pub used: f32,
    pub resets_at: Option<u64>,
}

impl Window {
    pub fn remaining(&self) -> u8 {
        (100.0 - self.used).round().clamp(0.0, 100.0) as u8
    }
}

/// a pair of five-hour and weekly usage windows for one model group.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Windows {
    pub five_hour: Option<Window>,
    pub weekly: Option<Window>,
}

impl Windows {
    pub fn is_empty(&self) -> bool {
        self.five_hour.is_none() && self.weekly.is_none()
    }
}

/// Grok Build's monthly quota, split between Cursor's own models and the others.
#[derive(Clone, Copy, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Monthly {
    pub cursor: Option<Window>,
    pub other: Option<Window>,
}

impl Monthly {
    pub fn is_empty(&self) -> bool {
        self.cursor.is_none() && self.other.is_none()
    }
}

/// `five_hour` is `None` while no five-hour window runs, i.e. the tool wasn't used in the last five hours; `gemini`
/// and `other` hold Antigravity's two quota pools.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Usage {
    pub five_hour: Option<Window>,
    pub weekly: Option<Window>,
    #[serde(default, skip_serializing_if = "Windows::is_empty")]
    pub gemini: Windows,
    #[serde(default, skip_serializing_if = "Windows::is_empty")]
    pub other: Windows,
    #[serde(default, skip_serializing_if = "Monthly::is_empty")]
    pub monthly: Monthly,
    /// when it was taken, in unix seconds, for a source that doesn't say when its windows start over.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seen_at: Option<u64>,
}

impl Usage {
    /// how long a reading without reset times counts: a five-hour window running then is over by the end of it, and
    /// the week may have moved on unseen.
    pub const SEEN_FOR: u64 = 5 * 3600;

    /// when a reading without reset times stops counting.
    fn seen_until(&self) -> Option<u64> {
        self.seen_at.map(|t| t.saturating_add(Self::SEEN_FOR))
    }

    pub fn window(&self, span: Span) -> Option<Window> {
        match span {
            Span::FiveHour => self.five_hour,
            Span::Weekly => self.weekly,
            Span::GeminiFiveHour => self.gemini.five_hour,
            Span::GeminiWeekly => self.gemini.weekly,
            Span::OtherFiveHour => self.other.five_hour,
            Span::OtherWeekly => self.other.weekly,
            Span::CursorMonthly => self.monthly.cursor,
            Span::OtherMonthly => self.monthly.other,
        }
    }

    /// a five-hour window that isn't running has nothing spent; an unknown longer one stays unknown.
    pub fn left(&self, span: Span, now: u64) -> Option<u8> {
        if self.seen_until().is_some_and(|t| t <= now) {
            return None;
        }
        match (span, self.window(span)) {
            (_, Some(w)) if w.resets_at.is_some_and(|t| t <= now) => Some(100),
            (_, Some(w)) => Some(w.remaining()),
            (s, None) if s.is_five_hour() => Some(100),
            (_, None) => None,
        }
    }

    /// the window runs now; one that hasn't started or has run out reads as full.
    pub fn running(&self, span: Span, now: u64) -> bool {
        self.window(span).and_then(|w| w.resets_at.or(self.seen_until())).is_some_and(|t| t > now)
    }

    /// a longer window counts as in use once some of it is spent.
    fn pick_spent(&self, span: Span, now: u64) -> Option<(Span, u8)> {
        let spent = self.window(span).is_some_and(|w| w.used > 0.0);
        (spent && self.running(span, now)).then(|| Some((span, self.left(span, now)?))).flatten()
    }

    fn pick_pair(&self, five: Span, week: Span, choice: AiWindow, now: u64) -> Option<(Span, u8)> {
        match choice {
            AiWindow::Weekly => self.pick_spent(week, now),
            AiWindow::FiveHour => self.running(five, now).then(|| Some((five, self.left(five, now)?))).flatten(),
        }
    }

    /// the window a ring shows and what's left of it, or nothing while the tool isn't in use: with `FiveHour`, always
    /// the 5-hour window while it runs; with `Weekly`, the weekly one while some of it is spent. For Antigravity,
    /// picks the active pool with the lowest remaining share; so does Grok Build's month, whatever the choice.
    pub fn shown(&self, choice: AiWindow, now: u64) -> Option<(Span, u8)> {
        if self.five_hour.is_some() || self.weekly.is_some() {
            return self.pick_pair(Span::FiveHour, Span::Weekly, choice, now);
        }
        [
            self.pick_pair(Span::GeminiFiveHour, Span::GeminiWeekly, choice, now),
            self.pick_pair(Span::OtherFiveHour, Span::OtherWeekly, choice, now),
            self.pick_spent(Span::CursorMonthly, now),
            self.pick_spent(Span::OtherMonthly, now),
        ]
        .into_iter()
        .flatten()
        .min_by_key(|(_, left)| *left)
    }

    /// the next moment a window starts over or the reading stops counting, so a fresh read can follow it.
    pub fn next_reset(&self, now: u64) -> Option<u64> {
        let resets = Span::ALL.into_iter().filter_map(|s| self.window(s)?.resets_at);
        resets.chain(self.seen_until()).filter(|&t| t > now).min()
    }
}

/// the id of a json-rpc message, to find the answer among Codex's notifications.
pub fn rpc_id(line: &str) -> Option<u64> {
    serde_json::from_str::<Value>(line).ok()?.get("id")?.as_u64()
}

/// Claude Code's access token while it's valid for at least another minute; `now_ms` is unix milliseconds.
pub fn claude_token(credentials: &str, now_ms: u64) -> Option<String> {
    let oauth = serde_json::from_str::<Value>(credentials).ok()?.get("claudeAiOauth")?.clone();
    let expires = oauth.get("expiresAt")?.as_u64()?;
    (expires > now_ms + 60_000).then(|| oauth.get("accessToken")?.as_str().map(str::to_owned)).flatten()
}

/// the organization Claude Code is signed in to, also while its token is out of date; none once the sign-in can't be
/// renewed any more. The desktop app may be signed in to another one, whose usage isn't this one's.
pub fn claude_org(credentials: &str, now_ms: u64) -> Option<String> {
    let oauth = serde_json::from_str::<Value>(credentials).ok()?.get("claudeAiOauth")?.clone();
    let over = oauth.get("refreshTokenExpiresAt").and_then(Value::as_u64).is_some_and(|t| t <= now_ms);
    (!over).then(|| oauth.get("organizationUuid")?.as_str().map(str::to_owned)).flatten()
}

/// `{"five_hour": {"utilization": 17.0, "resets_at": "2026-10-28T12:49:59.8+03:00"}, "seven_day": {…}}`.
pub fn parse_claude(body: &str) -> Option<Usage> {
    let v: Value = serde_json::from_str(body).ok()?;
    let window = |key: &str| {
        let w = v.get(key)?;
        let used = w.get("utilization")?.as_f64()? as f32;
        let resets_at = w.get("resets_at").and_then(Value::as_str).and_then(iso_seconds);
        Some(Window { used, resets_at })
    };
    let five_hour = window("five_hour").filter(|w| w.resets_at.is_some());
    let weekly = window("seven_day");
    (v.get("five_hour").is_some() || weekly.is_some()).then_some(Usage { five_hour, weekly, ..Usage::default() })
}

/// the newest of the samples Claude's desktop app notes: `{"samples": [{"t": 1798539052342, "org": "…",
/// "u": {"fh": 38, "sd": 54}}, …]}`, `t` in unix milliseconds and the five-hour and weekly windows in percent spent.
/// Only `org`'s count when it's given. An unused five-hour window reads as not running, and a sample too old to count
/// as none.
pub fn parse_claude_desktop(text: &str, org: Option<&str>, now: u64) -> Option<Usage> {
    let v: Value = serde_json::from_str(text).ok()?;
    let ours = |s: &&Value| org.is_none_or(|o| s.get("org").and_then(Value::as_str) == Some(o));
    let samples = v.get("samples")?.as_array()?.iter().filter(ours);
    let (ms, spent) = samples.filter_map(|s| Some((s.get("t")?.as_u64()?, s.get("u")?))).max_by_key(|(ms, _)| *ms)?;
    let window = |key: &str| Some(Window { used: spent.get(key)?.as_f64()? as f32, resets_at: None });
    let (five_hour, weekly) = (window("fh"), window("sd"));
    if five_hour.is_none() && weekly.is_none() {
        return None;
    }
    let five_hour = five_hour.filter(|w| w.used > 0.0);
    let usage = Usage { five_hour, weekly, seen_at: Some((ms / 1000).min(now)), ..Usage::default() };
    usage.seen_until().is_some_and(|t| t > now).then_some(usage)
}

/// the answer to `account/rateLimits/read`; an idle window comes back unused and ending a full window from now,
/// so it reads as not running.
pub fn parse_codex(line: &str, now: u64) -> Option<Usage> {
    let v: Value = serde_json::from_str(line).ok()?;
    let limits = v.get("result")?.get("rateLimits")?;
    let mut usage = Usage::default();
    for key in ["primary", "secondary"] {
        let Some(w) = limits.get(key) else { continue };
        let (Some(used), Some(minutes)) = (w.get("usedPercent").and_then(Value::as_f64), w.get("windowDurationMins"))
        else {
            continue;
        };
        let minutes = minutes.as_u64().unwrap_or(0);
        let resets_at = w.get("resetsAt").and_then(Value::as_u64);
        let idle = used == 0.0 && resets_at.is_none_or(|t| t + 60 >= now + minutes * 60);
        let window = Window { used: used as f32, resets_at };
        match minutes {
            300 => usage.five_hour = (!idle).then_some(window),
            10080 => usage.weekly = Some(window),
            _ => {}
        }
    }
    Some(usage)
}

/// Antigravity 2.0 daemon metadata from `daemon/hub_*.json`.
pub fn parse_antigravity_hub(text: &str) -> Option<(u32, u16, String)> {
    let v: Value = serde_json::from_str(text).ok()?;
    let pid = u32::try_from(v.get("pid")?.as_u64()?).ok().filter(|&p| p > 0)?;
    let port = u16::try_from(v.get("httpPort")?.as_u64()?).ok().filter(|&p| p > 0)?;
    let csrf = v.get("csrfToken")?.as_str().filter(|s| !s.is_empty())?.to_owned();
    Some((pid, port, csrf))
}

/// the answer to Antigravity's `RetrieveUserQuotaSummary` (two model pools, each with 5-hour and weekly buckets),
/// falling back to `GetUserStatus` (`clientModelConfigs`) when `groups` is absent.
pub fn parse_antigravity(body: &str) -> Option<Usage> {
    let v: Value = serde_json::from_str(body).ok()?;
    if let Some(groups) =
        v.get("response").and_then(|r| r.get("groups")).or_else(|| v.get("groups")).and_then(Value::as_array)
    {
        let mut usage = Usage::default();
        for g in groups {
            let group_name = g.get("displayName").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
            let Some(buckets) = g.get("buckets").and_then(Value::as_array) else { continue };
            for b in buckets {
                let id = b.get("bucketId").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
                let win = b.get("window").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
                let is_five = matches!(win.as_str(), "5h" | "five_hour") || id.ends_with("-5h");
                let is_weekly = matches!(win.as_str(), "weekly" | "week") || id.ends_with("-weekly");
                if !is_five && !is_weekly {
                    continue;
                }
                let raw_left = b.get("remainingFraction").and_then(Value::as_f64);
                let resets_at = b.get("resetTime").and_then(Value::as_str).and_then(iso_seconds);
                if raw_left.is_none() && resets_at.is_none() {
                    continue;
                }
                let left = raw_left.unwrap_or(0.0).clamp(0.0, 1.0);
                let used = ((1.0 - left) * 100.0) as f32;
                let pool = if id.starts_with("gemini") || group_name.contains("gemini") {
                    &mut usage.gemini
                } else {
                    &mut usage.other
                };
                if is_five {
                    let idle = resets_at.is_none() || left >= 1.0;
                    pool.five_hour = (!idle).then_some(Window { used, resets_at });
                } else {
                    pool.weekly = Some(Window { used, resets_at });
                }
            }
        }
        return (!groups.is_empty()).then_some(usage);
    }

    let models = v.get("userStatus")?.get("cascadeModelConfigData")?.get("clientModelConfigs")?.as_array()?;
    let mut usage = Usage::default();
    let mut least_gemini: Option<(f64, Window)> = None;
    let mut least_other: Option<(f64, Window)> = None;
    for m in models {
        let Some(quota) = m.get("quotaInfo") else { continue };
        let raw_left = quota.get("remainingFraction").and_then(Value::as_f64);
        let resets_at = quota.get("resetTime").and_then(Value::as_str).and_then(iso_seconds);
        if raw_left.is_none() && resets_at.is_none() {
            continue;
        }
        let Some(resets_at) = resets_at else { continue };
        let left = raw_left.unwrap_or(0.0).clamp(0.0, 1.0);
        if left >= 1.0 {
            continue;
        }
        let Some(label) = m.get("label").and_then(Value::as_str) else { continue };
        let window = Window { used: ((1.0 - left) * 100.0) as f32, resets_at: Some(resets_at) };
        let slot = if label.to_ascii_lowercase().contains("gemini") { &mut least_gemini } else { &mut least_other };
        if slot.as_ref().is_none_or(|(best, _)| left < *best) {
            *slot = Some((left, window));
        }
    }
    usage.gemini.five_hour = least_gemini.map(|(_, w)| w);
    usage.other.five_hour = least_other.map(|(_, w)| w);
    Some(usage)
}

/// the access token Grok Build keeps for its Cursor account while it's valid for at least another minute; `now` is
/// unix seconds. A sign-in without that account has no quota to ask for.
pub fn grok_token(auth: &str, now: u64) -> Option<String> {
    let session = serde_json::from_str::<Value>(auth).ok()?.get("cursor::session")?.clone();
    let expires = iso_seconds(session.get("expires_at")?.as_str()?)?;
    (expires > now.saturating_add(60)).then(|| session.get("key")?.as_str().map(str::to_owned)).flatten()
}

/// `{"billingCycleEnd": "1798363986000", "planUsage": {"autoPercentUsed": 0.1, "apiPercentUsed": 6.2, …}}`. The two
/// pools differ in size, so the total next to them hides a small pool that has nearly run out.
pub fn parse_grok(body: &str) -> Option<Usage> {
    let v: Value = serde_json::from_str(body).ok()?;
    let plan = v.get("planUsage")?;
    let end = v.get("billingCycleEnd")?;
    let ends_ms = end.as_str().and_then(|s| s.parse().ok()).or_else(|| end.as_u64())?;
    let window = |key: &str| {
        let used = plan.get(key)?.as_f64()? as f32;
        Some(Window { used, resets_at: Some(ends_ms / 1000) })
    };
    let monthly = Monthly { cursor: window("autoPercentUsed"), other: window("apiPercentUsed") };
    (!monthly.is_empty()).then_some(Usage { monthly, ..Usage::default() })
}

/// `2026-10-28T12:49:59.805639+03:00` or `…Z` in unix seconds.
fn iso_seconds(s: &str) -> Option<u64> {
    let (date, rest) = s.split_once('T')?;
    let mut d = date.splitn(3, '-').map(|p| p.parse::<i64>().ok());
    let (y, m, day) = (d.next()??, d.next()??, d.next()??);
    let (clock, offset) = match rest.find(['+', '-', 'Z']) {
        Some(i) => rest.split_at(i),
        None => (rest, ""),
    };
    let mut c = clock.splitn(3, ':');
    let (hh, mm) = (c.next()?.parse::<i64>().ok()?, c.next()?.parse::<i64>().ok()?);
    let ss = c.next().map_or(Some(0.0), |s| s.parse::<f64>().ok())? as i64;
    let shift = match offset.as_bytes().first() {
        Some(b'+') | Some(b'-') => {
            let (oh, om) = offset[1..].split_once(':').unwrap_or((&offset[1..], "0"));
            let minutes = oh.parse::<i64>().ok()? * 60 + om.parse::<i64>().ok()?;
            if offset.starts_with('-') { -minutes } else { minutes }
        }
        _ => 0,
    };
    // days from the civil date, valid for the proleptic gregorian calendar.
    let (y, m) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss - shift * 60).ok()
}

/// cards for one tool as its usage moves, `step` percent apart in `Steps`; the first reading is the baseline and
/// earns none.
pub fn alerts(tool: Tool, before: Option<&Usage>, after: &Usage, mode: AiUsage, step: u8, now: u64) -> Vec<Notice> {
    const LOW: [u8; 2] = [20, 10];
    /// a window that renews after running this low earns a card.
    const RENEW_BELOW: u8 = 20;
    let Some(before) = before else { return Vec::new() };
    if mode == AiUsage::Off {
        return Vec::new();
    }
    // what was left before the window started over, so a renewal shows as more left.
    let raw = |u: &Usage, span: Span| match (span, u.window(span)) {
        (_, Some(w)) => Some(w.remaining()),
        (s, None) if s.is_five_hour() => Some(100),
        (_, None) => None,
    };
    let mut cards = Vec::new();
    for &span in tool.spans() {
        let (Some(was), Some(is)) = (raw(before, span), after.left(span, now)) else { continue };
        if is > was {
            let renewed = match (before.window(span), after.window(span)) {
                (_, None) => true,
                (Some(b), Some(a)) => match (b.resets_at, a.resets_at) {
                    (Some(bt), Some(at)) => bt <= now || at > bt + 60,
                    _ => true,
                },
                (None, Some(_)) => true,
            };
            if was <= RENEW_BELOW && is > RENEW_BELOW && renewed && !cards.contains(&Notice::UsageRenewed { tool }) {
                cards.push(Notice::UsageRenewed { tool });
            }
            continue;
        }
        let crossed = match mode {
            AiUsage::Steps => (0..100).step_by(step.max(1).into()).any(|level| was > level && is <= level),
            AiUsage::Low => LOW.iter().any(|&level| was > level && is <= level),
            AiUsage::Off => false,
        };
        if crossed {
            let resets_at = after.window(span).and_then(|w| w.resets_at);
            cards.push(Notice::Usage { tool, span, remaining: is, resets_at });
        }
    }
    cards
}

/// one tool's card on the Usage page: its name over a ring per window with what's left inside, when the window
/// starts over below the ring. A 4-ring card stacks two rows (`columns` and `groups` name them).
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub card: Rect,
    pub title: Rect,
    /// column headers above a 2×2 grid; empty for single-row cards.
    pub columns: Vec<Rect>,
    /// row headers for each stacked group; empty for single-row cards.
    pub groups: Vec<Rect>,
    pub gauges: Vec<Gauge>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Gauge {
    pub ring: Rect,
    pub caption: Rect,
    /// two lines: the day when it isn't today, then the time.
    pub value: Rect,
}

impl Card {
    pub const RING: f32 = 50.0;
    pub const STROKE: f32 = 5.0;
    pub const SMALL_RING: f32 = 36.0;
    pub const SMALL_STROKE: f32 = 3.5;
    /// the rings of a two-ring card in a full row.
    pub const NARROW_RING: f32 = 40.0;
    pub const NARROW_STROKE: f32 = 4.0;
    /// how many cards fit at their full width.
    const ROOMY: usize = 3;
    /// a four-ring card's width in a full row; its reset times need more than an even share.
    const GRID_WIDTH: f32 = 122.0;

    /// one card per entry, each holding that many rings: up to three are a third of `area` wide, centred; more share
    /// all of it.
    pub fn row(area: Rect, rings: &[usize]) -> Vec<Card> {
        let rings = &rings[..rings.len().min(Tool::ALL.len())];
        let full = rings.len() > Self::ROOMY;
        let (gap, pad, ring) = if full { (8.0, 5.0, Self::NARROW_RING) } else { (12.0, 8.0, Self::RING) };
        let third = (area.width() - (Self::ROOMY as f32 - 1.0) * gap) / Self::ROOMY as f32;
        let gaps = rings.len().saturating_sub(1) as f32 * gap;
        let grids = rings.iter().filter(|&&count| count == 4).count();
        let share = (area.width() - gaps - grids as f32 * Self::GRID_WIDTH) / (rings.len() - grids).max(1) as f32;
        let width_of = |count: usize| match (full, count) {
            (false, _) => third,
            (true, 4) => Self::GRID_WIDTH,
            (true, _) => share,
        };
        let taken = rings.iter().map(|&count| width_of(count)).sum::<f32>() + gaps;
        let mut next = area.left + (area.width() - taken) * 0.5;
        let r = |left: f32, top: f32, width: f32, height: f32| Rect {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        rings
            .iter()
            .map(|&count| {
                let (x, width) = (next, width_of(count));
                next += width + gap;
                let (top, inner) = (area.top, width - 2.0 * pad);
                let title = r(x, top + 14.0, width, 18.0);
                if count == 4 {
                    let column = inner * 0.5;
                    let columns = (0..2).map(|j| r(x + pad + j as f32 * column, top + 32.0, column, 12.0)).collect();
                    let mut groups = Vec::with_capacity(2);
                    let mut gauges = Vec::with_capacity(4);
                    for row in 0..2 {
                        let row_top = top + 46.0 + row as f32 * 66.0;
                        groups.push(r(x + pad, row_top, inner, 12.0));
                        for j in 0..2 {
                            let col = x + pad + j as f32 * column;
                            gauges.push(Gauge {
                                ring: r(
                                    col + (column - Self::SMALL_RING) * 0.5,
                                    row_top + 13.0,
                                    Self::SMALL_RING,
                                    Self::SMALL_RING,
                                ),
                                caption: r(col, row_top, 0.0, 0.0),
                                value: r(col, row_top + 50.0, column, 13.0),
                            });
                        }
                    }
                    return Card { card: r(x, top, width, area.height()), title, columns, groups, gauges };
                }
                let column = inner / count.max(1) as f32;
                let gauges = (0..count)
                    .map(|j| {
                        let col = x + pad + j as f32 * column;
                        Gauge {
                            ring: r(col + (column - ring) * 0.5, top + 75.0 - ring * 0.5, ring, ring),
                            caption: r(col, top + 110.0, column, 16.0),
                            value: r(col, top + 128.0, column, 32.0),
                        }
                    })
                    .collect();
                Card { card: r(x, top, width, area.height()), title, columns: Vec::new(), groups: Vec::new(), gauges }
            })
            .collect()
    }
}

/// when to read a tool next: soon after it's been used, but at most once per the tool's gap, just after a window
/// starts over, and never while the service asked to wait; never on a fixed beat.
#[derive(Clone, Copy, Debug)]
pub struct Refresh {
    gap: u64,
    last: Option<u64>,
    wanted: bool,
    /// a turn just ended, so the read may come after `TURN_GAP` instead of the gap.
    turn: bool,
    reset: Option<u64>,
    held: Option<u64>,
}

impl Refresh {
    /// the service may take a moment to show the new window.
    pub const RESET_GRACE: u64 = 30;
    /// the wait after a turned-away read that didn't say how long.
    pub const LIMITED: u64 = 900;
    /// a longer `Retry-After` is cut to this.
    pub const MOST_HELD: u64 = 6 * 3600;
    /// the fewest seconds between two reads when a turn ended.
    pub const TURN_GAP: u64 = 60;

    pub fn new(tool: Tool) -> Self {
        Self { gap: tool.gap(), last: None, wanted: false, turn: false, reset: None, held: None }
    }

    /// carries on from the last launch's reading and wait.
    pub fn resume(&mut self, kept: &Kept, now: u64) {
        self.last = Some(kept.read);
        self.reset = kept.usage.as_ref().and_then(|u| u.next_reset(now));
        self.held = kept.held.filter(|&t| t > now);
    }

    pub fn want(&mut self) {
        self.wanted = true;
    }

    /// the tool finished a turn: what it spent shows soon after, not a whole gap later.
    pub fn turn_ended(&mut self) {
        self.wanted = true;
        self.turn = true;
    }

    pub fn read(&mut self, now: u64, usage: Option<&Usage>) {
        self.last = Some(now);
        self.wanted = false;
        self.turn = false;
        self.reset = usage.and_then(|u| u.next_reset(now));
        self.held = None;
    }

    /// the service turned the read away; `retry_after` is the seconds it asked to wait, when it said.
    pub fn hold(&mut self, now: u64, retry_after: Option<u64>) -> u64 {
        let until = now + retry_after.unwrap_or(Self::LIMITED).clamp(self.gap, Self::MOST_HELD);
        self.held = Some(until);
        self.wanted = true;
        until
    }

    pub fn held(&self) -> Option<u64> {
        self.held
    }

    pub fn due(&self) -> Option<u64> {
        let gap = if self.turn { Self::TURN_GAP.min(self.gap) } else { self.gap };
        let asked = self.wanted.then(|| self.last.map_or(0, |t| t + gap));
        let reset = self.reset.map(|t| t + Self::RESET_GRACE);
        let due = match (asked, reset) {
            (Some(a), Some(r)) => Some(a.min(r)),
            (a, r) => a.or(r),
        };
        due.map(|d| self.held.map_or(d, |h| d.max(h)))
    }
}

/// a tool's last reading and the wait it asked for, kept across launches so a restart neither loses the ring nor
/// asks a service that's still turning reads away.
#[derive(Clone, Debug, Default, PartialEq, Deserialize, Serialize)]
pub struct Kept {
    pub usage: Option<Usage>,
    /// unix seconds of the last read, whether it worked or not.
    pub read: u64,
    pub held: Option<u64>,
    /// unix seconds `usage` is from, so an older sample never replaces it.
    #[serde(default)]
    pub seen: u64,
}

impl Kept {
    /// whether `usage` is at least as new as the reading kept here; one without a time of its own is from now.
    pub fn takes(&self, usage: &Usage) -> bool {
        usage.seen_at.is_none_or(|t| t >= self.seen)
    }
}

pub fn parse_kept(text: &str) -> HashMap<Tool, Kept> {
    let map: BTreeMap<String, Kept> = serde_json::from_str(text).unwrap_or_default();
    Tool::ALL.into_iter().filter_map(|t| Some((t, map.get(t.id())?.clone()))).collect()
}

pub fn kept_text(kept: &HashMap<Tool, Kept>) -> String {
    let map: BTreeMap<&str, &Kept> = kept.iter().map(|(t, k)| (t.id(), k)).collect();
    serde_json::to_string_pretty(&map).unwrap_or_default()
}

/// the tools whose usage is read: all of them for cards or the Usage page, otherwise only those the pill shows.
pub fn wanted(s: &Settings) -> Vec<Tool> {
    let all = s.notices.ai_usage != AiUsage::Off || s.pages.resolve().shows(Page::Usage);
    let in_pill = |t: Tool| Part::ALL.into_iter().any(|p| p.tool() == Some(t) && s.pill.shows(p));
    Tool::ALL.into_iter().filter(|&t| all || in_pill(t)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_tools_the_user_turned_on_are_read() {
        let mut s = Settings::default();
        assert!(wanted(&s).is_empty(), "nothing is read out of the box");
        s.pill.right = vec!["codex".into()];
        assert_eq!(wanted(&s), [Tool::Codex], "a codex ring alone leaves claude's sign-in unread");
        s.pill.left = vec!["antigravity".into()];
        assert_eq!(wanted(&s), [Tool::Codex, Tool::Antigravity]);
        let mut cards = Settings::default();
        cards.notices.ai_usage = AiUsage::Low;
        assert_eq!(wanted(&cards), Tool::ALL);
        let mut page = Settings::default();
        page.pages.hidden = vec![];
        assert_eq!(wanted(&page), Tool::ALL);
    }

    const NOW: u64 = 1_793_163_953;

    fn usage(five: Option<(f32, u64)>, week: Option<(f32, u64)>) -> Usage {
        let w = |(used, at): (f32, u64)| Window { used, resets_at: Some(at) };
        Usage { five_hour: five.map(w), weekly: week.map(w), ..Usage::default() }
    }

    #[test]
    fn claude_answers_parse_with_their_offsets() {
        let body = r#"{"five_hour":{"utilization":17.0,"resets_at":"2026-10-28T12:49:59.805639+03:00","limit_dollars":null},
            "seven_day":{"utilization":10,"resets_at":"2026-10-31T20:00:00.172932+00:00"},"seven_day_opus":null}"#;
        let u = parse_claude(body).unwrap();
        assert_eq!(u.five_hour, Some(Window { used: 17.0, resets_at: Some(1_793_180_999) }));
        assert_eq!(u.weekly.unwrap().resets_at, Some(1_793_476_800));
        assert_eq!(u.five_hour.unwrap().remaining(), 83);
        let idle =
            r#"{"five_hour":{"utilization":0,"resets_at":null},"seven_day":{"utilization":17,"resets_at":null}}"#;
        assert_eq!(parse_claude(idle).unwrap().five_hour, None, "no five-hour window runs");
        assert_eq!(parse_claude("{\"error\":1}"), None);
        assert_eq!(iso_seconds("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(iso_seconds("1970-01-01T01:00:00-01:00"), Some(7200));
    }

    #[test]
    fn the_desktop_apps_newest_sample_counts_for_five_hours() {
        let at = |secs: u64, spent: &str| format!(r#"{{"t":{},"org":"o","u":{spent}}}"#, secs * 1000 + 342);
        let file = |samples: &[String]| format!(r#"{{"version":2,"samples":[{}]}}"#, samples.join(","));
        let text = file(&[at(NOW - 60, r#"{"fh":38,"sd":54,"xu":1}"#), at(NOW - 9_000, r#"{"fh":12,"sd":40}"#)]);
        let u = parse_claude_desktop(&text, None, NOW).unwrap();
        assert_eq!((u.left(Span::FiveHour, NOW), u.left(Span::Weekly, NOW)), (Some(62), Some(46)));
        assert_eq!(u.shown(AiWindow::FiveHour, NOW), Some((Span::FiveHour, 62)));
        assert_eq!(u.shown(AiWindow::Weekly, NOW), Some((Span::Weekly, 46)));
        assert_eq!(u.window(Span::FiveHour).unwrap().resets_at, None, "the app doesn't say when it starts over");

        let end = NOW - 60 + Usage::SEEN_FOR;
        assert_eq!(u.next_reset(NOW), Some(end));
        assert!(u.running(Span::FiveHour, end - 1) && !u.running(Span::FiveHour, end));
        assert_eq!((u.left(Span::FiveHour, end), u.left(Span::Weekly, end)), (None, None), "unknown, not unused");
        assert_eq!(u.shown(AiWindow::Weekly, end), None);
        assert_eq!(parse_claude_desktop(&text, None, end), None, "too old to start from");

        let idle = parse_claude_desktop(&file(&[at(NOW, r#"{"fh":0,"sd":30}"#)]), None, NOW).unwrap();
        assert_eq!((idle.five_hour, idle.left(Span::FiveHour, NOW)), (None, Some(100)));
        let ahead = parse_claude_desktop(&file(&[at(NOW + 900, r#"{"fh":5}"#)]), None, NOW).unwrap();
        assert_eq!((ahead.seen_at, ahead.left(Span::Weekly, NOW)), (Some(NOW), None), "a clock set back");
        for odd in ["{}", r#"{"samples":[]}"#, r#"{"samples":[{"t":1}]}"#, &file(&[at(NOW, "{}")])] {
            assert_eq!(parse_claude_desktop(odd, None, NOW), None);
        }
    }

    #[test]
    fn another_accounts_samples_never_stand_in_for_claude_codes() {
        let creds = r#"{"claudeAiOauth":{"accessToken":"tok","expiresAt":1,"refreshTokenExpiresAt":9000,"organizationUuid":"work"}}"#;
        assert_eq!(claude_token(creds, 5_000), None);
        assert_eq!(claude_org(creds, 5_000).as_deref(), Some("work"), "out of date, but still signed in");
        assert_eq!(claude_org(creds, 9_000), None, "a sign-in that is over doesn't hide the desktop app");
        assert_eq!(claude_org(r#"{"mcpOAuth":{}}"#, 0), None, "signed out");

        let at = |secs: u64, org: &str, fh: u8| format!(r#"{{"t":{},"org":"{org}","u":{{"fh":{fh}}}}}"#, secs * 1000);
        let text = format!(r#"{{"samples":[{},{}]}}"#, at(NOW - 600, "work", 20), at(NOW - 60, "home", 70));
        let left = |org: Option<&str>| parse_claude_desktop(&text, org, NOW)?.left(Span::FiveHour, NOW);
        assert_eq!((left(Some("work")), left(Some("home")), left(None)), (Some(80), Some(30), Some(30)));
        assert_eq!(left(Some("other")), None);
    }

    #[test]
    fn a_sample_older_than_the_last_reading_is_left_alone() {
        let kept = Kept { usage: Some(usage(Some((81.0, NOW + 600)), None)), read: NOW, held: None, seen: NOW };
        let sample = |seen: u64| Usage { seen_at: Some(seen), ..Usage::default() };
        assert!(!kept.takes(&sample(NOW - 600)), "less spent then, which would read as renewed");
        assert!(kept.takes(&sample(NOW)) && kept.takes(&usage(None, None)));
        let earlier = parse_kept(r#"{"claude":{"usage":null,"read":1793163953,"held":null}}"#);
        assert!(earlier[&Tool::Claude].takes(&sample(1)), "a file from before samples were read");
    }

    #[test]
    fn only_the_chatgpt_app_stands_for_a_tool() {
        let store = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1218.14179.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
        assert_eq!(Tool::of_app(store), Some(Tool::Codex));
        assert_eq!(Tool::of_app("chatgpt.exe"), Some(Tool::Codex));
        for other in ["", r"C:\ChatGPT.exe\notes.exe", r"C:\app\Claude.exe", r"C:\app\MyChatGPT.exe"] {
            assert_eq!(Tool::of_app(other), None, "{other}");
        }
    }

    #[test]
    fn codex_answers_parse_and_an_idle_window_reads_as_not_running() {
        let line = |used: u32, at: u64| {
            format!(
                r#"{{"id":1,"result":{{"rateLimits":{{"primary":{{"usedPercent":{used},"windowDurationMins":300,"resetsAt":{at}}},
                "secondary":{{"usedPercent":10,"windowDurationMins":10080,"resetsAt":{}}}}}}}}}"#,
                NOW + 400_000
            )
        };
        assert_eq!(rpc_id(&line(0, 0)), Some(1));
        assert_eq!(rpc_id(r#"{"method":"account/rateLimits/updated"}"#), None);
        let idle = parse_codex(&line(0, NOW + 18_000), NOW).unwrap();
        assert_eq!(idle.five_hour, None);
        assert_eq!(idle.weekly, Some(Window { used: 10.0, resets_at: Some(NOW + 400_000) }));
        let busy = parse_codex(&line(42, NOW + 9_000), NOW).unwrap();
        assert_eq!(busy.five_hour, Some(Window { used: 42.0, resets_at: Some(NOW + 9_000) }));
        assert!(busy.shown(AiWindow::FiveHour, NOW).is_some() && busy.shown(AiWindow::FiveHour, NOW + 9_000).is_none());
    }

    #[test]
    fn antigravity_hub_metadata_requires_live_port_and_token() {
        assert_eq!(
            parse_antigravity_hub(r#"{"pid":80512,"httpPort":6454,"httpsPort":6453,"csrfToken":"tok"}"#),
            Some((80512, 6454, "tok".into()))
        );
        assert_eq!(parse_antigravity_hub(r#"{"pid":0,"httpPort":6454,"csrfToken":"tok"}"#), None);
        assert_eq!(parse_antigravity_hub(r#"{"pid":80512,"httpPort":0,"csrfToken":"tok"}"#), None);
        assert_eq!(parse_antigravity_hub(r#"{"pid":80512,"httpPort":6454,"csrfToken":""}"#), None);
        assert_eq!(parse_antigravity_hub("not json"), None);
    }

    #[test]
    fn antigravity_parses_quota_summary_pools_and_status_fallback() {
        let summary = r#"{
            "response": {
                "groups": [
                    {
                        "displayName": "Gemini Models",
                        "buckets": [
                            {"bucketId":"gemini-weekly","window":"weekly","remainingFraction":0.284,"resetTime":"2026-10-30T05:55:04Z"},
                            {"bucketId":"gemini-5h","window":"5h","remainingFraction":0.965,"resetTime":"2026-10-28T09:00:00Z"}
                        ]
                    },
                    {
                        "displayName": "Claude and GPT models",
                        "buckets": [
                            {"bucketId":"3p-weekly","window":"weekly","remainingFraction":0.793,"resetTime":"2026-10-30T06:56:23Z"},
                            {"bucketId":"3p-5h","window":"5h","remainingFraction":1}
                        ]
                    }
                ]
            }
        }"#;
        let u = parse_antigravity(summary).unwrap();
        assert_eq!(u.left(Span::GeminiFiveHour, NOW), Some(97));
        assert_eq!(u.left(Span::GeminiWeekly, NOW), Some(28));
        assert_eq!(u.other.five_hour, None, "3p-5h without resetTime is idle");
        assert_eq!(u.left(Span::OtherFiveHour, NOW), Some(100));
        assert_eq!(u.left(Span::OtherWeekly, NOW), Some(79));
        assert_eq!(u.shown(AiWindow::FiveHour, NOW), Some((Span::GeminiFiveHour, 97)));
        assert_eq!(u.shown(AiWindow::Weekly, NOW), Some((Span::GeminiWeekly, 28)));

        let low_week = Usage {
            gemini: Windows {
                five_hour: Some(Window { used: 3.0, resets_at: Some(NOW + 9_000) }),
                weekly: Some(Window { used: 85.0, resets_at: Some(NOW + 1_000) }),
            },
            other: Windows { five_hour: Some(Window { used: 20.0, resets_at: Some(NOW + 9_000) }), weekly: None },
            ..Usage::default()
        };
        assert_eq!(
            low_week.shown(AiWindow::FiveHour, NOW),
            Some((Span::OtherFiveHour, 80)),
            "5-hour priority picks the lowest active 5-hour pool even when weekly is low"
        );
        assert_eq!(low_week.shown(AiWindow::Weekly, NOW), Some((Span::GeminiWeekly, 15)));

        let cached_idle = r#"{"groups":[{"displayName":"Gemini Models","buckets":[
            {"bucketId":"gemini-5h","window":"5h","remainingFraction":1,"resetTime":"2026-10-28T10:00:53Z"}
        ]}]}"#;
        let s = parse_antigravity(cached_idle).unwrap();
        assert_eq!(s.gemini.five_hour, None, "full 5h window is idle even with drifted cached resetTime");

        let slightly_used = r#"{"groups":[{"displayName":"Gemini Models","buckets":[
            {"bucketId":"gemini-5h","window":"5h","remainingFraction":0.995,"resetTime":"2026-10-28T10:00:53Z"}
        ]}]}"#;
        let su = parse_antigravity(slightly_used).unwrap();
        assert!(su.gemini.five_hour.is_some(), "remainingFraction < 1.0 with resetTime is active");

        let exhausted = r#"{"groups":[{"displayName":"Claude and GPT models","buckets":[
            {"bucketId":"3p-5h","window":"5h","resetTime":"2026-10-28T09:00:00Z"},
            {"bucketId":"3p-weekly","window":"weekly"}
        ]}]}"#;
        let ex = parse_antigravity(exhausted).unwrap();
        assert_eq!(ex.left(Span::OtherFiveHour, NOW), Some(0), "omitted remainingFraction with resetTime is 0%");
        assert_eq!(ex.other.weekly, None, "bucket with neither fraction nor resetTime is skipped");

        let model = |label: &str, quota: &str| format!(r#"{{"label":"{label}","modelId":"x","quotaInfo":{quota}}}"#);
        let fallback_body = |models: &[String]| {
            format!(
                r#"{{"userStatus":{{"name":"n","cascadeModelConfigData":{{"clientModelConfigs":[{}]}}}}}}"#,
                models.join(",")
            )
        };
        let fb = parse_antigravity(&fallback_body(&[
            model("Gemini 4 Carbon (High)", "{}"),
            model("Gemini 4 Neon (High)", r#"{"remainingFraction":0.80,"resetTime":"2026-10-28T09:00:00Z"}"#),
            model("Claude Opus 5.5 (High)", r#"{"remainingFraction":0.60,"resetTime":"2026-10-28T09:00:00Z"}"#),
        ]))
        .unwrap();
        assert_eq!(fb.left(Span::GeminiFiveHour, NOW), Some(80));
        assert_eq!(fb.left(Span::OtherFiveHour, NOW), Some(60));
        assert_eq!(parse_antigravity("{\"error\":1}"), None);
    }

    #[test]
    fn grok_reads_both_monthly_pools_and_its_ring_shows_the_lower_one() {
        let body = r#"{"billingCycleStart":"1795771986000","billingCycleEnd":"1798363986000","planUsage":{"totalSpend":330,
            "limit":2000,"autoPercentUsed":0.0962962962962963,"apiPercentUsed":6.177777777777778,
            "totalPercentUsed":0.5641025641025641},"enabled":true}"#;
        let u = parse_grok(body).unwrap();
        let end = 1_798_363_986;
        assert_eq!(u.monthly.other, Some(Window { used: 6.177_778, resets_at: Some(end) }));
        assert_eq!((u.left(Span::CursorMonthly, NOW), u.left(Span::OtherMonthly, NOW)), (Some(100), Some(94)));
        for choice in [AiWindow::FiveHour, AiWindow::Weekly] {
            assert_eq!(u.shown(choice, NOW), Some((Span::OtherMonthly, 94)), "the month shows whatever the choice");
            assert_eq!(u.shown(choice, end), None, "the month started over");
        }
        assert_eq!(u.next_reset(NOW), Some(end));
        let unused = r#"{"billingCycleEnd":"1798363986000","planUsage":{"autoPercentUsed":0,"apiPercentUsed":0}}"#;
        assert_eq!(parse_grok(unused).unwrap().shown(AiWindow::FiveHour, NOW), None, "not used this month");
        let one = r#"{"billingCycleEnd":"1798363986000","planUsage":{"autoPercentUsed":40}}"#;
        assert_eq!(parse_grok(one).unwrap().left(Span::OtherMonthly, NOW), None, "an unknown pool stays unknown");
        for odd in ["{}", r#"{"billingCycleEnd":"x","planUsage":{"autoPercentUsed":1}}"#, r#"{"planUsage":{}}"#] {
            assert_eq!(parse_grok(odd), None);
        }

        let tool = Tool::Grok;
        let at = |used: f32, end: u64| Usage {
            monthly: Monthly { cursor: None, other: Some(Window { used, resets_at: Some(end) }) },
            ..Usage::default()
        };
        assert_eq!(
            alerts(tool, Some(&at(78.0, end)), &at(81.0, end), AiUsage::Low, 10, NOW),
            vec![Notice::Usage { tool, span: Span::OtherMonthly, remaining: 19, resets_at: Some(end) }]
        );
        assert_eq!(
            alerts(tool, Some(&at(90.0, end)), &at(0.0, end + 2_592_000), AiUsage::Low, 10, end + 60),
            vec![Notice::UsageRenewed { tool }]
        );
    }

    #[test]
    fn grok_tokens_come_from_the_cursor_account_only() {
        let auth = r#"{"cursor::session":{"key":"tok","expires_at":"2027-02-20T07:07:44Z","refresh_token":"r"}}"#;
        let expires = iso_seconds("2027-02-20T07:07:44Z").unwrap();
        assert_eq!(grok_token(auth, NOW).as_deref(), Some("tok"));
        assert_eq!(grok_token(auth, expires - 30), None, "too close to expiry");
        assert_eq!(grok_token(r#"{"xai::session":{"key":"tok","expires_at":"2027-02-20T07:07:44Z"}}"#, NOW), None);
        assert_eq!(grok_token("not json", NOW), None);
    }

    #[test]
    fn antigravity_cards_follow_both_pools() {
        let tool = Tool::Antigravity;
        let before = Usage {
            gemini: Windows {
                five_hour: Some(Window { used: 78.0, resets_at: Some(NOW + 9_000) }),
                weekly: Some(Window { used: 79.0, resets_at: Some(NOW + 90_000) }),
            },
            other: Windows {
                five_hour: Some(Window { used: 85.0, resets_at: Some(NOW + 9_000) }),
                weekly: Some(Window { used: 10.0, resets_at: Some(NOW + 90_000) }),
            },
            ..Usage::default()
        };
        let after = Usage {
            gemini: Windows {
                five_hour: Some(Window { used: 81.0, resets_at: Some(NOW + 9_000) }),
                weekly: Some(Window { used: 81.0, resets_at: Some(NOW + 90_000) }),
            },
            other: Windows { five_hour: None, weekly: Some(Window { used: 10.0, resets_at: Some(NOW + 90_000) }) },
            ..Usage::default()
        };
        assert_eq!(
            alerts(tool, Some(&before), &after, AiUsage::Low, 10, NOW),
            vec![
                Notice::Usage { tool, span: Span::GeminiFiveHour, remaining: 19, resets_at: Some(NOW + 9_000) },
                Notice::Usage { tool, span: Span::GeminiWeekly, remaining: 19, resets_at: Some(NOW + 90_000) },
                Notice::UsageRenewed { tool },
            ]
        );
        assert_eq!(before.next_reset(NOW), Some(NOW + 9_000));
    }

    #[test]
    fn usage_cards_keep_their_rings_and_text_apart_inside_the_page() {
        let area = Rect { left: 52.0, top: 34.0, right: 492.0, bottom: 218.0 };
        let inside = |outer: Rect, r: Rect| {
            r.left >= outer.left && r.right <= outer.right && r.top >= outer.top && r.bottom <= outer.bottom
        };
        let three = Card::row(area, &[2, 2, 4]);
        assert_eq!(three.len(), 3);
        assert!(three.iter().all(|c| inside(area, c.card)));
        assert!(three.windows(2).all(|w| w[0].card.right < w[1].card.left));
        for c in &three[..2] {
            assert!(c.title.bottom <= c.gauges[0].ring.top);
            for g in &c.gauges {
                assert!(inside(c.card, g.ring) && inside(c.card, g.value) && g.ring.bottom <= g.caption.top);
                assert!(g.caption.bottom <= g.value.top);
            }
        }
        let [a, b] = [three[0].gauges[0], three[0].gauges[1]];
        assert!(a.ring.right < b.ring.left && a.caption.right <= b.caption.left);

        let ag = &three[2];
        assert_eq!(ag.columns.len(), 2);
        assert_eq!(ag.groups.len(), 2);
        assert_eq!(ag.gauges.len(), 4);
        assert!(ag.title.bottom <= ag.columns[0].top);
        assert!(ag.columns[0].right <= ag.columns[1].left);
        assert!(ag.columns[0].bottom <= ag.groups[0].top);
        for (row, g) in ag.gauges.as_chunks::<2>().0.iter().enumerate() {
            assert!(inside(ag.card, ag.groups[row]));
            assert!(ag.groups[row].bottom <= g[0].ring.top);
            assert!(g[0].ring.right < g[1].ring.left);
            assert!(g[0].value.right <= g[1].value.left);
            for cell in g {
                assert!(inside(ag.card, cell.ring) && inside(ag.card, cell.value));
                assert!(cell.ring.bottom <= cell.value.top);
            }
        }
        assert!(ag.gauges[0].value.bottom <= ag.groups[1].top);

        let four = Card::row(area, &[2, 2, 4, 2]);
        assert_eq!(four.len(), 4);
        assert!(four.iter().all(|c| inside(area, c.card)));
        assert!(four.windows(2).all(|w| w[0].card.right < w[1].card.left));
        assert!((four[0].card.left - area.left).abs() < 0.01 && (four[3].card.right - area.right).abs() < 0.01);
        for c in &four {
            assert!(c.gauges.iter().all(|g| inside(c.card, g.ring) && inside(c.card, g.value)));
            assert!(c.gauges.as_chunks::<2>().0.iter().all(|[a, b]| a.ring.right < b.ring.left));
        }

        let one = Card::row(area, &[2]);
        let mid = (one[0].card.left + one[0].card.right) * 0.5;
        assert!((mid - (area.left + area.right) * 0.5).abs() < 0.01, "fewer cards stay centred");
        assert!((one[0].card.width() - three[0].card.width()).abs() < 0.01, "as wide as with three");
        assert!(Card::row(area, &[]).is_empty());
    }

    #[test]
    fn tokens_count_only_while_they_have_a_minute_left() {
        let creds = r#"{"claudeAiOauth":{"accessToken":"tok","expiresAt":2000000,"scopes":[]}}"#;
        assert_eq!(claude_token(creds, 1_000_000).as_deref(), Some("tok"));
        assert_eq!(claude_token(creds, 1_950_000), None, "too close to expiry");
        assert_eq!(claude_token("{}", 0), None);
    }

    #[test]
    fn rings_show_the_chosen_window_with_five_hour_priority() {
        let five = AiWindow::FiveHour;
        let u = usage(Some((30.0, NOW + 100)), Some((60.0, NOW + 9_000)));
        assert_eq!(u.shown(five, NOW), Some((Span::FiveHour, 70)));
        assert_eq!(u.shown(AiWindow::Weekly, NOW), Some((Span::Weekly, 40)));
        let low = usage(Some((30.0, NOW + 100)), Some((90.0, NOW + 9_000)));
        assert_eq!(
            low.shown(five, NOW),
            Some((Span::FiveHour, 70)),
            "five-hour stays prioritized even when weekly is low"
        );
        assert_eq!(low.shown(AiWindow::Weekly, NOW), Some((Span::Weekly, 10)));
        let unused = usage(None, Some((10.0, NOW + 9_000)));
        assert_eq!(unused.shown(five, NOW), None, "not used in the last five hours");
        assert_eq!(unused.shown(AiWindow::Weekly, NOW), Some((Span::Weekly, 90)));
        let fresh_week = usage(None, Some((0.0, NOW + 9_000)));
        assert_eq!(fresh_week.shown(AiWindow::Weekly, NOW), None, "not used this week");
        assert_eq!(unused.shown(AiWindow::Weekly, NOW + 9_000), None, "the week started over");
        let u = usage(Some((80.0, NOW + 100)), Some((10.0, NOW + 9_000)));
        assert_eq!(u.next_reset(NOW), Some(NOW + 100));
        assert_eq!(u.next_reset(NOW + 100), Some(NOW + 9_000));
    }

    #[test]
    fn steps_and_lows_card_once_per_crossing_and_the_baseline_earns_none() {
        let at = |used: f32| usage(Some((used, NOW + 9_000)), Some((5.0, NOW + 90_000)));
        let tool = Tool::Claude;
        assert!(alerts(tool, None, &at(50.0), AiUsage::Steps, 10, NOW).is_empty());
        let cards = alerts(tool, Some(&at(38.0)), &at(41.0), AiUsage::Steps, 10, NOW);
        assert_eq!(
            cards,
            vec![Notice::Usage { tool, span: Span::FiveHour, remaining: 59, resets_at: Some(NOW + 9_000) }]
        );
        assert!(alerts(tool, Some(&at(41.0)), &at(44.0), AiUsage::Steps, 10, NOW).is_empty());
        assert_eq!(
            alerts(tool, Some(&at(41.0)), &at(85.0), AiUsage::Steps, 10, NOW).len(),
            1,
            "one card for many steps"
        );
        assert!(alerts(tool, Some(&at(41.0)), &at(75.0), AiUsage::Low, 10, NOW).is_empty());
        assert_eq!(alerts(tool, Some(&at(79.0)), &at(85.0), AiUsage::Low, 10, NOW).len(), 1);
        assert!(alerts(tool, Some(&at(38.0)), &at(41.0), AiUsage::Off, 10, NOW).is_empty());
        assert!(alerts(tool, Some(&at(38.0)), &at(41.0), AiUsage::Steps, 25, NOW).is_empty(), "62% to 59% left");
        assert_eq!(alerts(tool, Some(&at(45.0)), &at(52.0), AiUsage::Steps, 25, NOW).len(), 1, "past 50%");
        assert_eq!(alerts(tool, Some(&at(38.0)), &at(41.0), AiUsage::Steps, 5, NOW).len(), 1, "past 60%");
    }

    #[test]
    fn a_window_that_renews_after_running_low_cards_once() {
        let tool = Tool::Codex;
        let low = usage(Some((85.0, NOW + 10)), Some((20.0, NOW + 90_000)));
        let fresh = usage(None, Some((20.0, NOW + 90_000)));
        assert_eq!(alerts(tool, Some(&low), &fresh, AiUsage::Low, 10, NOW + 20), vec![Notice::UsageRenewed { tool }]);
        let half = usage(Some((50.0, NOW + 10)), Some((20.0, NOW + 90_000)));
        assert!(alerts(tool, Some(&half), &fresh, AiUsage::Steps, 10, NOW + 20).is_empty(), "it never ran low");

        let jitter_a = usage(None, Some((82.0, NOW + 90_000)));
        let jitter_b = usage(None, Some((81.0, NOW + 90_000)));
        assert!(alerts(tool, Some(&jitter_a), &jitter_b, AiUsage::Low, 10, NOW).is_empty(), "1% jitter below 20%");
        let jitter_c = usage(None, Some((80.0, NOW + 90_000)));
        let jitter_d = usage(None, Some((79.0, NOW + 90_000)));
        assert!(
            alerts(tool, Some(&jitter_c), &jitter_d, AiUsage::Low, 10, NOW).is_empty(),
            "1% jitter on the same reset window does not renew"
        );
        let real_reset = usage(None, Some((5.0, NOW + 18_000 + 90_000)));
        assert_eq!(
            alerts(tool, Some(&jitter_c), &real_reset, AiUsage::Low, 10, NOW),
            vec![Notice::UsageRenewed { tool }]
        );
    }

    #[test]
    fn reads_follow_use_at_most_once_per_gap_and_reset_times() {
        let mut r = Refresh::new(Tool::Codex);
        assert_eq!(r.due(), None, "nothing asked, nothing read");
        r.want();
        assert_eq!(r.due(), Some(0), "the first read is right away");
        r.read(NOW, Some(&usage(Some((10.0, NOW + 600)), None)));
        assert_eq!(r.due(), Some(NOW + 600 + Refresh::RESET_GRACE));
        r.want();
        assert_eq!(r.due(), Some(NOW + 60));
        r.read(NOW + 60, None);
        assert_eq!(r.due(), None);
        let mut c = Refresh::new(Tool::Claude);
        c.read(NOW, None);
        c.want();
        assert_eq!(c.due(), Some(NOW + 120), "Claude's endpoint is asked less often while it works");
        c.turn_ended();
        assert_eq!(c.due(), Some(NOW + Refresh::TURN_GAP), "a turn's end reads it sooner");
        c.read(NOW + 60, None);
        c.want();
        assert_eq!(c.due(), Some(NOW + 180), "the next read in the same work waits the whole gap again");
        c.turn_ended();
        c.hold(NOW + 60, Some(600));
        assert_eq!(c.due(), Some(NOW + 660), "a turn's end doesn't cut a wait the service asked for");
    }

    #[test]
    fn a_turned_away_read_waits_as_long_as_it_was_told() {
        let mut r = Refresh::new(Tool::Claude);
        r.want();
        r.read(NOW, None);
        assert_eq!(r.hold(NOW, Some(1884)), NOW + 1884);
        assert_eq!(r.due(), Some(NOW + 1884), "the read comes back on its own after the wait");
        r.want();
        r.read(NOW + 1884, Some(&usage(Some((10.0, NOW + 9_000)), None)));
        assert_eq!(r.held(), None, "a read that worked ends the wait");
        assert_eq!(r.hold(NOW, None), NOW + Refresh::LIMITED, "no Retry-After");
        assert_eq!(r.hold(NOW, Some(5)), NOW + 120, "never sooner than the gap");
        assert_eq!(r.hold(NOW, Some(86_400)), NOW + Refresh::MOST_HELD);
        r.want();
        r.read(NOW, Some(&usage(Some((10.0, NOW + 100)), None)));
        r.hold(NOW, Some(1000));
        assert_eq!(r.due(), Some(NOW + 1000), "a window's reset waits too");
    }

    #[test]
    fn a_restart_keeps_the_reading_and_the_wait() {
        let kept = HashMap::from([
            (
                Tool::Claude,
                Kept {
                    usage: Some(usage(Some((40.0, NOW + 600)), None)),
                    read: NOW,
                    held: Some(NOW + 1884),
                    seen: NOW,
                },
            ),
            (Tool::Codex, Kept { usage: None, read: NOW - 30, held: None, seen: 0 }),
        ]);
        let text = kept_text(&kept);
        assert!(text.contains("\"claude\"") && text.contains("\"codex\""));
        assert_eq!(parse_kept(&text), kept);
        assert!(parse_kept("not json").is_empty() && parse_kept(r#"{"other":{"read":1}}"#).is_empty());
        let mut r = Refresh::new(Tool::Claude);
        r.resume(&kept[&Tool::Claude], NOW + 10);
        r.want();
        assert_eq!(r.due(), Some(NOW + 1884), "a relaunch doesn't ask before the wait is over");
        let mut r = Refresh::new(Tool::Claude);
        r.resume(&kept[&Tool::Claude], NOW + 2000);
        r.want();
        assert_eq!(r.held(), None, "a wait that ran out is dropped");
        assert_eq!(r.due(), Some(NOW + 120).min(Some(NOW + 600 + Refresh::RESET_GRACE)));
        let mut r = Refresh::new(Tool::Codex);
        r.resume(&kept[&Tool::Codex], NOW);
        r.want();
        assert_eq!(r.due(), Some(NOW + 30), "the gap counts from the last launch's read");
    }
}

use crate::{content::Rect, island::Metrics, spring::SpringParams};
use std::time::{Duration, Instant};

pub const PAGE_SPRING: SpringParams = SpringParams::new(0.32, 0.88);
pub const PRESETS: [u32; 4] = [1, 5, 15, 25];
pub const CLIPBOARD_ROWS: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    Shelf,
    Clipboard,
    #[default]
    Media,
    Timer,
    System,
    Usage,
}
impl Page {
    pub const ALL: [Self; 6] = [Self::Shelf, Self::Clipboard, Self::Media, Self::Timer, Self::System, Self::Usage];
    pub const TOOLS: [Self; 5] = [Self::Shelf, Self::Clipboard, Self::Timer, Self::System, Self::Usage];
    /// hidden until the user shows them, also in a file written before they existed: Usage reads other apps'
    /// sign-ins.
    pub const HIDDEN: [Self; 2] = [Self::System, Self::Usage];
    pub fn id(self) -> &'static str {
        match self {
            Self::Shelf => "shelf",
            Self::Clipboard => "clipboard",
            Self::Media => "media",
            Self::Timer => "timer",
            Self::System => "system",
            Self::Usage => "usage",
        }
    }
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.id() == id)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pages(Vec<Page>);
impl Default for Pages {
    fn default() -> Self {
        Self::new(&[], &[])
    }
}
impl Pages {
    /// a page missing from `order` is new to the file: it goes last, hidden if it's one of `Page::HIDDEN`.
    pub fn new(order: &[String], hidden: &[String]) -> Self {
        let mut pages: Vec<Page> = Vec::new();
        for page in order.iter().filter_map(|id| Page::from_id(id)).chain(Page::ALL) {
            if !pages.contains(&page) {
                pages.push(page);
            }
        }
        let listed = |p: Page| order.iter().any(|id| id == p.id());
        let hides = |p: Page| hidden.iter().any(|id| id == p.id()) || (!listed(p) && Page::HIDDEN.contains(&p));
        pages.retain(|p| *p == Page::Media || !hides(*p));
        Self(pages)
    }
    pub fn visible(&self) -> &[Page] {
        &self.0
    }
    pub fn shows(&self, page: Page) -> bool {
        self.0.contains(&page)
    }
    /// hidden pages are parked far away so they never land between visible ones.
    pub fn position(&self, page: Page) -> f32 {
        let at = |p| self.0.iter().position(|q| *q == p);
        match (at(page), at(Page::Media)) {
            (Some(i), Some(media)) => i as f32 - media as f32,
            _ => 100.0,
        }
    }
    pub fn left(&self, page: Page) -> Option<Page> {
        let i = self.0.iter().position(|p| *p == page)?;
        i.checked_sub(1).map(|i| self.0[i])
    }
    pub fn right(&self, page: Page) -> Option<Page> {
        let i = self.0.iter().position(|p| *p == page)?;
        self.0.get(i + 1).copied()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    Left,
    Right,
    Tab(Page),
    Copy(usize),
    ClearHistory,
    File(usize),
    RemoveFile(usize),
    ClearShelf,
    Clock(ClockPart),
    Preset(u32),
    ToggleTimer,
    ResetTimer,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClockPart {
    Minutes,
    Seconds,
}

pub struct ToolLayout {
    center: f32,
    pub rows: [Rect; CLIPBOARD_ROWS],
    pub footer: Rect,
    pub message: Rect,
    pub ring: Rect,
    pub clock: Rect,
    pub presets: [Rect; 4],
    pub toggle: Rect,
    pub reset: Rect,
    pub hint: Rect,
    pub minutes: Rect,
    pub seconds: Rect,
    pub files: [Rect; crate::shelf::LIMIT],
    pub removes: [Rect; crate::shelf::LIMIT],
    pub usage: [crate::system::Row; 2],
    /// where the Usage page's cards sit.
    pub ai: Rect,
}
pub const FILE_ICON: f32 = 48.0;
pub const FILE_LABEL_TOP: f32 = 62.0;
const TAB: (f32, f32) = (30.0, 22.0);
const TAB_GAP: f32 = 4.0;

impl ToolLayout {
    pub fn new(m: &Metrics) -> Self {
        let (cw, _) = m.canvas_size();
        let x = (cw - m.expanded.0) * 0.5 + 20.0;
        let width = m.expanded.0 - 40.0;
        let r = |left, top, width, height| Rect { left, top, right: left + width, bottom: top + height };
        let mid = cw * 0.5;
        let cy = 124.0;
        let (pill, pill_gap) = (28.0, 10.0);
        let pills_top = cy - (4.0 * pill + 3.0 * pill_gap) * 0.5;
        let buttons_x = x + width - 16.0 - 26.0;
        let card = (width - 12.0) * 0.5;
        Self {
            center: mid,
            rows: std::array::from_fn(|i| r(x, 34.0 + i as f32 * 32.0, width, 26.0)),
            footer: r(x, m.expanded.1 - 30.0, width, 20.0),
            message: r(x, 40.0, width, 56.0),
            ring: r(mid - 70.0, cy - 70.0, 140.0, 140.0),
            clock: r(mid - 60.0, cy - 20.0, 120.0, 40.0),
            presets: std::array::from_fn(|i| r(x + 16.0, pills_top + i as f32 * (pill + pill_gap), 72.0, pill)),
            toggle: r(buttons_x - 26.0, cy - 50.0, 52.0, 52.0),
            reset: r(buttons_x - 20.0, cy + 14.0, 40.0, 40.0),
            hint: r(x, cy + 74.0, width, 18.0),
            minutes: r(mid - 53.0, cy - 22.0, 46.0, 44.0),
            seconds: r(mid + 7.0, cy - 22.0, 46.0, 44.0),
            files: std::array::from_fn(|i| r(x + i as f32 * width / 5.0 + 2.0, 36.0, width / 5.0 - 4.0, 96.0)),
            removes: std::array::from_fn(|i| r(x + (i + 1) as f32 * width / 5.0 - 22.0, 38.0, 18.0, 18.0)),
            usage: [x, x + card + 12.0].map(|left| crate::system::Row::new(r(left, 34.0, card, 184.0))),
            ai: r(x, 34.0, width, 184.0),
        }
    }
    /// one icon per visible page, centred in the header.
    pub fn tabs(&self, pages: &Pages) -> Vec<(Page, Rect)> {
        let n = pages.visible().len() as f32;
        let left = self.center - (n * TAB.0 + (n - 1.0) * TAB_GAP) * 0.5;
        pages
            .visible()
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                let x = left + i as f32 * (TAB.0 + TAB_GAP);
                (p, Rect { left: x, top: 2.0, right: x + TAB.0, bottom: 2.0 + TAB.1 })
            })
            .collect()
    }
    pub fn clip_rows(&self, spans: &[usize]) -> Vec<Rect> {
        let mut slot = 0;
        let mut out = Vec::new();
        for &span in spans {
            if slot + span > CLIPBOARD_ROWS {
                break;
            }
            out.push(Rect { bottom: self.rows[slot + span - 1].bottom, ..self.rows[slot] });
            slot += span;
        }
        out
    }
    pub fn list(&self) -> Rect {
        Rect { bottom: self.rows[CLIPBOARD_ROWS - 1].bottom, ..self.rows[0] }
    }
    pub fn hit(&self, pages: &Pages, page: Page, x: f32, y: f32, list: &[usize], start: usize) -> Option<Hit> {
        let count = list.len();
        if let Some((p, _)) = self.tabs(pages).into_iter().find(|(p, r)| *p != page && r.contains(x, y)) {
            return Some(Hit::Tab(p));
        }
        match page {
            Page::Shelf => {
                for i in 0..count.min(crate::shelf::LIMIT) {
                    if self.removes[i].contains(x, y) {
                        return Some(Hit::RemoveFile(i));
                    }
                    if self.files[i].contains(x, y) {
                        return Some(Hit::File(i));
                    }
                }
                (count > 0 && self.footer.contains(x, y)).then_some(Hit::ClearShelf)
            }
            Page::Clipboard => {
                for (i, r) in self.clip_rows(&list[start.min(count)..]).iter().enumerate() {
                    if r.contains(x, y) {
                        return Some(Hit::Copy(start + i));
                    }
                }
                (count > 0 && self.footer.contains(x, y)).then_some(Hit::ClearHistory)
            }
            Page::Timer => {
                for (i, r) in self.presets.iter().enumerate() {
                    if r.contains(x, y) {
                        return Some(Hit::Preset(PRESETS[i]));
                    }
                }
                if self.minutes.contains(x, y) {
                    return Some(Hit::Clock(ClockPart::Minutes));
                }
                if self.seconds.contains(x, y) {
                    return Some(Hit::Clock(ClockPart::Seconds));
                }
                if self.toggle.contains(x, y) {
                    Some(Hit::ToggleTimer)
                } else if self.reset.contains(x, y) {
                    Some(Hit::ResetTimer)
                } else {
                    None
                }
            }
            Page::Media | Page::System | Page::Usage => None,
        }
    }
}

pub fn max_start(spans: &[usize]) -> usize {
    let mut used = 0;
    for (i, span) in spans.iter().enumerate().rev() {
        used += span;
        if used > CLIPBOARD_ROWS {
            return i + 1;
        }
    }
    0
}

/// the share left now and, while running, how long until it empties; the compositor runs the ring down from there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimerRing {
    pub share: f32,
    pub empties_in: Option<Duration>,
}

#[derive(Clone, Debug)]
pub struct Countdown {
    duration: Duration,
    left: Duration,
    deadline: Option<Instant>,
    finished: bool,
}
impl Default for Countdown {
    fn default() -> Self {
        let duration = Duration::from_secs(15 * 60);
        Self { duration, left: duration, deadline: None, finished: false }
    }
}
impl Countdown {
    pub fn duration(&self) -> Duration {
        self.duration
    }
    /// what is left of the chosen duration, for the ring.
    pub fn share(&self, now: Instant) -> f32 {
        self.remaining(now).as_secs_f32() / self.duration.as_secs_f32()
    }
    pub fn remaining(&self, now: Instant) -> Duration {
        self.deadline.map_or(self.left, |d| d.saturating_duration_since(now))
    }
    pub fn seconds(&self, now: Instant) -> u64 {
        let d = self.remaining(now);
        d.as_secs() + u64::from(d.subsec_nanos() > 0)
    }
    /// ticking a fixed second after each redraw drifts by the timer's lateness until a second is skipped.
    pub fn next_change(&self, now: Instant) -> Option<Instant> {
        let left = self.deadline?.saturating_duration_since(now);
        let fraction = Duration::from_nanos(u64::from(left.subsec_nanos()));
        Some(now + if fraction.is_zero() { Duration::from_secs(1) } else { fraction })
    }
    pub fn running(&self) -> bool {
        self.deadline.is_some()
    }
    pub fn paused(&self) -> bool {
        !self.running() && !self.finished && self.left < self.duration
    }
    pub fn finished(&self) -> bool {
        self.finished
    }
    pub fn deadline(&self) -> Option<Instant> {
        self.deadline
    }
    /// what the timer page's ring shows.
    pub fn arc(&self, now: Instant) -> TimerRing {
        TimerRing { share: self.share(now), empties_in: self.deadline.map(|d| d - now.min(d)) }
    }
    /// what the ring beside the closed island shows; nothing once the timer is idle or done.
    pub fn ring(&self, now: Instant) -> Option<TimerRing> {
        (self.running() || self.paused()).then(|| self.arc(now))
    }
    pub fn select(&mut self, minutes: u32) {
        self.select_seconds(u64::from(minutes.clamp(1, 1440)) * 60);
    }
    pub fn select_seconds(&mut self, seconds: u64) {
        self.duration = Duration::from_secs(seconds.clamp(1, 86400));
        self.reset();
    }
    pub fn reset(&mut self) {
        self.deadline = None;
        self.left = self.duration;
        self.finished = false;
    }
    pub fn adjust(&mut self, part: ClockPart, steps: i32) -> bool {
        if self.running() || self.finished {
            return false;
        }
        let left = self.left.as_secs() + u64::from(self.left.subsec_nanos() > 0);
        let (m, s) = ((left / 60) as i64, (left % 60) as i64);
        let (m, s) = match part {
            ClockPart::Minutes => ((m + i64::from(steps)).clamp(0, 99), s),
            ClockPart::Seconds => {
                let snapped = if steps > 0 { s / 5 * 5 } else { (s + 4) / 5 * 5 };
                (m, (snapped + i64::from(steps) * 5).clamp(0, s.max(55)))
            }
        };
        let next = (m * 60 + s) as u64;
        if next == 0 || next == left {
            return false;
        }
        self.select_seconds(next);
        true
    }
    pub fn toggle(&mut self, now: Instant) {
        if let Some(d) = self.deadline.take() {
            self.left = d.saturating_duration_since(now);
        } else {
            if self.left.is_zero() {
                self.reset();
            }
            self.deadline = Some(now + self.left);
        }
        self.finished = false;
    }
    pub fn poll(&mut self, now: Instant) -> bool {
        if self.deadline.is_some_and(|d| now >= d) {
            self.deadline = None;
            self.left = Duration::ZERO;
            self.finished = true;
            true
        } else {
            false
        }
    }
}

/// typed digits fill the clock from the right like a microwave; seconds above 59 carry over.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Entry {
    digits: String,
}
impl Entry {
    const MAX: usize = 4;
    pub fn push(&mut self, c: char) -> bool {
        if !c.is_ascii_digit() || self.digits.len() == Self::MAX || (self.digits.is_empty() && c == '0') {
            return false;
        }
        self.digits.push(c);
        true
    }
    pub fn pop(&mut self) -> bool {
        self.digits.pop().is_some()
    }
    pub fn seconds(&self) -> u64 {
        let n: u64 = self.digits.parse().unwrap_or(0);
        n / 100 * 60 + n % 100
    }
    pub fn text(&self) -> (String, usize) {
        let padded = format!("{:0>4}", self.digits);
        let typed = self.digits.len();
        (format!("{}:{}", &padded[..2], &padded[2..]), if typed > 2 { typed + 1 } else { typed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn the_ring_shows_while_running_or_paused_and_runs_down_only_while_running() {
        let t = Instant::now();
        let mut c = Countdown::default();
        c.select(2);
        assert_eq!(c.ring(t), None, "a set but unstarted timer has no ring");
        c.toggle(t);
        let half = t + Duration::from_secs(60);
        assert_eq!(c.ring(half), Some(TimerRing { share: 0.5, empties_in: Some(Duration::from_secs(60)) }));
        c.toggle(half);
        assert_eq!(c.ring(half + Duration::from_secs(5)), Some(TimerRing { share: 0.5, empties_in: None }));
        c.toggle(half);
        assert!(c.poll(t + Duration::from_secs(120)));
        assert_eq!(c.ring(t + Duration::from_secs(121)), None, "done");
        c.toggle(t);
        c.reset();
        assert_eq!(c.ring(t), None, "reset");
    }
    #[test]
    fn tick_lands_on_the_next_shown_second_without_drift() {
        let t = Instant::now();
        let mut c = Countdown::default();
        c.select(1);
        assert_eq!(c.next_change(t), None);
        assert_eq!(c.share(t), 1.0);
        c.toggle(t);
        assert_eq!(c.share(t + Duration::from_secs(30)), 0.5);
        let late = t + Duration::from_millis(1016);
        let next = c.next_change(late).unwrap();
        assert_eq!(next, t + Duration::from_secs(2));
        assert_eq!(c.seconds(late), 59);
        assert_eq!(c.seconds(next), 58);
        assert_eq!(c.next_change(next), Some(t + Duration::from_secs(3)));
    }
    #[test]
    fn pause_resume_does_not_restart_and_finishes_once() {
        let t = Instant::now();
        let mut c = Countdown::default();
        c.select(1);
        c.toggle(t);
        c.toggle(t + Duration::from_secs(10));
        assert_eq!(c.seconds(t + Duration::from_secs(30)), 50);
        assert_eq!(c.deadline(), None);
        c.toggle(t + Duration::from_secs(30));
        assert!(!c.poll(t + Duration::from_secs(79)));
        assert!(c.poll(t + Duration::from_secs(80)));
        assert!(!c.poll(t + Duration::from_secs(81)));
        assert!(c.finished());
        c.toggle(t + Duration::from_secs(82));
        assert_eq!(c.seconds(t + Duration::from_secs(82)), 60);
    }
    #[test]
    fn page_edges_and_rows_do_not_steal_empty_space() {
        let m = Metrics::default();
        let l = ToolLayout::new(&m);
        let pages = Pages::default();
        let with_system = Pages::new(&["system".into()], &[]);
        let center = |r: Rect| ((r.left + r.right) * 0.5, (r.top + r.bottom) * 0.5);
        let tab = |pages: &Pages, page| pages.visible().iter().position(|p| *p == page).map(|i| l.tabs(pages)[i].1);
        assert_eq!(tab(&pages, Page::System), None, "a hidden page has no tab");
        let (sx, sy) = center(tab(&with_system, Page::System).unwrap());
        assert_eq!(l.hit(&with_system, Page::Timer, sx, sy, &[], 0), Some(Hit::Tab(Page::System)));
        let (tx, ty) = center(tab(&pages, Page::Timer).unwrap());
        assert_eq!(l.hit(&pages, Page::Timer, tx, ty, &[], 0), None, "the page in view is not a button");
        assert_eq!(l.hit(&pages, Page::Shelf, tx, ty, &[], 0), Some(Hit::Tab(Page::Timer)));
        let tabs = l.tabs(&with_system);
        assert!(tabs.windows(2).all(|w| w[0].1.right < w[1].1.left));
        assert!(
            tabs[0].1.left > l.rows[0].left + 30.0 && tabs[4].1.right < l.rows[0].right - 30.0,
            "pin and gear stay clear"
        );
        let (fx, fy) = center(l.files[1]);
        assert_eq!(l.hit(&pages, Page::Shelf, fx, fy, &[1; 2], 0), Some(Hit::File(1)));
        let (rx, ry) = center(l.removes[1]);
        assert_eq!(l.hit(&pages, Page::Shelf, rx, ry, &[1; 2], 0), Some(Hit::RemoveFile(1)));
        assert!(l.files[1].contains(rx, ry), "the remove button sits on its tile");
        let (ex, ey) = center(l.files[2]);
        assert_eq!(l.hit(&pages, Page::Shelf, ex, ey, &[1; 2], 0), None);
        assert!(l.files[4].right <= l.footer.right && l.files[0].bottom < l.footer.top);
        assert_eq!(
            l.hit(&pages, Page::Shelf, l.footer.left + 1.0, l.footer.top + 1.0, &[1; 1], 0),
            Some(Hit::ClearShelf)
        );
        assert_eq!(l.hit(&pages, Page::Shelf, l.footer.left + 1.0, l.footer.top + 1.0, &[1; 0], 0), None);
        assert_eq!(l.hit(&pages, Page::Media, l.rows[0].left + 1.0, 40.0, &[1; 1], 0), None);
        assert_eq!(l.hit(&pages, Page::Clipboard, l.rows[0].left + 1.0, 40.0, &[1; 1], 0), Some(Hit::Copy(0)));
        assert_eq!(l.hit(&pages, Page::Clipboard, l.rows[1].left + 1.0, l.rows[1].top + 1.0, &[1; 1], 0), None);
        assert_eq!(l.hit(&pages, Page::Clipboard, l.footer.left + 1.0, l.footer.top + 1.0, &[1; 0], 0), None);
        assert!(l.reset.bottom < m.expanded.1);
        assert!(l.presets.iter().all(|p| p.right < l.ring.left) && l.ring.right < l.reset.left.min(l.toggle.left));
        assert!(l.minutes.left > l.ring.left && l.seconds.right < l.ring.right, "the clock sits in the ring");
        assert!(l.ring.bottom <= l.hint.top && l.hint.bottom < m.expanded.1 - 12.0);
        let rings = [l.usage[0].card, l.usage[1].card];
        assert!(rings[0].right < rings[1].left && rings[1].right <= l.rows[0].right && rings[0].bottom < m.expanded.1);
        let list = l.list();
        assert!(l.rows.iter().all(|r| list.contains(r.left, r.top) && list.contains(r.right - 0.1, r.bottom - 0.1)));
        assert!(
            list.top > l.tabs(&pages)[0].1.bottom && list.bottom <= l.footer.top,
            "header and footer are not the list"
        );
    }
    #[test]
    fn pages_follow_the_saved_order_and_media_stays() {
        let ids = |ids: &[&str]| ids.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let pages = Pages::default();
        assert_eq!(pages.left(Page::Shelf), None);
        assert_eq!(pages.left(Page::Clipboard), Some(Page::Shelf));
        assert_eq!(pages.right(Page::Timer), None, "the system page starts hidden");
        assert_eq!(
            (pages.position(Page::Shelf), pages.position(Page::Media), pages.position(Page::Timer)),
            (-2.0, 0.0, 1.0)
        );
        let pages =
            Pages::new(&ids(&["timer", "media", "x", "timer", "shelf", "system"]), &ids(&["media", "clipboard"]));
        assert_eq!(
            pages.0,
            [Page::Timer, Page::Media, Page::Shelf, Page::System],
            "unknown and repeated ids are skipped, missing pages go last, a new usage page stays hidden"
        );
        assert!(Pages::new(&ids(&["usage"]), &[]).shows(Page::Usage), "listed and not hidden, it shows");
        assert_eq!(
            (pages.position(Page::Timer), pages.position(Page::Media), pages.position(Page::System)),
            (-1.0, 0.0, 2.0)
        );
        assert!(!pages.shows(Page::Clipboard) && pages.position(Page::Clipboard) > 2.0);
        assert_eq!(pages.right(Page::Media), Some(Page::Shelf));
        assert_eq!(pages.left(Page::Clipboard), None);
        assert_eq!(Page::ALL.map(|p| Page::from_id(p.id())), Page::ALL.map(Some));
    }
    #[test]
    fn images_take_two_rows_and_scrolling_stops_at_a_full_last_page() {
        let pages = Pages::default();
        let l = ToolLayout::new(&Metrics::default());
        let rows = l.clip_rows(&[2, 1, 2, 1]);
        assert_eq!(rows.len(), 3, "2 + 1 + 2 slots fill five rows");
        assert_eq!((rows[0].top, rows[0].bottom), (l.rows[0].top, l.rows[1].bottom));
        assert_eq!(rows[1], l.rows[2]);
        let (x, y) = (l.rows[1].left + 1.0, l.rows[1].top + 1.0);
        assert_eq!(l.hit(&pages, Page::Clipboard, x, y, &[2, 1, 2, 1], 0), Some(Hit::Copy(0)));
        assert_eq!(l.hit(&pages, Page::Clipboard, x, y, &[2, 1, 2, 1], 1), Some(Hit::Copy(2)));
        assert_eq!(max_start(&[1, 1, 1]), 0);
        assert_eq!(max_start(&[1; 7]), 2);
        assert_eq!(max_start(&[1, 2, 2, 2]), 2);
        assert_eq!(max_start(&[2, 2, 1, 1]), 1);
    }
    #[test]
    fn typed_digits_fill_the_clock_from_the_right() {
        let mut e = Entry::default();
        assert_eq!(e.text(), ("00:00".to_string(), 0));
        assert!(!e.push('0'));
        assert!(!e.push('x'));
        for c in "330".chars() {
            assert!(e.push(c));
        }
        assert_eq!(e.text(), ("03:30".to_string(), 4));
        assert_eq!(e.seconds(), 210);
        assert!(e.push('0'));
        assert!(!e.push('1'));
        assert_eq!(e.text(), ("33:00".to_string(), 5));
        assert!(e.pop() && e.pop() && e.pop());
        assert_eq!(e.text(), ("00:03".to_string(), 1));
        assert_eq!(e.seconds(), 3);
        let mut carry = Entry::default();
        carry.push('9');
        carry.push('0');
        assert_eq!(carry.seconds(), 90);
        assert_eq!(Entry::default().seconds(), 0);
    }
    #[test]
    fn wheel_steps_minutes_and_five_seconds_only_while_stopped() {
        let now = Instant::now();
        let mut c = Countdown::default();
        c.select(1);
        assert!(c.adjust(ClockPart::Minutes, 2));
        assert_eq!(c.seconds(now), 180);
        assert!(c.adjust(ClockPart::Seconds, 1));
        assert_eq!(c.seconds(now), 185);
        assert!(c.adjust(ClockPart::Minutes, -9));
        assert_eq!(c.seconds(now), 5);
        assert!(!c.adjust(ClockPart::Seconds, -1), "never zero");
        c.select_seconds(58);
        assert!(!c.adjust(ClockPart::Seconds, 1), "no wrap past the minute");
        assert!(c.adjust(ClockPart::Seconds, -1));
        assert_eq!(c.seconds(now), 55);
        c.select(99);
        assert!(!c.adjust(ClockPart::Minutes, 1));
        c.toggle(now);
        assert!(!c.adjust(ClockPart::Minutes, -1));
        assert_eq!(c.seconds(now), 99 * 60);
    }
}

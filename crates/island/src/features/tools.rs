use notchee_core::{
    clipboard::{Clip, Image, RecentClips},
    shelf::Shelf,
    system::Usage,
    tools::{ClockPart, Countdown, Entry, Hit, Page, Pages, max_start},
};
use notchee_win::window::{foreground, kill_timer, set_timer};
use std::{
    cell::{Cell, RefCell},
    sync::Arc,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    UI::{Input::KeyboardAndMouse::GetDoubleClickTime, WindowsAndMessaging::*},
};
pub const TIMER_COUNTDOWN: usize = crate::app::ids::timer("tools.countdown");
pub const TIMER_FEEDBACK: usize = crate::app::ids::timer("tools.feedback");
pub const TIMER_ALERT: usize = crate::app::ids::timer("tools.alert");
#[derive(Clone, Default)]
pub struct State {
    pub page: Page,
    pub pages: Pages,
    pub usage: Usage,
    pub timer: Countdown,
    pub start: usize,
    pub copied: Option<Clip>,
    pub copy_failed: bool,
    pub history: RecentClips,
    pub alert: Option<(Instant, Page)>,
    pub entry: Option<Entry>,
    pub shelf: Shelf,
    pub copied_file: Option<Arc<str>>,
    pub copied_path: bool,
    pub selected: Option<Arc<str>>,
    pub dropping: Option<Page>,
    last_file_click: Option<(Instant, Arc<str>)>,
}
impl State {
    fn poll(&mut self, now: Instant) -> bool {
        if !self.timer.poll(now) {
            return false;
        }
        let previous = self.page;
        self.page = Page::Timer;
        self.alert = Some((now + Duration::from_secs(8), previous));
        true
    }
    fn expire(&mut self, now: Instant) {
        if let Some((until, previous)) = self.alert
            && now >= until
        {
            self.alert = None;
            self.page = previous;
        }
    }
}
thread_local! {
    static STATE: RefCell<State> = RefCell::new(State::default());
    static PREVIOUS: Cell<HWND> = Cell::new(HWND::default());
}
pub fn state() -> State {
    STATE.with(|s| s.borrow().clone())
}
pub fn alert_visible() -> bool {
    state().alert.is_some()
}
/// true while a restart would lose a countdown, its alert or files on the shelf; none of them are kept on disk.
pub fn in_use() -> bool {
    STATE.with(|s| {
        let s = s.borrow();
        s.timer.running() || s.timer.paused() || s.alert.is_some() || !s.shelf.items().is_empty()
    })
}
pub fn shows(page: Page) -> bool {
    STATE.with(|s| s.borrow().pages.shows(page))
}
pub fn set_pages(pages: Pages) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        if !pages.shows(Page::Shelf) {
            if let Some(previous) = s.dropping.take() {
                s.page = previous;
            }
            s.shelf.clear();
            s.copied_file = None;
            s.selected = None;
        }
        if !pages.shows(Page::Clipboard) {
            s.history.clear();
            s.start = 0;
            s.copied = None;
        }
        if !pages.shows(Page::Timer) {
            s.timer.reset();
            s.alert = None;
            s.entry = None;
        }
        let shown = |p: &mut Page| {
            if !pages.shows(*p) {
                *p = Page::Media;
            }
        };
        shown(&mut s.page);
        if let Some((_, previous)) = &mut s.alert {
            shown(previous);
        }
        if let Some(previous) = &mut s.dropping {
            shown(previous);
        }
        s.pages = pages;
    });
}
pub fn sample_usage(restart: bool) {
    STATE.with(|s| {
        let usage = &mut s.borrow_mut().usage;
        if restart {
            *usage = Usage::default();
        }
        usage.sample(crate::features::system::times(), crate::features::system::memory());
    });
}
pub fn capture(text: String) -> bool {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let changed = s.history.push(text);
        if changed {
            s.start = 0;
        }
        changed
    })
}
pub fn begin_drop() {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.alert = None;
        s.entry = None;
        if s.dropping.is_none() {
            s.dropping = Some(s.page);
            s.page = Page::Shelf;
        }
    });
}
pub fn end_drop(paths: Option<Vec<String>>) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let Some(previous) = s.dropping.take() else {
            return;
        };
        match paths {
            Some(paths) => {
                s.shelf.add(paths);
            }
            None => s.page = previous,
        }
    });
}
pub fn remove_file(path: &str) -> bool {
    STATE.with(|s| s.borrow_mut().shelf.remove(path))
}
pub fn deselect() -> bool {
    STATE.with(|s| s.borrow_mut().selected.take().is_some())
}
/// a disconnected network path can block for seconds, so only local paths are checked on the window thread.
pub fn check_shelf() -> bool {
    STATE.with(|s| s.borrow_mut().shelf.check(|p| p.starts_with(r"\\") || std::path::Path::new(p).exists()))
}
pub fn capture_image(image: Image) -> bool {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        // the Clipboard page may have been hidden while decoding.
        if !s.pages.shows(Page::Clipboard) {
            return false;
        }
        let changed = s.history.push_image(image);
        if changed {
            s.start = 0;
        }
        changed
    })
}
pub fn bump_image(png_hash: u64) -> Option<bool> {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let moved = s.history.bump_image(png_hash)?;
        if moved {
            s.start = 0;
        }
        Some(moved)
    })
}
pub fn scroll(delta: i32) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.start = s.start.saturating_add_signed(if delta < 0 { 1 } else { -1 }).min(max_start(&s.history.spans()));
    });
}
pub fn adjust(part: ClockPart, steps: i32) -> bool {
    STATE.with(|s| s.borrow_mut().timer.adjust(part, steps))
}
pub fn begin_entry(hwnd: HWND) {
    STATE.with(|s| {
        s.borrow_mut().entry.get_or_insert_default();
    });
    let previous = foreground();
    if previous != hwnd {
        PREVIOUS.set(previous);
    }
    // SAFETY: hwnd is the island window.
    if !unsafe { SetForegroundWindow(hwnd) }.as_bool() {
        notchee_win::report!("[Tools] time entry couldn't come to the front");
    }
}
pub fn type_digit(c: char) -> bool {
    STATE.with(|s| s.borrow_mut().entry.as_mut().is_some_and(|e| e.push(c)))
}
pub fn erase() -> bool {
    STATE.with(|s| s.borrow_mut().entry.as_mut().is_some_and(Entry::pop))
}
pub fn commit(hwnd: HWND) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let seconds = s.entry.as_ref().map_or(0, Entry::seconds);
        if seconds > 0 {
            s.alert = None;
            s.timer.select_seconds(seconds);
        }
    });
    end_entry(hwnd, true);
    arm(hwnd);
}
pub fn end_entry(hwnd: HWND, restore: bool) -> bool {
    let open = STATE.with(|s| s.borrow_mut().entry.take().is_some());
    if open && restore && foreground() == hwnd {
        // SAFETY: a previous window that has closed makes SetForegroundWindow fail harmlessly.
        let _ = unsafe { SetForegroundWindow(PREVIOUS.get()) };
    }
    open
}
pub fn activate(hwnd: HWND, hit: Hit) {
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        s.alert = None;
        s.entry = None;
        match hit {
            Hit::Left => {
                if let Some(page) = s.pages.left(s.page) {
                    s.page = page;
                }
            }
            Hit::Right => {
                if let Some(page) = s.pages.right(s.page) {
                    s.page = page;
                }
            }
            Hit::Tab(page) => s.page = page,
            Hit::Preset(minutes) => s.timer.select(minutes),
            Hit::ToggleTimer => s.timer.toggle(Instant::now()),
            Hit::ResetTimer => s.timer.reset(),
            Hit::Copy(i) => {
                if let Some(clip) = s.history.items().get(i).cloned() {
                    s.copy_failed = match &clip {
                        Clip::Text(text) => crate::features::clipboard::copy(hwnd, text),
                        Clip::Image(image) => crate::features::clipboard::copy_image(hwnd, image),
                    }
                    .is_err();
                    s.copied = (!s.copy_failed).then_some(clip);
                    set_timer(hwnd, TIMER_FEEDBACK, 1500);
                }
            }
            Hit::ClearHistory => {
                s.history.clear();
                s.start = 0;
                s.copied = None;
            }
            Hit::File(i) => {
                if let Some(path) = s.shelf.items().get(i).map(|f| f.path.clone()) {
                    let now = Instant::now();
                    let double = s.last_file_click.take().is_some_and(|(at, last)| {
                        // SAFETY: GetDoubleClickTime has no preconditions.
                        last == path && now - at <= Duration::from_millis(u64::from(unsafe { GetDoubleClickTime() }))
                    });
                    s.selected = Some(path.clone());
                    if double {
                        crate::features::shortcut::open(&path);
                    } else {
                        s.last_file_click = Some((now, path.clone()));
                        s.copied_path = std::path::Path::new(&*path).is_dir();
                        let copied = if s.copied_path {
                            crate::features::clipboard::copy(hwnd, &path)
                        } else {
                            crate::features::clipboard::copy_file(hwnd, &path)
                        };
                        s.copy_failed = copied.is_err();
                        s.copied_file = (!s.copy_failed).then_some(path);
                        set_timer(hwnd, TIMER_FEEDBACK, 1500);
                    }
                }
            }
            Hit::RemoveFile(i) => {
                if let Some(path) = s.shelf.items().get(i).map(|f| f.path.clone()) {
                    s.shelf.remove(&path);
                    if s.selected.as_ref() == Some(&path) {
                        s.selected = None;
                    }
                }
            }
            Hit::ClearShelf => {
                s.shelf.clear();
                s.copied_file = None;
                s.selected = None;
            }
            Hit::Clock(_) => {}
        }
    });
    arm(hwnd);
}
pub fn arm(hwnd: HWND) {
    kill_timer(hwnd, TIMER_COUNTDOWN);
    kill_timer(hwnd, TIMER_ALERT);
    let s = state();
    for (id, deadline) in [(TIMER_COUNTDOWN, s.timer.deadline()), (TIMER_ALERT, s.alert.map(|a| a.0))] {
        if let Some(d) = deadline {
            set_timer(hwnd, id, notchee_core::clock::ms_until(d, Instant::now()));
        }
    }
}
pub fn timer(hwnd: HWND, id: usize) -> bool {
    if !matches!(id, TIMER_COUNTDOWN | TIMER_FEEDBACK | TIMER_ALERT) {
        return false;
    }
    kill_timer(hwnd, id);
    STATE.with(|s| {
        let mut s = s.borrow_mut();
        let now = Instant::now();
        match id {
            TIMER_COUNTDOWN => {
                if s.poll(now) {
                    // SAFETY: MessageBeep takes a plain value.
                    unsafe {
                        let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_OK);
                    }
                }
            }
            TIMER_ALERT => s.expire(now),
            _ => {
                s.copied = None;
                s.copied_file = None;
                s.copy_failed = false;
            }
        }
    });
    arm(hwnd);
    true
}
/// `SetTimer` rounds to milliseconds and may fire early; without slack the same second is redrawn.
pub fn tick_deadline(timer: &Countdown) -> Option<Instant> {
    timer.next_change(Instant::now()).map(|t| t + Duration::from_millis(4))
}
pub struct View<'a> {
    pub page: Page,
    pub state: &'a State,
    pub hover: Option<Hit>,
}

pub struct Tools;

impl crate::app::feature::Feature for Tools {
    fn start(&self, _: HWND, _: &notchee_core::settings::Settings) {
        use windows::Win32::Foundation::LRESULT;
        use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_BACK, VK_ESCAPE, VK_RETURN};
        use windows::Win32::UI::WindowsAndMessaging::{WA_INACTIVE, WM_ACTIVATE, WM_CHAR, WM_KEYDOWN};
        crate::app::router::on(WM_CHAR, |_, wparam, _| {
            if char::from_u32(wparam.0 as u32).is_some_and(type_digit) {
                crate::app::shell::with_scene(|s| s.tools_changed());
            }
            Some(LRESULT(0))
        });
        crate::app::router::on(WM_KEYDOWN, |hwnd, wparam, _| {
            let changed = match VIRTUAL_KEY(wparam.0 as u16) {
                VK_RETURN => {
                    commit(hwnd);
                    true
                }
                VK_ESCAPE => end_entry(hwnd, true),
                VK_BACK => erase(),
                _ => false,
            };
            if changed {
                crate::app::shell::with_scene(|s| s.tools_changed());
                crate::app::shell::apply_visibility(hwnd);
            }
            Some(LRESULT(0))
        });
        crate::app::router::on(WM_ACTIVATE, |hwnd, wparam, _| {
            if (wparam.0 & 0xFFFF) as u32 == WA_INACTIVE && end_entry(hwnd, false) {
                crate::app::shell::with_scene(|s| s.tools_changed());
            }
            None
        });
        for id in [TIMER_COUNTDOWN, TIMER_FEEDBACK, TIMER_ALERT] {
            crate::app::router::on_timer(id, |hwnd, id| {
                if timer(hwnd, id) {
                    crate::app::shell::with_scene(|s| s.tools_changed());
                    crate::app::shell::apply_visibility(hwnd);
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_drag_opens_shelf_and_leaving_without_drop_restores_the_page() {
        STATE.with(|s| s.borrow_mut().page = Page::Timer);
        begin_drop();
        begin_drop();
        assert_eq!(state().page, Page::Shelf);
        end_drop(None);
        assert_eq!(state().page, Page::Timer);
        assert!(state().dropping.is_none());
        begin_drop();
        end_drop(Some(vec!["a".into(), "b".into()]));
        let s = state();
        assert_eq!(s.page, Page::Shelf, "a drop stays on the shelf");
        assert_eq!(s.shelf.items().len(), 2);
        end_drop(Some(vec!["c".into()]));
        assert_eq!(state().shelf.items().len(), 2, "no drop without a drag");
        assert!(remove_file("a"));
        assert_eq!(state().shelf.items().len(), 1);
    }
    #[test]
    fn files_on_the_shelf_and_a_started_countdown_are_in_use() {
        assert!(!in_use());
        begin_drop();
        end_drop(Some(vec!["a".into()]));
        assert!(in_use());
        assert!(remove_file("a"));
        assert!(!in_use());
        let now = Instant::now();
        STATE.with(|s| s.borrow_mut().timer.toggle(now));
        assert!(in_use(), "running");
        STATE.with(|s| s.borrow_mut().timer.toggle(now + Duration::from_secs(5)));
        assert!(in_use(), "paused");
        STATE.with(|s| s.borrow_mut().timer.reset());
        assert!(!in_use());
    }
    #[test]
    fn hiding_a_page_stops_its_work_and_leaves_it() {
        let all = Page::ALL.map(|p| p.id().to_string());
        let hide = |ids: &[&str]| set_pages(Pages::new(&all, &ids.iter().map(|s| s.to_string()).collect::<Vec<_>>()));
        hide(&[]);
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.page = Page::Clipboard;
            s.alert = Some((Instant::now(), Page::System));
        });
        hide(&["system"]);
        assert_eq!(state().alert.map(|a| a.1), Some(Page::Media), "the alert does not return to a hidden page");
        assert_eq!(state().page, Page::Clipboard);
        STATE.with(|s| {
            let mut s = s.borrow_mut();
            s.history.push("a".into());
            s.shelf.add(vec!["a".into()]);
            s.timer.select(5);
            s.timer.toggle(Instant::now());
        });
        hide(&["clipboard", "shelf", "timer"]);
        let s = state();
        assert_eq!(s.page, Page::Media);
        assert!(s.history.items().is_empty() && s.shelf.items().is_empty() && !s.timer.running() && s.alert.is_none());
        assert_eq!(s.pages.right(Page::Media), Some(Page::System));
    }
    #[test]
    fn completion_opens_timer_once_and_restores_previous_page() {
        let now = Instant::now();
        let mut s = State { page: Page::Clipboard, ..Default::default() };
        s.timer.select_seconds(2);
        s.timer.toggle(now);
        assert!(!s.poll(now + Duration::from_secs(1)));
        assert!(s.poll(now + Duration::from_secs(2)));
        assert_eq!(s.page, Page::Timer);
        assert!(s.alert.is_some());
        assert!(!s.poll(now + Duration::from_secs(3)));
        s.expire(now + Duration::from_secs(9));
        assert!(s.alert.is_some());
        s.expire(now + Duration::from_secs(10));
        assert_eq!(s.page, Page::Clipboard);
        assert!(s.alert.is_none());
        assert!(s.timer.finished());
        s.expire(now + Duration::from_secs(11));
        assert_eq!(s.page, Page::Clipboard);
    }
}

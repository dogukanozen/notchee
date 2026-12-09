//! hands window messages and timers to the modules that asked for them, so adding a feature never touches the
//! window procedure.

use std::cell::RefCell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::WM_APP;

/// answers a message, or returns `None` to let the next handler and then the default procedure see it.
pub type Handler = fn(HWND, WPARAM, LPARAM) -> Option<LRESULT>;
pub type TimerHandler = fn(HWND, usize);

thread_local! {
    static MESSAGES: RefCell<Vec<(u32, Handler)>> = const { RefCell::new(Vec::new()) };
    static TIMERS: RefCell<Vec<(usize, TimerHandler)>> = const { RefCell::new(Vec::new()) };
}

/// several modules may share a system message; a private message belongs to one module, so a second claim means
/// two names hash to one number.
pub fn on(msg: u32, handler: Handler) {
    MESSAGES.with_borrow_mut(|m| {
        if msg >= WM_APP && m.iter().any(|(id, _)| *id == msg) {
            notchee_win::report!("[Shell] message {msg:#x} claimed twice; rename one of the two");
            debug_assert!(false, "message {msg:#x} claimed twice");
        }
        m.push((msg, handler));
    });
}

pub fn on_timer(id: usize, handler: TimerHandler) {
    TIMERS.with_borrow_mut(|t| {
        if t.iter().any(|(i, _)| *i == id) {
            notchee_win::report!("[Shell] timer {id:#x} claimed twice; rename one of the two");
            debug_assert!(false, "timer {id:#x} claimed twice");
        }
        t.push((id, handler));
    });
}

/// runs every handler for `msg` in registration order and returns the first answer; the list isn't borrowed
/// while a handler runs, since handlers send messages that come back here.
pub fn dispatch(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let mut answer = None;
    let mut from = 0;
    while let Some((at, handler)) =
        MESSAGES.with_borrow(|m| m[from..].iter().position(|(id, _)| *id == msg).map(|i| (from + i, m[from + i].1)))
    {
        from = at + 1;
        answer = answer.or(handler(hwnd, wparam, lparam));
    }
    answer
}

pub fn timer(hwnd: HWND, id: usize) -> bool {
    let handler = TIMERS.with_borrow(|t| t.iter().find(|(i, _)| *i == id).map(|(_, h)| *h));
    handler.inspect(|h| h(hwnd, id)).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{WM_SETTINGCHANGE, WM_TIMECHANGE};

    thread_local! {
        static CALLS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
    }

    fn calls() -> Vec<&'static str> {
        CALLS.take()
    }

    fn record(name: &'static str) {
        CALLS.with_borrow_mut(|c| c.push(name));
    }

    #[test]
    fn every_handler_runs_in_order_and_the_first_answer_wins() {
        on(WM_SETTINGCHANGE, |_, _, _| {
            record("a");
            None
        });
        on(WM_SETTINGCHANGE, |_, _, _| {
            record("b");
            Some(LRESULT(1))
        });
        on(WM_TIMECHANGE, |_, _, _| {
            record("other");
            None
        });
        on(WM_SETTINGCHANGE, |_, _, _| {
            record("c");
            Some(LRESULT(2))
        });
        assert_eq!(dispatch(HWND::default(), WM_SETTINGCHANGE, WPARAM(0), LPARAM(0)), Some(LRESULT(1)));
        assert_eq!(calls(), ["a", "b", "c"]);
        assert_eq!(dispatch(HWND::default(), WM_APP, WPARAM(0), LPARAM(0)), None);
        assert!(calls().is_empty());
    }

    #[test]
    fn a_handler_can_send_a_message_that_comes_back() {
        on(WM_SETTINGCHANGE, |hwnd, _, _| {
            record("outer");
            dispatch(hwnd, WM_TIMECHANGE, WPARAM(0), LPARAM(0))
        });
        on(WM_TIMECHANGE, |_, _, _| {
            record("inner");
            on(WM_TIMECHANGE, |_, _, _| None);
            Some(LRESULT(7))
        });
        assert_eq!(dispatch(HWND::default(), WM_SETTINGCHANGE, WPARAM(0), LPARAM(0)), Some(LRESULT(7)));
        assert_eq!(calls(), ["outer", "inner"]);
    }

    #[test]
    fn a_timer_reaches_only_its_handler() {
        on_timer(5, |_, id| {
            assert_eq!(id, 5);
            record("five");
        });
        assert!(timer(HWND::default(), 5));
        assert!(!timer(HWND::default(), 6));
        assert_eq!(calls(), ["five"]);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "claimed twice")]
    fn a_private_message_claimed_twice_is_caught() {
        on(WM_APP + 1, |_, _, _| None);
        on(WM_APP + 1, |_, _, _| None);
    }
}

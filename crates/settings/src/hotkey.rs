//! the hook runs in a `--record-hotkey` child process (in-process hooks got no events) that exits when stdin closes.

use std::io::{BufRead, BufReader, Read};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::thread;
use std::time::Duration;

use notchee_core::settings::{Hotkey, Key};
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::{CREATE_NO_WINDOW, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const CHILD_ARG: &str = "--record-hotkey";
const LIMIT: Duration = Duration::from_secs(30);

static CHILD: Mutex<Option<Child>> = Mutex::new(None);

/// `Err("cancel")` when interrupted; Backspace/Delete clears the hotkey (`Ok(None)`).
pub fn record() -> Result<Option<String>, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let mut child = Command::new(exe)
        .arg(CHILD_ARG)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW.0)
        .spawn()
        .map_err(|e| format!("recording failed to start: {e}"))?;
    let out = child.stdout.take().unwrap();
    *CHILD.lock().unwrap() = Some(child);
    let mut line = String::new();
    let _ = BufReader::new(out).read_line(&mut line);
    if let Some(mut c) = CHILD.lock().unwrap().take() {
        let _ = c.wait();
    }
    answer(&line)
}

/// the child's one line: `set <hotkey>`, `clear`, or anything else for cancel, including nothing at all.
fn answer(line: &str) -> Result<Option<String>, String> {
    match line.trim().split_once(' ').unwrap_or((line.trim(), "")) {
        ("set", h) => Ok(Some(h.to_string())),
        ("clear", _) => Ok(None),
        _ => Err("cancel".into()),
    }
}

pub fn cancel() {
    if let Some(c) = CHILD.lock().unwrap().as_mut() {
        let _ = c.kill();
    }
}

pub fn run_child() {
    thread::spawn(|| {
        let _ = std::io::stdin().read_to_end(&mut Vec::new());
        quit();
    });
    thread::spawn(|| {
        thread::sleep(LIMIT);
        quit();
    });
    let line = match hook() {
        Recorded::Set(h) => format!("set {h}"),
        Recorded::Clear => "clear".into(),
        Recorded::Cancel => "cancel".into(),
    };
    println!("{line}");
}

#[derive(Debug, PartialEq)]
enum Recorded {
    Set(Hotkey),
    Clear,
    Cancel,
}

struct State {
    ctrl: bool,
    alt: bool,
    shift: bool,
    win: bool,
    result: Option<Recorded>,
}

impl State {
    /// the first key pressed decides; modifiers are only remembered. a key without a modifier is ignored, so a
    /// shortcut can't take over plain typing.
    fn key(&mut self, vk: VIRTUAL_KEY, down: bool) {
        match vk {
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => self.ctrl = down,
            VK_LMENU | VK_RMENU | VK_MENU => self.alt = down,
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => self.shift = down,
            VK_LWIN | VK_RWIN => self.win = down,
            _ if down && self.result.is_none() => {
                let any = self.ctrl || self.alt || self.shift || self.win;
                self.result = match vk {
                    VK_ESCAPE => Some(Recorded::Cancel),
                    VK_BACK | VK_DELETE => Some(Recorded::Clear),
                    _ => key(vk.0).filter(|_| any).map(|key| {
                        Recorded::Set(Hotkey { ctrl: self.ctrl, alt: self.alt, shift: self.shift, win: self.win, key })
                    }),
                };
            }
            _ => {}
        }
    }

    /// done once decided and every modifier is up, so releasing them doesn't reach the window below.
    fn done(&self) -> bool {
        self.result.is_some() && !(self.ctrl || self.alt || self.shift || self.win)
    }
}

static STATE: Mutex<State> = Mutex::new(State { ctrl: false, alt: false, shift: false, win: false, result: None });
static THREAD: AtomicU32 = AtomicU32::new(0);

fn hook() -> Recorded {
    // SAFETY: the hook is installed and removed on this thread, which pumps the messages it needs.
    unsafe {
        THREAD.store(GetCurrentThreadId(), Ordering::SeqCst);
        let Ok(hook) = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), None, 0) else {
            return Recorded::Cancel;
        };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {}
        let _ = UnhookWindowsHookEx(hook);
    }
    STATE.lock().unwrap().result.take().unwrap_or(Recorded::Cancel)
}

fn quit() {
    let t = THREAD.load(Ordering::SeqCst);
    if t != 0 {
        // SAFETY: t is the id of the live hook thread and the message carries no pointers.
        let _ = unsafe { PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code < 0 {
        // SAFETY: the arguments are passed through unchanged as the hook contract requires.
        return unsafe { CallNextHookEx(None, code, w, l) };
    }
    // SAFETY: for WH_KEYBOARD_LL with code >= 0, l points to a KBDLLHOOKSTRUCT valid during the call.
    let vk = VIRTUAL_KEY(unsafe { (*(l.0 as *const KBDLLHOOKSTRUCT)).vkCode } as u16);
    let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    let mut s = STATE.lock().unwrap();
    s.key(vk, down);
    if s.done() {
        // SAFETY: low-level hook callbacks run on the installing thread, whose loop this ends.
        unsafe { PostQuitMessage(0) };
    }
    LRESULT(1)
}

fn key(vk: u16) -> Option<Key> {
    match vk {
        0x30..=0x39 | 0x41..=0x5A => Some(Key::Char(vk as u8 as char)),
        0x70..=0x87 => Some(Key::F((vk - 0x6F) as u8)),
        0x20 => Some(Key::Space),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_follow_core_rules() {
        assert_eq!(key(0x41), Some(Key::Char('A')));
        assert_eq!(key(0x39), Some(Key::Char('9')));
        assert_eq!(key(0x70), Some(Key::F(1)));
        assert_eq!(key(0x87), Some(Key::F(24)));
        assert_eq!(key(0x20), Some(Key::Space));
        assert_eq!(key(0x0D), None); // Enter
        assert_eq!(key(0xBA), None); // OEM key
    }

    fn state() -> State {
        State { ctrl: false, alt: false, shift: false, win: false, result: None }
    }

    fn press(s: &mut State, keys: &[VIRTUAL_KEY]) {
        for &vk in keys {
            s.key(vk, true);
        }
    }

    #[test]
    fn a_key_with_modifiers_is_recorded_once_they_are_released() {
        let mut s = state();
        press(&mut s, &[VK_LCONTROL, VK_RSHIFT, VIRTUAL_KEY(0x4B)]);
        let want = Hotkey { ctrl: true, alt: false, shift: true, win: false, key: Key::Char('K') };
        assert_eq!(s.result, Some(Recorded::Set(want)));
        assert!(!s.done(), "modifiers still held");
        s.key(VK_LCONTROL, false);
        s.key(VK_RSHIFT, false);
        assert!(s.done());
    }

    #[test]
    fn a_plain_key_is_ignored_and_the_first_decision_stays() {
        let mut s = state();
        press(&mut s, &[VIRTUAL_KEY(0x41)]);
        assert_eq!(s.result, None, "typing a letter alone sets nothing");
        press(&mut s, &[VK_LWIN, VK_F5, VIRTUAL_KEY(0x41)]);
        let want = Hotkey { ctrl: false, alt: false, shift: false, win: true, key: Key::F(5) };
        assert_eq!(s.result, Some(Recorded::Set(want)));
    }

    #[test]
    fn escape_cancels_and_backspace_or_delete_clears() {
        for (vk, want) in [(VK_ESCAPE, Recorded::Cancel), (VK_BACK, Recorded::Clear), (VK_DELETE, Recorded::Clear)] {
            let mut s = state();
            s.key(vk, true);
            assert_eq!(s.result, Some(want));
            assert!(s.done());
        }
    }

    #[test]
    fn a_key_coming_up_decides_nothing() {
        let mut s = state();
        press(&mut s, &[VK_LMENU]);
        s.key(VIRTUAL_KEY(0x51), false);
        assert_eq!(s.result, None);
    }

    #[test]
    fn the_child_answer_reads_back() {
        assert_eq!(answer("set Ctrl+Shift+K\r\n"), Ok(Some("Ctrl+Shift+K".into())));
        assert_eq!(answer("clear\n"), Ok(None));
        assert_eq!(answer("cancel\n"), Err("cancel".into()));
        assert_eq!(answer(""), Err("cancel".into()), "a child that died says nothing");
    }
}

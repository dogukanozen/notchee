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
    match vk {
        VK_LCONTROL | VK_RCONTROL | VK_CONTROL => s.ctrl = down,
        VK_LMENU | VK_RMENU | VK_MENU => s.alt = down,
        VK_LSHIFT | VK_RSHIFT | VK_SHIFT => s.shift = down,
        VK_LWIN | VK_RWIN => s.win = down,
        _ if down && s.result.is_none() => {
            let any = s.ctrl || s.alt || s.shift || s.win;
            s.result = match vk {
                VK_ESCAPE => Some(Recorded::Cancel),
                VK_BACK | VK_DELETE => Some(Recorded::Clear),
                _ => key(vk.0)
                    .filter(|_| any)
                    .map(|key| Recorded::Set(Hotkey { ctrl: s.ctrl, alt: s.alt, shift: s.shift, win: s.win, key })),
            };
        }
        _ => {}
    }
    if s.result.is_some() && !(s.ctrl || s.alt || s.shift || s.win) {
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
}

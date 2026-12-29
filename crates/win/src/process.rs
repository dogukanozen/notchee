//! what a running process is: its exe path, command line, the name its file gives itself and the ports it listens on.

use windows::Wdk::System::Threading::{NtQueryInformationProcess, ProcessCommandLineInformation};
use windows::Win32::Foundation::{CloseHandle, HWND, UNICODE_STRING};
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, MIB_TCPROW_OWNER_PID, MIB_TCPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_LISTENER,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId;
use windows::core::*;

const AF_INET: u32 = 2;

/// the process a window belongs to; none for a null or stale handle.
pub fn of_window(hwnd: HWND) -> Option<u32> {
    let mut pid = 0;
    // SAFETY: pid is a local the call fills, and a handle that is gone leaves it 0.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

pub fn path(pid: u32) -> Option<String> {
    // SAFETY: buf and len describe the same buffer and the process handle is closed before returning.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = CloseHandle(process);
        ok.then(|| String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// the ids of running processes whose exe file name starts with `prefix`, ignoring case.
pub fn find(prefix: &str) -> Vec<u32> {
    let prefix = prefix.to_ascii_lowercase();
    let mut found = Vec::new();
    // SAFETY: entry carries its dwSize and the snapshot handle is closed once after it opens.
    unsafe {
        let Ok(snap) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return found;
        };
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snap, &mut entry).is_ok();
        while more {
            let end = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            if String::from_utf16_lossy(&entry.szExeFile[..end]).to_ascii_lowercase().starts_with(&prefix) {
                found.push(entry.th32ProcessID);
            }
            more = Process32NextW(snap, &mut entry).is_ok();
        }
        let _ = CloseHandle(snap);
    }
    found
}

/// the command line another process of this user was started with.
pub fn command_line(pid: u32) -> Option<String> {
    // SAFETY: the buffer is u64-aligned for the UNICODE_STRING the call writes at its start, its Buffer points into
    // the same allocation for Length bytes, and the process handle is closed before returning.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut len = 0u32;
        let _ = NtQueryInformationProcess(process, ProcessCommandLineInformation, std::ptr::null_mut(), 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8).max(2)];
        let status = NtQueryInformationProcess(
            process,
            ProcessCommandLineInformation,
            buf.as_mut_ptr().cast(),
            (buf.len() * 8) as u32,
            &mut len,
        );
        let _ = CloseHandle(process);
        if status.is_err() {
            return None;
        }
        let s = &*buf.as_ptr().cast::<UNICODE_STRING>();
        if s.Buffer.is_null() {
            return None;
        }
        let chars = std::slice::from_raw_parts(s.Buffer.0, s.Length as usize / 2);
        Some(String::from_utf16_lossy(chars))
    }
}

/// the loopback ports a process listens on over IPv4.
pub fn loopback_ports(pid: u32) -> Vec<u16> {
    let mut size = 0u32;
    // SAFETY: the first call only reports the size; the second fills a u32-aligned buffer of that size, which holds
    // dwNumEntries rows after its count.
    unsafe {
        let _ = GetExtendedTcpTable(None, &mut size, false, AF_INET, TCP_TABLE_OWNER_PID_LISTENER, 0);
        let mut buf = vec![0u32; (size as usize).div_ceil(4)];
        if GetExtendedTcpTable(
            Some(buf.as_mut_ptr().cast()),
            &mut size,
            false,
            AF_INET,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        ) != 0
        {
            return Vec::new();
        }
        let table = buf.as_ptr().cast::<MIB_TCPTABLE_OWNER_PID>();
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).table).cast::<MIB_TCPROW_OWNER_PID>(),
            (*table).dwNumEntries as usize,
        );
        rows.iter()
            .filter(|r| r.dwOwningPid == pid && r.dwLocalAddr.to_ne_bytes() == [127, 0, 0, 1])
            .map(|r| u16::from_be(r.dwLocalPort as u16))
            .collect()
    }
}

/// the file description, e.g. `Google Chrome` for chrome.exe; the file name without `.exe` when it has none.
pub fn name(path: &str) -> String {
    description(path).unwrap_or_else(|| {
        let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
        file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file).to_owned()
    })
}

fn description(path: &str) -> Option<String> {
    let file = HSTRING::from(path);
    // SAFETY: data is sized by GetFileVersionInfoSizeW and every pointer VerQueryValueW returns points into it.
    unsafe {
        let size = GetFileVersionInfoSizeW(&file, None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&file, None, size, data.as_mut_ptr().cast()).ok()?;
        let mut ptr = std::ptr::null_mut();
        let mut len = 0u32;
        let lang = if VerQueryValueW(data.as_ptr().cast(), w!("\\VarFileInfo\\Translation"), &mut ptr, &mut len)
            .as_bool()
            && len >= 4
        {
            let pair = ptr.cast::<u16>();
            (pair.read_unaligned(), pair.add(1).read_unaligned())
        } else {
            (0x0409, 0x04B0)
        };
        let key = HSTRING::from(format!("\\StringFileInfo\\{:04x}{:04x}\\FileDescription", lang.0, lang.1));
        if !VerQueryValueW(data.as_ptr().cast(), &key, &mut ptr, &mut len).as_bool() || len == 0 {
            return None;
        }
        let text = std::slice::from_raw_parts(ptr.cast::<u16>(), len as usize);
        let end = text.iter().position(|&c| c == 0).unwrap_or(text.len());
        let s = String::from_utf16_lossy(&text[..end]).trim().to_owned();
        (!s.is_empty()).then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_come_from_the_file_or_its_name() {
        let explorer = std::env::var("WINDIR").unwrap() + "\\explorer.exe";
        assert!(!name(&explorer).is_empty() && name(&explorer) != "explorer", "{}", name(&explorer));
        assert_eq!(name("C:\\nowhere\\Spotify.exe"), "Spotify");
        assert!(path(std::process::id()).is_some_and(|p| p.to_ascii_lowercase().ends_with(".exe")));
    }

    #[test]
    fn a_process_reads_its_own_command_line_and_ports() {
        let me = std::process::id();
        let line = command_line(me).unwrap();
        assert!(line.contains(&std::env::args().next().unwrap()), "{line}");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        assert!(loopback_ports(me).contains(&port));
        let exe = path(me).unwrap();
        let file = exe.rsplit('\\').next().unwrap();
        assert!(find(&file[..4]).contains(&me));
    }
}

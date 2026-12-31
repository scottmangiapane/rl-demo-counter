//! Where Rocket League is on screen, and whether it is running and in front.
//! Reads only the window list and process list; never opens the game process,
//! so there is nothing for anti-cheat to object to.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Probe {
    pub running: bool,
    /// Set while the game is the foreground window.
    pub rect: Option<Rect>,
    /// Exclusive fullscreen: nothing can draw on top.
    pub exclusive: bool,
}

#[cfg(windows)]
pub fn probe() -> Probe {
    use windows_sys::Win32::{
        Foundation::{POINT, RECT},
        Graphics::Gdi::ClientToScreen,
        UI::{
            Shell::{SHQueryUserNotificationState, QUNS_RUNNING_D3D_FULL_SCREEN},
            WindowsAndMessaging::{GetClientRect, GetForegroundWindow, GetWindowThreadProcessId},
        },
    };

    let games = game_pids();
    if games.is_empty() {
        return Probe::default();
    }
    let mut out = Probe { running: true, ..Default::default() };
    // SAFETY: plain queries on a window handle; a stale handle makes them fail.
    unsafe {
        let window = GetForegroundWindow();
        let mut pid = 0;
        GetWindowThreadProcessId(window, &mut pid);
        if !games.contains(&pid) {
            return out;
        }
        let mut r: RECT = std::mem::zeroed();
        let mut origin = POINT { x: 0, y: 0 };
        if GetClientRect(window, &mut r) != 0 && ClientToScreen(window, &mut origin) != 0 && r.bottom > 0 {
            out.rect = Some(Rect { x: origin.x, y: origin.y, w: r.right, h: r.bottom });
        }
        let mut state = 0;
        out.exclusive = SHQueryUserNotificationState(&mut state) == 0 && state == QUNS_RUNNING_D3D_FULL_SCREEN;
    }
    out
}

#[cfg(windows)]
fn game_pids() -> Vec<u32> {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
        System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
        },
    };
    // SAFETY: standard snapshot walk; `dwSize` is set and the handle closed.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return Vec::new();
        }
        let mut p: PROCESSENTRY32W = std::mem::zeroed();
        p.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut found = Vec::new();
        let mut more = Process32FirstW(snapshot, &mut p) != 0;
        while more {
            let len = p.szExeFile.iter().position(|&c| c == 0).unwrap_or(p.szExeFile.len());
            if String::from_utf16_lossy(&p.szExeFile[..len]).eq_ignore_ascii_case("RocketLeague.exe") {
                found.push(p.th32ProcessID);
            }
            more = Process32NextW(snapshot, &mut p) != 0;
        }
        CloseHandle(snapshot);
        found
    }
}

/// Development stand-in: pretend the game fills a 16:9 window.
#[cfg(not(windows))]
pub fn probe() -> Probe {
    let rect = std::env::var("RL_DEMO_RECT").ok().and_then(|v| {
        let n: Vec<i32> = v.split(',').filter_map(|n| n.trim().parse().ok()).collect();
        (n.len() == 4).then(|| Rect { x: n[0], y: n[1], w: n[2], h: n[3] })
    });
    Probe { running: rect.is_some(), rect, exclusive: false }
}

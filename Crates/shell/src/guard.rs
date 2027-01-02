//! A second, tiny process that waits for the first one to end. However that happens, the
//! Windows taskbar comes back.
use smooth_platform::{taskbar, util};
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;

/// What a program that has panicked ends with.
pub const PANIC: u32 = 101;

fn spawn(how: &str, pid: u32) {
    if let Ok(exe) = std::env::current_exe() {
        // Its own process group, so closing a console does not take it along.
        let _ = Command::new(exe).args([how, &pid.to_string()]).creation_flags(CREATE_NEW_PROCESS_GROUP.0 | DETACHED_PROCESS.0).spawn();
    }
}
pub fn start() {
    spawn("--guard", std::process::id());
}
/// The guard is started by a process that ends at once. That way it belongs to nobody, and
/// "End process tree" in Task Manager does not reach it.
pub fn detach(pid: u32) {
    spawn("--watch", pid);
}

/// The guard itself.
pub fn watch(pid: u32) {
    let code = unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_TERMINATE, false, pid) else {
            return taskbar::restore();
        };
        // Holds almost nothing in memory while it waits.
        let _ = SetProcessWorkingSetSize(GetCurrentProcess(), usize::MAX, usize::MAX);
        let started = util::now();
        attend::until_gone(p);
        let mut code = 0;
        let _ = GetExitCodeProcess(p, &mut code);
        let _ = CloseHandle(p);
        (code, util::now() - started)
    };
    // The next copy may be there already. It looks after the taskbar itself.
    if !running() {
        smooth_platform::banners::restore();
        taskbar::restore();
    }
    let second = Duration::from_secs(1);
    std::thread::sleep(second * 2);
    taskbar::settle();
    // Come back after a crash, but not in circles, and not when somebody ended it on purpose.
    let (code, lived) = code;
    if (code == PANIC || code >= 0xC000_0000) && lived > 60 {
        if let Ok(exe) = std::env::current_exe() {
            let _ = Command::new(exe).spawn();
        }
        return;
    }
    // Explorer itself may be down, or just starting. Wait until there is a taskbar to give back,
    // unless another copy has taken over.
    for _ in 0..600 {
        if !taskbar::hidden() || running() {
            break;
        }
        std::thread::sleep(second);
        taskbar::restore();
        if !taskbar::hidden() {
            std::thread::sleep(second * 2);
            taskbar::settle();
        }
    }
}

/// What the guard offers while it waits: a notification-area icon and a way out. Both live here,
/// so they still work when Smooth itself does not.
mod attend {
    use crate::win::{call, Call};
    use smooth_core::i18n::tr;
    use smooth_platform::taskbar;
    use std::cell::Cell;
    use std::process::Command;
    use std::time::Duration;
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Foundation::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    const ICON: u32 = WM_APP + 1;
    const EMERGENCY: i32 = 1;
    const SETTINGS: usize = 1;
    const RESTART: usize = 2;
    const EXIT: usize = 3;
    const PLAY: usize = 4;
    const RESTORE: usize = 5;

    thread_local! {
        static MAIN: Cell<isize> = const { Cell::new(0) };
        static TASKBAR_CREATED: Cell<u32> = const { Cell::new(0) };
    }

    fn data(h: HWND) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: h, uID: 1, ..Default::default() }
    }
    unsafe fn add(h: HWND) {
        unsafe {
            let mut d = data(h);
            d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
            d.uCallbackMessage = ICON;
            // Number 1 is the icon the build script puts in.
            let own = GetModuleHandleW(None).ok().and_then(|m| LoadIconW(Some(m.into()), PCWSTR(1 as _)).ok());
            d.hIcon = own.or_else(|| LoadIconW(None, IDI_APPLICATION).ok()).unwrap_or_default();
            for (to, from) in d.szTip.iter_mut().zip("Snappy".encode_utf16()) {
                *to = from;
            }
            // Where there is one already, this changes nothing.
            let _ = Shell_NotifyIconW(NIM_ADD, &d);
        }
    }
    /// Ask nicely, and insist if there is no answer.
    fn end_smooth() {
        call(Call::Quit);
        let h = MAIN.get();
        unsafe {
            let p = HANDLE(h as *mut _);
            if WaitForSingleObject(p, 5000) != WAIT_OBJECT_0 {
                let _ = TerminateProcess(p, 0);
            }
        }
    }
    fn run_self(option: &str) {
        if let Ok(exe) = std::env::current_exe() {
            let _ = Command::new(exe).arg(option).spawn();
        }
    }
    unsafe fn menu(h: HWND) {
        unsafe {
            let Ok(m) = CreatePopupMenu() else { return };
            for (id, text) in
                [(SETTINGS, tr("Open Settings")), (RESTART, tr("Restart Snappy")), (PLAY, tr("Play Welcome Animation")), (RESTORE, tr("Restore Windows Taskbar")), (EXIT, tr("Exit Snappy"))]
            {
                let _ = AppendMenuW(m, MF_STRING, id, &HSTRING::from(text));
            }
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            // Without this the menu does not close on a click elsewhere.
            let _ = SetForegroundWindow(h);
            let chosen = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, None, h, None).0 as usize;
            let _ = DestroyMenu(m);
            match chosen {
                SETTINGS => {
                    call(Call::Show);
                }
                RESTART => run_self("--restart"),
                // A process of its own: it cannot take Smooth down, and there is only ever one.
                PLAY => run_self("--intro"),
                RESTORE => {
                    if call(Call::Restore).is_none() {
                        taskbar::give_back(Duration::from_secs(2));
                    }
                }
                EXIT => end_smooth(),
                _ => {}
            }
        }
    }
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe {
            match m {
                ICON => match l.0 as u32 & 0xFFFF {
                    WM_RBUTTONUP | WM_CONTEXTMENU => menu(h),
                    WM_LBUTTONDBLCLK => {
                        call(Call::Show);
                    }
                    _ => {}
                },
                // Signing out or shutting down: a second chance after Smooth's own.
                WM_ENDSESSION if w.0 != 0 => {
                    taskbar::give_back(Duration::from_secs(2));
                }
                _ if m == TASKBAR_CREATED.get() && m != 0 => add(h),
                _ => return DefWindowProcW(h, m, w, l),
            }
            LRESULT(0)
        }
    }
    /// Wait for that process to end.
    pub unsafe fn until_gone(p: HANDLE) {
        unsafe {
            MAIN.set(p.0 as isize);
            TASKBAR_CREATED.set(RegisterWindowMessageW(w!("TaskbarCreated")));
            let class = w!("SnappyGuard");
            let instance = GetModuleHandleW(None).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
            // A real window, not a message-only one: those hear no broadcasts.
            let window = CreateWindowExW(WS_EX_TOOLWINDOW, class, w!("Snappy guard"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance.into()), None).ok();
            // Ctrl+Alt+Shift+R: end Smooth at once, which brings everything back.
            let register = || RegisterHotKey(None, EMERGENCY, MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT, u32::from(b'R')).is_ok();
            let mut keys = register();
            if let Some(h) = window {
                add(h);
            }
            // Smooth may not have its tray ready yet, so the icon is offered again now and then.
            let mut offers = 0;
            loop {
                let wait = if offers < 5 { 2000 } else { INFINITE };
                let what = MsgWaitForMultipleObjects(Some(&[p]), false, wait, QS_ALLINPUT);
                if what == WAIT_OBJECT_0 || what == WAIT_FAILED {
                    break;
                }
                if what == WAIT_TIMEOUT {
                    offers += 1;
                    // An earlier guard may still have held the shortcut.
                    keys = keys || register();
                    if let Some(h) = window {
                        add(h);
                    }
                }
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    if msg.message == WM_HOTKEY && msg.wParam.0 as i32 == EMERGENCY {
                        // Ending with 0 also means: do not start it again.
                        let _ = TerminateProcess(p, 0);
                    } else {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
            }
            if keys {
                let _ = UnregisterHotKey(None, EMERGENCY);
            }
            if let Some(h) = window {
                let _ = Shell_NotifyIconW(NIM_DELETE, &data(h));
                let _ = DestroyWindow(h);
            }
        }
    }
}

/// Each data folder has its own instance.
fn name() -> HSTRING {
    let id = util::data_dir().to_string_lossy().to_lowercase().bytes().fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100_0000_01b3));
    HSTRING::from(format!("Local\\SnappyShell-{id:016x}"))
}
pub fn running() -> bool {
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name()).map(|m| CloseHandle(m)).is_ok() }
}
/// `true` when this is the only instance using this data folder.
pub fn alone() -> bool {
    unsafe {
        let Ok(m) = CreateMutexW(None, false, &name()) else { return false };
        // Kept open until the process ends, but not if it belongs to somebody else: it would outlive them.
        let ours = GetLastError() != ERROR_ALREADY_EXISTS;
        if !ours {
            let _ = CloseHandle(m);
        }
        ours
    }
}
/// Wait for a process to end, but not for longer than that.
pub fn ended(pid: u32, time: Duration) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let gone = WaitForSingleObject(p, time.as_millis() as u32) == WAIT_OBJECT_0;
        let _ = CloseHandle(p);
        gone
    }
}

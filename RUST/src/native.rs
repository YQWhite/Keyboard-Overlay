//! Alpha in the GL buffer alone does not make an HWND transparent to DWM.
//! glutin can disable a child window's transparency based on its GL config,
//! which skips winit's creation-time DWM setup. Install it on the actual HWND.
use std::{cell::Cell, ptr, sync::mpsc, thread::JoinHandle, time::Duration};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::{Dwm::*, Gdi::*},
    System::Threading::GetCurrentProcessId,
    UI::{Accessibility::*, Shell::*, WindowsAndMessaging::*},
};

const ALPHA_SUBCLASS: usize = 0x4B4C_414C;
const RESTORE_TOPMOST: u32 = WM_APP + 0x4B1;

thread_local! {
    // OUTOFCONTEXT events run on the installing window thread. Only one
    // desktop output exists; never access the app mutex from these callbacks.
    static TOPMOST_TARGET: Cell<HWND> = const { Cell::new(ptr::null_mut()) };
    static TOPMOST_PENDING: Cell<bool> = const { Cell::new(false) };
}

struct WindowState {
    alpha: bool,
    paced: bool,
    gate: crate::pacing::FrameGate,
    topmost: Option<TopmostGuard>,
}

pub fn ensure_desktop() -> Result<(), String> {
    install("Keyloom Desktop Overlay", true, true, true)
}

/// Called on eframe's window thread, once per frame, with no repeated DWM work.
/// The subclass belongs to the HWND, so recreation cannot inherit stale state.
pub fn ensure_alpha(title: &str) -> Result<(), String> {
    install(title, true, title != "Keyloom Background Service", false)
}
pub fn ensure_frame_limit(title: &str) -> Result<(), String> {
    install(title, false, true, false)
}
fn install(title: &str, alpha: bool, paced: bool, topmost: bool) -> Result<(), String> {
    let title: Vec<u16> = title.encode_utf16().chain(Some(0)).collect();
    unsafe {
        let hwnd = FindWindowW(ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return Ok(());
        }
        let mut process = 0;
        GetWindowThreadProcessId(hwnd, &mut process);
        if process != GetCurrentProcessId() {
            return Err("透明合成目标不属于当前程序".into());
        }
        let mut reference = 0;
        if GetWindowSubclass(hwnd, Some(alpha_proc), ALPHA_SUBCLASS, &mut reference) != 0 {
            return Ok(());
        }
        if alpha {
            apply_alpha(hwnd)?;
        }
        let state = Box::into_raw(Box::new(WindowState {
            alpha,
            paced,
            gate: crate::pacing::FrameGate::new(),
            topmost: if topmost {
                Some(TopmostGuard::install(hwnd)?)
            } else {
                None
            },
        }));
        if SetWindowSubclass(hwnd, Some(alpha_proc), ALPHA_SUBCLASS, state as usize) == 0 {
            drop(Box::from_raw(state));
            return Err(format!(
                "无法安装透明窗口回调：{}",
                std::io::Error::last_os_error()
            ));
        }
        if topmost {
            restore_topmost(hwnd);
        }
    }
    Ok(())
}

/// An event-driven z-order guard plus a slow fallback, independent of FPS and
/// root window visibility. All resources belong to this particular HWND.
struct TopmostGuard {
    hwnd: HWND,
    hooks: Vec<HWINEVENTHOOK>,
    stop: mpsc::Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl TopmostGuard {
    unsafe fn install(hwnd: HWND) -> Result<Self, String> {
        let (stop, wait) = mpsc::channel();
        let target = hwnd as usize;
        // WM_TIMER is synthesized only when the message queue is idle and
        // can starve during uncapped GPU rendering. Post a normal message
        // from a sleeping worker instead; do all HWND changes on the UI thread.
        let worker = std::thread::Builder::new()
            .name("keyloom-z-order".into())
            .spawn(move || {
                while wait.recv_timeout(Duration::from_millis(250))
                    == Err(mpsc::RecvTimeoutError::Timeout)
                {
                    unsafe { PostMessageW(target as HWND, RESTORE_TOPMOST, 0, 0) };
                }
            })
            .map_err(|error| format!("无法启动覆盖层置顶维护：{error}"))?;
        let mut guard = Self {
            hwnd,
            hooks: Vec::new(),
            stop,
            worker: Some(worker),
        };
        TOPMOST_TARGET.set(hwnd);
        TOPMOST_PENDING.set(false);
        for (first, last) in [
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_SYSTEM_DESKTOPSWITCH, EVENT_SYSTEM_DESKTOPSWITCH),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_REORDER),
        ] {
            let hook = unsafe {
                SetWinEventHook(
                    first,
                    last,
                    ptr::null_mut(),
                    Some(z_order_event),
                    0,
                    0,
                    WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
                )
            };
            // A restricted desktop may disallow a hook. The worker still
            // restores topmost when normal desktop access resumes.
            if !hook.is_null() {
                guard.hooks.push(hook);
            }
        }
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE as isize);
        }
        Ok(guard)
    }
}

impl Drop for TopmostGuard {
    fn drop(&mut self) {
        if TOPMOST_TARGET.get() == self.hwnd {
            TOPMOST_TARGET.set(ptr::null_mut());
            TOPMOST_PENDING.set(false);
        }
        unsafe {
            for hook in self.hooks.drain(..) {
                UnhookWinEvent(hook);
            }
        }
        // Wake immediately on shutdown; no lingering timer, thread or posts to
        // a destroyed/reused HWND when the output is toggled off.
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

unsafe extern "system" fn z_order_event(
    _hook: HWINEVENTHOOK,
    event: u32,
    _hwnd: HWND,
    object: i32,
    child: i32,
    _thread: u32,
    _time: u32,
) {
    // Z-order changes are reported on the desktop's OBJID_CLIENT rather
    // than on the moved window. Filtering those out misses topmost contention.
    if event >= EVENT_OBJECT_SHOW
        && (child != 0
            || (object != OBJID_WINDOW
                && !(event == EVENT_OBJECT_REORDER && object == OBJID_CLIENT)))
    {
        return;
    }
    // Coalesce bursts (e.g. fullscreen transitions). Posting also avoids
    // changing z-order inside another application's accessibility event.
    let target = TOPMOST_TARGET.get();
    if !target.is_null()
        && !TOPMOST_PENDING.replace(true)
        && unsafe { PostMessageW(target, RESTORE_TOPMOST, 0, 0) } == 0
    {
        TOPMOST_PENDING.set(false);
    }
}

unsafe fn restore_topmost(hwnd: HWND) {
    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return;
        }
        let mut bounds: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut bounds) == 0 {
            return;
        }
        let mut raise = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOPMOST as isize == 0;
        let mut above = GetWindow(hwnd, GW_HWNDPREV);
        // Bound traversal because foreign windows may be reordered/destroyed
        // concurrently. Skip other monitors, minimized and cloaked windows.
        for _ in 0..256 {
            if raise || above.is_null() {
                break;
            }
            if IsWindowVisible(above) != 0 && IsIconic(above) == 0 {
                let mut rect: RECT = std::mem::zeroed();
                let mut cloaked: u32 = 0;
                let _ = DwmGetWindowAttribute(
                    above,
                    DWMWA_CLOAKED as u32,
                    (&mut cloaked as *mut u32).cast(),
                    std::mem::size_of::<u32>() as u32,
                );
                if cloaked == 0
                    && GetWindowRect(above, &mut rect) != 0
                    && rect.left < bounds.right
                    && rect.right > bounds.left
                    && rect.top < bounds.bottom
                    && rect.bottom > bounds.top
                {
                    raise = true;
                }
            }
            above = GetWindow(above, GW_HWNDPREV);
        }
        if raise {
            SetWindowPos(
                hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
            );
        }
    }
}

unsafe fn apply_alpha(hwnd: HWND) -> Result<(), String> {
    // On Windows 10/11 this enables per-pixel composition, with no blur or tint.
    let region = unsafe { CreateRectRgn(0, 0, -1, -1) };
    if region.is_null() {
        return Err(format!(
            "无法创建透明区域：{}",
            std::io::Error::last_os_error()
        ));
    }
    let blur = DWM_BLURBEHIND {
        dwFlags: DWM_BB_ENABLE | DWM_BB_BLURREGION,
        fEnable: 1,
        hRgnBlur: region,
        fTransitionOnMaximized: 0,
    };
    let result = unsafe { DwmEnableBlurBehindWindow(hwnd, &blur) };
    unsafe { DeleteObject(region) };
    if result < 0 {
        Err(format!("无法启用桌面透明合成（DWM 0x{result:08X}）"))
    } else {
        Ok(())
    }
}

unsafe extern "system" fn alpha_proc(
    hwnd: HWND,
    message: u32,
    wp: WPARAM,
    lp: LPARAM,
    id: usize,
    reference: usize,
) -> LRESULT {
    // SetWindowPos/DefSubclassProc can synchronously reenter this procedure.
    // Keep state borrows local and release them before invoking Win32.
    let state = reference as *mut WindowState;
    match message {
        WM_PAINT
            if unsafe { (*state).paced }
                && !unsafe { &mut (*state).gate }
                    .admit(std::time::Instant::now(), crate::pacing::limit()) =>
        {
            // Suppress unsolicited animation/parent paints before eframe performs
            // GPU work. The common high-resolution clock supplies the next tick.
            unsafe {
                ValidateRect(hwnd, ptr::null());
            }
            return 0;
        }
        WM_DWMCOMPOSITIONCHANGED | WM_THEMECHANGED => {
            if unsafe { (*state).alpha } {
                let _ = unsafe { apply_alpha(hwnd) };
            }
        }
        WM_WINDOWPOSCHANGING if unsafe { (*state).topmost.is_some() } && lp != 0 => {
            let position = unsafe { &mut *(lp as *mut WINDOWPOS) };
            position.flags |= SWP_NOACTIVATE;
            if position.flags & SWP_NOZORDER == 0 {
                position.hwndInsertAfter = HWND_TOPMOST;
            }
        }
        RESTORE_TOPMOST if unsafe { (*state).topmost.is_some() } => {
            TOPMOST_PENDING.set(false);
            unsafe { restore_topmost(hwnd) };
            return 0;
        }
        WM_NCDESTROY => {
            unsafe { RemoveWindowSubclass(hwnd, Some(alpha_proc), id) };
            unsafe {
                drop(Box::from_raw(reference as *mut WindowState));
            }
        }
        _ => {}
    }
    unsafe { DefSubclassProc(hwnd, message, wp, lp) }
}

use crate::model::{key_code, key_name};
use crossbeam_channel::{Receiver, Sender, bounded};
use std::{
    cell::RefCell,
    collections::HashSet,
    ptr,
    sync::{
        Arc, OnceLock, RwLock,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::JoinHandle,
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::*},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Desktop,
    Obs,
    Show,
}
pub enum InputEvent {
    Key {
        key: String,
        down: bool,
        at: Instant,
    },
    Action(Action),
    Status(String),
    Warning(String),
}
struct HookState {
    tx: Sender<InputEvent>,
    ctx: egui::Context,
    allowed: Arc<RwLock<HashSet<String>>>,
    capture: Arc<AtomicBool>,
}
static HOOK: OnceLock<HookState> = OnceLock::new();
static DRIVER: OnceLock<Arc<DriverSignal>> = OnceLock::new();
thread_local! { static PHYSICAL: RefCell<HashSet<u32>> = RefCell::new(HashSet::new()); }

fn emit(vk: u32, down: bool) {
    let Some(state) = HOOK.get() else {
        return;
    };
    let Some(key) = key_name(vk) else {
        return;
    };
    let changed = PHYSICAL.with(|keys| {
        let mut keys = keys.borrow_mut();
        if down {
            keys.insert(vk)
        } else {
            let removed = keys.remove(&vk);
            removed
                && !keys
                    .iter()
                    .any(|code| key_name(*code).as_deref() == Some(key.as_str()))
        }
    });
    if !changed {
        return;
    }
    if !state.capture.load(Ordering::Relaxed)
        && !state.allowed.read().is_ok_and(|keys| keys.contains(&key))
    {
        return;
    }
    let _ = state.tx.try_send(InputEvent::Key {
        key,
        down,
        at: Instant::now(),
    });
    wake(&state.ctx);
}
unsafe extern "system" fn keyboard_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let event = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
        match w as u32 {
            WM_KEYDOWN | WM_SYSKEYDOWN => emit(event.vkCode, true),
            WM_KEYUP | WM_SYSKEYUP => emit(event.vkCode, false),
            _ => {}
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, w, l) }
}
unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let event = unsafe { &*(l as *const MSLLHOOKSTRUCT) };
        let key = match w as u32 {
            WM_LBUTTONDOWN => Some((1, true)),
            WM_LBUTTONUP => Some((1, false)),
            WM_RBUTTONDOWN => Some((2, true)),
            WM_RBUTTONUP => Some((2, false)),
            WM_MBUTTONDOWN => Some((4, true)),
            WM_MBUTTONUP => Some((4, false)),
            WM_XBUTTONDOWN | WM_XBUTTONUP => Some((
                if event.mouseData >> 16 == 1 { 5 } else { 6 },
                w as u32 == WM_XBUTTONDOWN,
            )),
            _ => None,
        };
        if let Some((vk, down)) = key {
            emit(vk, down);
        }
    }
    unsafe { CallNextHookEx(ptr::null_mut(), code, w, l) }
}

pub struct Input {
    pub rx: Receiver<InputEvent>,
    pub capture: Arc<AtomicBool>,
    allowed: Arc<RwLock<HashSet<String>>>,
    thread_id: Arc<AtomicU32>,
    stopping: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}
impl Input {
    pub fn start(ctx: egui::Context) -> Self {
        let (tx, rx) = bounded(2048);
        let capture = Arc::new(AtomicBool::new(false));
        let allowed = Arc::new(RwLock::new(HashSet::new()));
        let thread_id = Arc::new(AtomicU32::new(0));
        let stopping = Arc::new(AtomicBool::new(false));
        let thread_stopping = stopping.clone();
        let state = HookState {
            tx: tx.clone(),
            ctx: ctx.clone(),
            allowed: allowed.clone(),
            capture: capture.clone(),
        };
        let _ = HOOK.set(state);
        let tid = thread_id.clone();
        let join = std::thread::spawn(move || unsafe {
            // Create the message queue before publishing its ID, so shutdown cannot race startup.
            let mut message: MSG = std::mem::zeroed();
            PeekMessageW(&mut message, ptr::null_mut(), 0, 0, PM_NOREMOVE);
            tid.store(GetCurrentThreadId(), Ordering::Release);
            let module = GetModuleHandleW(ptr::null());
            let keyboard = SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), module, 0);
            let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), module, 0);
            if keyboard.is_null() || mouse.is_null() {
                let _ = tx.send(InputEvent::Status(format!(
                    "全局输入监听安装失败（Windows {}）",
                    GetLastError()
                )));
            } else {
                let _ = tx.send(InputEvent::Status("全局键盘与鼠标监听就绪".into()));
            }
            for (id, vk) in [(1, b'K'), (2, b'O'), (3, b'M')] {
                if RegisterHotKey(
                    ptr::null_mut(),
                    id,
                    MOD_CONTROL | MOD_ALT | MOD_NOREPEAT,
                    vk as u32,
                ) == 0
                {
                    let _ = tx.send(InputEvent::Warning(format!(
                        "Ctrl+Alt+{} 注册失败（Windows {}）；请使用窗口或托盘操作。",
                        vk as char,
                        GetLastError()
                    )));
                }
            }
            ctx.request_repaint();
            while !thread_stopping.load(Ordering::Acquire)
                && GetMessageW(&mut message, ptr::null_mut(), 0, 0) > 0
            {
                if message.message == WM_HOTKEY {
                    let action = match message.wParam {
                        1 => Action::Desktop,
                        2 => Action::Obs,
                        _ => Action::Show,
                    };
                    let _ = tx.try_send(InputEvent::Action(action));
                    wake(&ctx);
                }
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
            for id in 1..=3 {
                UnregisterHotKey(ptr::null_mut(), id);
            }
            if !keyboard.is_null() {
                UnhookWindowsHookEx(keyboard);
            }
            if !mouse.is_null() {
                UnhookWindowsHookEx(mouse);
            }
        });
        Self {
            rx,
            capture,
            allowed,
            thread_id,
            stopping,
            join: Some(join),
        }
    }
    pub fn set_keys<'a>(&self, keys: impl Iterator<Item = &'a str>) {
        if let Ok(mut allowed) = self.allowed.write() {
            *allowed = keys.map(str::to_string).collect();
        }
    }
    pub fn is_pressed(key: &str) -> bool {
        key_code(key).is_some_and(|vk| unsafe { GetAsyncKeyState(vk as i32) < 0 })
    }
}
impl Drop for Input {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let id = self.thread_id.load(Ordering::Acquire);
        if id != 0 {
            unsafe {
                PostThreadMessageW(id, WM_QUIT, 0, 0);
            }
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

#[derive(Clone, Debug)]
pub struct Monitor {
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub scale: f32,
    pub refresh_hz: u32,
}
unsafe extern "system" fn monitor_callback(
    handle: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> BOOL {
    let monitors = unsafe { &mut *(data as *mut Vec<Monitor>) };
    let mut info: MONITORINFOEXW = unsafe { std::mem::zeroed() };
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if unsafe { GetMonitorInfoW(handle, &mut info as *mut _ as *mut MONITORINFO) } != 0 {
        let r = info.monitorInfo.rcMonitor;
        let name = String::from_utf16_lossy(&info.szDevice)
            .trim_end_matches('\0')
            .to_string();
        // winit uses logical window geometry. Query per-monitor DPI, including monitors at negative coordinates.
        let mut dx = 96u32;
        let mut dy = 96u32;
        unsafe {
            GetDpiForMonitor(handle, 0, &mut dx, &mut dy);
        }
        let scale = dx as f32 / 96.0;
        let mut mode: DEVMODEW = unsafe { std::mem::zeroed() };
        mode.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        let refresh_hz = if unsafe {
            EnumDisplaySettingsW(info.szDevice.as_ptr(), ENUM_CURRENT_SETTINGS, &mut mode)
        } != 0
            && mode.dmDisplayFrequency > 1
        {
            mode.dmDisplayFrequency
        } else {
            60
        };
        let monitor = Monitor {
            name,
            x: r.left as f32 / scale,
            y: r.top as f32 / scale,
            width: (r.right - r.left) as f32 / scale,
            height: (r.bottom - r.top) as f32 / scale,
            scale,
            refresh_hz,
        };
        if info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0 {
            monitors.insert(0, monitor);
        } else {
            monitors.push(monitor);
        }
    }
    1
}
#[link(name = "shcore")]
unsafe extern "system" {
    fn GetDpiForMonitor(monitor: HMONITOR, kind: i32, x: *mut u32, y: *mut u32) -> i32;
}
pub fn monitors() -> Vec<Monitor> {
    let mut monitors = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(monitor_callback),
            &mut monitors as *mut _ as LPARAM,
        );
    }
    if monitors.is_empty() {
        monitors.push(Monitor {
            name: "主显示器".into(),
            x: 0.0,
            y: 0.0,
            width: 1920.0,
            height: 1080.0,
            scale: 1.0,
            refresh_hz: 60,
        });
    }
    monitors
}

pub fn service_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("keyloom-background-service")
}

/// The service viewport keeps input and output updates independent of the main window.
pub fn wake(ctx: &egui::Context) {
    ctx.request_repaint();
    ctx.request_repaint_of(service_id());
    wake_clock();
}
pub fn wake_clock() {
    if let Some(driver) = DRIVER.get() {
        unsafe {
            SetEvent(driver.event as HANDLE);
        }
    }
}

pub fn main_is_visible() -> bool {
    let title: Vec<u16> = "Keyloom 键流\0".encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(ptr::null(), title.as_ptr());
        !hwnd.is_null() && IsWindowVisible(hwnd) != 0 && IsIconic(hwnd) == 0
    }
}

pub struct RepaintDriver {
    signal: Arc<DriverSignal>,
    join: Option<JoinHandle<()>>,
    pub fps: Arc<AtomicU32>,
}
struct DriverSignal {
    event: usize,
    stopping: AtomicBool,
}
impl Drop for DriverSignal {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.event as HANDLE);
        }
    }
}
impl RepaintDriver {
    pub fn start() -> Self {
        let signal = Arc::new(DriverSignal {
            event: unsafe { CreateEventW(ptr::null(), 0, 0, ptr::null()) } as usize,
            stopping: AtomicBool::new(false),
        });
        assert_ne!(signal.event, 0, "create repaint wake event");
        let _ = DRIVER.set(signal.clone());
        let fps = Arc::new(AtomicU32::new(1));
        let rate = fps.clone();
        let wake = signal.clone();
        let join = std::thread::spawn(move || {
            let mut timer = unsafe {
                CreateWaitableTimerExW(
                    ptr::null(),
                    ptr::null(),
                    CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                    TIMER_ALL_ACCESS,
                )
            };
            if timer.is_null() {
                timer = unsafe {
                    CreateWaitableTimerExW(ptr::null(), ptr::null(), 0, TIMER_ALL_ACCESS)
                };
            }
            let mut deadline = Instant::now();
            let titles: Vec<Vec<u16>> = [
                "Keyloom Background Service",
                "Keyloom Desktop Overlay",
                "Keyloom OBS Output",
            ]
            .into_iter()
            .map(|s| s.encode_utf16().chain(Some(0)).collect())
            .collect();
            loop {
                if wake.stopping.load(Ordering::Acquire) {
                    break;
                }
                for title in &titles {
                    unsafe {
                        let hwnd = FindWindowW(ptr::null(), title.as_ptr());
                        if !hwnd.is_null() {
                            PostMessageW(hwnd, WM_PAINT, 0, 0);
                        }
                    }
                }
                // Uncapped outputs request their own next frame. Keep only the
                // service viewport on a modest clock, avoiding a busy polling loop.
                let target = rate.load(Ordering::Relaxed);
                let interval = std::time::Duration::from_secs_f64(
                    1.0 / if target == 0 { 60 } else { target } as f64,
                );
                deadline = crate::pacing::next_deadline(deadline, Instant::now(), interval);
                let wait = deadline.saturating_duration_since(Instant::now());
                if timer.is_null() {
                    if unsafe {
                        WaitForSingleObject(wake.event as HANDLE, wait.as_millis().max(1) as u32)
                    } == WAIT_OBJECT_0
                    {
                        deadline = Instant::now();
                    }
                } else {
                    let due = -(wait.as_nanos().div_ceil(100).max(1) as i64);
                    unsafe {
                        SetWaitableTimer(timer, &due, 0, None, ptr::null(), 0);
                        if WaitForMultipleObjects(
                            2,
                            [wake.event as HANDLE, timer].as_ptr(),
                            0,
                            INFINITE,
                        ) == WAIT_OBJECT_0
                        {
                            deadline = Instant::now();
                        }
                    }
                }
            }
            if !timer.is_null() {
                unsafe {
                    CloseHandle(timer);
                }
            }
        });
        Self {
            signal,
            join: Some(join),
            fps,
        }
    }
}
impl Drop for RepaintDriver {
    fn drop(&mut self) {
        self.signal.stopping.store(true, Ordering::Release);
        unsafe {
            SetEvent(self.signal.event as HANDLE);
        }
        if let Some(join) = self.join.take() {
            let _ = join.join();
        }
    }
}

pub struct SingleInstance(HANDLE);
impl SingleInstance {
    pub fn acquire() -> Option<Self> {
        let name: Vec<u16> = "Local\\Keyloom.Native.1\0".encode_utf16().collect();
        let handle = unsafe { CreateMutexW(ptr::null(), 0, name.as_ptr()) };
        if handle.is_null() {
            return Some(Self(handle));
        }
        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            let title: Vec<u16> = "Keyloom 键流\0".encode_utf16().collect();
            unsafe {
                let hwnd = FindWindowW(ptr::null(), title.as_ptr());
                if !hwnd.is_null() {
                    ShowWindow(hwnd, SW_SHOW);
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }
                CloseHandle(handle);
            }
            None
        } else {
            Some(Self(handle))
        }
    }
}
impl Drop for SingleInstance {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

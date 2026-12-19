use crossbeam_channel::{Receiver, Sender, unbounded};
use std::ptr;
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::GetModuleHandleW,
    UI::{Shell::*, WindowsAndMessaging::*},
};

pub enum Command {
    Show,
    Desktop,
    Obs,
    Quit,
}
const SHOW: u32 = 101;
const DESKTOP: u32 = 102;
const OBS: u32 = 103;
const QUIT: u32 = 104;
const CALLBACK: u32 = WM_APP + 20;

struct State {
    menu: HMENU,
    icon: HICON,
    tx: Sender<Command>,
    ctx: egui::Context,
    restart: u32,
}
pub struct Tray {
    hwnd: usize,
    menu: usize,
    pub rx: Receiver<Command>,
}
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

fn notify_data(hwnd: HWND, icon: HICON) -> NOTIFYICONDATAW {
    let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = 1;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = CALLBACK;
    data.hIcon = icon;
    let tip = wide("Keyloom 键流 · 原生按键显示");
    data.szTip[..tip.len()].copy_from_slice(&tip);
    data
}
unsafe extern "system" fn procedure(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if message == WM_NCCREATE {
        let create = unsafe { &*(l as *const CREATESTRUCTW) };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
    }
    let state = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut State };
    if !state.is_null() {
        let state = unsafe { &mut *state };
        let command = if message == CALLBACK {
            match l as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => Some(SHOW),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    let mut point: POINT = unsafe { std::mem::zeroed() };
                    unsafe {
                        GetCursorPos(&mut point);
                        SetForegroundWindow(hwnd);
                        let id = TrackPopupMenu(
                            state.menu,
                            TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN,
                            point.x,
                            point.y,
                            0,
                            hwnd,
                            ptr::null(),
                        ) as u32;
                        PostMessageW(hwnd, WM_NULL, 0, 0);
                        Some(id)
                    }
                }
                _ => None,
            }
        } else if message == WM_COMMAND {
            Some((w & 0xffff) as u32)
        } else {
            None
        };
        if let Some(id) = command {
            let command = match id {
                SHOW => Some(Command::Show),
                DESKTOP => Some(Command::Desktop),
                OBS => Some(Command::Obs),
                QUIT => Some(Command::Quit),
                _ => None,
            };
            if let Some(command) = command {
                let _ = state.tx.send(command);
                crate::input::wake(&state.ctx);
            }
        }
        if message == state.restart {
            let data = notify_data(hwnd, state.icon);
            unsafe {
                Shell_NotifyIconW(NIM_ADD, &data);
            }
        }
    }
    if message == WM_NCDESTROY && !state.is_null() {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
            drop(Box::from_raw(state));
        }
    }
    unsafe { DefWindowProcW(hwnd, message, w, l) }
}
impl Tray {
    pub fn new(ctx: egui::Context, desktop: bool, obs: bool) -> Result<Self, String> {
        unsafe {
            let instance = GetModuleHandleW(ptr::null());
            let class = wide("KeyloomTrayWindow");
            let wc = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&wc);
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return Err(format!("创建托盘菜单失败：{}", GetLastError()));
            }
            for (id, name) in [
                (SHOW, "打开 Keyloom 键流\tCtrl+Alt+M"),
                (DESKTOP, "桌面原生覆盖\tCtrl+Alt+K"),
                (OBS, "OBS 原生输出\tCtrl+Alt+O"),
                (QUIT, "退出 Keyloom"),
            ] {
                if id == DESKTOP || id == QUIT {
                    AppendMenuW(menu, MF_SEPARATOR, 0, ptr::null());
                }
                AppendMenuW(menu, MF_STRING, id as usize, wide(name).as_ptr());
            }
            // MAKEINTRESOURCEW(1): an integer resource ID, not a dereferenced pointer.
            let icon = LoadIconW(instance, std::ptr::without_provenance(1));
            let icon = if icon.is_null() {
                LoadIconW(ptr::null_mut(), IDI_APPLICATION)
            } else {
                icon
            };
            let (tx, rx) = unbounded();
            let state = Box::new(State {
                menu,
                icon,
                tx,
                ctx,
                restart: RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()),
            });
            let state = Box::into_raw(state);
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                class.as_ptr(),
                wide("Keyloom Tray").as_ptr(),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                ptr::null_mut(),
                ptr::null_mut(),
                instance,
                state as *const _,
            );
            if hwnd.is_null() {
                let error = GetLastError();
                drop(Box::from_raw(state));
                DestroyMenu(menu);
                return Err(format!("创建托盘消息窗口失败：{error}"));
            }
            let data = notify_data(hwnd, icon);
            if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
                let error = GetLastError();
                DestroyWindow(hwnd);
                DestroyMenu(menu);
                return Err(format!("Windows 通知区域拒绝图标：{error}"));
            }
            let tray = Self {
                hwnd: hwnd as usize,
                menu: menu as usize,
                rx,
            };
            tray.sync(desktop, obs);
            Ok(tray)
        }
    }
    pub fn sync(&self, desktop: bool, obs: bool) {
        unsafe {
            CheckMenuItem(
                self.menu as HMENU,
                DESKTOP,
                MF_BYCOMMAND | if desktop { MF_CHECKED } else { MF_UNCHECKED },
            );
            CheckMenuItem(
                self.menu as HMENU,
                OBS,
                MF_BYCOMMAND | if obs { MF_CHECKED } else { MF_UNCHECKED },
            );
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let data = notify_data(self.hwnd as HWND, ptr::null_mut());
            Shell_NotifyIconW(NIM_DELETE, &data);
            DestroyWindow(self.hwnd as HWND);
            DestroyMenu(self.menu as HMENU);
        }
    }
}

"""Test real desktop alpha, click-through, HWND recreation and held input.

Uses a controlled blue underlay and an isolated temporary config. Captures only
the test underlay, never the user's desktop. Requires an interactive desktop.
"""
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import time
import zlib

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'artifacts'
OUT.mkdir(exist_ok=True)
user = c.WinDLL('user32', use_last_error=True)
gdi = c.WinDLL('gdi32', use_last_error=True)
dwm = c.WinDLL('dwmapi', use_last_error=True)

def api(lib, name, result, *args):
    function = getattr(lib, name)
    function.restype = result
    function.argtypes = args
    return function

api(user, 'SetProcessDpiAwarenessContext', w.BOOL, c.c_void_p)(c.c_void_p(-4))
PROC = c.WINFUNCTYPE(w.LPARAM, w.HWND, w.UINT, w.WPARAM, w.LPARAM)

class WNDCLASS(c.Structure):
    _fields_ = [('style', w.UINT), ('proc', PROC), ('class_extra', c.c_int), ('window_extra', c.c_int),
               ('instance', w.HINSTANCE), ('icon', w.HICON), ('cursor', w.HANDLE), ('brush', w.HBRUSH),
               ('menu', w.LPCWSTR), ('name', w.LPCWSTR)]

class MOUSEINPUT(c.Structure):
    _fields_ = [('dx', w.LONG), ('dy', w.LONG), ('data', w.DWORD), ('flags', w.DWORD),
               ('time', w.DWORD), ('extra', c.c_size_t)]

class KEYBDINPUT(c.Structure):
    _fields_ = [('key', w.WORD), ('scan', w.WORD), ('flags', w.DWORD), ('time', w.DWORD), ('extra', c.c_size_t)]

class INPUTDATA(c.Union):
    _fields_ = [('mouse', MOUSEINPUT), ('keyboard', KEYBDINPUT)]

class INPUT(c.Structure):
    _fields_ = [('type', w.DWORD), ('data', INPUTDATA)]

class BLUR(c.Structure):
    _fields_ = [('flags', w.DWORD), ('enable', w.BOOL), ('region', w.HRGN), ('transition', w.BOOL)]

api(user, 'CreateWindowExW', w.HWND, w.DWORD, w.LPCWSTR, w.LPCWSTR, w.DWORD,
    c.c_int, c.c_int, c.c_int, c.c_int, w.HWND, w.HMENU, w.HINSTANCE, c.c_void_p)
api(user, 'RegisterClassW', w.ATOM, c.POINTER(WNDCLASS))
api(user, 'DefWindowProcW', w.LPARAM, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
api(user, 'FindWindowW', w.HWND, w.LPCWSTR, w.LPCWSTR)
api(user, 'GetWindowThreadProcessId', w.DWORD, w.HWND, c.POINTER(w.DWORD))
api(user, 'SetWindowPos', w.BOOL, w.HWND, w.HWND, c.c_int, c.c_int, c.c_int, c.c_int, w.UINT)
api(user, 'UpdateWindow', w.BOOL, w.HWND)
api(user, 'DestroyWindow', w.BOOL, w.HWND)
api(user, 'GetDC', w.HDC, w.HWND)
api(user, 'ReleaseDC', c.c_int, w.HWND, w.HDC)
api(user, 'PostMessageW', w.BOOL, w.HWND, w.UINT, w.WPARAM, w.LPARAM)
api(user, 'IsWindowVisible', w.BOOL, w.HWND)
api(user, 'SetForegroundWindow', w.BOOL, w.HWND)
api(user, 'GetForegroundWindow', w.HWND)
api(user, 'GetWindowRect', w.BOOL, w.HWND, c.POINTER(w.RECT))
api(user, 'GetCursorPos', w.BOOL, c.POINTER(w.POINT))
api(user, 'SetCursorPos', w.BOOL, c.c_int, c.c_int)
api(user, 'SendInput', w.UINT, w.UINT, c.POINTER(INPUT), c.c_int)
api(user, 'GetAsyncKeyState', c.c_short, c.c_int)
api(user, 'PeekMessageW', w.BOOL, c.POINTER(w.MSG), w.HWND, w.UINT, w.UINT, w.UINT)
api(user, 'TranslateMessage', w.BOOL, c.POINTER(w.MSG))
api(user, 'DispatchMessageW', w.LPARAM, c.POINTER(w.MSG))
api(gdi, 'GetPixel', w.DWORD, w.HDC, c.c_int, c.c_int)
api(gdi, 'CreateSolidBrush', w.HBRUSH, w.DWORD)
api(gdi, 'DeleteObject', w.BOOL, w.HGDIOBJ)
api(gdi, 'CreateCompatibleDC', w.HDC, w.HDC)
api(gdi, 'DeleteDC', w.BOOL, w.HDC)
api(gdi, 'CreateDIBSection', w.HBITMAP, w.HDC, c.c_void_p, w.UINT, c.POINTER(c.c_void_p), w.HANDLE, w.DWORD)
api(gdi, 'SelectObject', w.HGDIOBJ, w.HDC, w.HGDIOBJ)
api(gdi, 'BitBlt', w.BOOL, w.HDC, c.c_int, c.c_int, c.c_int, c.c_int, w.HDC, c.c_int, c.c_int, w.DWORD)
api(dwm, 'DwmIsCompositionEnabled', c.c_long, c.POINTER(w.BOOL))
api(dwm, 'DwmEnableBlurBehindWindow', c.c_long, w.HWND, c.POINTER(BLUR))

def pump():
    message = w.MSG()
    while user.PeekMessageW(c.byref(message), None, 0, 0, 1):
        user.TranslateMessage(c.byref(message))
        user.DispatchMessageW(c.byref(message))

def settle(seconds=.12):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        pump()
        time.sleep(.01)
    dwm.DwmFlush()

def until(predicate, description, timeout=4):
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        pump()
        result = predicate()
        if result:
            return result
        time.sleep(.02)
    raise AssertionError(description)

def pixel(x, y):
    dc = user.GetDC(None)
    try:
        color = gdi.GetPixel(dc, round(x), round(y))
        assert color != 0xffffffff, 'Desktop screen pixels are unavailable'
        return [color & 255, (color >> 8) & 255, (color >> 16) & 255]
    finally:
        user.ReleaseDC(None, dc)

def screenshot(path, rect):
    """Save only our controlled underlay and overlay content, with no dependencies."""
    x, y, width, height = rect
    screen = user.GetDC(None)
    dc = gdi.CreateCompatibleDC(screen)
    bits = c.c_void_p()
    info = c.create_string_buffer(struct.pack('<IiiHHIIiiII', 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0))
    bitmap = gdi.CreateDIBSection(screen, info, 0, c.byref(bits), None, 0)
    assert bitmap and bits.value
    previous = gdi.SelectObject(dc, bitmap)
    try:
        assert gdi.BitBlt(dc, 0, 0, width, height, screen, x, y, 0x40CC0020)
        raw = c.string_at(bits, width * height * 4)
        rgba = bytearray(raw)
        rgba[0::4], rgba[2::4] = raw[2::4], raw[0::4]
        rgba[3::4] = b'\xff' * (width * height)
        scanlines = b''.join(b'\0' + rgba[i:i + width * 4] for i in range(0, len(rgba), width * 4))
        def chunk(tag, data):
            return struct.pack('>I', len(data)) + tag + data + struct.pack('>I', zlib.crc32(tag + data))
        path.write_bytes(b'\x89PNG\r\n\x1a\n' + chunk(b'IHDR', struct.pack('>IIBBBBB', width, height, 8, 6, 0, 0, 0))
                         + chunk(b'IDAT', zlib.compress(scanlines)) + chunk(b'IEND', b''))
    finally:
        gdi.SelectObject(dc, previous)
        gdi.DeleteObject(bitmap)
        gdi.DeleteDC(dc)
        user.ReleaseDC(None, screen)

def top(hwnd):
    assert user.SetWindowPos(hwnd, c.c_void_p(-1), 0, 0, 0, 0, 0x53)
    settle()

def send(*inputs):
    array = (INPUT * len(inputs))(*inputs)
    assert user.SendInput(len(array), array, c.sizeof(INPUT)) == len(array), c.WinError(c.get_last_error())

def key(down):
    send(INPUT(type=1, data=INPUTDATA(keyboard=KEYBDINPUT(key=0x57, flags=0 if down else 2))))

def main():
    exe = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / 'target/debug/keyloom.exe'
    expected = [37, 149, 211]
    clicks = []
    @PROC
    def procedure(hwnd, message, wp, lp):
        if message == 0x201:
            clicks.append(time.monotonic())
        return user.DefWindowProcW(hwnd, message, wp, lp)
    brush = gdi.CreateSolidBrush(expected[0] | expected[1] << 8 | expected[2] << 16)
    wc = WNDCLASS(proc=procedure, brush=brush, name='KeyloomCompositionProbe')
    assert user.RegisterClassW(c.byref(wc))
    probe = user.CreateWindowExW(0x80, wc.name, 'Keyloom Composition Probe', 0x90000000,
                                 64, 64, 160, 160, None, None, None, None)
    assert probe, c.WinError(c.get_last_error())
    cursor = w.POINT()
    user.GetCursorPos(c.byref(cursor))
    process = None
    tray = None
    held = False
    report = {'executable': str(exe), 'underlay_rgb': expected, 'status': 'failed'}
    with tempfile.TemporaryDirectory(prefix='composition-data-', dir=OUT) as data:
        try:
            # Defaults, no migration from the user's layout, no user statistics touched.
            Path(data, 'config.json').write_text('{"version":1}', encoding='utf-8')
            env = os.environ.copy()
            env['KEYLOOM_DATA_DIR'] = data
            with (OUT / 'composition-app.log').open('w', encoding='utf-8') as log:
                process = subprocess.Popen([str(exe)], env=env, stdout=log, stderr=log)
                def owned(title):
                    hwnd = user.FindWindowW(None, title)
                    pid = w.DWORD()
                    if hwnd:
                        user.GetWindowThreadProcessId(hwnd, c.byref(pid))
                    return hwnd if pid.value == process.pid else None
                overlay = until(lambda: owned('Keyloom Desktop Overlay'), 'Desktop overlay was not created')
                tray = until(lambda: owned('Keyloom Tray'), 'Tray window was not created')
                root = until(lambda: owned('Keyloom 键流'), 'Main window was not created')
                composition = w.BOOL()
                assert dwm.DwmIsCompositionEnabled(c.byref(composition)) == 0 and composition.value
                report['dwm_enabled'] = True
                top(probe)
                user.UpdateWindow(probe)
                report['before_overlay'] = pixel(96, 96)
                assert report['before_overlay'] == expected, 'Controlled baseline is not visible'
                user.SetForegroundWindow(probe)
                top(overlay)
                report['through_overlay'] = pixel(96, 96)
                screenshot(OUT / 'composition-clear.png', (64, 64, 160, 160))
                assert report['through_overlay'] == expected, 'Actual desktop composition is opaque'
                report['transparent_composition'] = True

                assert user.SetCursorPos(96, 96)
                send(INPUT(type=0, data=INPUTDATA(mouse=MOUSEINPUT(flags=2))),
                     INPUT(type=0, data=INPUTDATA(mouse=MOUSEINPUT(flags=4))))
                until(lambda: clicks, 'Mouse click did not reach the window under the overlay')
                report['click_through'] = True

                # Simulate loss of per-HWND DWM state, then notify the application.
                assert dwm.DwmEnableBlurBehindWindow(overlay, c.byref(BLUR(1, 0, None, 0))) == 0
                settle()
                report['composition_disabled_rgb'] = pixel(96, 96)
                assert user.PostMessageW(overlay, 0x31E, 0, 0)  # WM_DWMCOMPOSITIONCHANGED
                until(lambda: pixel(96, 96) == expected, 'DWM alpha did not recover after composition change')
                report['composition_change_recovered'] = True

                assert user.PostMessageW(tray, 0x111, 102, 0)  # Desktop off
                until(lambda: not owned('Keyloom Desktop Overlay'), 'Desktop overlay did not close')
                assert pixel(96, 96) == expected
                assert user.PostMessageW(tray, 0x111, 102, 0)  # Desktop on
                overlay = until(lambda: owned('Keyloom Desktop Overlay'), 'Desktop overlay did not reopen')
                top(overlay)
                until(lambda: pixel(96, 96) == expected, 'Recreated overlay lost alpha composition')
                report['recreated_overlay_transparent'] = True

                assert user.PostMessageW(root, 0x10, 0, 0)  # Close to tray
                until(lambda: not user.IsWindowVisible(root), 'Main window did not hide to tray')
                report['main_hidden'] = True

                # Default W geometry in the same 1920 x 1080 canvas used by render.rs.
                bounds = w.RECT()
                assert user.GetWindowRect(overlay, c.byref(bounds))
                width, height = bounds.right - bounds.left, bounds.bottom - bounds.top
                scale = min(width / 1920, height / 1080)
                center_x = bounds.left + (width - 1920 * scale) / 2 + 172.8 * scale
                center_y = bounds.top + (height - 1080 * scale) / 2 + 599.5 * scale
                rect = tuple(round(v) for v in (center_x - 50 * scale, center_y - 50 * scale, 400 * scale, 100 * scale))
                assert user.SetWindowPos(probe, c.c_void_p(-1), *rect, 0x50)
                user.UpdateWindow(probe)
                user.SetForegroundWindow(probe)
                top(overlay)
                until(lambda: user.GetForegroundWindow() == probe, 'Cannot focus controlled input target')
                key_point = (center_x - 22 * scale, center_y)
                trail_point = (center_x + (33.8 + 45) * scale, center_y)
                report['key_idle_rgb'] = pixel(*key_point)
                assert pixel(*trail_point) == expected
                key(True)
                held = True
                report['async_key_after_down'] = user.GetAsyncKeyState(0x57)
                until(lambda: pixel(*key_point)[1] > report['key_idle_rgb'][1] + 50,
                      'Held key did not render while the main window was hidden')
                settle(1.1)
                report['async_key_while_held'] = user.GetAsyncKeyState(0x57)
                report['key_held_rgb'] = pixel(*key_point)
                report['held_trail_rgb'] = pixel(*trail_point)
                assert report['held_trail_rgb'][1] > expected[1] + 5, 'Held trail is not visible'
                assert pixel(center_x + 160 * scale, center_y + 45 * scale) == expected
                screenshot(OUT / 'composition-held.png', rect)
                key(False)
                held = False
                until(lambda: pixel(*trail_point) == expected, 'Released trail did not clear')
                settle(.2)
                report['key_released_rgb'] = pixel(*key_point)
                assert report['key_released_rgb'] == report['key_idle_rgb']
                report['held_input_and_trail_while_hidden'] = True
                assert user.PostMessageW(tray, 0x111, 101, 0)
                until(lambda: user.IsWindowVisible(root), 'Main window did not restore')
                report['main_restored'] = True
                report['status'] = 'verified'
        except BaseException as error:
            report['error'] = str(error)
            raise
        finally:
            if held:
                key(False)
            user.SetCursorPos(cursor.x, cursor.y)
            if process and process.poll() is None:
                if tray:
                    user.PostMessageW(tray, 0x111, 104, 0)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.terminate()
                    process.wait(timeout=3)
            user.DestroyWindow(probe)
            gdi.DeleteObject(brush)
            (OUT / 'composition-report.json').write_text(json.dumps(report, ensure_ascii=False, indent=2), encoding='utf-8')
            print(json.dumps(report, ensure_ascii=False), flush=True)

if __name__ == '__main__':
    main()

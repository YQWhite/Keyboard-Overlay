"""Exercise real Win32 z-order contention with isolated app configs.

Creates controlled foreign windows, including a borderless fullscreen window.
Checks actual desktop pixels, z-order, focus, click-through and recreation.
Only the controlled test rectangle is captured; restores the cursor on exit.
"""
import argparse
from check_composition import (
    OUT, ROOT, INPUT, INPUTDATA, MOUSEINPUT, PROC, WNDCLASS, api, c, gdi,
    os, pixel, screenshot, send, settle, subprocess, tempfile, time, until, user, w,
)
import json
from pathlib import Path
import hashlib

api(user, 'GetWindow', w.HWND, w.HWND, w.UINT)
api(user, 'GetWindowLongPtrW', c.c_ssize_t, w.HWND, c.c_int)
api(user, 'ShowWindow', w.BOOL, w.HWND, c.c_int)
api(user, 'IsWindow', w.BOOL, w.HWND)

FLAGS = 0x213  # NOACTIVATE | NOMOVE | NOSIZE | NOOWNERZORDER
BLUE = [37, 149, 211]


def above(first, second):
    current = user.GetWindow(second, 3)  # GW_HWNDPREV
    for _ in range(512):
        if not current:
            return False
        if current == first:
            return True
        current = user.GetWindow(current, 3)
    raise AssertionError('Z-order traversal did not terminate')


def raise_window(hwnd, after=-1):
    assert user.SetWindowPos(hwnd, c.c_void_p(after), 0, 0, 0, 0, FLAGS), c.WinError(c.get_last_error())


def focus(hwnd, point):
    user.SetForegroundWindow(hwnd)
    if user.GetForegroundWindow() != hwnd:
        # Foreground-lock rules may reject a programmatic activation. A real
        # click on our controlled window is also a click-through regression.
        assert user.SetCursorPos(*point)
        send(INPUT(type=0, data=INPUTDATA(mouse=MOUSEINPUT(flags=2))),
             INPUT(type=0, data=INPUTDATA(mouse=MOUSEINPUT(flags=4))))
    until(lambda: user.GetForegroundWindow() == hwnd, 'Could not focus controlled window')


def run(exe, name, output, wc, clicks):
    result = {'case': name, 'output': output, 'status': 'failed', 'recoveries': []}
    windows = []
    tray = None
    process = None
    try:
        with tempfile.TemporaryDirectory(prefix='topmost-data-', dir=OUT) as data:
            config = {
                'version': 1,
                'tracks': [{'id': 1, 'x': 50, 'y': 50, 'keys': [{'key': 'W'}]}],
                'appearance': {'scale': 1, 'key_size': 80, 'opacity': 1, 'show_counts': False,
                               'show_kps': False, 'auto_hide': False, 'animations': False},
                'output': {'obs': True, **output},
            }
            Path(data, 'config.json').write_text(json.dumps(config), encoding='utf-8')
            env = os.environ.copy()
            env['KEYLOOM_DATA_DIR'] = data
            with (OUT / f'topmost-{name}.log').open('w', encoding='utf-8') as log:
                process = subprocess.Popen([str(exe)], env=env, stdout=log, stderr=log)

                def owned(title):
                    hwnd = user.FindWindowW(None, title)
                    pid = w.DWORD()
                    if hwnd:
                        user.GetWindowThreadProcessId(hwnd, c.byref(pid))
                    return hwnd if pid.value == process.pid else None

                try:
                    overlay = until(lambda: owned('Keyloom Desktop Overlay'), 'Desktop was not created', 8)
                    tray = until(lambda: owned('Keyloom Tray'), 'Tray was not created')
                    root = until(lambda: owned('Keyloom 键流'), 'Main window was not created')
                    obs = until(lambda: owned('Keyloom OBS Output'), 'OBS output was not created')
                    assert user.PostMessageW(root, 0x10, 0, 0)
                    until(lambda: not user.IsWindowVisible(root), 'Main did not hide')
                    result['main_hidden'] = True
                    bounds = w.RECT()
                    assert user.GetWindowRect(overlay, c.byref(bounds))
                    cx = (bounds.left + bounds.right) // 2
                    cy = (bounds.top + bounds.bottom) // 2
                    width, height = bounds.right - bounds.left, bounds.bottom - bounds.top
                    scale = min(width / 1920, height / 1080)
                    sample = (cx - round(20 * scale), cy + round(15 * scale))
                    rect = (cx - 120, cy - 80, 240, 160)

                    def make_probe(title, visible=True, topmost=False):
                        hwnd = user.CreateWindowExW(0x88 if topmost else 0x80, wc.name, title,
                                                     0x90000000 if visible else 0x80000000,
                                                     *rect, None, None, None, None)
                        assert hwnd, c.WinError(c.get_last_error())
                        windows.append(hwnd)
                        user.UpdateWindow(hwnd)
                        return hwnd

                    probe = make_probe('Keyloom Z-order Probe')
                    raise_window(probe)
                    focus(probe, (rect[0] + 15, rect[1] + 15))
                    # Establish the same reference for old and new builds.
                    raise_window(overlay)
                    until(lambda: pixel(*sample) != BLUE, 'Reference key did not render', 4)
                    settle(.08)
                    reference = pixel(*sample)
                    assert reference == [23, 29, 36], reference
                    assert pixel(rect[0] + 15, rect[1] + 15) == BLUE
                    result['key_rgb'] = reference

                    def recovered(label, action, target=probe, foreground=None):
                        started = time.monotonic()
                        action()
                        stolen = above(target, overlay)
                        until(lambda: above(overlay, target), f'{label}: overlay stayed below foreign window', 1)
                        elapsed = (time.monotonic() - started) * 1000
                        assert user.GetWindowLongPtrW(overlay, -20) & 8, f'{label}: lost WS_EX_TOPMOST'
                        settle(.06)
                        assert pixel(*sample) == reference, f'{label}: key is covered in actual desktop pixels'
                        expected_focus = target if foreground is None else foreground
                        assert user.GetForegroundWindow() == expected_focus, f'{label}: overlay stole focus'
                        result['recoveries'].append({'trigger': label, 'ms': round(elapsed, 2),
                                                     'foreign_window_was_above': stolen})

                    recovered('foreign topmost raise', lambda: raise_window(probe))
                    recovered('explicit HWND_NOTOPMOST demotion', lambda: raise_window(overlay, -2))
                    assert user.GetWindowLongPtrW(overlay, -20) & 0x08000000, 'Missing WS_EX_NOACTIVATE'
                    assert user.GetWindowLongPtrW(overlay, -20) & 0x20, 'Lost click-through style'
                    assert not user.GetWindowLongPtrW(obs, -20) & 8, 'OBS was incorrectly made topmost'
                    assert not user.GetWindowLongPtrW(root, -20) & 8, 'Main was incorrectly made topmost'

                    stolen_count = 0
                    for _ in range(16):
                        raise_window(probe)
                        stolen_count += above(probe, overlay)
                        settle(.025)
                    recovered('repeated topmost contention stopped', lambda: None)
                    result['contending_raises'] = 16
                    result['observed_z_order_takeovers'] = stolen_count

                    other = make_probe('Keyloom Foreground Switch Probe', visible=False, topmost=True)
                    recovered('new topmost window shown', lambda: user.ShowWindow(other, 4), other, probe)
                    raise_window(other)
                    focus(other, (rect[0] + 15, rect[1] + 15))
                    recovered('foreground window switch', lambda: raise_window(other), other)
                    user.ShowWindow(other, 0)
                    focus(probe, (rect[0] + 15, rect[1] + 15))

                    def fullscreen():
                        assert user.SetWindowPos(probe, c.c_void_p(-1), bounds.left, bounds.top, width, height, 0x210)
                        user.UpdateWindow(probe)
                    recovered('borderless fullscreen', fullscreen)
                    user.ShowWindow(probe, 6)  # Minimize
                    settle(.08)
                    user.ShowWindow(probe, 9)  # Restore
                    focus(probe, (rect[0] + 15, rect[1] + 15))
                    recovered('minimize and restore fullscreen', lambda: raise_window(probe))
                    assert user.SetWindowPos(probe, c.c_void_p(-1), *rect, 0x210)
                    recovered('leave fullscreen', lambda: raise_window(probe))

                    # Click on transparent content while the overlay is above.
                    before = len(clicks)
                    assert user.SetCursorPos(rect[0] + 15, rect[1] + 15)
                    send(INPUT(type=0, data=INPUTDATA(mouse=MOUSEINPUT(flags=2))),
                         INPUT(type=0, data=INPUTDATA(mouse=MOUSEINPUT(flags=4))))
                    until(lambda: len(clicks) > before, 'Mouse did not pass through the topmost overlay')
                    assert user.GetForegroundWindow() == probe
                    result['click_through_without_focus_steal'] = True
                    screenshot(OUT / f'topmost-{name}.png', rect)

                    for index in range(3):
                        old = overlay
                        assert user.PostMessageW(tray, 0x111, 102, 0)
                        until(lambda: not owned('Keyloom Desktop Overlay'), 'Desktop did not switch off')
                        assert not user.IsWindow(old), 'Disabled overlay HWND is still alive'
                        raise_window(probe)
                        settle(.3)
                        assert pixel(*sample) == BLUE, 'Disabled overlay is still rendering'
                        assert user.PostMessageW(tray, 0x111, 102, 0)
                        overlay = until(lambda: owned('Keyloom Desktop Overlay'), 'Desktop did not switch on')
                        until(lambda: pixel(*sample) == reference, 'Recreated overlay did not render', 4)
                        recovered(f'recreated HWND {index + 1}', lambda: raise_window(probe))
                    result['off_on_cycles'] = 3
                    result['status'] = 'verified'
                finally:
                    if process.poll() is None:
                        if tray:
                            user.PostMessageW(tray, 0x111, 104, 0)
                        try:
                            process.wait(timeout=5)
                        except subprocess.TimeoutExpired:
                            process.terminate()
                            process.wait(timeout=3)
                    assert process.returncode == 0, f'App exit: {process.returncode}'
    except BaseException as error:
        result['error'] = str(error)
        raise
    finally:
        for hwnd in windows:
            user.DestroyWindow(hwnd)
        print(json.dumps(result, ensure_ascii=False), flush=True)
        REPORT['cases'].append(result)
    return result


REPORT = {'cases': [], 'status': 'failed'}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('executable', nargs='?', default=str(ROOT / 'dist/Keyloom.exe'))
    parser.add_argument('--report', default='topmost-report.json')
    parser.add_argument('--quick', action='store_true')
    args = parser.parse_args()
    exe = Path(args.executable).resolve()
    REPORT['executable'] = str(exe)
    REPORT['sha256'] = hashlib.sha256(exe.read_bytes()).hexdigest().upper()
    cursor = w.POINT()
    user.GetCursorPos(c.byref(cursor))
    clicks = []

    @PROC
    def procedure(hwnd, message, wp, lp):
        if message == 0x201:
            clicks.append(hwnd)
        return user.DefWindowProcW(hwnd, message, wp, lp)

    brush = gdi.CreateSolidBrush(BLUE[0] | BLUE[1] << 8 | BLUE[2] << 16)
    wc = WNDCLASS(proc=procedure, brush=brush, name='KeyloomTopmostProbe')
    assert user.RegisterClassW(c.byref(wc))
    try:
        cases = [('default-60', {}), ('low-1', {'fps': 1}), ('unlimited', {'unlimited_fps': True})]
        for name, output in cases[:1] if args.quick else cases:
            run(exe, name, output, wc, clicks)
        REPORT['status'] = 'verified'
    finally:
        user.SetCursorPos(cursor.x, cursor.y)
        gdi.DeleteObject(brush)
        (OUT / args.report).write_text(json.dumps(REPORT, ensure_ascii=False, indent=2), encoding='utf-8')
    print('PASS native desktop z-order, composition, focus and click-through')


if __name__ == '__main__':
    main()

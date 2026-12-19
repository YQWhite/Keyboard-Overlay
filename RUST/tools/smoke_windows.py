"""Run all native pages and inspect real HWND geometry; no third-party packages."""
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import subprocess
import sys
import time
import zlib

ROOT = Path(__file__).resolve().parents[1]
ARTIFACTS = ROOT / 'artifacts'
ARTIFACTS.mkdir(exist_ok=True)
EXE = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / 'target/debug/keyloom.exe'
user = ctypes.WinDLL('user32', use_last_error=True)
user.SetProcessDpiAwarenessContext.argtypes = [ctypes.c_void_p]
user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
user.FindWindowW.argtypes = [wintypes.LPCWSTR, wintypes.LPCWSTR]
user.FindWindowW.restype = wintypes.HWND
user.GetClientRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
user.GetWindowLongPtrW.argtypes = [wintypes.HWND, ctypes.c_int]
user.GetWindowLongPtrW.restype = ctypes.c_ssize_t

def describe(title):
    hwnd = user.FindWindowW(None, title)
    if not hwnd:
        return None
    rect = wintypes.RECT()
    if not user.GetClientRect(hwnd, ctypes.byref(rect)):
        raise ctypes.WinError(ctypes.get_last_error())
    return {'title': title, 'width': rect.right - rect.left, 'height': rect.bottom - rect.top,
            'extended_style': hex(user.GetWindowLongPtrW(hwnd, -20))}

def inspect_png(path):
    raw = path.read_bytes()
    assert raw[:8] == b'\x89PNG\r\n\x1a\n', path
    data = bytearray()
    offset = 8
    while offset < len(raw):
        size = int.from_bytes(raw[offset:offset + 4], 'big')
        if raw[offset + 4:offset + 8] == b'IDAT':
            data.extend(raw[offset + 8:offset + 8 + size])
        offset += 12 + size
    row = zlib.decompress(data)
    # The first pixel's PNG filter predictors are all zero for RGBA8.
    return {'width': int.from_bytes(raw[16:20], 'big'), 'height': int.from_bytes(raw[20:24], 'big'),
            'bytes': len(raw), 'corner_rgba': list(row[1:5])}

reports = []
for index, page in enumerate(('layout', 'tracks', 'style', 'stream', 'stats', 'settings')):
    env = os.environ.copy()
    env['KEYLOOM_DATA_DIR'] = str(ARTIFACTS / 'smoke-data-unused')
    with (ARTIFACTS / f'smoke-{page}.log').open('w', encoding='utf-8') as log:
        process = subprocess.Popen([str(EXE), '--smoke-test', f'--page={page}'], env=env, stdout=log, stderr=log)
        windows = None
        deadline = time.monotonic() + 12
        while process.poll() is None and time.monotonic() < deadline:
            desktop = describe('Keyloom Desktop Overlay')
            obs = describe('Keyloom OBS Output')
            if desktop and obs:
                # Allow the DPI correction to settle before checking physical pixel sizes.
                time.sleep(.3)
                windows = [describe('Keyloom Desktop Overlay'), describe('Keyloom OBS Output')]
                break
            time.sleep(.1)
        try:
            code = process.wait(timeout=15)
        except subprocess.TimeoutExpired:
            process.terminate()
            process.wait(timeout=5)
            raise AssertionError(f'{page}: app hung while main window was hidden')
    assert code == 0, (page, code)
    assert windows and all(windows), (page, 'missing native output window')
    assert windows[1]['width'] == 1920 and windows[1]['height'] == 1080, windows
    assert int(windows[0]['extended_style'], 16) & 0x20, 'desktop is not click-through'
    runtime = json.loads((ARTIFACTS / f'runtime-{index}.json').read_text(encoding='utf-8'))
    assert runtime['hidden_window_restored'], 'hidden main window stopped updating'
    report = {'page': page, 'windows': windows, 'screenshot': inspect_png(ARTIFACTS / f'page-{index}.png'), 'runtime': runtime}
    reports.append(report)
    print(f'PASS {page}: GPU screenshot, native geometry, main-window hide/restore', flush=True)

assert not (ARTIFACTS / 'smoke-data-unused').exists(), 'smoke run modified persistent data'
result = {'executable': str(EXE), 'pages': reports,
          'desktop_capture': inspect_png(ARTIFACTS / 'desktop.png'),
          'obs_capture': inspect_png(ARTIFACTS / 'obs.png')}
assert result['desktop_capture']['corner_rgba'][3] == 0, 'desktop GPU clear must preserve transparent alpha'
assert result['obs_capture']['corner_rgba'] == [0, 255, 0, 255], 'OBS background must be opaque chroma green'
(ARTIFACTS / 'smoke-report.json').write_text(json.dumps(result, ensure_ascii=False, indent=2), encoding='utf-8')
print('Saved artifacts/smoke-report.json')

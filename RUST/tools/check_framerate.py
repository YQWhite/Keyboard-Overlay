"""Measure real GL paint callbacks at idle, with main visible/hidden and OBS on.

No input injection; uses temporary configs, exits each test via the native tray.
Frame callbacks are recorded only when KEYLOOM_FRAME_REPORT is set.
"""
import ctypes as c
from ctypes import wintypes as w
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
OUT = ROOT / 'artifacts'
OUT.mkdir(exist_ok=True)
user = c.WinDLL('user32', use_last_error=True)
user.FindWindowW.argtypes = [w.LPCWSTR, w.LPCWSTR]
user.FindWindowW.restype = w.HWND
user.GetWindowThreadProcessId.argtypes = [w.HWND, c.POINTER(w.DWORD)]
user.PostMessageW.argtypes = [w.HWND, w.UINT, w.WPARAM, w.LPARAM]
user.IsWindowVisible.argtypes = [w.HWND]

def run(exe, name, output, hidden):
    trace_path = OUT / f'frame-trace-{name}.json'
    with tempfile.TemporaryDirectory(prefix='fps-data-', dir=OUT) as data:
        Path(data, 'config.json').write_text(json.dumps({'version': 1, 'output': output}), encoding='utf-8')
        env = os.environ.copy()
        env['KEYLOOM_DATA_DIR'] = data
        env['KEYLOOM_FRAME_REPORT'] = str(trace_path)
        with (OUT / f'fps-{name}.log').open('w', encoding='utf-8') as log:
            process = subprocess.Popen([str(exe)], env=env, stdout=log, stderr=log)
            tray = None
            try:
                deadline = time.monotonic() + 7
                while process.poll() is None and time.monotonic() < deadline:
                    tray = user.FindWindowW(None, 'Keyloom Tray')
                    pid = w.DWORD()
                    if tray:
                        user.GetWindowThreadProcessId(tray, c.byref(pid))
                    if tray and pid.value == process.pid:
                        break
                    time.sleep(.05)
                assert tray and pid.value == process.pid, 'Test app not running; exit the existing Keyloom first'
                time.sleep(.8)
                root = user.FindWindowW(None, 'Keyloom 键流')
                if hidden:
                    assert user.PostMessageW(root, 0x10, 0, 0)
                    time.sleep(.5)
                    assert not user.IsWindowVisible(root)
                time.sleep(4.3)
            finally:
                if tray and process.poll() is None:
                    user.PostMessageW(tray, 0x111, 104, 0)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.terminate()
                    process.wait(timeout=3)
            assert process.returncode == 0, process.returncode
        trace = json.loads(trace_path.read_text(encoding='utf-8'))
    result = {'case': name, 'hidden': hidden, 'configured_fps': output.get('fps', 60),
              'effective_limit': trace['limit'], 'refresh_hz': trace['refresh_hz'], 'unlimited': trace['unlimited']}
    for key in ('desktop', 'obs'):
        frames = [t for t in trace[key] if 2 <= t < 5]
        if not frames:
            continue
        intervals = sorted((b - a) * 1000 for a, b in zip(frames, frames[1:]))
        result[key] = {'frames': len(frames), 'fps': round((len(frames) - 1) / (frames[-1] - frames[0]), 2),
                       'p95_ms': round(intervals[min(len(intervals) - 1, int(len(intervals) * .95))], 2)}
    print(json.dumps(result, ensure_ascii=False), flush=True)
    return result

if __name__ == '__main__':
    args = [arg for arg in sys.argv[1:] if not arg.startswith('--')]
    exe = Path(args[0]).resolve() if args else ROOT / 'target/debug/keyloom.exe'
    cases = [
        ('default-visible', {}, False),
        ('default-hidden', {}, True),
        ('60-hidden-with-obs', {'obs': True}, True),
        ('30-hidden-with-obs', {'fps': 30, 'obs': True}, True),
        ('monitor-limit-hidden', {'fps': 10000}, True),
        ('unlimited-hidden', {'unlimited_fps': True}, True),
    ]
    if '--quick' in sys.argv:
        cases = cases[:2]
    results = [run(exe, *case) for case in cases]
    (OUT / 'framerate-report.json').write_text(json.dumps({'executable': str(exe), 'cases': results}, indent=2), encoding='utf-8')
    for result in results:
        for key in ('desktop', 'obs'):
            if key in result and not result['unlimited']:
                assert .9 * result['effective_limit'] <= result[key]['fps'] <= 1.1 * result['effective_limit'], result
        if result['unlimited']:
            assert result['desktop']['fps'] > result['refresh_hz'], result
    print('PASS real render frame rate')

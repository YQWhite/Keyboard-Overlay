"""Click the actual native settings slider/toggle/reset and check saved values.

Uses the default window size and current DPI; screenshots only the app client.
All config and statistics are isolated, and the cursor is restored afterwards.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import check_composition as d

d.api(d.user, 'ClientToScreen', d.w.BOOL, d.w.HWND, d.c.POINTER(d.w.POINT))
d.api(d.user, 'GetClientRect', d.w.BOOL, d.w.HWND, d.c.POINTER(d.w.RECT))

def main():
    exe = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else d.ROOT / 'dist/Keyloom.exe'
    cursor = d.w.POINT()
    d.user.GetCursorPos(d.c.byref(cursor))
    report = {'executable': str(exe), 'stages': [], 'status': 'failed'}
    with tempfile.TemporaryDirectory(prefix='settings-test-', dir=d.OUT) as data:
        config = Path(data, 'config.json')
        config.write_text('{"version":1}', encoding='utf-8')
        trace = d.OUT / 'frame-trace-settings.json'
        env = os.environ.copy()
        env.update(KEYLOOM_DATA_DIR=data, KEYLOOM_FRAME_REPORT=str(trace))
        with (d.OUT / 'frame-settings.log').open('w', encoding='utf-8') as log:
            begin = time.monotonic()
            process = subprocess.Popen([str(exe), '--page=settings'], env=env, stdout=log, stderr=log)
            tray = None
            try:
                root = d.until(lambda: d.user.FindWindowW(None, 'Keyloom 键流'), 'Main window was not created')
                pid = d.w.DWORD()
                d.user.GetWindowThreadProcessId(root, d.c.byref(pid))
                assert pid.value == process.pid, 'Another Keyloom is already running'
                tray = d.until(lambda: d.user.FindWindowW(None, 'Keyloom Tray'), 'Tray was not created')
                d.top(root)
                d.user.SetForegroundWindow(root)
                d.settle(.8)
                rect = d.w.RECT()
                origin = d.w.POINT()
                d.user.GetClientRect(root, d.c.byref(rect))
                d.user.ClientToScreen(root, d.c.byref(origin))
                scale = rect.right / 1860
                d.screenshot(d.OUT / 'frame-settings-before.png', (origin.x, origin.y, rect.right, rect.bottom))
                assert abs(rect.bottom / 1230 - scale) < .02, 'Unexpected native window geometry'
                def click(x, y, label):
                    d.user.SetCursorPos(round(origin.x + x * scale), round(origin.y + y * scale))
                    d.send(d.INPUT(type=0, data=d.INPUTDATA(mouse=d.MOUSEINPUT(flags=2))))
                    d.settle(.12)
                    d.send(d.INPUT(type=0, data=d.INPUTDATA(mouse=d.MOUSEINPUT(flags=4))))
                    start = time.monotonic() - begin
                    d.settle(3.6)
                    d.screenshot(d.OUT / f'frame-settings-{label}.png', (origin.x, origin.y, rect.right, rect.bottom))
                    saved = json.loads(config.read_text(encoding='utf-8'))['output']
                    report['stages'].append({'action': label, 'fps': saved['fps'],
                                             'unlimited': saved['unlimited_fps'],
                                             'start': start, 'end': time.monotonic() - begin})
                    return saved
                saved = click(610, 575, 'slider')
                assert saved['fps'] != 60 and not saved['unlimited_fps'], saved
                slider_value = saved['fps']
                saved = click(808, 583, 'unlimited')
                assert saved['unlimited_fps'] and saved['fps'] == slider_value, saved
                saved = click(980, 583, 'default')
                assert saved['fps'] == 60 and not saved['unlimited_fps'], saved
                d.screenshot(d.OUT / 'frame-settings-tested.png', (origin.x, origin.y, rect.right, rect.bottom))
                report['status'] = 'verified'
            finally:
                d.user.SetCursorPos(cursor.x, cursor.y)
                if tray and process.poll() is None:
                    d.user.PostMessageW(tray, 0x111, 104, 0)
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    process.terminate()
                    process.wait(timeout=3)
                if trace.exists():
                    frames = json.loads(trace.read_text(encoding='utf-8'))['desktop']
                    for stage in report['stages']:
                        sample = [t for t in frames if stage['start'] + .5 < t < stage['end'] - .4]
                        if len(sample) > 1:
                            stage['measured_fps'] = round((len(sample) - 1) / (sample[-1] - sample[0]), 2)
                (d.OUT / 'frame-settings-report.json').write_text(json.dumps(report, indent=2), encoding='utf-8')
                print(json.dumps(report), flush=True)
    for stage in report['stages']:
        if not stage['unlimited']:
            assert .9 * stage['fps'] < stage['measured_fps'] < 1.1 * stage['fps'], stage

if __name__ == '__main__':
    main()

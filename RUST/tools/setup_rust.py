"""Install a project-local Rust toolchain. Direct HTTPS first, proxy :7890 second."""
import os
from pathlib import Path
import subprocess
import urllib.request

ROOT = Path(__file__).resolve().parents[1]
TOOLS = ROOT / '.tools'

def download(url, destination):
    error = None
    for proxy in (None, 'http://127.0.0.1:7890'):
        try:
            print('Downloading directly...' if proxy is None else 'Retrying through proxy :7890...', flush=True)
            proxies = {} if proxy is None else {'http': proxy, 'https': proxy}
            opener = urllib.request.build_opener(urllib.request.ProxyHandler(proxies))
            with opener.open(url, timeout=30) as response:
                destination.write_bytes(response.read())
            return proxy
        except Exception as exc:
            error = exc
    raise RuntimeError(f'Both direct HTTPS and :7890 proxy failed: {error}')

if __name__ == '__main__':
    TOOLS.mkdir(exist_ok=True)
    env = os.environ.copy()
    env['RUSTUP_HOME'] = str(TOOLS / 'rustup')
    env['CARGO_HOME'] = str(TOOLS / 'cargo')
    cargo = TOOLS / 'cargo' / 'bin' / 'cargo.exe'
    if not cargo.exists():
        installer = TOOLS / 'rustup-init.exe'
        proxy = download('https://static.rust-lang.org/rustup/dist/x86_64-pc-windows-msvc/rustup-init.exe', installer)
        for key in ('HTTP_PROXY', 'HTTPS_PROXY', 'ALL_PROXY'):
            env[key] = proxy or ''
        subprocess.run([str(installer), '-y', '--no-modify-path', '--profile', 'minimal',
                        '--default-host', 'x86_64-pc-windows-msvc', '--default-toolchain', 'stable'], env=env, check=True)
    subprocess.run([str(cargo), '--version'], env=env, check=True)
    print('Project-local Rust is ready; global PATH is unchanged.')

"""Collect shipped dependency licenses, including embedded font licenses."""
import json
import os
from pathlib import Path
import subprocess
import shutil
import hashlib

ROOT = Path(__file__).resolve().parents[1]
env = os.environ.copy()
local_cargo = ROOT / '.tools/cargo/bin/cargo.exe'
if local_cargo.is_file():
    env['RUSTUP_HOME'] = str(ROOT / '.tools/rustup')
    env['CARGO_HOME'] = str(ROOT / '.tools/cargo')
    cargo = str(local_cargo)
else:
    cargo = shutil.which('cargo')
    if not cargo:
        raise RuntimeError('Cargo was not found; install Rust or run build.ps1 first.')
metadata = json.loads(subprocess.check_output([str(cargo), 'metadata', '--locked', '--offline', '--filter-platform', 'x86_64-pc-windows-msvc', '--format-version', '1'], cwd=ROOT, env=env))
active = {node['id'] for node in metadata['resolve']['nodes']}
override_dir = ROOT / 'assets/license-overrides'
overrides = {(p['name'], p['version']): p for p in json.loads((override_dir / 'index.json').read_text(encoding='utf-8'))}
out = ROOT / 'dist/licenses'
out.mkdir(parents=True, exist_ok=True)
index = []
for package in metadata['packages']:
    if package['name'] == 'keyloom' or package['id'] not in active:
        continue
    source = Path(package['manifest_path']).parent
    copied = []
    for path in source.rglob('*'):
        if not path.is_file() or not (path.name.lower().startswith(('license', 'licence', 'notice', 'copying', 'copyright')) or path.name in ('OFL.txt', 'UFL.txt')):
            continue
        if path.stat().st_size > 250_000:
            continue
        relative = path.relative_to(source)
        target = out / f"{package['name']}-{package['version']}" / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(path.read_bytes())
        copied.append(str(relative))
    override = overrides.get((package['name'], package['version']))
    if not copied and override:
        data = (override_dir / override['file']).read_bytes()
        if hashlib.sha256(data).hexdigest() != override['sha256']:
            raise RuntimeError(f"License checksum mismatch: {package['name']}")
        relative = 'LICENSE-UPSTREAM.txt'
        target = out / f"{package['name']}-{package['version']}" / relative
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(data)
        copied.append(relative)
    if not copied:
        raise RuntimeError(f"No license text collected for {package['name']}-{package['version']}")
    entry = {'name': package['name'], 'version': package['version'], 'license': package.get('license'), 'repository': package.get('repository'), 'files': copied}
    if override:
        entry['upstream_license'] = override['source']
    index.append(entry)
(out / 'index.json').write_text(json.dumps(index, indent=2), encoding='utf-8')
print(f'Collected license/notice files for {len(index)} locked Windows x64 packages (including build dependencies).')

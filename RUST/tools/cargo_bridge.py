"""Loopback-only download bridge for Windows hosts with broken libcurl/SChannel.

Cargo still validates package checksums. Try HTTPS directly, then the user's 7890
proxy. No TLS verification is disabled and no external interface is exposed.
"""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import hashlib
import json
import sys
import urllib.request

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 17890
CACHE = Path(__file__).resolve().parents[1] / '.tools' / 'download-cache'
CACHE.mkdir(parents=True, exist_ok=True)

class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        if self.path == '/index/config.json':
            data = json.dumps({'dl': f'http://127.0.0.1:{PORT}/crate/{{crate}}/{{version}}/download', 'api': 'https://crates.io'}).encode()
        else:
            if self.path.startswith('/index/'):
                url = 'https://index.crates.io/' + self.path[len('/index/'):]
            elif self.path.startswith('/crate/'):
                parts = self.path.split('/')
                if len(parts) != 5 or parts[4] != 'download':
                    self.send_error(404)
                    return
                name, version = parts[2:4]
                url = f'https://static.crates.io/crates/{name}/{name}-{version}.crate'
            else:
                self.send_error(404)
                return
            cached = CACHE / hashlib.sha256(url.encode()).hexdigest()
            if cached.exists():
                data = cached.read_bytes()
            else:
                error = None
                for proxies in ({}, {'http': 'http://127.0.0.1:7890', 'https': 'http://127.0.0.1:7890'}):
                    try:
                        opener = urllib.request.build_opener(urllib.request.ProxyHandler(proxies))
                        with opener.open(url, timeout=20) as response:
                            data = response.read()
                        cached.write_bytes(data)
                        error = None
                        break
                    except Exception as exc:
                        error = exc
                if error:
                    self.send_error(502, str(error))
                    return
        self.send_response(200)
        self.send_header('Content-Length', str(len(data)))
        self.send_header('Content-Type', 'application/octet-stream')
        self.end_headers()
        try:
            self.wfile.write(data)
        except (ConnectionResetError, BrokenPipeError):
            pass

    def log_message(self, *_):
        pass

if __name__ == '__main__':
    server = ThreadingHTTPServer(('127.0.0.1', PORT), Handler)
    print(f'Cargo HTTPS bridge ready on 127.0.0.1:{PORT}', flush=True)
    server.serve_forever()

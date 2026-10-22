#!/usr/bin/env python3
"""Serves build/site on 127.0.0.1:8744 but cuts the editor's download after
the first 16 KB, as some networks do, to check that the page says so
(docs/requirements/site.md, W-16). Usage: scripts/throttle-server.py [build/site]"""
import http.server, os, socketserver, sys, time
root = sys.argv[1] if len(sys.argv) > 1 else "build/site"
class H(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k): super().__init__(*a, directory=root, **k)
    def log_message(self, *a): pass
    def do_GET(self):
        if self.path.endswith('_bg.wasm'):
            p = os.path.join(root, self.path.lstrip('/'))
            data = open(p, 'rb').read()
            self.send_response(200)
            self.send_header('Content-Type', 'application/wasm')
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data[:16384]); self.wfile.flush()
            time.sleep(120)
            return
        super().do_GET()
class T(socketserver.ThreadingMixIn, http.server.HTTPServer): daemon_threads = True
T(('127.0.0.1', 8744), H).serve_forever()

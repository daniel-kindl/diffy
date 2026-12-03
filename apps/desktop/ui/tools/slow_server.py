"""Serve the built UI, but answer each .css file only after a delay.

The page's module script can run before its stylesheet is applied, on a slow
disk or network. The Monaco theme was then built from empty tokens and kept
colors that fail on a changed line (issue 403). Run the checks against this
server to see that the page copes with a late stylesheet:

    npm run build
    python3 tools/slow_server.py 8766 2.5 dist &
    DISPLAY=:0 GDK_BACKEND=x11 python3 tools/axe_check.py http://127.0.0.1:8766/

Arguments: the port, the delay in seconds and the folder to serve. The harness
waits 4 seconds before it runs axe, so a delay below that is a late stylesheet
and not a missing one.
"""
import functools
import http.server
import socketserver
import sys
import time

port, delay, root = int(sys.argv[1]), float(sys.argv[2]), sys.argv[3]


class Handler(http.server.SimpleHTTPRequestHandler):
    def do_GET(self):
        if self.path.endswith(".css"):
            time.sleep(delay)
        return super().do_GET()

    def log_message(self, *args):
        pass


socketserver.ThreadingTCPServer.allow_reuse_address = True
with socketserver.ThreadingTCPServer(("127.0.0.1", port), functools.partial(Handler, directory=root)) as server:
    server.serve_forever()

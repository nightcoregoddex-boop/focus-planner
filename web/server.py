"""Focus Planner local server.

Serves the app on http://localhost:8080 and adds one helper endpoint, /proxy,
that fetches .ics calendar feeds (school timetables, shift apps) for the app,
since browsers block those cross-site downloads. Only answers this computer.
"""
import http.server, os, sys, urllib.parse, urllib.request, webbrowser

PORT = int(os.environ.get("PORT", "8080"))
ROOT = os.path.dirname(os.path.abspath(__file__))


class Handler(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **kw):
        super().__init__(*a, directory=ROOT, **kw)

    def end_headers(self):
        self.send_header("Cache-Control", "no-cache")
        super().end_headers()

    def _send(self, code, body, ctype="text/plain; charset=utf-8"):
        self.send_response(code)
        self.send_header("Content-Type", ctype)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_GET(self):
        p = urllib.parse.urlparse(self.path)
        if p.path.startswith("/proxy"):
            # Custom header = other websites can't trigger this endpoint from your browser.
            if self.headers.get("X-Planner") != "1":
                return self._send(403, b"forbidden")
            if p.path == "/proxy/ping":
                return self._send(200, b"ok")
            url = urllib.parse.parse_qs(p.query).get("url", [""])[0].strip()
            if url.lower().startswith("webcal://"):
                url = "https://" + url[9:]
            if not url.lower().startswith(("http://", "https://")):
                return self._send(400, b"Not a web link")
            try:
                req = urllib.request.Request(url, headers={"User-Agent": "FocusPlanner/2.0"})
                with urllib.request.urlopen(req, timeout=25) as r:
                    data = r.read(15_000_000)
            except Exception as e:  # noqa: BLE001
                return self._send(502, f"Could not fetch feed: {e}".encode())
            if b"BEGIN:VCALENDAR" not in data[:4000]:
                return self._send(422, b"That link didn't return a calendar (.ics)")
            return self._send(200, data, "text/calendar; charset=utf-8")
        return super().do_GET()

    def log_message(self, fmt, *args):
        if "/proxy" in (args[0] if args else ""):
            return
        super().log_message(fmt, *args)


if __name__ == "__main__":
    srv = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), Handler)
    url = f"http://localhost:{PORT}"
    print(f"Focus Planner running at {url}  (close this window to stop)")
    if "--no-browser" not in sys.argv:
        webbrowser.open(url)
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        pass

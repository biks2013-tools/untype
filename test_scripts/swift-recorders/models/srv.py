import http.server,sys
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s):
        print(s.path, dict(s.headers), file=sys.stderr, flush=True)
        if s.path=='/r': s.send_response(302); s.send_header('Location','/f'); s.end_headers(); return
        s.send_response(404 if s.path=='/404' else 200); s.send_header('Content-Length','2'); s.end_headers(); s.wfile.write(b'ab')
    def log_message(*a): pass
http.server.HTTPServer(('127.0.0.1',18977),H).serve_forever()

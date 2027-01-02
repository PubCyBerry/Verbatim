# updserver.py <APK 폴더> <상황 파일> <로그>: 에뮬레이터가 10.0.2.2:8765로 부르는 가짜 릴리스. 상황 파일의 글로 답을 바꾼다.
import hashlib, http.server, json, os, sys
root, mode_file, log = sys.argv[1:4]
def mode():
    return open(mode_file, encoding='utf8').read().strip()
def apk():
    return os.path.join(root, {'other-key': 'other-key.apk', 'old-inside': 'verbatim-0.23.0-release.apk'}.get(mode(), 'verbatim-0.23.1-release.apk'))
class H(http.server.BaseHTTPRequestHandler):
    protocol_version = 'HTTP/1.1'
    def log_message(self, *a): pass
    def do_GET(self):
        m = mode()
        with open(log, 'a', encoding='utf8') as f:
            f.write(json.dumps({'mode': m, 'path': self.path, 'headers': dict(self.headers)}) + '\n')
        if self.path == '/latest.json':
            if m == 'down':
                self.send_response(503); self.send_header('Content-Length','0'); self.end_headers(); return
            v = '0.23.0' if m == 'same' else '0.23.1'
            data = open(apk(), 'rb').read()
            digest = hashlib.sha256(data).hexdigest()
            if m == 'bad-hash': digest = 'a' * 64
            name = f'verbatim-{v}-release.apk'
            body = json.dumps({'tag_name': 'v' + v, 'assets': [{'name': name, 'size': len(data), 'digest': 'sha256:' + digest,
                'browser_download_url': f'http://10.0.2.2:8765/v{v}/{name}'}]}).encode()
        else:
            body = open(apk(), 'rb').read()
        start = 0
        r = self.headers.get('Range')
        if r and self.path != '/latest.json':
            start = int(r.split('=')[1].split('-')[0])
            self.send_response(206); self.send_header('Content-Range', f'bytes {start}-{len(body)-1}/{len(body)}')
        else:
            self.send_response(200)
        self.send_header('Content-Length', str(len(body) - start)); self.end_headers()
        self.wfile.write(body[start:])
http.server.ThreadingHTTPServer(('127.0.0.1', 8765), H).serve_forever()

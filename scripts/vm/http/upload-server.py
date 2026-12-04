import http.server,os,sys
D=sys.argv[1]
class H(http.server.BaseHTTPRequestHandler):
    def do_POST(self):
        n=int(self.headers.get('Content-Length',0)); b=self.rfile.read(n)
        name=os.path.basename(self.path) or 'x'
        open(os.path.join(D,name),'wb').write(b)
        self.send_response(200); self.end_headers()
    def log_message(self,*a): pass
http.server.HTTPServer(('0.0.0.0',8100),H).serve_forever()

import socket, threading, time, sys
SSE=b': keep\r\n\r\ndata: {"a":1}\r\n\r\nevent: x\ndata:{"b":2}\n\n data:  {"c":3} \ndata:\ndata: \xc2\xa0\ndatax: no\ndata : no\ndata: [DONE]\ndata: {"after":1}\n\n'
ODD=b'data: a\xe2\x80\xa8b\ndata: c\xc2\x85data: d\rdata: e\x0bdata: f\ndata: \xff\ndata:\xcc\x81x\ndata: \xcc\x81y\n\xef\xbb\xbfdata: bom\ndata: [DONE] \ndata: z'
def ok(b,h=b'',l=None): return b'HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: %d\r\n%sConnection: close\r\n\r\n'%(len(b) if l is None else l,h)+b
def serve(c):
    d=b''
    try:
        while b'\r\n\r\n' not in d:
            x=c.recv(65536)
            if not x: return
            d+=x
        import re
        m=re.search(rb'(?i)content-length: (\d+)',d); n=int(m[1]) if m else 0
        while len(d.split(b'\r\n\r\n',1)[1])<n: d+=c.recv(65536)
        head=d.split(b'\r\n')[0].split(b' ')
        p=head[1]; sys.stderr.write(d.decode('latin1')+'\n---\n'); sys.stderr.flush()
        if p==b'/sse': c.sendall(ok(SSE))
        elif p==b'/sse-odd': c.sendall(ok(ODD))
        elif p==b'/err401': c.sendall(ok(b'{"error":"no"}').replace(b'200 OK',b'401 Unauthorized'))
        elif p==b'/err500': c.sendall(ok(b'x'*300).replace(b'200 OK',b'500 Oops'))
        elif p==b'/slow': time.sleep(8)
        elif p==b'/cut': c.sendall(ok(b'partial',l=100))
        elif p==b'/cutsse': c.sendall(ok(b'data: 1\ndata: 2',l=100))
        elif p==b'/redirect307': c.sendall(ok(b'',b'Location: /echo\r\n').replace(b'200 OK',b'307 T'))
        elif p==b'/redirect302': c.sendall(ok(b'',b'Location: /echo\r\n').replace(b'200 OK',b'302 F'))
        elif p==b'/redirect-loop': c.sendall(ok(b'',b'Location: /redirect-loop\r\n').replace(b'200 OK',b'307 T'))
        elif p==b'/echo':
            h=d.lower(); c.sendall(ok(b'data: '+head[0]+b' auth='+(b'1' if b'authorization' in h else b'0')+b' type='+(b'1' if b'content-type' in h else b'0')+b'\n'))
        elif p==b'/empty': c.sendall(ok(b''))
        elif p==b'/close': pass
        elif p==b'/slowdrip':
            c.sendall(b'HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n')
            for i in range(4): c.sendall(b'data: %d\n'%i); time.sleep(.6)
        elif p==b'/nolength-cut': c.sendall(b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\ndata: 1\n\r\n')
        elif p==b'/chunk-cut-data': c.sendall(b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n20\r\ndata: 1\ndata: 2')
        elif p==b'/chunk-cut-end': c.sendall(b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\ndata: 1\n')
        elif p==b'/chunk-cut-size': c.sendall(b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\ndata: 1\n\r\n1')
        elif p==b'/chunk-bad-size': c.sendall(b'HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\ndata: 1\n\r\nzz\r\n')
        elif p==b'/garbage': c.sendall(b'hello there\r\n\r\n')
        time.sleep(.05)
    except OSError: pass
    finally: c.close()
s=socket.socket(); s.setsockopt(socket.SOL_SOCKET,socket.SO_REUSEADDR,1); s.bind(('127.0.0.1',18473)); s.listen(64)
while True:
    c,_=s.accept(); threading.Thread(target=serve,args=(c,),daemon=True).start()

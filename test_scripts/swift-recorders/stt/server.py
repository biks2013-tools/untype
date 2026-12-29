import asyncio, base64, hashlib, ssl, struct, sys, time, socket
T0=time.time()
def log(*a): print(f"{time.time()-T0:.2f}",*a,flush=True)
def frame(op,payload,fin=True):
    n=len(payload); h=bytes([(0x80 if fin else 0)|op])
    h+= bytes([n]) if n<126 else (b'\x7e'+struct.pack('>H',n) if n<65536 else b'\x7f'+struct.pack('>Q',n))
    return h+payload
async def readframe(r):
    a,b=await r.readexactly(2); n=b&127
    if n==126: n,=struct.unpack('>H',await r.readexactly(2))
    elif n==127: n,=struct.unpack('>Q',await r.readexactly(8))
    m=await r.readexactly(4) if b&128 else b'\0'*4
    p=await r.readexactly(n); return a,bytes(c^m[i%4] for i,c in enumerate(p)) if n<5000 else p
async def handle(r,w):
    try:
        req=await r.readuntil(b'\r\n\r\n')
    except Exception as e: log('no request',repr(e)[:80]); w.close(); return
    path=req.split()[1].decode()
    log('REQ',path,repr(req.decode('latin1')) if path in('/plain','/hdr') or '?' in path else '')
    if path.startswith('/http'):
        w.write(f"HTTP/1.1 {path[5:]} X\r\nContent-Length: 2\r\n\r\nhi".encode()); await w.drain(); w.close(); return
    if path=='/loop':
        w.write(b'HTTP/1.1 302 Found\r\nLocation: /loop\r\nContent-Length: 0\r\n\r\n'); await w.drain(); w.close(); return
    if path=='/redirect':
        w.write(b"HTTP/1.1 302 Found\r\nLocation: /plain\r\nContent-Length: 0\r\n\r\n"); await w.drain(); w.close(); return
    if path=='/noaccept':
        await asyncio.sleep(100); return
    if path=='/dropshake': w.close(); return
    if path=='/slowshake': await asyncio.sleep(0.5)
    key=[l.split(b': ')[1] for l in req.split(b'\r\n') if l.lower().startswith(b'sec-websocket-key')][0]
    acc=base64.b64encode(hashlib.sha1(key+b'258EAFA5-E914-47DA-95CA-C5AB0DC85B11').digest())
    if path=='/badaccept': acc=b'AAAA'
    w.write(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: "+acc+b"\r\n\r\n")
    async def reader():
        try:
            while True:
                a,p=await readframe(r); log(path,'FRAME',hex(a),len(p),p[:40])
                if a&15==8: w.write(frame(8,p[:2])); await w.drain(); w.close(); return
        except Exception as e: log(path,'reader end',repr(e)[:80])
    try:
        if path not in('/silent','/nofirst','/plain'): 
            a,p=await readframe(r); log(path,'FIRST',hex(a),len(p),p[:40])
        C=lambda c,s:frame(8,struct.pack('>H',c)+s)
        t=lambda s:frame(1,s)
        out={'/reason':[C(1008,b'  API key not valid \n')],'/noreason':[C(1000,b'')],'/nocode':[frame(8,b'')],'/blank':[C(1011,b'  ')],'/custom':[C(4001,b'custom')],
         '/burst':[t(b'%d'%i) for i in range(5)]+[C(1008,b'bye')],'/burstdrop':[t(b'%d'%i) for i in range(5)],'/burstnoreason':[t(b'%d'%i) for i in range(5)]+[C(1000,b'')],
         '/big':[t(b'x'*1048575),t(b'y'*1048576),t(b'z'*1048577)],
         '/bin':[frame(2,'καλά'.encode()),frame(2,b'\xff\xfe'),t(b'after'),t(b'\xff\xfe')],
         '/ping':[frame(9,b'pp'),t(b'pinged')],'/frag':[frame(1,b'ab',False),frame(9,b'q'),frame(0,b'cd')],'/empty':[t(b'')],'/masked':[bytes([0x81,0x81,1,2,3,4,5])],'/rsv':[bytes([0xF1,0x01,0x41])]}.get(path,[])
        for o in out: w.write(o)
        await w.drain()
        if path in('/drop','/burstdrop'): w.close(); return
        if path=='/rst':
            w.get_extra_info('socket').setsockopt(socket.SOL_SOCKET,socket.SO_LINGER,struct.pack('ii',1,0)); w.transport.abort(); return
        await reader()
    except Exception as e: log(path,'end',repr(e)[:80])
async def main():
    s=await asyncio.start_server(handle,'127.0.0.1',18765)
    c=ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER); c.load_cert_chain('cert.pem','key.pem')
    s2=await asyncio.start_server(handle,'127.0.0.1',18766,ssl=c)
    async def slam(r,w): w.close()
    s3=await asyncio.start_server(slam,'127.0.0.1',18767)
    log('up'); await asyncio.sleep(900)
asyncio.run(main())

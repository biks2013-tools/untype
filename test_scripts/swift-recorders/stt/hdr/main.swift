import Foundation
for (u,h) in [("ws://127.0.0.1:18765/hdr","é"),("wss://localhost:18767/","x"),("wss:x","x"),("wss:///p","x"),("wss://h:99999/x","x"),("ws://127.0.0.1:18765/loop","x")] {
 var r=URLRequest(url:URL(string:u)!); r.setValue(h,forHTTPHeaderField:"x-k"); r.setValue("a\u{7f}b\u{1}",forHTTPHeaderField:"x-ctl")
 let c=URLSessionRealtimeWebSocketClient(request:r); try await c.connect()
 do {try await c.sendText("hi"); print(u,"ok")} catch {let n=error as NSError; print(u,error.localizedDescription,n.domain,n.code)}; c.close() }
let s=URLSession.shared
for u in ["http://127.0.0.1:18799/","https://nonexistent.invalid/","https://localhost:18766/x","http://127.0.0.1:18765/dropshake"] { do {_=try await s.data(for:URLRequest(url:URL(string:u)!,timeoutInterval:15)); print("ok")} catch {print(u,error.localizedDescription,(error as NSError).code)} }
exit(0)

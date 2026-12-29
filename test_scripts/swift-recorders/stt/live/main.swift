import Foundation
setvbuf(stdout,nil,_IONBF,0)
let t0 = Date()
func log(_ n:String,_ s:String){ print(String(format:"%.2f",Date().timeIntervalSince(t0)),n,s) }
func d(_ e:Error)->String { let n=e as NSError; return "\(e.localizedDescription) [\(n.domain) \(n.code)] \(type(of:e))" }
func make(_ name:String,_ url:String,slow:Bool=false,headers:[String:String]=[:])->URLSessionRealtimeWebSocketClient{
  var r=URLRequest(url:URL(string:url)!); for (k,v) in headers {r.setValue(v,forHTTPHeaderField:k)}
  let c=URLSessionRealtimeWebSocketClient(request:r)
  c.setHandlers(RealtimeWebSocketHandlers(text:{ t in log(name,"text \(t.count) \(t.prefix(20))"); if slow {try? await Task.sleep(nanoseconds:100_000_000)} },error:{ e in log(name,"ERROR \(d(e))")},closed:{log(name,"CLOSED")}))
  return c }
func send(_ c:URLSessionRealtimeWebSocketClient,_ n:String,_ t:String) async { do {try await c.sendText(t); log(n,"sent ok")} catch {log(n,"send threw \(d(error))")} }
func run(_ n:String,_ url:String,slow:Bool=false,headers:[String:String]=[:],wait:Double=1.0) async {
  let c=make(n,url,slow:slow,headers:headers)
  do {try await c.connect(); log(n,"connect returned")} catch {log(n,"connect threw \(d(error))")}
  await send(c,n,"hello")
  try? await Task.sleep(nanoseconds:UInt64(wait*1e9))
  await send(c,n,"second")
  c.close(); await send(c,n,"after close") }
let b="ws://127.0.0.1:18765"
log("cancel",CancellationError().localizedDescription)
async let long1:Void = run("silent",b+"/silent",wait:130)
async let long2:Void = run("noaccept",b+"/noaccept",wait:1)
await run("plain",b+"/plain")
await run("hdr",b+"/hdr",headers:["xi-api-key":"a\nb","x-greek":"κλειδί"])
await run("query",b+"/q?a=it's")
for p in ["reason","noreason","nocode","blank","custom","drop","rst","dropshake","badaccept","http401","http403","http500","http200","redirect","bin","ping","frag","empty","masked","rsv"] { await run(p,b+"/"+p,wait:0.5) }
for p in ["burst","burstdrop","burstnoreason"] { await run(p,b+"/"+p,slow:true,wait:1.2) }
await run("big",b+"/big",wait:1)
await run("refused","ws://127.0.0.1:18799/")
await run("nohost","wss://nonexistent.invalid/")
await run("tlsplain","wss://127.0.0.1:18765/")
await run("selfsigned","wss://localhost:18766/plain")
do { let c=make("shake",b+"/slowshake"); try await c.connect(); async let s:Void=send(c,"shake","pending"); try? await Task.sleep(nanoseconds:100_000_000); c.close(); await s; try? await Task.sleep(nanoseconds:800_000_000)
 try await c.connect(); log("shake","reconnect ok"); do {try await c.connect()} catch {log("shake",d(error))}; await send(c,"shake","again"); await send(c,"shake",""); c.close(); c.close(); try? await Task.sleep(nanoseconds:500_000_000) }
do { let c=make("queued",b+"/plain"); try await c.connect(); for i in 0..<5 { Task{ await send(c,"queued","m\(i)") } }; try? await Task.sleep(nanoseconds:2_000_000); c.close(); try? await Task.sleep(nanoseconds:500_000_000) }
await long2; await long1

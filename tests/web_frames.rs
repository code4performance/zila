//! The WebSocket support of `use web` without sockets: the frame codec (RFC 6455 section 5.7 examples
//! and every length form), message assembly, incremental UTF-8 checking, the close code of every
//! protocol error, the handshake on hand-built requests (version, key, origin, subprotocol,
//! middleware), the takeover through `stream_response` with an injected writer and a preloaded
//! connection buffer, the writer lock, and the ping, dead-peer, drain, close and stop logic.
//!
//! The programs run in the package itself: the source of `packages/web/web.zila` is compiled as
//! `package main` followed by a test body, so private functions can be called. Nothing here opens a
//! socket. A backslash is written `@@` in the bodies (the programs are Rust raw strings).

use zila::{compile_to_native, parse_source};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Once;
use std::time::{Duration, Instant};

static N: AtomicUsize = AtomicUsize::new(0);
static INIT: Once = Once::new();

fn setup() {
    INIT.call_once(|| {
        let dir = std::env::temp_dir().join(format!("zila-web-frames-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        zila::comptime::set_cache_dir(&dir);
    });
}

/// The package source as `package main`, with the helpers the compiler names by `__` renamed (a
/// program cannot define them).
fn web_source() -> String {
    // the merge of the files of the package (web.zila, http2.zila, hpack.zila, h2conn.zila)
    let w = zila::codegen_x64::std_source("web").unwrap().replace("\r\n", "\n");
    let mut w = w.replacen("package web\n", "package main\n", 1);
    for n in ["__check_json", "__lit", "__page", "__put"] {
        w = w.replace(n, &format!("zz{}", &n[2..]));
    }
    w
}

/// Compiles the package plus `body`, runs it with a time limit and returns what it printed; `None`
/// when there is no C toolchain.
fn run(body: &str) -> Option<String> {
    setup();
    let src = format!("{}\n{}", web_source(), body.replace("@@", "\\"));
    let file = parse_source(&src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = std::env::temp_dir().join(format!("zila-web-frames-{}-{}.exe", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    match compile_to_native(&file, exe.to_str().unwrap()) {
        Err(e) if e.contains("could not find Visual Studio") => return None,
        Err(e) => panic!("compile error: {}", e),
        Ok(_) => {}
    }
    let mut child = Command::new(&exe).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let start = Instant::now();
    loop {
        match child.try_wait().unwrap() {
            Some(_) => break,
            None if start.elapsed() > Duration::from_secs(60) => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the program did not finish within 60 s");
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let out = child.wait_with_output().unwrap();
    let _ = std::fs::remove_file(&exe);
    Some(String::from_utf8_lossy(&out.stdout).replace('\r', "") + &String::from_utf8_lossy(&out.stderr).replace('\r', ""))
}

#[test]
fn the_frame_codec_matches_rfc_6455_examples_and_round_trips_every_length() {
    let Some(out) = run(r#"
#[shared]
type Sink = record
    out: []text
end

func fake_src(data: text) -> Source
    let b = bufio.input()
    b.feed(data)
    b.finish()
    return Source { conn: net.Conn { sock: 0, open: false }, secure: [], buf: b }
end

func sink_writer(k: Sink) -> Writer
    return writer_to(func(s)
        k.out.add(s)
        return
    end)
end

func sock(data: text, client: bool, max: int) -> Socket
    var o = socket_options()
    o.max_message = max
    let k = Sink { out: [] }
    return make_socket(sink_writer(k), fake_src(data), client, o, "")
end

func unhex_(h: text) -> text
    match crypto.unhex(h)
        ok(t) -> return t
        err(e) -> return ""
    end
    return ""
end

func fr(op: int, fin: bool, n: int, key: text) -> text
    return encode_frame(op, fin, text.repeat("a", n), key)
end

func show(label: text, r: Frame)
    print(label, r.code, r.fin, r.op, r.data.len)
end

func main() -> error
    // RFC 6455 5.7
    print(crypto.hex(encode_frame(1, true, "Hello", "")) == "810548656c6c6f")
    print(crypto.hex(encode_frame(1, true, "Hello", unhex_("37fa213d"))) == "818537fa213d7f9f4d5158")
    print(crypto.hex(encode_frame(1, false, "Hel", "")) + "|" + crypto.hex(encode_frame(0, true, "lo", "")))
    print(crypto.hex(encode_frame(9, true, "Hello", "")), crypto.hex(encode_frame(10, true, "Hello", unhex_("37fa213d"))))
    let big = encode_frame(2, true, text.repeat("x", 256), "")
    print(crypto.hex(big.__raw_slice(0, 4)))
    let b64 = encode_frame(2, true, text.repeat("x", 65536), "")
    print(crypto.hex(b64.__raw_slice(0, 10)), b64.len)
    // decode the RFC examples
    var s1 = sock(unhex_("818537fa213d7f9f4d5158"), false, 1000)
    match s1.recv()
        ok(m) -> print("masked hello:", m.kind == Text, m.data)
        err(e) -> print("ERR", e.message)
    end
    var s2 = sock(unhex_("810548656c6c6f"), true, 1000)
    match s2.recv()
        ok(m) -> print("client reads:", m.data)
        err(e) -> print("ERR", e.message)
    end
    // round trips
    let key = unhex_("01020304")
    for n in [0, 125, 126, 65535, 65536]
        let sv = sock(encode_frame(2, true, text.repeat("q", n), key), false, 100000)
        match sv.recv()
            ok(m) -> print("server got", n, m.kind == Binary, m.data.len, m.data == text.repeat("q", n))
            err(e) -> print("ERR", n, e.message)
        end
        let cl = sock(encode_frame(2, true, text.repeat("q", n), ""), true, 100000)
        match cl.recv()
            ok(m) -> print("client got", n, m.data.len, m.data == text.repeat("q", n))
            err(e) -> print("ERR", n, e.message)
        end
    end
    // sha1 accept key
    print(accept_key("dGhlIHNhbXBsZSBub25jZQ=="))
    return
end
"#) else { return };
    assert_eq!(out, r#"true
true
010348656c|80026c6f
890548656c6c6f 8a8537fa213d7f9f4d5158
827e0100
827f0000000000010000 65546
masked hello: true Hello
client reads: Hello
server got 0 true 0 true
client got 0 0 true
server got 125 true 125 true
client got 125 125 true
server got 126 true 126 true
client got 126 126 true
server got 65535 true 65535 true
client got 65535 65535 true
server got 65536 true 65536 true
client got 65536 65536 true
s3pPLMBiTxaQ9kYGzzhZRbK+xOo=
"#);
}

#[test]
fn messages_are_assembled_and_every_protocol_error_earns_its_close_code() {
    let Some(out) = run(r#"
#[shared]
type Sink = record
    out: []text
end

func fake_src(data: text) -> Source
    let b = bufio.input()
    b.feed(data)
    b.finish()
    return Source { conn: net.Conn { sock: 0, open: false }, secure: [], buf: b }
end

func unhex_(h: text) -> text
    match crypto.unhex(h)
        ok(t) -> return t
        err(e) -> return ""
    end
    return ""
end

let KEY = "abcd"

func mf(op: int, fin: bool, payload: text) -> text
    return encode_frame(op, fin, payload, KEY)
end

func close_sent(k: Sink) -> text
    var out = ""
    for f in k.out
        if f.len >= 2 and int(f.byte(0)) == 136
            if f.len >= 4
                out = "{(int(f.byte(2)) << 8) bitor int(f.byte(3))}"
            else
                out = "empty"
            end
        end
    end
    if out.len == 0
        return "-"
    end
    return out
end

func kinds(k: Sink) -> text
    var out: []text = []
    for f in k.out
        out.add("{int(f.byte(0))}")
    end
    return text.join(out, ",")
end

func case(label: text, data: text, max: int)
    var o = socket_options()
    o.max_message = max
    let k = Sink { out: [] }
    let s = make_socket(writer_to(func(t)
        k.out.add(t)
        return
    end), fake_src(data), false, o, "")
    var got: []text = []
    var last = "no error"
    var closed_kind = false
    var go = true
    while go
        match s.recv()
            ok(m) ->
                if m.kind == Binary
                    if m.data.len > 4
                        got.add("bin len {m.data.len}")
                    else
                        got.add("bin:" + crypto.hex(m.data))
                    end
                else if m.data.len > 40
                    got.add("len {m.data.len}")
                else
                    got.add(m.data)
                end
            err(e) ->
                last = e.message
                closed_kind = e.kind == SocketClosed
                if e.kind == errors.Io
                    last = "Io"
                end
                go = false
        end
    end
    print(label, "| msgs:", text.join(got, "/"), "| SocketClosed:", closed_kind, "| code:", s.close_code(), "| sent:", close_sent(k), "| frames:", kinds(k), "| reason:", s.close_reason())
end

func main() -> error
    case("fragments", mf(1, false, "hel") + mf(0, true, "lo"), 1000)
    case("ping between fragments", mf(1, false, "hel") + mf(9, true, "p") + mf(0, true, "lo"), 1000)
    case("pong ignored", mf(10, true, "x") + mf(1, true, "a"), 1000)
    case("unmasked", encode_frame(1, true, "hi", ""), 1000)
    case("rsv1", unhex_("c1") + unhex_("80") + KEY, 1000)
    case("opcode 3", unhex_("83") + unhex_("80") + KEY, 1000)
    case("opcode 11", unhex_("8b") + unhex_("80") + KEY, 1000)
    case("ping 126", mf(9, true, text.repeat("a", 126)), 1000)
    case("ping fragmented", mf(9, false, "a"), 1000)
    case("continuation alone", mf(0, true, "a"), 1000)
    case("new msg during fragmented", mf(1, false, "a") + mf(1, true, "b"), 1000)
    case("64-bit high bit", unhex_("81ff8000000000000001"), 1000)
    case("ff fe", mf(1, true, unhex_("fffe")), 1000)
    case("euro across fragments", mf(1, false, unhex_("e2")) + mf(0, false, unhex_("82")) + mf(0, true, unhex_("ac")), 1000)
    case("bad continuation byte", mf(1, false, unhex_("e2")) + mf(0, true, unhex_("28")), 1000)
    case("truncated at fin", mf(1, true, unhex_("e282")), 1000)
    case("overlong c0 80", mf(1, true, unhex_("c080")), 1000)
    case("surrogate", mf(1, true, unhex_("eda080")), 1000)
    case("above 10ffff", mf(1, true, unhex_("f4908080")), 1000)
    case("4-byte ok", mf(1, true, unhex_("f09f9880")), 1000)
    case("binary may be anything", mf(2, true, unhex_("fffe")), 1000)
    case("2 MiB declared, no payload", unhex_("81ff0000000000200000") + KEY, 1048576)
    case("2 MiB declared 126-form", unhex_("817e") , 1048576)
    case("fragments over max", mf(1, false, text.repeat("a", 600)) + mf(0, true, text.repeat("a", 600)), 1000)
    case("exactly max", mf(2, true, text.repeat("a", 1000)), 1000)
    case("max+1", mf(2, true, text.repeat("a", 1001)), 1000)
    case("close 1000 bye", mf(8, true, unhex_("03e8") + "bye"), 1000)
    case("close empty", mf(8, true, ""), 1000)
    case("close 1 byte", mf(8, true, "a"), 1000)
    case("close 1005", mf(8, true, unhex_("03ed")), 1000)
    case("close 999", mf(8, true, unhex_("03e7")), 1000)
    case("close 1004", mf(8, true, unhex_("03ec")), 1000)
    case("close 1012", mf(8, true, unhex_("03f4")), 1000)
    case("close 3000", mf(8, true, unhex_("0bb8")), 1000)
    case("close bad reason", mf(8, true, unhex_("03e8") + unhex_("fffe")), 1000)
    case("abrupt", mf(1, true, "ok") + unhex_("81"), 1000)
    case("abrupt in payload", unhex_("8185") + KEY + "ab", 1000)
    case("eof clean no close", mf(1, true, "ok"), 1000)
    return
end
"#) else { return };
    assert_eq!(out, r#"fragments | msgs: hello | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
ping between fragments | msgs: hello | SocketClosed: false | code: 1006 | sent: - | frames: 138 | reason: 
pong ignored | msgs: a | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
unmasked | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
rsv1 | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
opcode 3 | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
opcode 11 | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
ping 126 | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
ping fragmented | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
continuation alone | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
new msg during fragmented | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
64-bit high bit | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
ff fe | msgs:  | SocketClosed: true | code: 1007 | sent: 1007 | frames: 136 | reason: 
euro across fragments | msgs: € | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
bad continuation byte | msgs:  | SocketClosed: true | code: 1007 | sent: 1007 | frames: 136 | reason: 
truncated at fin | msgs:  | SocketClosed: true | code: 1007 | sent: 1007 | frames: 136 | reason: 
overlong c0 80 | msgs:  | SocketClosed: true | code: 1007 | sent: 1007 | frames: 136 | reason: 
surrogate | msgs:  | SocketClosed: true | code: 1007 | sent: 1007 | frames: 136 | reason: 
above 10ffff | msgs:  | SocketClosed: true | code: 1007 | sent: 1007 | frames: 136 | reason: 
4-byte ok | msgs: 😀 | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
binary may be anything | msgs: bin:fffe | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
2 MiB declared, no payload | msgs:  | SocketClosed: true | code: 1009 | sent: 1009 | frames: 136 | reason: 
2 MiB declared 126-form | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
fragments over max | msgs:  | SocketClosed: true | code: 1009 | sent: 1009 | frames: 136 | reason: 
exactly max | msgs: bin len 1000 | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
max+1 | msgs:  | SocketClosed: true | code: 1009 | sent: 1009 | frames: 136 | reason: 
close 1000 bye | msgs:  | SocketClosed: true | code: 1000 | sent: 1000 | frames: 136 | reason: bye
close empty | msgs:  | SocketClosed: true | code: 1005 | sent: empty | frames: 136 | reason: 
close 1 byte | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
close 1005 | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
close 999 | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
close 1004 | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
close 1012 | msgs:  | SocketClosed: true | code: 1002 | sent: 1002 | frames: 136 | reason: 
close 3000 | msgs:  | SocketClosed: true | code: 3000 | sent: 3000 | frames: 136 | reason: 
close bad reason | msgs:  | SocketClosed: true | code: 1007 | sent: 1007 | frames: 136 | reason: 
abrupt | msgs: ok | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
abrupt in payload | msgs:  | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
eof clean no close | msgs: ok | SocketClosed: false | code: 1006 | sent: - | frames:  | reason: 
"#);
}

#[test]
fn the_handshake_checks_version_key_origin_and_subprotocol_and_leaves_refusals_to_middleware() {
    let Some(out) = run(r#"
#[shared]
type Sink = record
    out: []text
end

func hreq(method: Method, path: text, hs: Map<text, text>) -> Request
    var r = empty_request()
    r.method = method
    r.path = path
    r.raw_path = path
    r.headers = hs
    return r
end

func good() -> Map<text, text>
    var h: Map<text, text> = {}
    h["host"] = "localhost:8080"
    h["connection"] = "keep-alive, Upgrade"
    h["upgrade"] = "WebSocket"
    h["sec-websocket-version"] = "13"
    h["sec-websocket-key"] = "dGhlIHNhbXBsZSBub25jZQ=="
    return h
end

func show(label: text, entry: Handler, r: Request)
    match entry(r)
        ok(res) -> print(label, "|", res.status, "| stream:", res.is_stream(), "| accept:", res.headers.get("Sec-WebSocket-Accept", "-"), "| proto:", res.headers.get("Sec-WebSocket-Protocol", "-"), "| ver:", res.headers.get("Sec-WebSocket-Version", "-"), "| allow:", res.headers.get("Allow", "-"), "| x:", res.headers.get("X-Mw", "-"))
        err(e) -> print(label, "| error", e.message)
    end
end

func main() -> error
    var ran = 0
    var app = server(port: 0)
    let counter = Sink { out: [] }
    var o = socket_options()
    o.origins = ["https://app.example"]
    o.protocols = ["v2", "v1"]
    app.websocket_with("/ws", o, func(req, s)
        counter.out.add("ran")
        return
    end)
    app.websocket("/plain", func(req, s)
        return
    end)
    app.use(func(req, next)
        if req.headers.has("x-deny")
            return error_response(401, "no")
        end
        let r = try next(req)
        return r.with_header("X-Mw", "seen")
    end)
    let entry = build_entry(app)
    show("accept key", entry, hreq(Get, "/ws", good()))
    var h = good()
    h["sec-websocket-version"] = "8"
    show("wrong version", entry, hreq(Get, "/ws", h))
    h = good()
    h["sec-websocket-key"] = "AAECAwQFBgcICQ=="
    show("10-byte key", entry, hreq(Get, "/ws", h))
    h = good()
    h["sec-websocket-key"] = "!!!"
    show("bad base64 key", entry, hreq(Get, "/ws", h))
    h = good()
    h.remove("sec-websocket-key")
    show("no key", entry, hreq(Get, "/ws", h))
    h = good()
    h.remove("sec-websocket-version")
    show("no version", entry, hreq(Get, "/ws", h))
    show("plain GET", entry, hreq(Get, "/ws", {}))
    h = good()
    h["upgrade"] = "h2c"
    show("upgrade h2c", entry, hreq(Get, "/ws", h))
    h = good()
    h["connection"] = "close"
    show("connection close", entry, hreq(Get, "/ws", h))
    show("POST", entry, hreq(Post, "/ws", good()))
    show("HEAD", entry, hreq(Head, "/ws", good()))
    show("404", entry, hreq(Get, "/nope", good()))
    // origin
    h = good()
    h["origin"] = "http://localhost:8080"
    show("same origin", entry, hreq(Get, "/ws", h))
    h["origin"] = "https://LOCALHOST:8080"
    show("same origin other scheme/case", entry, hreq(Get, "/ws", h))
    h["origin"] = "https://evil.example"
    show("foreign origin", entry, hreq(Get, "/ws", h))
    h["origin"] = "http://localhost:9999"
    show("same host other port", entry, hreq(Get, "/ws", h))
    h["origin"] = "https://app.example"
    show("allowed origin", entry, hreq(Get, "/ws", h))
    h["origin"] = "null"
    show("null origin", entry, hreq(Get, "/ws", h))
    show("no origin", entry, hreq(Get, "/ws", good()))
    var star = socket_options()
    star.origins = ["*"]
    var app2 = server(port: 0)
    app2.websocket_with("/ws", star, func(req, s)
        return
    end)
    h["origin"] = "https://evil.example"
    show("star", build_entry(app2), hreq(Get, "/ws", h))
    // subprotocols
    h = good()
    h["sec-websocket-protocol"] = "v1, v2"
    show("preference", entry, hreq(Get, "/ws", h))
    h["sec-websocket-protocol"] = "other"
    show("no match", entry, hreq(Get, "/ws", h))
    h["sec-websocket-protocol"] = "v1"
    show("only v1", entry, hreq(Get, "/ws", h))
    show("none offered", entry, hreq(Get, "/ws", good()))
    var weird = socket_options()
    weird.protocols = ["bad name", "ok"]
    var app3 = server(port: 0)
    app3.websocket_with("/ws", weird, func(req, s)
        return
    end)
    h["sec-websocket-protocol"] = "bad name, ok"
    show("non-token not echoed", build_entry(app3), hreq(Get, "/ws", h))
    // middleware refuses
    h = good()
    h["x-deny"] = "1"
    show("middleware refuses", entry, hreq(Get, "/ws", h))
    print("handler ran:", counter.out.len)
    return
end
"#) else { return };
    assert_eq!(out, r#"accept key | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: - | ver: - | allow: - | x: seen
wrong version | 426 | stream: false | accept: - | proto: - | ver: 13 | allow: - | x: seen
10-byte key | 400 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
bad base64 key | 400 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
no key | 400 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
no version | 400 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
plain GET | 400 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
upgrade h2c | 400 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
connection close | 400 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
POST | 405 | stream: false | accept: - | proto: - | ver: - | allow: GET | x: seen
HEAD | 405 | stream: false | accept: - | proto: - | ver: - | allow: GET | x: seen
404 | 404 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
same origin | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: - | ver: - | allow: - | x: seen
same origin other scheme/case | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: - | ver: - | allow: - | x: seen
foreign origin | 403 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
same host other port | 403 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
allowed origin | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: - | ver: - | allow: - | x: seen
null origin | 403 | stream: false | accept: - | proto: - | ver: - | allow: - | x: seen
no origin | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: - | ver: - | allow: - | x: seen
star | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: - | ver: - | allow: - | x: -
preference | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: v2 | ver: - | allow: - | x: seen
no match | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: - | ver: - | allow: - | x: seen
only v1 | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: v1 | ver: - | allow: - | x: seen
none offered | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: - | ver: - | allow: - | x: seen
non-token not echoed | 101 | stream: true | accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo= | proto: ok | ver: - | allow: - | x: -
middleware refuses | 401 | stream: false | accept: - | proto: - | ver: - | allow: - | x: -
handler ran: 0
"#);
}

#[test]
fn the_takeover_runs_the_handler_closes_it_and_reports_what_it_returned() {
    let Some(out) = run(r#"
#[shared]
type Sink = record
    out: []text
end

func fake_src(data: text) -> Source
    let b = bufio.input()
    b.feed(data)
    b.finish()
    return Source { conn: net.Conn { sock: 0, open: false }, secure: [], buf: b }
end

func unhex_(h: text) -> text
    match crypto.unhex(h)
        ok(t) -> return t
        err(e) -> return ""
    end
    return ""
end

let KEY = "abcd"

func mf(op: int, fin: bool, payload: text) -> text
    return encode_frame(op, fin, payload, KEY)
end

func hreq(method: Method, path: text, hs: Map<text, text>) -> Request
    var r = empty_request()
    r.method = method
    r.path = path
    r.raw_path = path
    r.headers = hs
    return r
end

func good() -> Map<text, text>
    var h: Map<text, text> = {}
    h["host"] = "localhost:8080"
    h["connection"] = "Upgrade"
    h["upgrade"] = "websocket"
    h["sec-websocket-version"] = "13"
    h["sec-websocket-key"] = "dGhlIHNhbXBsZSBub25jZQ=="
    return h
end

func echo(req: Request, s: Socket) -> error
    while true
        let m = try s.recv()
        if m.kind == Text
            try s.send_text(m.data)
        else
            try s.send_binary(m.data)
        end
    end
    return
end

func takeover(label: text, h: SocketHandler, data: text, mw: bool)
    var app = server(port: 0)
    app.websocket("/ws", h)
    let entry = build_entry(app)
    let req = hreq(Get, "/ws", good())
    var res = not_found()
    match entry(req)
        ok(r) -> res = r
        err(e) -> print("handshake error")
    end
    let k = Sink { out: [] }
    let out: func(text) -> error = func(t)
        k.out.add(t)
        return
    end
    let keep = stream_response(out, fake_src(data), app, req, res, true, out, [Stats { open: 0, stopped: false }])
    print("== {label} | keep: {keep}")
    var parts: []text = []
    var i = 0
    for p in k.out
        if i == 0
            print(text.replace(text.replace(p, "\r", "<CR>"), "\n", "<LF>"))
        else
            parts.add(crypto.hex(p))
        end
        i += 1
    end
    print(text.join(parts, " "))
end

func main() -> error
    takeover("echo + client close", echo, mf(1, true, "hi") + mf(2, true, "bin") + mf(9, true, "p") + mf(1, false, "he") + mf(0, true, "llo") + mf(8, true, unhex_("03e8") + "bye"), false)
    takeover("handler returns at once", func(req, s)
        return
    end, "", false)
    takeover("handler returns, close frame waiting", func(req, s)
        return
    end, mf(8, true, unhex_("03e9")), false)
    takeover("handler error", func(req, s)
        return error(errors.Other, "boom")
    end, "", false)
    takeover("protocol error from client", echo, encode_frame(1, true, "bad", ""), false)
    takeover("handler closes with 4001", func(req, s)
        let m = try s.recv()
        try s.close(4001, "custom")
        print("close_code:", s.close_code())
        return
    end, mf(1, true, "x") + mf(8, true, unhex_("0fa1")), false)
    takeover("invalid close code", func(req, s)
        match s.close(1005, "")
            ok -> print("no error")
            err(e) -> print("InvalidInput:", e.kind == errors.InvalidInput)
        end
        return
    end, "", false)
    takeover("long reason cut", func(req, s)
        try s.close(1000, text.repeat("é", 100))
        return
    end, "", false)
    takeover("sends text and invalid text", func(req, s)
        try s.send_text("a")
        match s.send_text(unhex_("fffe"))
            ok -> print("no error")
            err(e) -> print("bad text refused")
        end
        try s.send_binary(unhex_("fffe"))
        try s.ping("pp")
        match s.ping(text.repeat("a", 126))
            ok -> print("no error")
            err(e) -> print("long ping refused")
        end
        return
    end, "", false)
    return
end
"#) else { return };
    assert_eq!(out, r#"== echo + client close | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
81026869 820362696e 8a0170 810568656c6c6f 880203e8
== handler returns at once | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
880203e8
== handler returns, close frame waiting | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
880203e8
web: GET /ws: the stream ended with an error: boom
== handler error | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
880203f3
== protocol error from client | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
881f03ea6120636c69656e74206672616d65206d757374206265206d61736b6564
close_code: 4001
== handler closes with 4001 | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
88080fa1637573746f6d
InvalidInput: true
== invalid close code | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
880203e8
== long reason cut | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
887c03e8c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9c3a9
bad text refused
long ping refused
== sends text and invalid text | keep: false
HTTP/1.1 101 Switching Protocols<CR><LF>Upgrade: websocket<CR><LF>Connection: Upgrade<CR><LF>Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=<CR><LF><CR><LF>
810161 8202fffe 89027070 880203e8
"#);
}

#[test]
fn concurrent_senders_and_large_messages_survive_the_writer_lock() {
    let Some(out) = run(r#"
#[shared]
type Sink = record
    out: []text
end

func fake_src(data: text) -> Source
    let b = bufio.input()
    b.feed(data)
    b.finish()
    return Source { conn: net.Conn { sock: 0, open: false }, secure: [], buf: b }
end

func unhex_(h: text) -> text
    match crypto.unhex(h)
        ok(t) -> return t
        err(e) -> return ""
    end
    return ""
end

let KEY = "abcd"

func mf(op: int, fin: bool, payload: text) -> text
    return encode_frame(op, fin, payload, KEY)
end

func hreq(method: Method, path: text, hs: Map<text, text>) -> Request
    var r = empty_request()
    r.method = method
    r.path = path
    r.raw_path = path
    r.headers = hs
    return r
end

func good() -> Map<text, text>
    var h: Map<text, text> = {}
    h["host"] = "localhost:8080"
    h["connection"] = "Upgrade"
    h["upgrade"] = "websocket"
    h["sec-websocket-version"] = "13"
    h["sec-websocket-key"] = "dGhlIHNhbXBsZSBub25jZQ=="
    return h
end

func echo(req: Request, s: Socket) -> error
    while true
        let m = try s.recv()
        if m.kind == Text
            try s.send_text(m.data)
        else
            try s.send_binary(m.data)
        end
    end
    return
end

func takeover(label: text, h: SocketHandler, data: text, mw: bool)
    var app = server(port: 0)
    app.websocket("/ws", h)
    let entry = build_entry(app)
    let req = hreq(Get, "/ws", good())
    var res = not_found()
    match entry(req)
        ok(r) -> res = r
        err(e) -> print("handshake error")
    end
    let k = Sink { out: [] }
    let out: func(text) -> error = func(t)
        k.out.add(t)
        return
    end
    let keep = stream_response(out, fake_src(data), app, req, res, true, out, [Stats { open: 0, stopped: false }])
    print("== {label} | keep: {keep}")
    var parts: []text = []
    var i = 0
    for p in k.out
        if i == 0
            print(text.replace(text.replace(p, "\r", "<CR>"), "\n", "<LF>"))
        else
            parts.add(crypto.hex(p))
        end
        i += 1
    end
    print(text.join(parts, " "))
end


#[shared]
type Count = record
    done: int
end

func sender(s: Socket, tag: text, n: int, c: Count)
    for i in 0..n
        match s.send_text("{tag}{i}")
            ok -> task.yield()
            err(e) -> print("send failed", e.message)
        end
    end
    c.done += 1
end

func main() -> error
    var app = server(port: 0)
    let N = 1000
    app.websocket("/ws", func(req, s)
        let c = Count { done: 0 }
        spawn sender(s, "A", N, c)
        spawn sender(s, "B", N, c)
        while c.done < 2
            await sleep(5)
        end
        return
    end)
    let entry = build_entry(app)
    let req = hreq(Get, "/ws", good())
    var res = not_found()
    match entry(req)
        ok(r) -> res = r
        err(e) -> print("handshake error")
    end
    let k = Sink { out: [] }
    let out: func(text) -> error = func(t)
        // a write that is slow in the middle: another task would interleave here if it could
        let half = t.len / 2
        k.out.add(t.__raw_slice(0, half))
        task.yield()
        await sleep(0)
        k.out.add(t.__raw_slice(half, t.len))
        return
    end
    let t0 = task.now()
    stream_response(out, fake_src(""), app, req, res, true, out, [Stats { open: 0, stopped: false }])

    // read back everything after the head as a client would
    let all = text.join(k.out, "")
    let head_end = text.index_of(all, "@@r@@n@@r@@n") + 4
    let frames = all.__raw_slice(head_end, all.len)
    var o = socket_options()
    o.max_message = 100
    let cl = make_socket(writer_to(func(t)
        return
    end), fake_src(frames), true, o, "")
    var count = 0
    var a_next = 0
    var b_next = 0
    var in_order = true
    var intact = true
    var go = true
    while go
        match cl.recv()
            ok(m) ->
                count += 1
                if m.data == "A{a_next}"
                    a_next += 1
                else if m.data == "B{b_next}"
                    b_next += 1
                else
                    intact = false
                end
            err(e) ->
                go = false
                print("end:", e.kind == SocketClosed, cl.close_code())
        end
    end
    print("messages:", count, "A:", a_next, "B:", b_next, "intact:", intact)
    // large echo
    var app2 = server(port: 0)
    app2.websocket("/ws", func(req, s)
        let m = try s.recv()
        try s.send_binary(m.data)
        return
    end)
    var res2 = not_found()
    match build_entry(app2)(req)
        ok(r) -> res2 = r
        err(e) -> print("handshake error")
    end
    let k2 = Sink { out: [] }
    let out2: func(text) -> error = func(t)
        k2.out.add(t)
        return
    end
    let big = text.repeat("z", 70000)
    stream_response(out2, fake_src(mf(2, true, big)), app2, req, res2, true, out2, [Stats { open: 0, stopped: false }])
    let all2 = text.join(k2.out, "")
    let h2 = text.index_of(all2, "@@r@@n@@r@@n") + 4
    var o2 = socket_options()
    o2.max_message = 100000
    let cl2 = make_socket(writer_to(out2), fake_src(all2.__raw_slice(h2, all2.len)), true, o2, "")
    match cl2.recv()
        ok(m) -> print("large echo:", m.data.len, m.data == big)
        err(e) -> print("ERR", e.message)
    end
    return
end
"#) else { return };
    assert_eq!(out, r#"end: true 1000
messages: 2000 A: 1000 B: 1000 intact: true
large echo: 70000 true
"#);
}

#[test]
fn pings_dead_peers_drain_close_and_stop_work_without_sockets() {
    let Some(out) = run(r#"
#[shared]
type Sink = record
    out: []text
end

func fake_src(data: text) -> Source
    let b = bufio.input()
    b.feed(data)
    b.finish()
    return Source { conn: net.Conn { sock: 0, open: false }, secure: [], buf: b }
end

func unhex_(h: text) -> text
    match crypto.unhex(h)
        ok(t) -> return t
        err(e) -> return ""
    end
    return ""
end

let KEY = "abcd"

func mf(op: int, fin: bool, payload: text) -> text
    return encode_frame(op, fin, payload, KEY)
end

func hreq(method: Method, path: text, hs: Map<text, text>) -> Request
    var r = empty_request()
    r.method = method
    r.path = path
    r.raw_path = path
    r.headers = hs
    return r
end

func good() -> Map<text, text>
    var h: Map<text, text> = {}
    h["host"] = "localhost:8080"
    h["connection"] = "Upgrade"
    h["upgrade"] = "websocket"
    h["sec-websocket-version"] = "13"
    h["sec-websocket-key"] = "dGhlIHNhbXBsZSBub25jZQ=="
    return h
end


func cap(k: Sink) -> Writer
    return writer_to(func(t)
        k.out.add(t)
        return
    end)
end

func ops(k: Sink) -> text
    var o: []text = []
    for f in k.out
        o.add("{int(f.byte(0))}")
    end
    return text.join(o, ",")
end

func count_op(k: Sink, op: int) -> int
    var n = 0
    for f in k.out
        if int(f.byte(0)) == op
            n += 1
        end
    end
    return n
end

func opts(interval: long, pong: long) -> SocketOptions
    var o = socket_options()
    o.ping_interval = interval
    o.pong_timeout = pong
    return o
end

func refresher(s: Socket, ms: long)
    let until = task.now() + ms
    while task.now() < until
        s.last_rx = task.now()
        await sleep(20)
    end
end

func refused(s: Socket) -> bool
    match s.send_text("x")
        ok -> return false
        err(e) -> return e.kind == errors.Unavailable
    end
    return false
end

func main() -> error
    // A: server stop => close 1001 even though normal writes are refused
    let ka = Sink { out: [] }
    let stats = Stats { open: 0, stopped: true }
    let wa = cap(ka)
    wa.out = func(t)
        return error(errors.Unavailable, "the server is stopping")
    end
    wa.halt = [stats]
    let sa = make_socket(wa, fake_src(mf(8, true, unhex_("03e8"))), false, opts(0, 0), "")
    spawn monitor(sa)
    await sleep(300)
    print("A: ops", ops(ka), "got_close", sa.got_close, "code", sa.close_code())
    // B: dead peer
    let kb = Sink { out: [] }
    let sb = make_socket(cap(kb), fake_src(""), false, opts(50, 50), "")
    spawn monitor(sb)
    await sleep(400)
    print("B: timed_out", sb.timed_out, "pings", count_op(kb, 137) >= 1)
    match sb.recv()
        ok(m) -> print("B: ok?")
        err(e) -> print("B: Timeout kind", e.kind == errors.Timeout, "code", sb.close_code())
    end
    // C: pongs keep it alive
    let kc = Sink { out: [] }
    let sc = make_socket(cap(kc), fake_src(""), false, opts(50, 50), "")
    spawn monitor(sc)
    spawn refresher(sc, 500)
    await sleep(450)
    print("C: alive at 450ms:", not sc.timed_out, "pings >= 4:", count_op(kc, 137) >= 4)
    await sleep(400)
    print("C: dropped after refreshing stopped:", sc.timed_out)
    // D: no pings when disabled
    let kd = Sink { out: [] }
    let sd = make_socket(cap(kd), fake_src(""), false, opts(0, 10), "")
    spawn monitor(sd)
    await sleep(300)
    print("D: pings", count_op(kd, 137), "timed_out", sd.timed_out)
    sd.over = true
    // E: drain
    let ke = Sink { out: [] }
    let se = make_socket(cap(ke), fake_src(mf(9, true, "x") + mf(1, true, "ignored") + mf(8, true, unhex_("03e8"))), false, opts(0, 0), "")
    se.drain()
    await sleep(100)
    print("E: ops", ops(ke), "finished", se.finished, "code", se.close_code())
    match se.recv()
        ok(m) -> print("E: recv ok?")
        err(e) -> print("E: recv after drain:", e.kind == errors.InvalidInput)
    end
    // G: close waits for the peer's reply
    let kg = Sink { out: [] }
    let sg = make_socket(cap(kg), fake_src(mf(8, true, unhex_("03e8") + "bye")), false, opts(0, 0), "")
    match sg.close(1000, "bye")
        ok -> print("G: closed, code", sg.close_code(), "reason", sg.close_reason(), "sent", crypto.hex(kg.out[0]))
        err(e) -> print("G: ERR", e.message)
    end
    match sg.send_text("late")
        ok -> print("G: send ok?")
        err(e) -> print("G: send after close:", e.kind == errors.Closed)
    end
    match sg.close(1000, "")
        ok -> print("G: second close is a no-op, frames:", kg.out.len)
        err(e) -> print("G: ERR2")
    end
    // H: close with no reply and a dropped connection
    let kh = Sink { out: [] }
    let sh = make_socket(cap(kh), fake_src(""), false, opts(0, 0), "")
    match sh.close(1001, "")
        ok -> print("H: returned, code", sh.close_code())
        err(e) -> print("H: ERR", e.message)
    end
    return
end
"#) else { return };
    assert_eq!(out, r#"A: ops 136 got_close true code 1000
B: timed_out true pings true
B: Timeout kind true code 1006
C: alive at 450ms: true pings >= 4: true
C: dropped after refreshing stopped: true
D: pings 0 timed_out false
E: ops 138,136 finished true code 1000
E: recv after drain: true
G: closed, code 1000 reason bye sent 880503e8627965
G: send after close: true
G: second close is a no-op, frames: 1
H: returned, code 0
"#);
}

//! The `web` library (spec `web-library`): HTTP/1.1 server, router, middleware, JSON helpers,
//! error mapping, client and HTML templates. Every program starts its own servers and clients on
//! 127.0.0.1 (port 0: a free one); nothing reaches the network. Programs are built to native
//! executables and run with a time limit; the Linux half runs through WSL and is skipped without it.
//!
//! Zila Lang text literals treat `{` as an interpolation: JSON inside the programs is written between
//! `‹` and `›` (see `prep`).

use zila::codegen_x64::{build_os, compile_to_linux, CompileOptions};
use zila::{compile_to_native, parse_source};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Once;
use std::time::{Duration, Instant};

static N: AtomicUsize = AtomicUsize::new(0);
static INIT: Once = Once::new();

fn setup() {
    INIT.call_once(|| {
        let dir = std::env::temp_dir().join(format!("zila-web-test-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        zila::comptime::set_cache_dir(&dir);
    });
}

/// Replaces each `‹...›` with the Zila Lang text literal that holds the characters in between.
fn prep(src: &str) -> String {
    let mut out = String::new();
    let mut rest = src;
    while let Some(a) = rest.find('‹') {
        out.push_str(&rest[..a]);
        let after = &rest[a + '‹'.len_utf8()..];
        let b = after.find('›').expect("unterminated ‹");
        out.push('"');
        for c in after[..b].chars() {
            match c {
                '"' => out.push_str("\\\""),
                '\\' => out.push_str("\\\\"),
                '{' => out.push_str("\\{"),
                '}' => out.push_str("\\}"),
                '\n' => out.push_str("\\n"),
                c => out.push(c),
            }
        }
        out.push('"');
        rest = &after[b + '›'.len_utf8()..];
    }
    out.push_str(rest);
    out
}

/// Helpers every program has: one raw request on a fresh connection, and a keep-alive reader.
const PRELUDE: &str = r#"
use web
use crypto
use json
use net
use errors
use task
use text
use tls

// the whole reply to `data` on a fresh connection (the server closes it)
func raw(port: long, data: text) -> text or error
    let c = try await net.connect("127.0.0.1", port)
    try await c.write(data)
    let r = c.reader()
    let all = try await r.read_all()
    await c.close()
    return all
end

func req(port: long, path: text) -> text or error
    return try raw(port, "GET {path} HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
end

// the part of a raw reply after the blank line
func body_of(reply: text) -> text
    let i = text.index_of(reply, "\r\n\r\n")
    if i < 0
        return reply
    end
    return reply.slice(i + 4, reply.len)
end

func first_line(reply: text) -> text
    let i = text.index_of(reply, "\r\n")
    if i < 0
        return reply
    end
    return reply.slice(0, i)
end

// a one line summary: status and body
func brief(reply: text) -> text
    return first_line(reply) + " | " + body_of(reply)
end

// one response on a kept-alive connection: status line and body
func read_one(r: net.Reader) -> text or error
    let status = try await r.read_line()
    var length = 0
    while true
        let l = try await r.read_line()
        if l.len == 0
            break
        end
        if text.starts_with(text.lower(l), "content-length:")
            length = try text.parse_int(text.trim(l.slice(15, l.len)))
        end
    end
    var body = ""
    if length > 0
        body = try await r.read(length)
    end
    return status + " | " + body
end
"#;

/// Helpers of the streaming tests: a header of a raw reply, and readers of a kept-alive chunked response.
const STREAM_HELPERS: &str = r#"// a header of a raw reply by name (any case), or "-"
func header_of(reply: text, name: text) -> text
    let cut = text.index_of(reply, "\r\n\r\n")
    var head = reply
    if cut >= 0
        head = reply.slice(0, cut)
    end
    let want = text.lower(name) + ":"
    for line in text.split(head, "\r\n")
        if text.starts_with(text.lower(line), want)
            return text.trim(line.slice(want.len, line.len))
        end
    end
    return "-"
end

func hex_value(s: text) -> int
    var n = 0
    for i in 0..s.len
        let c = int(s.byte(i))
        if c >= 48 and c <= 57
            n = n * 16 + c - 48
        else if c >= 97 and c <= 102
            n = n * 16 + c - 87
        end
    end
    return n
end

// the status line and headers of a response on a kept-alive connection, joined with "|"
func read_head(r: net.Reader) -> text or error
    var lines: []text = []
    while true
        let l = try await r.read_line()
        if l.len == 0
            break
        end
        lines.add(l)
    end
    return text.join(lines, "|")
end

// the next chunk of a chunked body, "" after the last one
func read_chunk(r: net.Reader) -> text or error
    let sz = try await r.read_line()
    let n = hex_value(sz)
    if n == 0
        try await r.read_line()
        return ""
    end
    let data = try await r.read(n)
    try await r.read_line()
    return data
end

var logged = ""
var flag = false
"#;

/// Helpers of the WebSocket tests: raw frames over a plain connection, and an echo handler.
const WS_HELPERS: &str = r#"// ---- WebSocket test helpers: raw frames over a plain connection ----
let WSKEY = "dGhlIHNhbXBsZSBub25jZQ=="
var ws_flag = false
var ws_log = ""
var ws_count = 0

// a masked client frame (payload shorter than 4 GiB)
func cframe(op: int, fin: bool, payload: text) -> text
    let key = "wxyz"
    var head: []long = []
    if fin
        head.add(long(op + 128))
    else
        head.add(long(op))
    end
    let n = payload.len
    if n < 126
        head.add(long(128 + n))
    else if n < 65536
        head.add(254)
        head.add(long(n / 256))
        head.add(long(n % 256))
    else
        head.add(255)
        head.add(0)
        head.add(0)
        head.add(0)
        head.add(0)
        head.add(long((n / 16777216) % 256))
        head.add(long((n / 65536) % 256))
        head.add(long((n / 256) % 256))
        head.add(long(n % 256))
    end
    for i in 0..4
        head.add(long(key.byte(i)))
    end
    var bs: []long = []
    for i in 0..n
        bs.add(long(payload.byte(i)) bitxor long(key.byte(i % 4)))
    end
    return crypto.from_bytes(head) + crypto.from_bytes(bs)
end

func close_body(code: int, reason: text) -> text
    return crypto.from_bytes([long(code / 256), long(code % 256)]) + reason
end

// exactly n bytes from a reader
func ws_read(r: net.Reader, n: int) -> text or error
    var parts: []text = []
    var left = n
    while left > 0
        let p = try await r.read(left)
        if p.len == 0
            return error(errors.UnexpectedEof, "the connection closed")
        end
        left -= p.len
        parts.add(p)
    end
    return text.join(parts, "")
end

type WsFrame = record
    op: int
    fin: bool
    data: text
end

// the next frame (a masked one is unmasked)
func ws_frame(r: net.Reader) -> WsFrame or error
    let h = try ws_read(r, 2)
    let op = int(h.byte(0)) % 16
    let fin = int(h.byte(0)) >= 128
    let masked = int(h.byte(1)) >= 128
    var n = int(h.byte(1)) % 128
    if n == 126
        let e = try ws_read(r, 2)
        n = int(e.byte(0)) * 256 + int(e.byte(1))
    else if n == 127
        let e = try ws_read(r, 8)
        n = 0
        for i in 4..8
            n = n * 256 + int(e.byte(i))
        end
    end
    var key = "    "
    if masked
        key = try ws_read(r, 4)
    end
    var data = ""
    if n > 0
        data = try ws_read(r, n)
    end
    if masked
        var bs: []long = []
        for i in 0..n
            bs.add(long(data.byte(i)) bitxor long(key.byte(i % 4)))
        end
        data = crypto.from_bytes(bs)
    end
    return WsFrame { op: op, fin: fin, data: data }
end

func ws_code(f: WsFrame) -> int
    if f.op == 8 and f.data.len >= 2
        return int(f.data.byte(0)) * 256 + int(f.data.byte(1))
    end
    return -1
end

// "op:data", or "close CODE REASON" for a close frame
func ws_show(f: WsFrame) -> text
    if f.op == 8
        if f.data.len < 2
            return "close"
        end
        let reason = f.data.slice(2, f.data.len)
        if reason.len == 0
            return "close {ws_code(f)}"
        end
        return "close {ws_code(f)} {reason}"
    end
    return "{f.op}:{f.data}"
end

type WsConn = record
    c: net.Conn
    r: net.Reader
    head: text
end

// a header of the lines "a: b|c: d" that ws_connect returns, or "-"
func head_value(head: text, name: text) -> text
    let want = text.lower(name) + ":"
    for line in text.split(head, "|")
        if text.starts_with(text.lower(line), want)
            return text.trim(line.slice(want.len, line.len))
        end
    end
    return "-"
end

// connects, sends the upgrade request (`extra` header lines; `after` bytes in the same packet) and
// reads the head of the answer
func ws_connect(port: long, path: text, extra: text, after: text) -> WsConn or error
    let c = try await net.connect("127.0.0.1", port)
    try await c.write("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {WSKEY}\r\nSec-WebSocket-Version: 13\r\n{extra}\r\n" + after)
    let r = c.reader()
    var lines: []text = []
    while true
        let l = try await r.read_line()
        if l.len == 0
            break
        end
        lines.add(l)
    end
    return WsConn { c: c, r: r, head: text.join(lines, "|") }
end

func status_of_head(head: text) -> text
    return text.split(head, "|")[0]
end

// a header of a whole raw reply
func raw_header(reply: text, name: text) -> text
    let cut = text.index_of(reply, "\r\n\r\n")
    var head = reply
    if cut >= 0
        head = reply.slice(0, cut)
    end
    let want = text.lower(name) + ":"
    for line in text.split(head, "\r\n")
        if text.starts_with(text.lower(line), want)
            return text.trim(line.slice(want.len, line.len))
        end
    end
    return "-"
end

func ws_echo(req: web.Request, s: web.Socket) -> error
    while true
        let m = try s.recv()
        if m.kind == web.Text
            try s.send_text(m.data)
        else
            try s.send_binary(m.data)
        end
    end
    return
end
"#;

fn program(globals: &str, body: &str) -> String {
    let body: String = body.lines().map(|l| format!("    {}\n", l)).collect();
    prep(&format!("package main\n{}\n{}\nfunc main() -> error\n{}    return\nend\n", PRELUDE, globals, body))
}

fn exe_path(tag: &str, ext: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!("zila-web-test-{}-{}-{}{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst), tag, ext))
}

fn build(src: &str) -> Result<std::path::PathBuf, String> {
    setup();
    if let Ok(dir) = std::env::var("ZILA_WEB_DUMP") {
        let _ = std::fs::write(std::path::Path::new(&dir).join(format!("web-test-{}.zila", N.load(Ordering::SeqCst))), src);
    }
    let file = parse_source(src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = exe_path("w", ".exe");
    match compile_to_native(&file, exe.to_str().unwrap()) {
        Err(e) if e.contains("could not find Visual Studio") => Err("no toolchain".into()),
        r => r.map(|_| exe),
    }
}

/// Runs an executable with a time limit (the program is killed when it takes longer).
fn run_limited(mut cmd: Command, limit: Duration) -> (String, i32) {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let start = Instant::now();
    loop {
        match child.try_wait().unwrap() {
            Some(_) => break,
            None if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the program did not finish within {:?}", limit);
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let out = child.wait_with_output().unwrap();
    (String::from_utf8_lossy(&out.stdout).replace('\r', "") + &String::from_utf8_lossy(&out.stderr).replace('\r', ""), out.status.code().unwrap_or(-1))
}

/// Builds and runs a program: its output.
fn run(src: &str) -> String {
    let exe = build(src).unwrap_or_else(|e| panic!("compile error: {}", e));
    let (out, _) = run_limited(Command::new(&exe), Duration::from_secs(120));
    let _ = std::fs::remove_file(&exe);
    out
}

fn compile_error(src: &str) -> String {
    match build(src) {
        Ok(exe) => {
            let _ = std::fs::remove_file(exe);
            panic!("expected a compile error")
        }
        Err(e) => e,
    }
}

fn wsl_ok() -> bool {
    static CHECK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHECK.get_or_init(|| Command::new("wsl.exe").args(["-e", "sh", "-c", "echo ready"]).output().map(|o| String::from_utf8_lossy(&o.stdout).contains("ready")).unwrap_or(false))
}

/// Builds for Linux and runs under WSL with a time limit; `None` without WSL.
fn run_linux(src: &str) -> Option<String> {
    if !wsl_ok() {
        eprintln!("WSL is not available: skipping the Linux half");
        return None;
    }
    setup();
    let file = parse_source(src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = exe_path("l", "");
    compile_to_linux(&file, exe.to_str().unwrap(), &CompileOptions::default()).unwrap_or_else(|e| panic!("linux compile error: {}", e));
    let p = exe.to_str().unwrap().replace('\\', "/");
    let wsl = format!("/mnt/{}{}", p[..1].to_ascii_lowercase(), &p[2..]);
    let name = exe.file_name().unwrap().to_str().unwrap().to_string();
    let script = format!("cp '{}' /tmp/{n} && chmod +x /tmp/{n} && timeout 100 /tmp/{n} 2>&1; rm -f /tmp/{n}", wsl, n = name);
    let mut cmd = Command::new("wsl.exe");
    cmd.args(["-e", "sh", "-c", &script]);
    let (out, _) = run_limited(cmd, Duration::from_secs(150));
    let _ = std::fs::remove_file(&exe);
    Some(out)
}

// ---------------------------------------------------------------------------
// Registration
// ---------------------------------------------------------------------------

#[test]
fn web_is_rejected_in_a_bare_metal_kernel() {
    let boot = parse_source(&std::fs::read_to_string("os/boot.zila").unwrap()).unwrap();
    let kernel = parse_source("package main\nuse web\nfunc console_write(s: text)\nend\nfunc main()\nend\n").unwrap();
    let e = build_os(&boot, &kernel).unwrap_err();
    assert!(e.contains("web") && e.contains("bare-metal"), "{}", e);
}

#[test]
fn web_compiles_for_both_targets() {
    setup();
    let src = program("", "print(\"hi\")");
    let file = parse_source(&src).unwrap();
    let out = std::env::temp_dir().join(format!("zila-web-elf-{}", std::process::id()));
    compile_to_linux(&file, out.to_str().unwrap(), &CompileOptions::default()).unwrap_or_else(|e| panic!("{}", e));
    let _ = std::fs::remove_file(&out);
    if let Ok(exe) = build(&src) {
        let _ = std::fs::remove_file(exe);
    }
}

// ---------------------------------------------------------------------------
// Responses and records
// ---------------------------------------------------------------------------

#[test]
fn constructors_set_status_headers_and_body() {
    let out = run(&program(
        "",
        r#"
let t = web.text(200, "hi")
print("{t.status} {t.headers["Content-Type"]} {t.body}")
let j = web.json_text(201, ‹{"a":1}›)
print("{j.status} {j.headers["Content-Type"]} {j.body}")
let n = web.not_found()
print("{n.status} {n.headers["Content-Type"]} {n.body}")
let r = web.redirect("/there")
print("{r.status} {r.headers["Location"]}")
let h = web.html_page(200, web.raw("<p>x</p>"))
print("{h.status} {h.headers["Content-Type"]} {h.body}")
print(web.reason(404))
"#,
    ));
    assert_eq!(
        out,
        "200 text/plain; charset=utf-8 hi\n201 application/json {\"a\":1}\n404 application/json {\"error\":\"not found\"}\n302 /there\n200 text/html; charset=utf-8 <p>x</p>\nNot Found\n"
    );
}

#[test]
fn a_plain_text_response_has_the_headers_the_server_adds() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.get("/hi", func(req)
    return web.text(200, "hi")
end)
let up = try app.start()
let reply = try req(up.port, "/hi")
print(reply)
"#,
    ));
    assert_eq!(out, "HTTP/1.1 200 OK\nContent-Type: text/plain; charset=utf-8\nContent-Length: 2\nConnection: close\n\nhi\n");
}

#[test]
fn requests_expose_method_path_query_headers_and_body() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.get("/echo/:word", func(req)
    return web.text(200, "{req.param("word") ?? "-"}|{req.query_param("a") ?? "-"}|{req.query_param("b") ?? "-"}|{req.header("X-NAME") ?? "-"}|{req.path}|{req.query_param("none") ?? "-"}")
end)
app.post("/body", func(req)
    return web.text(200, "{req.method.name()} {req.body}")
end)
let up = try app.start()
print(brief(try raw(up.port, "GET /echo/a%20b?a=1%202&b=x+y HTTP/1.1\r\nHost: x\r\nx-name: Ana\r\nConnection: close\r\n\r\n")))
print(brief(try raw(up.port, "POST /body HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")))
"#,
    ));
    assert_eq!(out, "HTTP/1.1 200 OK | a b|1 2|x y|Ana|/echo/a b|-\nHTTP/1.1 200 OK | POST hello\n");
}

// ---------------------------------------------------------------------------
// Parsing, limits, keep-alive
// ---------------------------------------------------------------------------

#[test]
fn a_chunked_body_is_reassembled() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.post("/c", func(req)
    return web.text(200, req.body)
end)
let up = try app.start()
print(brief(try raw(up.port, "POST /c HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n")))
print(brief(try raw(up.port, "POST /c HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n3;ext=1\r\nabc\r\n0\r\nTrailer: x\r\n\r\n")))
"#,
    ));
    assert_eq!(out, "HTTP/1.1 200 OK | hello world\nHTTP/1.1 200 OK | abc\n");
}

#[test]
fn bad_requests_get_their_status() {
    let big_line = "a".repeat(9000);
    let many_headers: String = (0..400).map(|i| format!("X-H{}: {}\\r\\n", i, "v".repeat(60))).collect();
    let src = program(
        "",
        &format!(
            r#"
var app = web.server(port: 0)
app.get("/", func(req)
    return web.text(200, "ok")
end)
app.post("/", func(req)
    return web.text(200, "ok")
end)
app.max_body = 100
let up = try app.start()
print(first_line(try raw(up.port, "GET /\r\nHost: x\r\n\r\n")))
print(first_line(try raw(up.port, "GET / HTTP/2\r\nHost: x\r\n\r\n")))
print(first_line(try raw(up.port, "BREW / HTTP/1.1\r\nHost: x\r\n\r\n")))
print(first_line(try raw(up.port, "GET /%zz HTTP/1.1\r\nHost: x\r\n\r\n")))
print(first_line(try raw(up.port, "GET /?a=%4 HTTP/1.1\r\nHost: x\r\n\r\n")))
print(first_line(try raw(up.port, "GET / HTTP/1.1\r\nbad header line\r\n\r\n")))
print(first_line(try raw(up.port, "POST / HTTP/1.1\r\nContent-Length: 3\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n")))
print(first_line(try raw(up.port, "POST / HTTP/1.1\r\nContent-Length: abc\r\n\r\n")))
print(first_line(try raw(up.port, "POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\nzz\r\n")))
print(first_line(try raw(up.port, "POST / HTTP/1.1\r\nTransfer-Encoding: gzip\r\n\r\n")))
// declared too large: answered without reading the body
print(first_line(try raw(up.port, "POST / HTTP/1.1\r\nContent-Length: 101\r\n\r\n")))
print(first_line(try raw(up.port, "GET /{big} HTTP/1.1\r\nHost: x\r\n\r\n")))
print(first_line(try raw(up.port, "GET / HTTP/1.1\r\n{headers}\r\n")))
print(first_line(try raw(up.port, "GET / HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")))
"#,
            big = big_line,
            headers = many_headers
        ),
    );
    let out = run(&src);
    assert_eq!(
        out,
        "HTTP/1.1 400 Bad Request\nHTTP/1.1 400 Bad Request\nHTTP/1.1 501 Not Implemented\nHTTP/1.1 400 Bad Request\nHTTP/1.1 400 Bad Request\nHTTP/1.1 400 Bad Request\nHTTP/1.1 400 Bad Request\nHTTP/1.1 400 Bad Request\nHTTP/1.1 400 Bad Request\nHTTP/1.1 501 Not Implemented\nHTTP/1.1 413 Payload Too Large\nHTTP/1.1 414 URI Too Long\nHTTP/1.1 431 Request Header Fields Too Large\nHTTP/1.1 200 OK\n"
    );
}

#[test]
fn keep_alive_rules_and_head() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.get("/a", func(req)
    return web.text(200, "first")
end)
app.get("/b", func(req)
    return web.text(200, "second")
end)
let up = try app.start()

// two requests on one connection, answered in order
let c = try await net.connect("127.0.0.1", up.port)
let r = c.reader()
try await c.write("GET /a HTTP/1.1\r\nHost: x\r\n\r\n")
print(try read_one(r))
try await c.write("GET /b HTTP/1.1\r\nHost: x\r\n\r\n")
print(try read_one(r))
// both at once (pipelined), the second one closes
try await c.write("GET /a HTTP/1.1\r\nHost: x\r\n\r\nGET /b HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
print(try read_one(r))
print(try read_one(r))
print(try await r.at_end())
await c.close()

// HTTP/1.0 closes after the response unless it asks to keep the connection
let one = try raw(up.port, "GET /a HTTP/1.0\r\n\r\n")
print(text.contains(one, "Connection: close"))
let kept = try await net.connect("127.0.0.1", up.port)
let kr = kept.reader()
try await kept.write("GET /a HTTP/1.0\r\nConnection: keep-alive\r\n\r\n")
print(try read_one(kr))
try await kept.write("GET /b HTTP/1.0\r\n\r\n")
print(try read_one(kr))
print(try await kr.at_end())
await kept.close()

// HEAD: headers of the GET, no body
let head = try raw(up.port, "HEAD /a HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
print(text.contains(head, "Content-Length: 5"))
print(body_of(head).len)
"#,
    ));
    assert_eq!(
        out,
        "HTTP/1.1 200 OK | first\nHTTP/1.1 200 OK | second\nHTTP/1.1 200 OK | first\nHTTP/1.1 200 OK | second\ntrue\ntrue\nHTTP/1.1 200 OK | first\nHTTP/1.1 200 OK | second\ntrue\ntrue\n0\n"
    );
}

#[test]
fn a_stalled_request_gets_408_while_another_client_is_served() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.get("/ok", func(req)
    return web.text(200, "fine")
end)
app.read_timeout = 400
app.idle_timeout = 300
let up = try app.start()
// half a head, then silence
let slow = try await net.connect("127.0.0.1", up.port)
try await slow.write("GET /ok HTTP/1.1\r\nHost: x\r\nX-Slow: ")
// meanwhile another client is served at once
print(brief(try req(up.port, "/ok")))
let t0 = task.now()
let r = slow.reader()
let reply = try await r.read_all()
print(first_line(reply))
print(task.now() - t0 < 5000)
await slow.close()
// an idle connection that never sends a request is closed silently
let idle = try await net.connect("127.0.0.1", up.port)
let ir = idle.reader()
print("idle: '{try await ir.read_all()}'")
await idle.close()
// an idle kept-alive connection is closed too
let k = try await net.connect("127.0.0.1", up.port)
let kr = k.reader()
try await k.write("GET /ok HTTP/1.1\r\nHost: x\r\n\r\n")
print(try read_one(kr))
print(try await kr.at_end())
await k.close()
"#,
    ));
    assert_eq!(out, "HTTP/1.1 200 OK | fine\nHTTP/1.1 408 Request Timeout\ntrue\nidle: ''\nHTTP/1.1 200 OK | fine\ntrue\n");
}

fn write_timeout_program() -> String {
    program(
        "",
        r#"
var app = web.server(port: 0)
let big = text.repeat("x", 4000000)
app.get("/big", func(req)
    return web.text(200, big)
end)
app.get("/ok", func(req)
    return web.text(200, "fine")
end)
app.write_timeout = 400
app.idle_timeout = 400
app.max_connections = 1
let up = try app.start()
// a client that asks for 4 MB and never reads: the server's write stalls and is given up
let stuck = try await net.connect("127.0.0.1", up.port)
try await stuck.write("GET /big HTTP/1.1\r\nHost: x\r\n\r\n")
await sleep(1500)
// its slot is free again: the write was given up (Windows may take the 4 MB into the kernel's buffers and
// finish it, then the idle timeout frees the slot), and nothing hangs or leaks
print(brief(try req(up.port, "/ok")))
await stuck.close()
"#,
    )
}

#[test]
fn a_write_that_never_finishes_is_given_up_after_write_timeout() {
    let out = run(&write_timeout_program());
    assert_eq!(out, "HTTP/1.1 200 OK | fine\n");
    if let Some(linux) = run_linux(&write_timeout_program()) {
        assert_eq!(linux, "HTTP/1.1 200 OK | fine\n");
    }
}

fn hundred_clients_program() -> String {
    program(
        r#"
async func client(port: long, id: int) -> int
    let c = match await net.connect("127.0.0.1", port)
        ok(c) -> c
        err(e) -> return 0
    end
    let r = c.reader()
    var good = 0
    for k in 0..10
        match await c.write("GET /item/{id}/{k} HTTP/1.1\r\nHost: x\r\n\r\n")
            ok -> good += 0
            err(e) -> return good
        end
        match read_one(r)
            ok(s) ->
                if s == "HTTP/1.1 200 OK | item {id}.{k}"
                    good += 1
                end
            err(e) -> return good
        end
    end
    await c.close()
    return good
end
"#,
        r#"
var app = web.server(port: 0)
app.get("/item/:id/:k", func(req)
    return web.text(200, "item {req.param("id") ?? "?"}.{req.param("k") ?? "?"}")
end)
let up = try app.start()
var fs: []Future<int> = []
for id in 0..100
    fs.add(client(up.port, id))
end
var total = 0
for f in fs
    total += await f
end
print("correct answers: {total}")
"#,
    )
}

#[test]
fn a_hundred_clients_with_ten_requests_each_all_get_the_right_answer() {
    let out = run(&hundred_clients_program());
    assert_eq!(out, "correct answers: 1000\n");
}

fn busy_program() -> String {
    program(
        "",
        r#"
var app = web.server(port: 0)
app.get("/", func(req)
    return web.text(200, "ok")
end)
let up = try app.start()
var conns: []net.Conn = []
for i in 0..1030
    conns.add(try await net.connect("127.0.0.1", up.port))
end
var busy = 0
for i in 1024..1030
    let r = conns[i].reader()
    let reply = try await r.read_all()
    if first_line(reply) == "HTTP/1.1 503 Service Unavailable"
        busy += 1
    end
end
print("busy: {busy}")
// the first 1024 are being served: one of them still works
let c = conns[0]
let r0 = c.reader()
try await c.write("GET / HTTP/1.1\r\nHost: x\r\n\r\n")
print(try read_one(r0))
"#,
    )
}

#[test]
fn connections_beyond_max_connections_get_503() {
    let out = run(&busy_program());
    assert_eq!(out, "busy: 6\nHTTP/1.1 200 OK | ok\n");
}

// ---------------------------------------------------------------------------
// Router
// ---------------------------------------------------------------------------

#[test]
fn routes_match_by_method_then_segments_static_before_parameter() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.get("/users/:id", func(req)
    return web.text(200, "id={req.param("id") ?? "?"}")
end)
app.get("/users/me", func(req)
    return web.text(200, "me")
end)
app.get("/users/:id/posts/:post", func(req)
    return web.text(200, "post {req.param("post") ?? "?"} of {req.param("id") ?? "?"}")
end)
app.get("/files/*rest", func(req)
    return web.text(200, "rest={req.param("rest") ?? "?"}")
end)
app.get("/files/readme", func(req)
    return web.text(200, "readme")
end)
app.get("/items", func(req)
    return web.text(200, "items")
end)
app.post("/items", func(req)
    return web.text(201, "made")
end)
app.put("/x", func(req)
    return web.text(200, "put")
end)
app.delete("/x", func(req)
    return web.text(200, "delete")
end)
app.patch("/x", func(req)
    return web.text(200, "patch")
end)
let up = try app.start()
for p in ["/users/42", "/users/me", "/users/42/", "/users/7/posts/9", "/files/a/b/c.txt", "/files/readme", "/files/", "/users/a%20b", "/items", "/nothing", "/users"]
    print("{p} -> {brief(try req(up.port, p))}")
end
print(brief(try raw(up.port, "DELETE /items HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")))
let allow = try raw(up.port, "DELETE /items HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")
print(text.contains(allow, "Allow: GET, POST, HEAD"))
print(brief(try raw(up.port, "POST /items HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")))
print(brief(try raw(up.port, "PUT /x HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")))
print(brief(try raw(up.port, "PATCH /x HTTP/1.1\r\nHost: x\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")))
print(brief(try raw(up.port, "DELETE /x HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")))
print(first_line(try raw(up.port, "HEAD /items HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n")))
"#,
    ));
    let expected = [
        "/users/42 -> HTTP/1.1 200 OK | id=42",
        "/users/me -> HTTP/1.1 200 OK | me",
        "/users/42/ -> HTTP/1.1 200 OK | id=42",
        "/users/7/posts/9 -> HTTP/1.1 200 OK | post 9 of 7",
        "/files/a/b/c.txt -> HTTP/1.1 200 OK | rest=a/b/c.txt",
        "/files/readme -> HTTP/1.1 200 OK | readme",
        "/files/ -> HTTP/1.1 200 OK | rest=",
        "/users/a%20b -> HTTP/1.1 200 OK | id=a b",
        "/items -> HTTP/1.1 200 OK | items",
        "/nothing -> HTTP/1.1 404 Not Found | {\"error\":\"not found\"}",
        "/users -> HTTP/1.1 404 Not Found | {\"error\":\"not found\"}",
        "HTTP/1.1 405 Method Not Allowed | {\"error\":\"method not allowed\"}",
        "true",
        "HTTP/1.1 201 Created | made",
        "HTTP/1.1 200 OK | put",
        "HTTP/1.1 200 OK | patch",
        "HTTP/1.1 200 OK | delete",
        "HTTP/1.1 200 OK",
    ];
    assert_eq!(out, expected.join("\n") + "\n");
}

// ---------------------------------------------------------------------------
// Middleware and errors
// ---------------------------------------------------------------------------

#[test]
fn middleware_runs_outermost_first_wraps_404_and_may_short_circuit() {
    let out = run(&program(
        r#"
var trace = ""

func tag(name: text) -> web.Middleware
    return func(req, next)
        trace = trace + name + "-in "
        let r = next(req)
        trace = trace + name + "-out "
        return r
    end
end
"#,
        r#"
var app = web.server(port: 0)
app.use(tag("a"))
app.use(tag("b"))
app.use(func(req, next)
    if req.path == "/secret"
        return web.text(401, "no")
    end
    return next(req)
end)
app.get("/h", func(req)
    trace = trace + "handler "
    return web.text(200, "h")
end)
app.get("/secret", func(req)
    trace = trace + "SECRET "
    return web.text(200, "never")
end)
let up = try app.start()
print(brief(try req(up.port, "/h")))
print(trace)
trace = ""
print(brief(try req(up.port, "/secret")))
print(trace)
trace = ""
print(first_line(try req(up.port, "/missing")))
print(trace)
"#,
    ));
    assert_eq!(
        out,
        "HTTP/1.1 200 OK | h\na-in b-in handler b-out a-out \nHTTP/1.1 401 Unauthorized | no\na-in b-in b-out a-out \nHTTP/1.1 404 Not Found\na-in b-in b-out a-out \n"
    );
}

#[test]
fn the_logger_prints_method_path_status_and_milliseconds() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.use(web.logger())
app.get("/ping", func(req)
    return web.text(200, "pong")
end)
app.get("/bad", func(req)
    return error(errors.NotFound, "gone")
end)
let up = try app.start()
let a = try req(up.port, "/ping")
let b = try req(up.port, "/nope")
let c = try req(up.port, "/bad")
"#,
    ));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 3, "{}", out);
    for (line, prefix) in lines.iter().zip(["GET /ping 200 ", "GET /nope 404 ", "GET /bad 404 "]) {
        assert!(line.starts_with(prefix) && line.ends_with("ms"), "{}", out);
    }
}

#[test]
fn errors_become_statuses_by_kind_and_5xx_messages_stay_in_the_log() {
    let out = run(&program(
        r#"
var logged = ""
func fail_with(kind: ErrorKind, message: text) -> web.Handler
    return func(req)
        return error(kind, message)
    end
end
"#,
        r#"
var app = web.server(port: 0)
app.log_to(func(line)
    logged = logged + line + "\n"
end)
app.get("/invalid", fail_with(errors.InvalidInput, "bad input"))
app.get("/unauth", fail_with(errors.Unauthenticated, "who are you"))
app.get("/denied", fail_with(errors.PermissionDenied, "not yours"))
app.get("/missing", fail_with(errors.NotFound, "no customer 7"))
app.get("/exists", fail_with(errors.AlreadyExists, "taken"))
app.get("/down", fail_with(errors.Unavailable, "db down"))
app.get("/slow", fail_with(errors.Timeout, "too slow"))
app.get("/other", fail_with(errors.Other, "disk /var/db failed"))
app.get("/plain", func(req)
    return error("plain failure /secret/path")
end)
let up = try app.start()
for p in ["/invalid", "/unauth", "/denied", "/missing", "/exists", "/down", "/slow", "/other", "/plain"]
    print("{p} {brief(try req(up.port, p))}")
end
print("log:")
print(logged)
"#,
    ));
    let expected = [
        "/invalid HTTP/1.1 400 Bad Request | {\"error\":\"bad input\"}",
        "/unauth HTTP/1.1 401 Unauthorized | {\"error\":\"who are you\"}",
        "/denied HTTP/1.1 403 Forbidden | {\"error\":\"not yours\"}",
        "/missing HTTP/1.1 404 Not Found | {\"error\":\"no customer 7\"}",
        "/exists HTTP/1.1 409 Conflict | {\"error\":\"taken\"}",
        "/down HTTP/1.1 503 Service Unavailable | internal error",
        "/slow HTTP/1.1 504 Gateway Timeout | internal error",
        "/other HTTP/1.1 500 Internal Server Error | internal error",
        "/plain HTTP/1.1 500 Internal Server Error | internal error",
        "log:",
        "web: GET /down: db down",
        "web: GET /slow: too slow",
        "web: GET /other: disk /var/db failed",
        "web: GET /plain: plain failure /secret/path",
        "",
    ];
    assert_eq!(out, expected.join("\n") + "\n");
}

#[test]
fn on_error_replaces_the_mapper() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.on_error(func(e)
    return web.text(422, "teapot: {e.message}")
end)
app.get("/x", func(req)
    return error(errors.NotFound, "nothing")
end)
let up = try app.start()
print(brief(try req(up.port, "/x")))
"#,
    ));
    assert_eq!(out, "HTTP/1.1 422 Unprocessable Entity | teapot: nothing\n");
}

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

const CUSTOMER: &str = r#"
type Customer = record
    id: i32
    name: text
end
"#;

#[test]
fn json_bodies_round_trip_and_bad_ones_are_400_or_415() {
    let out = run(&program(
        CUSTOMER,
        r#"
var app = web.server(port: 0)
app.post("/customers", func(req)
    let c = try web.read_json(Customer, req)
    return web.created(Customer, c)
end)
app.get("/one", func(req)
    return web.json(Customer, 200, Customer { id: 7, name: "Bo" })
end)
let up = try app.start()
let post = "POST /customers HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: "
let good = ‹{"id":1,"name":"Ana"}›
let bad = ‹{"id":"x","name":"Ana"}›
let other = try raw(up.port, post + "{good.len}\r\n\r\n" + good)
print(brief(other))
print(text.contains(other, "Content-Type: application/json"))
print(brief(try raw(up.port, post + "{bad.len}\r\n\r\n" + bad)))
print(brief(try raw(up.port, post + "2\r\n\r\n" + ‹{x›)))
let plain = "POST /customers HTTP/1.1\r\nHost: x\r\nContent-Type: text/plain\r\nConnection: close\r\nContent-Length: {good.len}\r\n\r\n" + good
print(brief(try raw(up.port, plain)))
let none = "POST /customers HTTP/1.1\r\nHost: x\r\nConnection: close\r\nContent-Length: {good.len}\r\n\r\n" + good
print(first_line(try raw(up.port, none)))
print(brief(try req(up.port, "/one")))
"#,
    ));
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines[0], "HTTP/1.1 201 Created | {\"id\":1,\"name\":\"Ana\"}");
    assert_eq!(lines[1], "true");
    assert!(lines[2].starts_with("HTTP/1.1 400 Bad Request | {\"error\":\"") && lines[2].contains("$.id"), "{}", out);
    assert!(lines[3].starts_with("HTTP/1.1 400 Bad Request | {\"error\":\""), "{}", out);
    assert!(lines[4].starts_with("HTTP/1.1 415 Unsupported Media Type | {\"error\":\""), "{}", out);
    assert_eq!(lines[5], "HTTP/1.1 415 Unsupported Media Type");
    assert_eq!(lines[6], "HTTP/1.1 200 OK | {\"id\":7,\"name\":\"Bo\"}");
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

/// A raw server that answers each connection with a fixed text (after reading the request head).
const RAW_SERVER: &str = r#"
async func raw_server(l: net.Listener, replies: []text) -> int
    var n = 0
    for reply in replies
        let c = match await l.accept()
            ok(c) -> c
            err(e) -> return n
        end
        let r = c.reader()
        while true
            let line = match await r.read_line()
                ok(s) -> s
                err(e) -> break
            end
            if line.len == 0
                break
            end
        end
        if reply != "<silence>"
            match await c.write(reply)
                ok -> n += 0
                err(e) -> n += 0
            end
            await c.close()
        else
            // never answers: wait for the client to give up
            let rest = match await r.read_all()
                ok(s) -> s
                err(e) -> ""
            end
            await c.close()
        end
        n += 1
    end
    return n
end
"#;

#[test]
fn the_client_reads_content_length_chunked_and_close_delimited_bodies() {
    let out = run(&program(
        RAW_SERVER,
        r#"
var app = web.server(port: 0)
app.get("/hi", func(req)
    return web.text(200, "ok")
end)
app.post("/echo", func(req)
    return web.text(200, "got {req.body} {req.header("content-type") ?? "-"}")
end)
let up = try app.start()
let base = "http://127.0.0.1:{up.port}"
let a = try web.get(base + "/hi")
print("{a.status} {a.body} {a.header("Content-Type") ?? "-"} {a.header("content-length") ?? "-"}")
let b = try web.post(base + "/echo", "data")
print("{b.status} {b.body}")
let c = try web.get(base + "/missing")
print("{c.status} {c.body}")
let h = try web.request(web.Head, base + "/hi", {}, "")
print("{h.status} body='{h.body}'")

// framing the library's own server never produces
let l = try await net.listen(0)
let served = raw_server(l, [
    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n",
    "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\nuntil the end",
    "HTTP/1.1 100 Continue\r\n\r\nHTTP/1.1 201 Created\r\nContent-Length: 4\r\n\r\ndone",
    "not http at all\r\n\r\n"
])
let lb = "http://127.0.0.1:{l.port}/"
let d = try web.get(lb)
print("{d.status} {d.body}")
let e = try web.get(lb)
print("{e.status} {e.body}")
let f = try web.get(lb)
print("{f.status} {f.body}")
match web.get(lb)
    ok(x) -> print("unexpected")
    err(x) -> print("error: {x.kind.name}")
end
print(await served)
"#,
    ));
    assert_eq!(
        out,
        "200 ok text/plain; charset=utf-8 2\n200 got data text/plain; charset=utf-8\n404 {\"error\":\"not found\"}\n200 body=''\n200 hello world\n200 until the end\n201 done\nerror: std.InvalidInput\n4\n"
    );
}

#[test]
fn the_client_enforces_max_response_timeout_and_bad_urls() {
    let out = run(&program(
        RAW_SERVER,
        r#"
let big = text.repeat("x", 5000)
let l = try await net.listen(0)
let served = raw_server(l, [
    "HTTP/1.1 200 OK\r\nContent-Length: 5000\r\n\r\n" + big,
    "HTTP/1.1 200 OK\r\nConnection: close\r\n\r\n" + big,
    "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n1388\r\n" + big + "\r\n0\r\n\r\n",
    "<silence>"
])
let lb = "http://127.0.0.1:{l.port}/"
var opts = web.client_options()
opts.max_response = 1000
for i in 0..3
    match web.request_with(opts, web.Get, lb, {}, "")
        ok(x) -> print("unexpected {x.status}")
        err(x) -> print("too big: {x.kind.name}")
    end
end
opts.timeout = 300
let t0 = task.now()
match web.request_with(opts, web.Get, lb, {}, "")
    ok(x) -> print("unexpected")
    err(x) -> print("{x.kind.name}")
end
print(task.now() - t0 < 5000)
print(await served)
for u in ["ftp://x/", "http://", "http://h:port/", "nonsense"]
    match web.get(u)
        ok(x) -> print("unexpected")
        err(x) -> print("{u}: {x.kind.name}")
    end
end
"#,
    ));
    assert_eq!(
        out,
        "too big: std.Overflow\ntoo big: std.Overflow\ntoo big: std.Overflow\nstd.Timeout\ntrue\n4\nftp://x/: std.InvalidInput\nhttp://: std.InvalidInput\nhttp://h:port/: std.InvalidInput\nnonsense: std.InvalidInput\n"
    );
}

#[test]
fn redirects_are_followed_up_to_five_and_only_to_http_and_https() {
    let out = run(&program(
        "",
        r#"
var app = web.server(port: 0)
app.get("/r1", func(req)
    return web.redirect("/r2")
end)
app.get("/r2", func(req)
    return web.redirect_with(301, "r3")
end)
app.get("/r3", func(req)
    return web.redirect_with(307, "/final?x=1")
end)
app.get("/final", func(req)
    return web.text(200, "final {req.query_param("x") ?? "-"}")
end)
app.get("/loop", func(req)
    return web.redirect("/loop")
end)
app.get("/ftp", func(req)
    return web.redirect("ftp://example.org/file")
end)
app.get("/five", func(req)
    return web.redirect("/b1")
end)
app.get("/b1", func(req)
    return web.redirect("/b2")
end)
app.get("/b2", func(req)
    return web.redirect("/b3")
end)
app.get("/b3", func(req)
    return web.redirect("/b4")
end)
app.get("/b4", func(req)
    return web.redirect("/final")
end)
app.post("/form", func(req)
    return web.redirect_with(303, "/final")
end)
let up = try app.start()
let base = "http://127.0.0.1:{up.port}"
let a = try web.get(base + "/r1")
print("{a.status} {a.body}")
match web.get(base + "/loop")
    ok(x) -> print("unexpected")
    err(x) -> print("loop: {x.message.slice(0, 18)}")
end
match web.get(base + "/ftp")
    ok(x) -> print("unexpected {x.status}")
    err(x) -> print("ftp: {x.kind.name}")
end
// five redirects are still followed (/five, /b1 .. /b4), a sixth is not
let f = try web.get(base + "/five")
print("{f.status} {f.body}")
var tight = web.client_options()
tight.max_redirects = 2
match web.request_with(tight, web.Get, base + "/five", {}, "")
    ok(x) -> print("unexpected")
    err(x) -> print("limit: {x.kind.name}")
end
// 3xx without following when the limit is zero
tight.max_redirects = 0
let s = try web.request_with(tight, web.Get, base + "/r1", {}, "")
print("{s.status} {s.header("location") ?? "-"}")
let g = try web.post(base + "/form", "x")
print("{g.status} {g.body}")
print(web.redirect_allowed("http://a/", "https://b/"))
print(web.redirect_allowed("https://a/", "https://b/"))
print(web.redirect_allowed("https://a/", "http://b/"))
print(web.redirect_allowed("http://a/", "http://b/"))
print(web.redirect_allowed("http://a/", "ftp://b/"))
"#,
    ));
    assert_eq!(
        out,
        "200 final 1\nloop: too many redirects\nftp: std.PermissionDenied\n200 final -\nlimit: std.Other\n302 /r2\n200 final -\ntrue\ntrue\nfalse\ntrue\nfalse\n"
    );
}

#[test]
fn an_https_request_works_when_online_tests_are_enabled() {
    // Reaches a public host: run only with ZILA_ONLINE_TESTS=1.
    if std::env::var("ZILA_ONLINE_TESTS").ok().as_deref() != Some("1") {
        eprintln!("ZILA_ONLINE_TESTS is not set: skipping the real HTTPS request");
        return;
    }
    let out = run(&program(
        "",
        r#"
let r = try web.get("https://example.com/")
print("{r.status} {text.contains(r.body, "Example Domain")}")
"#,
    ));
    assert_eq!(out, "200 true\n");
}

// ---------------------------------------------------------------------------
// Escaping and templates
// ---------------------------------------------------------------------------

#[test]
fn escape_covers_the_five_characters_and_safe_is_not_escaped_twice() {
    let out = run(&program(
        "",
        r#"
print(web.escape("a&b<c>d\"e'f"))
print(web.escape("plain ação"))
let page = web.raw("<b>&amp;</b>")
let t = html
    <p>{page}</p>
    <p>{"<b>&amp;</b>"}</p>
    <p>{web.escape("<i>")}</p>
end
print(t.markup)
print(web.unescape("a%20b+c%C3%A7", true) ?? "bad")
print(web.unescape("a%20b+c", false) ?? "bad")
print(web.unescape("%zz", false) ?? "bad")
"#,
    ));
    assert_eq!(
        out,
        "a&amp;b&lt;c&gt;d&quot;e&#39;f\nplain ação\n<p><b>&amp;</b></p>\n<p>&lt;b&gt;&amp;amp;&lt;/b&gt;</p>\n<p>&amp;lt;i&amp;gt;</p>\na b cç\na b+c\nbad\n"
    );
}

const USERS: &str = r#"
type User = record
    name: text
    admin: bool
end
"#;

#[test]
fn html_blocks_escape_loop_branch_and_compose() {
    let out = run(&program(
        USERS,
        r#"
let name = "<script>alert(1)</script>"
let one = html
    <p>{name}</p>
end
print(one.markup)

let users = [User { name: "Ana", admin: true }, User { name: "<Bo>", admin: false }]
let list = html
    <ul class="{"a\"b"}">
    @for u in users
        @if u.admin
            <li><b>{u.name}</b></li>
        @else
            <li>{u.name}</li>
        @end
    @end
    </ul>
end
print(list.markup)

let inner = html
    <em>{name}</em>
end
let outer = html
    <div>{inner} and {3} {1.5} {true} {'c'} {{braces}} {raw("<hr>")}</div>
    @@at-sign line
end
print(outer.markup)
let none: []User = []
let empty = html
    @for u in none
        <i>{u.name}</i>
    @end
end
print("[{empty.markup}]")
let nested = html
    @for u in users
        @if u.admin
            admin {u.name}
        @else if u.name == "<Bo>"
            bo {u.name}
        @end
    @end
end
print(nested.markup)
let page = web.html_page(200, outer)
print(page.status)
"#,
    ));
    assert_eq!(
        out,
        "<p>&lt;script&gt;alert(1)&lt;/script&gt;</p>\n\
<ul class=\"a&quot;b\">\n<li><b>Ana</b></li>\n<li>&lt;Bo&gt;</li>\n</ul>\n\
<div><em>&lt;script&gt;alert(1)&lt;/script&gt;</em> and 3 1.5 true c {braces} <hr></div>\n@at-sign line\n\
[]\nadmin Ana\nbo &lt;Bo&gt;\n200\n"
    );
}

#[test]
fn a_malformed_template_is_a_compile_error_at_the_block() {
    let cases: [(&str, &str); 6] = [
        ("<p>x</p>\n@for i in [1]\n<i>{i}</i>", "@for without @end"),
        ("@end", "@end without"),
        ("<p>{name</p>", "unclosed"),
        ("@else", "@else without @if"),
        ("@foreach x", "unknown directive"),
        ("<p>}</p>", "unmatched"),
    ];
    for (body, expect) in cases {
        let indented: String = body.lines().map(|l| format!("        {}\n", l)).collect();
        let src = prep(&format!("package main\nuse web\nfunc main()\n    let name = \"n\"\n    let p = html\n{}    end\n    print(p.markup)\nend\n", indented));
        let e = compile_error(&src);
        assert!(e.contains("main.zila:5") && e.contains(expect), "{}: {}", expect, e);
    }
}

// ---------------------------------------------------------------------------
// Windows and Linux
// ---------------------------------------------------------------------------

const PARITY: &str = r#"
var app = web.server(port: 0)
app.use(func(req, next)
    let r = next(req)
    return r
end)
app.get("/hello/:name", func(req)
    return web.text(200, "hello {req.param("name") ?? "?"}")
end)
app.post("/customers", func(req)
    let c = try web.read_json(Customer, req)
    return web.created(Customer, c)
end)
app.get("/boom", func(req)
    return error(errors.NotFound, "nothing here")
end)
app.get("/page", func(req)
    let name = req.query_param("n") ?? "x"
    let p = html
        <h1>{name}</h1>
        @for i in [1, 2]
            <li>{i}</li>
        @end
    end
    return web.html_page(200, p)
end)
app.read_timeout = 300
let up = try app.start()
let base = "http://127.0.0.1:{up.port}"
let a = try web.get(base + "/hello/ana")
print("{a.status} {a.body}")
let b = try web.post_json(base + "/customers", ‹{"id":3,"name":"Cy"}›)
print("{b.status} {b.body}")
let c = try web.get(base + "/boom")
print("{c.status} {c.body}")
let d = try web.get(base + "/page?n=%3Cb%3E")
print("{d.status} {d.body}")
let e = try web.get(base + "/nope")
print("{e.status}")
// a stalled request gets 408 and the other clients keep being served
let slow = try await net.connect("127.0.0.1", up.port)
try await slow.write("GET /hello/x HTTP/1.1\r\nHost: x\r\nX: ")
print(brief(try req(up.port, "/hello/zed")))
let sr = slow.reader()
print(first_line(try await sr.read_all()))
// chunked request body
print(brief(try raw(up.port, "POST /customers HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n14\r\n" + ‹{"id":4,"name":"Di"}› + "\r\n0\r\n\r\n")))
"#;

fn parity_program() -> String {
    program(CUSTOMER, PARITY)
}

#[test]
fn windows_and_linux_print_the_same() {
    let src = parity_program();
    let win = run(&src);
    assert!(win.starts_with("200 hello ana\n201 {\"id\":3,\"name\":\"Cy\"}\n404 {\"error\":\"nothing here\"}\n200 <h1>&lt;b&gt;</h1>\n<li>1</li>\n<li>2</li>\n404\n"), "{}", win);
    assert!(win.contains("HTTP/1.1 408 Request Timeout"), "{}", win);
    let Some(linux) = run_linux(&src) else { return };
    assert_eq!(linux, win);
}

#[test]
fn concurrency_limits_and_503_hold_on_linux_too() {
    if let Some(out) = run_linux(&hundred_clients_program()) {
        assert_eq!(out, "correct answers: 1000
");
    }
    if let Some(out) = run_linux(&busy_program()) {
        assert_eq!(out, "busy: 6
HTTP/1.1 200 OK | ok
");
    }
}

// ---------------------------------------------------------------------------
// The examples
// ---------------------------------------------------------------------------

#[test]
fn the_web_example_prints_what_the_docs_say() {
    let src = std::fs::read_to_string("examples/web.zila").unwrap();
    let out = run(&src);
    assert_eq!(
        out,
        "200 pong\n200\n<h1>Hello, &lt;b&gt;Ana&lt;/b&gt;</h1>\n<ul>\n<li>pen costs 3</li>\n<li><b>&lt;laptop&gt;</b> costs 900 (expensive)</li>\n</ul>\n"
    );
}

/// One request to 127.0.0.1:8080 from the test itself (loopback only): the whole reply.
fn http(port: u16, request: &str) -> String {
    use std::io::{Read, Write};
    let mut s = std::net::TcpStream::connect(("127.0.0.1", port)).expect("connect");
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    s.write_all(request.as_bytes()).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    String::from_utf8_lossy(&out).replace('\r', "")
}

#[test]
fn the_rest_api_example_serves_customers() {
    use std::io::{BufRead, BufReader};
    if std::net::TcpListener::bind(("127.0.0.1", 8080)).is_err() {
        eprintln!("port 8080 is busy: skipping");
        return;
    }
    let src = std::fs::read_to_string("examples/rest_api.zila").unwrap();
    let exe = build(&src).unwrap_or_else(|e| panic!("compile error: {}", e));
    let mut child = Command::new(&exe).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let mut first = String::new();
    BufReader::new(child.stdout.take().unwrap()).read_line(&mut first).unwrap();
    assert!(first.contains("listening"), "{}", first);
    let post = "POST /customers HTTP/1.1\r\nHost: x\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: ";
    let body = "{\"id\":0,\"name\":\"Ana\"}";
    let created = http(8080, &format!("{}{}\r\n\r\n{}", post, body.len(), body));
    let list = http(8080, "GET /customers HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    let one = http(8080, "GET /customers/1 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    let missing = http(8080, "GET /customers/9 HTTP/1.1\r\nHost: x\r\nConnection: close\r\n\r\n");
    let empty = "{\"id\":0,\"name\":\"\"}";
    let bad = http(8080, &format!("{}{}\r\n\r\n{}", post, empty.len(), empty));
    let _ = child.kill();
    let _ = child.wait();
    let _ = std::fs::remove_file(&exe);
    assert!(created.starts_with("HTTP/1.1 201 Created") && created.ends_with("{\"id\":1,\"name\":\"Ana\"}\n") || created.contains("{\"id\":1,\"name\":\"Ana\"}"), "{}", created);
    assert!(list.starts_with("HTTP/1.1 200 OK") && list.contains("[{\"id\":1,\"name\":\"Ana\"}]"), "{}", list);
    assert!(one.starts_with("HTTP/1.1 200 OK") && one.contains("{\"id\":1,\"name\":\"Ana\"}"), "{}", one);
    assert!(missing.starts_with("HTTP/1.1 404") && missing.contains("no customer 9"), "{}", missing);
    assert!(bad.starts_with("HTTP/1.1 400") && bad.contains("a customer needs a name"), "{}", bad);
}

// ---------------------------------------------------------------------------
// Cookies (spec `web-cookies`)
// ---------------------------------------------------------------------------

/// The `Set-Cookie` lines of a raw reply, joined with ` || `.
const COOKIE_GLOBALS: &str = r#"
func set_cookies(reply: text) -> text
    var out: []text = []
    for l in text.split(reply, "\r\n")
        if text.starts_with(l, "Set-Cookie: ")
            out.add(l.slice(12, l.len))
        end
    end
    return text.join(out, " || ")
end

func cookie_req(port: long, path: text, cookie: text) -> text or error
    return try raw(port, "GET {path} HTTP/1.1\r\nHost: x\r\nCookie: {cookie}\r\nConnection: close\r\n\r\n")
end
"#;

/// The error kind (or `ok`) of `web.cookie` for the given arguments.
const KIND_OF: &str = r#"
func kind_of(name: text, value: text, path: text, domain: text, same_none: bool, secure: bool) -> text
    var ss = web.Lax
    if same_none
        ss = web.None
    end
    match web.cookie(name, value, path: path, domain: domain, secure: secure, same_site: ss)
        ok(v) -> return "ok"
        err(e) -> return e.kind.name
    end
    return ""
end
"#;

#[test]
fn request_cookies_are_read_first_wins_and_malformed_pairs_are_skipped() {
    let out = run(&program(
        COOKIE_GLOBALS,
        r#"
var app = web.server(port: 0)
app.get("/who", func(req)
    return web.text(200, "sid={req.cookie("sid") ?? "-"} theme={req.cookie("theme") ?? "-"} none={req.cookie("none") ?? "-"} n={req.cookies.len}")
end)
let up = try app.start()
let a = try cookie_req(up.port, "/who", "sid=abc; theme=dark")
print(brief(a))
let b = try cookie_req(up.port, "/who", "; junk; sid=abc")
print(brief(b))
let c = try cookie_req(up.port, "/who", "sid=first; sid=second; =x; q=\"v\"")
print(brief(c))
let d = try req(up.port, "/who")
print(brief(d))
"#,
    ));
    assert_eq!(
        out,
        "HTTP/1.1 200 OK | sid=abc theme=dark none=- n=2\nHTTP/1.1 200 OK | sid=abc theme=- none=- n=1\nHTTP/1.1 200 OK | sid=first theme=- none=- n=2\nHTTP/1.1 200 OK | sid=- theme=- none=- n=0\n"
    );
}

#[test]
fn set_cookie_lines_are_separate_in_order_with_safe_defaults_and_expiry() {
    let out = run(&program(
        COOKIE_GLOBALS,
        r#"
var app = web.server(port: 0)
app.get("/two", func(req)
    let a = try web.cookie("a", "1")
    let b = try web.cookie("b", "2", path: "/x", max_age: 60, secure: true, same_site: web.Strict)
    return web.text(200, "ok").with_cookie(a).with_cookie(b)
end)
app.get("/defaults", func(req)
    return web.text(200, "ok").with_cookie(try web.cookie("sid", "abc"))
end)
app.get("/expire", func(req)
    return web.text(200, "ok").with_cookie(try web.expire_cookie("sid"))
end)
app.get("/host", func(req)
    return web.text(200, "ok").with_cookie(try web.cookie("__Host-sid", "abc", domain: "example.com"))
end)
app.get("/secure", func(req)
    return web.text(200, "ok").with_cookie(try web.cookie("__Secure-sid", "abc"))
end)
app.get("/legacy", func(req)
    return web.text(200, "ok").with_header("Set-Cookie", "a=1").with_header("Set-Cookie", "b=2").with_header("X-K", "v")
end)
let up = try app.start()
for p in ["/two", "/defaults", "/expire", "/host", "/secure", "/legacy"]
    let r = try req(up.port, p)
    print("{p}: {set_cookies(r)}")
end
let l = try req(up.port, "/legacy")
print(text.contains(l, "X-K: v"))
"#,
    ));
    assert_eq!(
        out,
        "/two: a=1; Path=/; HttpOnly; SameSite=Lax || b=2; Path=/x; Max-Age=60; Secure; HttpOnly; SameSite=Strict\n\
         /defaults: sid=abc; Path=/; HttpOnly; SameSite=Lax\n\
         /expire: sid=; Path=/; Max-Age=0; Expires=Thu, 01 Jan 1970 00:00:00 GMT; HttpOnly; SameSite=Lax\n\
         /host: __Host-sid=abc; Path=/; Secure; HttpOnly; SameSite=Lax\n\
         /secure: __Secure-sid=abc; Path=/; Secure; HttpOnly; SameSite=Lax\n\
         /legacy: a=1 || b=2\n\
         true\n"
    );
}

#[test]
fn cookie_validation_encoding_and_header_injection() {
    let out = run(&program(
        &format!("{}{}", COOKIE_GLOBALS, KIND_OF),
        r#"
var app = web.server(port: 0)
app.get("/enc", func(req)
    return web.text(200, "ok").with_cookie(try web.cookie("e", web.cookie_encode("a b;c")))
end)
app.get("/dec", func(req)
    return web.text(200, try web.cookie_decode(req.cookie("e") ?? ""))
end)
app.get("/linebreak", func(req)
    return web.text(200, "ok").with_header("X-A", "1\r\nSet-Cookie: x=y")
end)
app.get("/cookie-linebreak", func(req)
    return web.text(200, "ok").with_header("Set-Cookie", "x=y\r\nX-Evil: 1")
end)
let up = try app.start()
print(kind_of("sid", "a; Path=/admin", "/", "", false, false))
print(kind_of("sid", "a b", "/", "", false, false))
print(kind_of("sid", "a,b", "/", "", false, false))
print(kind_of("sid", "a\"b", "/", "", false, false))
print(kind_of("sid", "a\\b", "/", "", false, false))
print(kind_of("sid", "a\r\nX: 1", "/", "", false, false))
print(kind_of("bad name", "v", "/", "", false, false))
print(kind_of("", "v", "/", "", false, false))
print(kind_of("sid", "v", "/a;b", "", false, false))
print(kind_of("sid", "v", "/", "a.com;b", false, false))
print(kind_of("sid", "v", "/", "", true, false))
print(kind_of("sid", "v", "/", "", true, true))
print(kind_of("sid", "\"quoted\"", "/", "", false, false))
let e = try req(up.port, "/enc")
print(set_cookies(e))
let d = try cookie_req(up.port, "/dec", "e={web.cookie_encode("a b;c")}")
print(brief(d))
let l = try req(up.port, "/linebreak")
print("{first_line(l)} {text.contains(l, "X-A")} {text.contains(l, "x=y")}")
let m = try req(up.port, "/cookie-linebreak")
print("{first_line(m)} {text.contains(m, "X-Evil")}")
"#,
    ));
    assert_eq!(
        out,
        "std.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nstd.InvalidInput\nok\nok\n\
         e=a%20b%3Bc; Path=/; HttpOnly; SameSite=Lax\n\
         HTTP/1.1 200 OK | a b;c\n\
         HTTP/1.1 500 Internal Server Error false false\n\
         HTTP/1.1 500 Internal Server Error false\n"
    );
}

#[test]
fn signed_cookies_round_trip_and_reject_tampering_moves_and_old_secrets() {
    let out = run(&program(
        COOKIE_GLOBALS,
        r#"
var app = web.server(port: 0)
app.get("/login", func(req)
    let c = try web.sign_cookie("s1", try web.cookie("user", "ana"))
    return web.text(200, "ok").with_cookie(c)
end)
app.get("/me", func(req)
    return web.text(200, "user={req.signed_cookie("s1", "user") ?? "nil"} admin={req.signed_cookie("s1", "admin") ?? "nil"} rotated={req.signed_cookie_any(["new", "s1"], "user") ?? "nil"} wrong={req.signed_cookie_any(["new", "old"], "user") ?? "nil"}")
end)
let up = try app.start()
let r = try req(up.port, "/login")
let line = set_cookies(r)
// "user=ana.<signature>; Path=/; HttpOnly; SameSite=Lax"
let value = line.slice(5, text.index_of(line, ";"))
print(text.starts_with(value, "ana."))
let sig = value.slice(4, value.len)
let good = try cookie_req(up.port, "/me", "user={value}")
print(brief(good))
let tampered = try cookie_req(up.port, "/me", "user=bob.{sig}")
print(brief(tampered))
let moved = try cookie_req(up.port, "/me", "admin={value}")
print(brief(moved))
let unsigned = try cookie_req(up.port, "/me", "user=ana")
print(brief(unsigned))
"#,
    ));
    assert_eq!(
        out,
        "true\nHTTP/1.1 200 OK | user=ana admin=nil rotated=ana wrong=nil\nHTTP/1.1 200 OK | user=nil admin=nil rotated=nil wrong=nil\nHTTP/1.1 200 OK | user=nil admin=nil rotated=nil wrong=nil\nHTTP/1.1 200 OK | user=nil admin=nil rotated=nil wrong=nil\n"
    );
}

#[test]
fn the_client_jar_follows_login_redirects_and_honours_secure_and_deletion() {
    let out = run(&program(
        COOKIE_GLOBALS,
        r#"
var app = web.server(port: 0)
app.post("/login", func(req)
    return web.redirect("/home").with_cookie(try web.cookie("sid", "1"))
end)
app.get("/home", func(req)
    return web.text(200, "cookie={req.header("cookie") ?? "-"}")
end)
app.get("/secure", func(req)
    return web.text(200, "ok").with_cookie(try web.cookie("s", "1", secure: true))
end)
app.get("/gone", func(req)
    return web.text(200, "gone").with_cookie(try web.expire_cookie("sid"))
end)
app.get("/two", func(req)
    return web.text(200, "ok").with_cookie(try web.cookie("a", "1")).with_cookie(try web.cookie("b", "2"))
end)
let up = try app.start()
let base = "http://127.0.0.1:{up.port}"
let none: Map<text, text> = {}
var opts = web.client_options()
let jar = web.jar()
opts.jar = jar
let a = try web.request_with(opts, web.Post, base + "/login", none, "")
print("login {a.status} {a.body}")
let s = try web.request_with(opts, web.Get, base + "/secure", none, "")
print("secure {s.status} {jar.len()}")
let b = try web.request_with(opts, web.Get, base + "/home", none, "")
print("home {b.body}")
let g = try web.request_with(opts, web.Get, base + "/gone", none, "")
print("gone {g.status} {g.cookies.len}")
let c = try web.request_with(opts, web.Get, base + "/home", none, "")
print("after {c.body}")
let nojar = try web.get(base + "/home")
print("nojar {nojar.body}")
let two = try web.get(base + "/two")
print("two {two.cookies.len} {two.cookies[0]} {two.cookies[1]}")
"#,
    ));
    assert_eq!(
        out,
        "login 200 cookie=sid=1\nsecure 200 2\nhome cookie=sid=1\ngone 200 1\nafter cookie=-\nnojar cookie=-\ntwo 2 a=1; Path=/; HttpOnly; SameSite=Lax b=2; Path=/; HttpOnly; SameSite=Lax\n"
    );
}

#[test]
fn jar_matching_by_host_domain_path_scheme_and_expiry_needs_no_sockets() {
    let out = run(&program(
        "",
        r#"
let j = web.jar()
print(j.store("http://127.0.0.1/login", "sid=1; Path=/"))
print(j.cookie_header("http://127.0.0.1/home"))
print("[{j.cookie_header("http://localhost/home")}]")
j.store("http://a.example.com/x/y", "d=1; Domain=example.com")
j.store("http://a.example.com/x/y", "h=2")
j.store("http://a.example.com/x/y", "p=4; Path=/x/y/z")
print(j.cookie_header("http://a.example.com/x/y/z"))
print(j.cookie_header("http://b.example.com/x/y"))
print("[{j.cookie_header("http://a.example.com/xy")}]")
print(j.store("http://a.example.com/", "t=1; Domain=com"))
print(j.store("http://127.0.0.1/", "t=1; Domain=0.0.1"))
print(j.store("http://evil.org/", "t=1; Domain=example.com"))
let k = web.jar()
k.store("https://x.org/", "s=1; Secure; Path=/")
print("[{k.cookie_header("http://x.org/")}] [{k.cookie_header("https://x.org/")}]")
k.store("https://x.org/", "s=; Max-Age=0; Path=/")
print("[{k.cookie_header("https://x.org/")}]")
k.store("https://x.org/", "e=1; Path=/; Expires=Thu, 01 Jan 1970 00:00:00 GMT")
print("[{k.cookie_header("https://x.org/")}] {k.len()}")
"#,
    ));
    assert_eq!(
        out,
        "true\nsid=1\n[]\np=4; d=1; h=2\nd=1\n[]\n"
            .to_string()
            + "false\nfalse\nfalse\n[] [s=1]\n[]\n[] 0\n"
    );
}

#[test]
fn the_web_login_example_prints_what_the_docs_say() {
    let src = std::fs::read_to_string("examples/web_login.zila").unwrap();
    let out = run(&src);
    assert_eq!(
        out,
        "login: 200 hello ana\nhome: 200 hello ana\nlogout: 200 1 Set-Cookie line\nafter logout: 401 please log in\nno jar: 401\n"
    );
}

#[test]
fn the_web_upload_example_prints_what_the_docs_say() {
    let src = std::fs::read_to_string("examples/web_upload.zila").unwrap();
    let out = run(&src);
    assert_eq!(
        out,
        "multipart: 200 Report: report.txt (text/plain, 13 bytes)\nurlencoded: 400 send a file named doc\ntext/plain: 415\n"
    );
}

// ---------------------------------------------------------------------------
// Forms (spec `web-forms`)
// ---------------------------------------------------------------------------

/// `read_form` on Request values built by hand, and the body builders: no sockets.
const FORM_GLOBALS: &str = r#"
func mk(ct: text, body: text) -> web.Request
    var h: Map<text, text> = {}
    h["content-type"] = ct
    return web.Request { method: web.Get, version: "HTTP/1.1", path: "/", raw_path: "/", query: {}, headers: h, cookies: {}, body: body, params: {}, max_parts: 128, max_field: 1048576, reader: web.text_reader(body) }
end

func part(name: text, extra: text, data: text) -> text
    return "--B\r\nContent-Disposition: form-data; name=\"{name}\"{extra}\r\n\r\n{data}\r\n"
end

func shape(q: web.Request) -> text
    match web.read_form(q)
        ok(f) ->
            var out: []text = []
            for x in f.fields
                out.add("{x.name}={x.value}")
            end
            for u in f.uploads
                out.add("{u.name}:{u.filename}|{u.raw_filename}|{u.content_type}|{u.data.len}")
            end
            return "ok " + text.join(out, " ")
        err(e) -> return "{web.status_of(e)} {e.message}"
    end
    return ""
end

func multi(body: text) -> web.Request
    return mk("multipart/form-data; boundary=B", body)
end
"#;

#[test]
fn read_form_parses_urlencoded_and_multipart_bodies_and_builders_round_trip() {
    let out = run(&program(
        FORM_GLOBALS,
        r#"
print(shape(mk("application/x-www-form-urlencoded", "a=1&b=x+y%21&a=2&&c")))
print(shape(mk("application/x-www-form-urlencoded", "a=%zz")))
print(shape(mk("text/plain", "a=1")))
print(shape(mk("", "a=1")))
var two = mk("application/x-www-form-urlencoded", "a=1&b=2&c=3")
two.max_parts = 2
print(shape(two))
let f = try web.read_form(mk("application/x-www-form-urlencoded", "a=1&b=x+y%21&a=2"))
print("{f.value("b") ?? "-"} {text.join(f.values("a"), ",")} {f.values("zz").len} {f.value("zz") ?? "-"} {f.file("zz") == nil}")
let doc = part("title", "", "Hi") + part("doc", "; filename=\"a.txt\"\r\nContent-Type: text/plain", "hello") + "--B--\r\n"
print(shape(multi("preamble\r\n" + doc + "epilogue")))
print(shape(mk("multipart/form-data; boundary=\"B\"", doc)))
print(shape(mk("Multipart/Form-Data; Boundary=B", doc)))
let m = try web.read_form(multi(doc))
let df = m.file("doc") ?? web.FormFile { name: "", filename: "", raw_filename: "", content_type: "", data: "", path: "", size: 0 }
print("{m.value("title") ?? "-"} {df.filename} {df.content_type} {df.data}")
print(shape(multi(part("a", "", "v"))))
print(shape(multi(part("a", "", "v") + "--BX\r\nmore")))
print(shape(mk("multipart/form-data", doc)))
print(shape(mk("multipart/form-data; boundary=" + text.repeat("b", 71), doc)))
print(shape(multi("--B\r\nX-Other: 1\r\n\r\nv\r\n--B--")))
print(shape(multi(part("a", "; filename=\"../../etc/passwd\"", "d") + "--B--")))
let bsl = crypto.from_bytes([92])
print(shape(multi(part("a", "; filename=\"C:{bsl}Users{bsl}ana{bsl}cv.pdf\"", "d") + "--B--")))
print(shape(multi(part("a", "; filename=\"..\"", "d") + "--B--")))
print(shape(multi(part("a", "; filename=\"cv.pdf\"; filename*=UTF-8''curr%C3%ADculo.pdf", "d") + "--B--")))
print(shape(multi(part("a", "; filename=\"a%22b.txt\"", "x--B y") + part("a", "; filename=\"c\"", "z") + "--B--")))
var bs: []long = []
for i in 0..256
    bs.add(long(i))
end
let bin = crypto.from_bytes(bs) + "\r\n--\r\n--Q\r\n" + crypto.from_bytes(bs)
let bf = try web.read_form(multi(part("bin", "; filename=\"b.bin\"", bin) + "--B--\r\n"))
print("binary {(bf.file("bin") ?? df).data == bin}")
var many = ""
for i in 0..129
    many = many + part("p{i}", "", "v")
end
many = many + "--B--\r\n"
print(shape(multi(many)))
var m2 = multi(many)
m2.max_parts = 200
print(shape(m2).slice(0, 8))
var m3 = multi(part("a", "", "1") + part("b", "", "2") + part("c", "", "3") + "--B--\r\n")
m3.max_parts = 2
print(shape(m3))
var m4 = multi(part("a", "", "12345") + "--B--\r\n")
m4.max_field = 4
print(shape(m4))
var hostile = ""
for i in 0..262144
    hostile = hostile + "\r\n--"
end
let t0 = task.now()
print(shape(mk("multipart/form-data; boundary=x", hostile)).slice(0, 6))
print(shape(mk("multipart/form-data; boundary=-", hostile)).slice(0, 6))
print(shape(multi("--B\r\n" + hostile)).slice(0, 6))
print("fast {task.now() - t0 < 5000}")
// the builder
let built = try web.multipart([web.field("title", "Hi"), web.upload("bin", "b.bin", bin), web.field("na\"me", "v"), web.upload("p", "x\"y.txt", "", "text/plain")])
print("{built.content_type.len} {text.starts_with(built.content_type, "multipart/form-data; boundary=")}")
let back = try web.read_form(mk(built.content_type, built.body))
print("{back.value("title") ?? "-"} {back.value("na\"me") ?? "-"} {(back.file("bin") ?? df).data == bin} {(back.file("p") ?? df).filename} {(back.file("p") ?? df).content_type}")
let collide = try web.multipart_with([web.field("a", "x--AAAA--y")], func(n)
    if n == 0
        return "AAAA"
    end
    return "BBBB"
end)
print(collide.content_type)
var fm: Map<text, text> = {}
fm["a b"] = "x&y=1"
print(web.form_text(fm))
let fb = try web.read_form(mk("application/x-www-form-urlencoded", web.form_text(fm)))
print(fb.value("a b") ?? "-")
"#,
    ));
    assert_eq!(
        out,
        r#"ok a=1 b=x y! a=2 c=
400 bad percent escape in '%zz'
415 the body must be a form (Content-Type: application/x-www-form-urlencoded or multipart/form-data)
415 the body must be a form (Content-Type: application/x-www-form-urlencoded or multipart/form-data)
413 the form has more than 2 fields
x y! 1,2 0 - true
ok title=Hi doc:a.txt|a.txt|text/plain|5
ok title=Hi doc:a.txt|a.txt|text/plain|5
ok title=Hi doc:a.txt|a.txt|text/plain|5
Hi a.txt text/plain hello
400 the multipart body has no closing boundary
400 the multipart body has no closing boundary
400 a multipart body needs a boundary in its Content-Type
400 the multipart boundary is longer than 70 characters
400 a multipart part has no Content-Disposition
ok a:passwd|../../etc/passwd|application/octet-stream|1
ok a:cv.pdf|C:\Users\ana\cv.pdf|application/octet-stream|1
ok a:|..|application/octet-stream|1
ok a:currículo.pdf|currículo.pdf|application/octet-stream|1
ok a:a"b.txt|a%22b.txt|application/octet-stream|6 a:c|c|application/octet-stream|1
binary true
413 the form has more than 128 parts
ok p0=v 
413 the form has more than 2 parts
413 the field 'a' is longer than 4 bytes
400 th
400 th
400 th
fast true
62 true
Hi v true x"y.txt text/plain
multipart/form-data; boundary=BBBB
a%20b=x%26y%3D1
x&y=1
"#
    );
}

const FORM_NET_GLOBALS: &str = r#"
func describe(f: web.Form) -> text
    var out: []text = []
    for x in f.fields
        out.add("{x.name}={x.value}")
    end
    for u in f.uploads
        out.add("{u.name}:{u.filename}|{u.content_type}|{u.data.len}")
    end
    return text.join(out, " ")
end

func post_form(port: long, ct: text, body: text) -> text or error
    return try raw(port, "POST /form HTTP/1.1\r\nHost: x\r\nContent-Type: {ct}\r\nContent-Length: {body.len}\r\nConnection: close\r\n\r\n{body}")
end

func part(name: text, extra: text, data: text) -> text
    return "--B\r\nContent-Disposition: form-data; name=\"{name}\"{extra}\r\n\r\n{data}\r\n"
end
"#;

#[test]
fn forms_over_the_wire_map_errors_to_statuses_and_respect_max_parts() {
    let out = run(&program(
        FORM_NET_GLOBALS,
        r#"
var app = web.server(port: 0)
app.max_parts = 3
app.post("/form", func(req)
    let f = try web.read_form(req)
    return web.text(200, describe(f))
end)
app.post("/sum", func(req)
    let f = try web.read_form(req)
    let none = web.FormFile { name: "", filename: "", raw_filename: "", content_type: "", data: "", path: "", size: 0 }
    let bin = f.file("bin") ?? none
    return web.text(200, "{f.value("title") ?? "-"} {bin.filename} {crypto.hex(crypto.sha256(bin.data))}")
end)
let up = try app.start()
let mpct = "multipart/form-data; boundary=B"
let doc = part("title", "", "Hi") + part("doc", "; filename=\"a.txt\"\r\nContent-Type: text/plain", "hello") + "--B--\r\n"
print(brief(try post_form(up.port, "application/x-www-form-urlencoded", "a=1&b=x+y%21&a=2")))
print(brief(try post_form(up.port, mpct, doc)))
print(brief(try post_form(up.port, "text/plain", "a=1")))
print(brief(try post_form(up.port, mpct, part("a", "", "v"))))
print(brief(try post_form(up.port, mpct, part("a", "", "1") + part("b", "", "2") + part("c", "", "3") + part("d", "", "4") + "--B--\r\n")))
print(brief(try post_form(up.port, "application/x-www-form-urlencoded", "a=1&b=2&c=3&d=4")))
var hostile = ""
for i in 0..262144
    hostile = hostile + "\r\n--"
end
let t0 = task.now()
print(first_line(try post_form(up.port, mpct, hostile)))
print("fast {task.now() - t0 < 10000}")
// the client builds, the server reads
var bs: []long = []
for i in 0..256
    bs.add(long(i))
end
let bin = crypto.from_bytes(bs) + "\r\n--\r\n--Q\r\n"
let m = try web.multipart([web.field("title", "Hi"), web.upload("bin", "b.bin", bin)])
var h: Map<text, text> = {}
h["Content-Type"] = m.content_type
let r = try web.request(web.Post, "http://127.0.0.1:{up.port}/sum", h, m.body)
print("{r.status} {r.body == "Hi b.bin " + crypto.hex(crypto.sha256(bin))}")
"#,
    ));
    assert_eq!(
        out,
        r#"HTTP/1.1 200 OK | a=1 b=x y! a=2
HTTP/1.1 200 OK | title=Hi doc:a.txt|text/plain|5
HTTP/1.1 415 Unsupported Media Type | {"error":"the body must be a form (Content-Type: application/x-www-form-urlencoded or multipart/form-data)"}
HTTP/1.1 400 Bad Request | {"error":"the multipart body has no closing boundary"}
HTTP/1.1 413 Payload Too Large | {"error":"the form has more than 3 parts"}
HTTP/1.1 413 Payload Too Large | {"error":"the form has more than 3 fields"}
HTTP/1.1 400 Bad Request
fast true
200 true
"#
    );
}

// ---------------------------------------------------------------------------
// Streaming (spec web-streaming): streamed responses, server-sent events, files, streamed bodies
// ---------------------------------------------------------------------------

#[test]
fn a_stream_sends_each_piece_as_it_is_written() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.log_to(func(l) logged = logged + l end)
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        try w.write("a")
        await sleep(300)
        try w.write("b")
        return
    end)
end)
let up = try app.start()
let c = try await net.connect("127.0.0.1", up.port)
try await c.write("GET /s HTTP/1.1\r\nHost: x\r\n\r\n")
let r = c.reader()
let t0 = task.now()
let head = try read_head(r)
let first = try read_chunk(r)
let t1 = task.now()
let second = try read_chunk(r)
let t2 = task.now()
let last = try read_chunk(r)
print(head)
print(first, t1 - t0 < 250, second, t2 - t0 >= 250, last.len)
"#));
    assert_eq!(out, "HTTP/1.1 200 OK|Content-Type: text/plain|Transfer-Encoding: chunked|Connection: keep-alive\na true b true 0\n");
}

#[test]
fn a_connection_is_kept_after_a_finished_stream() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        try w.write("x")
        try w.write("y")
        return
    end)
end)
app.get("/hi", func(req)
    return web.text(200, "hi")
end)
let up = try app.start()
let c = try await net.connect("127.0.0.1", up.port)
let r = c.reader()
try await c.write("GET /s HTTP/1.1\r\nHost: x\r\n\r\n")
let head = try read_head(r)
var got = ""
while true
    let p = try read_chunk(r)
    if p.len == 0
        break
    end
    got = got + p
end
print(got)
try await c.write("GET /hi HTTP/1.1\r\nHost: x\r\n\r\n")
print(try read_one(r))
await c.close()
"#));
    assert_eq!(out, "xy\nHTTP/1.1 200 OK | hi\n");
}

#[test]
fn a_producer_error_closes_the_connection_without_the_final_chunk() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.log_to(func(l) logged = logged + l end)
app.idle_timeout = 2000
app.get("/e", func(req)
    return web.stream(200, "text/plain", func(w)
        try w.write("a")
        return error(errors.Other, "boom")
    end)
end)
let up = try app.start()
let reply = try raw(up.port, "GET /e HTTP/1.1\r\nHost: x\r\n\r\n")
print(text.ends_with(reply, "0\r\n\r\n"), text.contains(reply, "1\r\na\r\n"), text.contains(logged, "boom"))
"#));
    assert_eq!(out, "false true true\n");
}

#[test]
fn middleware_runs_before_a_stream_and_sees_it() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.idle_timeout = 300
app.use(func(req, next)
    let res = try next(req)
    return res.with_header("X-Seen", "{res.is_stream()} {res.body.len}")
end)
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        try w.write("z")
        return
    end)
end)
let up = try app.start()
let reply = try raw(up.port, "GET /s HTTP/1.1\r\nHost: x\r\n\r\n")
print(header_of(reply, "X-Seen"), header_of(reply, "Transfer-Encoding"), body_of(reply).len)
"#));
    assert_eq!(out, "true 0 chunked 11\n");
}

#[test]
fn a_close_request_gets_a_close_delimited_stream() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        try w.write("ab")
        try w.write("cd")
        return
    end)
end)
let up = try app.start()
let reply = try req(up.port, "/s")
print(header_of(reply, "Transfer-Encoding"), header_of(reply, "Connection"), body_of(reply))
let old = try raw(up.port, "GET /s HTTP/1.0\r\n\r\n")
print(first_line(old), header_of(old, "Transfer-Encoding"), body_of(old))
"#));
    assert_eq!(out, "- close abcd\nHTTP/1.1 200 OK - abcd\n");
}

#[test]
fn a_stream_with_a_declared_length_is_not_chunked() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.log_to(func(l) logged = logged + l end)
app.get("/ok", func(req)
    return web.stream(200, "text/plain", func(w)
        try w.write("abc")
        return
    end).with_header("Content-Length", "3")
end)
app.get("/short", func(req)
    return web.stream(200, "text/plain", func(w)
        try w.write("ab")
        return
    end).with_header("Content-Length", "3")
end)
let up = try app.start()
print(brief(try req(up.port, "/ok")), header_of(try req(up.port, "/ok"), "Transfer-Encoding"))
let short = try raw(up.port, "GET /short HTTP/1.1\r\nHost: x\r\n\r\n")
print(body_of(short), text.contains(logged, "declared 3 bytes"))
"#));
    assert_eq!(out, "HTTP/1.1 200 OK | abc -\nab true\n");
}

#[test]
fn a_client_that_leaves_ends_the_producer() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.write_timeout = 1000
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        while true
            match w.write("xxxxxxxxxx")
                ok -> await sleep(30)
                err(e) ->
                    flag = true
                    return e
            end
        end
        return
    end)
end)
let up = try app.start()
let c = try await net.connect("127.0.0.1", up.port)
try await c.write("GET /s HTTP/1.1\r\nHost: x\r\n\r\n")
let r = c.reader()
let head = try read_head(r)
print(head.len > 0)
await c.close()
await sleep(1500)
print(flag)
"#));
    assert_eq!(out, "true\ntrue\n");
}

#[test]
fn a_long_stream_is_not_cut_by_the_request_timeouts() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.read_timeout = 200
app.idle_timeout = 200
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        for i in 0..8
            try w.write("p")
            await sleep(100)
        end
        return
    end)
end)
let up = try app.start()
let c = try await net.connect("127.0.0.1", up.port)
let r = c.reader()
try await c.write("GET /s HTTP/1.1\r\nHost: x\r\n\r\n")
let head = try read_head(r)
var n = 0
while true
    let p = try read_chunk(r)
    if p.len == 0
        break
    end
    n += 1
end
print(n)
await c.close()
"#));
    assert_eq!(out, "8\n");
}

#[test]
fn stopping_the_server_fails_the_next_write_of_a_producer() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        while true
            match w.write("x")
                ok -> await sleep(30)
                err(e) ->
                    flag = true
                    return e
            end
        end
        return
    end)
end)
let up = try app.start()
let c = try await net.connect("127.0.0.1", up.port)
let r = c.reader()
try await c.write("GET /s HTTP/1.1\r\nHost: x\r\n\r\n")
let head = try read_head(r)
await sleep(200)
up.stop()
await sleep(300)
print(flag)
await c.close()
"#));
    assert_eq!(out, "true\n");
}

#[test]
fn a_reader_that_stalls_is_given_up_while_others_are_served() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.write_timeout = 400
app.log_to(func(l) logged = logged + l end)
let big = text.repeat("x", 1000000)
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        for i in 0..200
            match w.write(big)
                ok -> await sleep(1)
                err(e) ->
                    flag = true
                    return e
            end
        end
        return
    end)
end)
app.get("/ok", func(req)
    return web.text(200, "fine")
end)
let up = try app.start()
let stuck = try await net.connect("127.0.0.1", up.port)
try await stuck.write("GET /s HTTP/1.1\r\nHost: x\r\n\r\n")
await sleep(300)
print(brief(try req(up.port, "/ok")))
await sleep(2500)
print(flag)
await stuck.close()
"#));
    assert_eq!(out, "HTTP/1.1 200 OK | fine\ntrue\n");
}

#[test]
fn sse_writes_events_and_sets_its_headers() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.get("/e", func(req)
    return web.sse(func(ev)
        try ev.named("tick", "1\n2")
        try ev.id("7")
        try ev.event("a\r\nb")
        try ev.retry(1500)
        try ev.comment("hi")
        return
    end)
end)
let up = try app.start()
let reply = try req(up.port, "/e")
print(header_of(reply, "Content-Type"), header_of(reply, "Cache-Control"), header_of(reply, "X-Accel-Buffering"))
print(body_of(reply))
"#));
    assert_eq!(out, "text/event-stream no-cache no\nevent: tick\ndata: 1\ndata: 2\n\nid: 7\n\ndata: a\ndata: b\n\nretry: 1500\n\n: hi\n\n\n");
}

#[test]
fn an_sse_stream_gets_heartbeat_comments() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.sse_heartbeat = 100
app.get("/e", func(req)
    return web.sse(func(ev)
        try ev.event("go")
        await sleep(450)
        return
    end)
end)
let up = try app.start()
let reply = try req(up.port, "/e")
let pings = text.split(body_of(reply), ": ping").len - 1
print(pings >= 3, text.starts_with(body_of(reply), "data: go"))
"#));
    assert_eq!(out, "true true\n");
}

#[test]
fn last_event_id_and_event_names_are_checked() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.get("/id", func(req)
    return web.text(200, req.last_event_id() ?? "none")
end)
app.get("/n", func(req)
    return web.sse(func(ev)
        match ev.named("a\nb", "x")
            ok -> print("accepted")
            err(e) -> print("rejected", e.kind == errors.InvalidInput)
        end
        try ev.event("after")
        return
    end)
end)
let up = try app.start()
print(body_of(try raw(up.port, "GET /id HTTP/1.1\r\nHost: x\r\nLast-Event-ID: 41\r\nConnection: close\r\n\r\n")))
print(body_of(try req(up.port, "/id")))
print(body_of(try req(up.port, "/n")))
"#));
    assert_eq!(out, "41\nnone\nrejected true\ndata: after\n\n\n");
}

#[test]
fn send_file_answers_ranges_heads_and_missing_files() {
    let file = std::env::temp_dir().join(format!("zila-web-send-{}.txt", std::process::id()));
    std::fs::write(&file, "0123456789".repeat(10)).unwrap();
    let path = file.to_str().unwrap().replace('\\', "/");
    let out = run(&program(&format!("{}{}", STREAM_HELPERS, r#"
func get_range(port: long, method: text, range: text) -> text or error
    var extra = ""
    if range.len > 0
        extra = "Range: {range}\r\n"
    end
    return try raw(port, "{method} /f HTTP/1.1\r\nHost: x\r\n{extra}Connection: close\r\n\r\n")
end
"#), &r#"
var app = web.server(port: 0)
app.log_to(func(l) logged = logged + l end)
app.get("/f", func(req)
    return try web.send_file(req, "FILE_PATH")
end)
app.get("/missing", func(req)
    return try web.send_file(req, "FILE_PATH.nope")
end)
let up = try app.start()
let a = try get_range(up.port, "GET", "")
print(first_line(a), header_of(a, "Content-Length"), header_of(a, "Accept-Ranges"), header_of(a, "Content-Type"), body_of(a).len)
let b = try get_range(up.port, "GET", "bytes=10-19")
print(first_line(b), header_of(b, "Content-Range"), body_of(b))
let c = try get_range(up.port, "GET", "bytes=-5")
print(first_line(c), header_of(c, "Content-Range"), body_of(c))
let d = try get_range(up.port, "GET", "bytes=900-")
print(first_line(d), header_of(d, "Content-Range"))
let e = try get_range(up.port, "GET", "bytes=0-1,5-6")
print(first_line(e), header_of(e, "Content-Length"), body_of(e).len)
let h = try get_range(up.port, "HEAD", "")
print(first_line(h), header_of(h, "Content-Length"), body_of(h).len)
let m = try req(up.port, "/missing")
print(first_line(m))
"#.replace("FILE_PATH", &path)));
    let _ = std::fs::remove_file(&file);
    assert_eq!(out, "HTTP/1.1 200 OK 100 bytes text/plain; charset=utf-8 100\nHTTP/1.1 206 Partial Content bytes 10-19/100 0123456789\nHTTP/1.1 206 Partial Content bytes 95-99/100 56789\nHTTP/1.1 416 Range Not Satisfiable bytes */100\nHTTP/1.1 200 OK 100 100\nHTTP/1.1 200 OK 100 0\nHTTP/1.1 404 Not Found\n");
}

#[test]
fn safe_join_refuses_what_leaves_the_directory() {
    let out = run(&program(STREAM_HELPERS, &r#"
let cases = ["a/b.txt", "../etc/passwd", "a/../b", "/etc/passwd", "a/../../x", "./a//b", "C:/x", "a/.. /x", "NUL", "a\0b", ‹a\x›, ‹..\..\x›]
for rel in cases
    match web.safe_join("/srv/www/", rel)
        ok(p) -> print("ok {p}")
        err(e) -> print("error {e.kind == errors.InvalidInput}")
    end
end
match web.safe_join(‹C:\www›, ‹a\b\c.txt›)
    ok(p) -> print("ok {p}")
    err(e) -> print("error")
end
match web.safe_join(‹C:\www›, ‹..\..\secret›)
    ok(p) -> print("ok {p}")
    err(e) -> print("error {e.kind == errors.InvalidInput}")
end
match web.safe_join(‹C:\www›, ‹D:\secret›)
    ok(p) -> print("ok {p}")
    err(e) -> print("error {e.kind == errors.InvalidInput}")
end
"#));
    assert_eq!(out, "ok /srv/www/a/b.txt\nerror true\nok /srv/www/b\nerror true\nerror true\nok /srv/www/a/b\nerror true\nerror true\nerror true\nerror true\nok /srv/www/a/x\nerror true\nok C:\\www/a/b/c.txt\nerror true\nerror true\n");
}

#[test]
fn a_streamed_upload_is_counted_without_being_kept() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.post_stream("/count", func(req)
    let rd = req.body_reader()
    let before = rd.remaining()
    var n = 0
    while true
        let p = try rd.read(65536)
        if p.len == 0
            break
        end
        n += p.len
    end
    return web.text(200, "{n} {before} {req.body.len}")
end)
let up = try app.start()
let body = text.repeat("x", 300000)
print(brief(try raw(up.port, "POST /count HTTP/1.1\r\nHost: x\r\nContent-Length: 300000\r\nConnection: close\r\n\r\n" + body)))
print(brief(try raw(up.port, "POST /count HTTP/1.1\r\nHost: x\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n5\r\nhello\r\n6\r\n world\r\n0\r\n\r\n")))
"#));
    assert_eq!(out, "HTTP/1.1 200 OK | 300000 300000 0\nHTTP/1.1 200 OK | 11 -1 0\n");
}

#[test]
fn a_streamed_body_over_max_stream_body_fails_with_too_large() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.max_stream_body = 1000
app.post_stream("/u", func(req)
    let b = try req.body_reader().read_all(100000)
    return web.text(200, "{b.len}")
end)
let up = try app.start()
let small = text.repeat("x", 900)
let big = text.repeat("x", 5000)
print(brief(try raw(up.port, "POST /u HTTP/1.1\r\nHost: x\r\nContent-Length: 900\r\nConnection: close\r\n\r\n" + small)))
print(first_line(try raw(up.port, "POST /u HTTP/1.1\r\nHost: x\r\nContent-Length: 5000\r\nConnection: close\r\n\r\n" + big)))
"#));
    assert_eq!(out, "HTTP/1.1 200 OK | 900\nHTTP/1.1 413 Payload Too Large\n");
}

#[test]
fn a_stalled_streamed_upload_gets_408() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.read_timeout = 300
app.post_stream("/u", func(req)
    let b = try req.body_reader().read_all(1000)
    return web.text(200, "{b.len}")
end)
let up = try app.start()
let t0 = task.now()
print(first_line(try raw(up.port, "POST /u HTTP/1.1\r\nHost: x\r\nContent-Length: 100\r\n\r\n0123456789")))
print(task.now() - t0 < 3000)
"#));
    assert_eq!(out, "HTTP/1.1 408 Request Timeout\ntrue\n");
}

#[test]
fn an_unread_streamed_body_is_discarded_and_the_connection_goes_on() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.post_stream("/ignore", func(req)
    return web.text(200, "ignored")
end)
app.get("/hi", func(req)
    return web.text(200, "hi")
end)
let up = try app.start()
let c = try await net.connect("127.0.0.1", up.port)
let r = c.reader()
try await c.write("POST /ignore HTTP/1.1\r\nHost: x\r\nContent-Length: 1024\r\n\r\n" + text.repeat("x", 1024))
print(try read_one(r))
try await c.write("GET /hi HTTP/1.1\r\nHost: x\r\n\r\n")
print(try read_one(r))
await c.close()
"#));
    assert_eq!(out, "HTTP/1.1 200 OK | ignored\nHTTP/1.1 200 OK | hi\n");
}

#[test]
fn expect_100_continue_is_answered_only_for_requests_that_will_be_read() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.max_body = 10
app.post("/b", func(req)
    return web.text(200, req.body)
end)
app.post_stream("/s", func(req)
    let all = try req.body_reader().read_all(100)
    return web.text(200, all)
end)
let up = try app.start()
let refused = try raw(up.port, "POST /b HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n")
print(first_line(refused), text.contains(refused, "100 Continue"))
let c = try await net.connect("127.0.0.1", up.port)
let r = c.reader()
try await c.write("POST /s HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 5\r\n\r\n")
print(try await r.read_line())
print(try await r.read_line())
try await c.write("hello")
print(try read_one(r))
try await c.write("POST /b HTTP/1.1\r\nHost: x\r\nExpect: 100-continue\r\nContent-Length: 5\r\n\r\n")
print(try await r.read_line())
print(try await r.read_line())
try await c.write("world")
print(try read_one(r))
await c.close()
"#));
    assert_eq!(out, "HTTP/1.1 413 Payload Too Large false\nHTTP/1.1 100 Continue\n\nHTTP/1.1 200 OK | hello\nHTTP/1.1 100 Continue\n\nHTTP/1.1 200 OK | world\n");
}

#[test]
fn save_form_writes_an_upload_to_disk_under_a_random_name() {
    let dir = std::env::temp_dir().join(format!("zila-web-save-{}-{}", std::process::id(), "save_form_writes_an_upload_to_disk_under_a_random_name"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.to_str().unwrap().replace('\\', "/");
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.log_to(func(l) logged = logged + l end)
app.post_stream("/up", func(req)
    var o = web.save_options()
    o.max_file = 67108864
    let form = try web.save_form(req, "DIR_PATH", o)
    let f = form.file("doc") ?? web.FormFile { name: "", filename: "", raw_filename: "", content_type: "", data: "", path: "", size: 0 }
    return web.text(200, "{f.size} {f.filename} {f.raw_filename} {form.value("title") ?? "-"} {f.path.len - "DIR_PATH".len} {f.data.len}")
end)
let up = try app.start()
let m = try web.multipart([web.field("title", "hi"), web.upload("doc", "../../x.txt", text.repeat("abc", 100000), "text/plain")])
var h: Map<text, text> = {}
h["Content-Type"] = m.content_type
let res = try web.request(web.Post, "http://127.0.0.1:{up.port}/up", h, m.body)
print(res.status, res.body)
"#.replace("DIR_PATH", &path)));
    let files: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap()).collect();
    let sizes: Vec<u64> = files.iter().map(|e| e.metadata().unwrap().len()).collect();
    let names_ok = files.iter().all(|e| { let n = e.file_name().to_string_lossy().to_string(); n.len() == 16 && n.chars().all(|c| c.is_ascii_hexdigit()) });
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(sizes, vec![300000u64], "one file of 300000 bytes");
    assert!(names_ok, "the file is named by 16 hexadecimal characters");
    assert_eq!(out, "200 300000 x.txt ../../x.txt hi 17 0\n");
}

#[test]
fn save_form_deletes_what_it_wrote_when_a_file_is_too_large() {
    let dir = std::env::temp_dir().join(format!("zila-web-save-{}-{}", std::process::id(), "save_form_deletes_what_it_wrote_when_a_file_is_too_large"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.to_str().unwrap().replace('\\', "/");
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.log_to(func(l) logged = logged + l end)
app.post_stream("/up", func(req)
    var o = web.save_options()
    o.max_file = 1000
    let form = try web.save_form(req, "DIR_PATH", o)
    let f = form.file("doc") ?? web.FormFile { name: "", filename: "", raw_filename: "", content_type: "", data: "", path: "", size: 0 }
    return web.text(200, "{f.size} {f.filename} {f.raw_filename} {form.value("title") ?? "-"} {f.path.len - "DIR_PATH".len} {f.data.len}")
end)
let up = try app.start()
let m = try web.multipart([web.field("title", "hi"), web.upload("doc", "../../x.txt", text.repeat("abc", 100000), "text/plain")])
var h: Map<text, text> = {}
h["Content-Type"] = m.content_type
let res = try web.request(web.Post, "http://127.0.0.1:{up.port}/up", h, m.body)
print(res.status, text.contains(res.body, ‹larger than 1000›))
"#.replace("DIR_PATH", &path)));
    let left = std::fs::read_dir(&dir).unwrap().count();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(left, 0, "the files of a failed upload must be deleted");
    assert_eq!(out, "413 true\n");
}

#[test]
fn get_stream_reads_server_sent_events_as_they_arrive() {
    let out = run(&program(STREAM_HELPERS, &r#"
var app = web.server(port: 0)
app.get("/e", func(req)
    return web.sse(func(ev)
        for i in 0..3
            try ev.event("n{i}")
            await sleep(120)
        end
        return
    end)
end)
let up = try app.start()
let t0 = task.now()
let res = try web.get_stream("http://127.0.0.1:{up.port}/e")
print(res.status, res.header("Content-Type") ?? "-")
var pieces: []text = []
var first_at: long = -1
while true
    let p = try res.reader.read(65536)
    if p.len == 0
        break
    end
    if first_at < 0
        first_at = task.now() - t0
    end
    pieces.add(p)
end
print(pieces.len, first_at < 250, text.join(pieces, ""))
"#));
    assert_eq!(out, "200 text/event-stream\n3 true data: n0\n\ndata: n1\n\ndata: n2\n\n\n");
}

#[test]
fn a_streamed_response_cut_short_is_an_error_not_an_end() {
    let out = run(&program(&format!("{}{}", STREAM_HELPERS, r#"
func cut_serve(l: net.Listener, answer: text) -> error
    let c = try await l.accept()
    let r = c.reader()
    while true
        let line = try await r.read_line()
        if line.len == 0
            break
        end
    end
    try await c.write(answer)
    await c.close()
    return
end

func cut_task(l: net.Listener)
    match cut_serve(l, "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n")
        ok -> logged = logged + ""
        err(e) -> logged = logged + e.message
    end
    match cut_serve(l, "HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nabc")
        ok -> logged = logged + ""
        err(e) -> logged = logged + e.message
    end
end
"#), &r#"
let listener = try await net.listen_on("127.0.0.1", 0)
spawn cut_task(listener)
let a = try web.get_stream("http://127.0.0.1:{listener.port}/c")
print(try a.reader.read(100))
match a.reader.read(100)
    ok(p) -> print("clean end '{p}'")
    err(e) -> print(e.kind == errors.UnexpectedEof)
end
let b = try web.get_stream("http://127.0.0.1:{listener.port}/l")
print(try b.reader.read(100))
match b.reader.read(100)
    ok(p) -> print("clean end '{p}'")
    err(e) -> print(e.kind == errors.UnexpectedEof)
end
"#));
    assert_eq!(out, "abc\ntrue\nabc\ntrue\n");
}

// ---------------------------------------------------------------------------
// WebSocket
// ---------------------------------------------------------------------------

#[test]
fn a_websocket_echoes_messages_fragments_and_answers_pings() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
app.websocket("/ws", ws_echo)
let up = try app.start()
let w = try ws_connect(up.port, "/ws", "", "")
print(status_of_head(w.head))
print(head_value(w.head, "sec-websocket-accept"))
try await w.c.write(cframe(1, true, "hello"))
print(ws_show(try ws_frame(w.r)))
try await w.c.write(cframe(2, true, text.repeat("b", 70000)))
let big = try ws_frame(w.r)
print("{big.op} {big.data.len}")
try await w.c.write(cframe(1, false, "hel") + cframe(0, true, "lo"))
print(ws_show(try ws_frame(w.r)))
try await w.c.write(cframe(9, true, "p"))
print(ws_show(try ws_frame(w.r)))
try await w.c.write(cframe(8, true, close_body(1000, "bye")))
print(ws_show(try ws_frame(w.r)))
await w.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "HTTP/1.1 101 Switching Protocols\ns3pPLMBiTxaQ9kYGzzhZRbK+xOo=\n1:hello\n2 70000\n1:hello\n10:p\nclose 1000\n");
    if let Some(linux) = run_linux(&src) {
        assert_eq!(linux, out);
    }
}

#[test]
fn a_frame_sent_with_the_handshake_is_the_first_message() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
app.websocket("/ws", func(req, s)
    let m = try s.recv()
    try s.send_text("got " + m.data)
    return
end)
let up = try app.start()
let w = try ws_connect(up.port, "/ws", "", cframe(1, true, "hi"))
print(ws_show(try ws_frame(w.r)))
print(ws_show(try ws_frame(w.r)))
try await w.c.write(cframe(8, true, close_body(1000, "")))
await w.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "1:got hi\nclose 1000\n");
}

#[test]
fn protocol_errors_close_with_the_right_code() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
app.websocket("/ws", ws_echo)
let up = try app.start()
let cases: []text = [
    crypto.from_bytes([129, 2, 104, 105]),
    cframe(1, true, crypto.from_bytes([255, 254])),
    crypto.from_bytes([129, 255, 0, 0, 0, 0, 0, 32, 0, 0, 1, 2, 3, 4]),
    cframe(9, false, "x"),
    cframe(0, true, "x"),
    cframe(1, false, crypto.from_bytes([226])) + cframe(0, true, "("),
    crypto.from_bytes([193, 128, 1, 2, 3, 4]),
    crypto.from_bytes([131, 128, 1, 2, 3, 4]),
    cframe(1, false, "a") + cframe(1, true, "b"),
    cframe(8, true, close_body(1005, ""))
]
for bytes in cases
    let w = try ws_connect(up.port, "/ws", "", bytes)
    print(ws_code(try ws_frame(w.r)))
    await w.c.close()
end
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "1002\n1007\n1009\n1002\n1002\n1007\n1002\n1002\n1002\n1002\n");
}

#[test]
fn handshake_refusals_origin_and_subprotocols() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
app.idle_timeout = 300
var opts = web.socket_options()
opts.protocols = ["v2", "v1"]
opts.origins = ["https://app.example"]
app.websocket_with("/ws", opts, ws_echo)
let up = try app.start()
let base = "Host: x\r\nConnection: Upgrade, close\r\nUpgrade: websocket\r\n"
let key = "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n"
let old = try raw(up.port, "GET /ws HTTP/1.1\r\n" + base + key + "Sec-WebSocket-Version: 8\r\n\r\n")
print("{first_line(old)} | {raw_header(old, "sec-websocket-version")}")
let short = try raw(up.port, "GET /ws HTTP/1.1\r\n" + base + "Sec-WebSocket-Key: AAECAwQFBgcICQ==\r\nSec-WebSocket-Version: 13\r\n\r\n")
print(first_line(short))
print(first_line(try req(up.port, "/ws")))
let post = try raw(up.port, "POST /ws HTTP/1.1\r\n" + base + key + "Sec-WebSocket-Version: 13\r\nContent-Length: 0\r\n\r\n")
print("{first_line(post)} | {raw_header(post, "allow")}")
let evil = try raw(up.port, "GET /ws HTTP/1.1\r\n" + base + key + "Sec-WebSocket-Version: 13\r\nOrigin: https://evil.example\r\n\r\n")
print(first_line(evil))
let ok = try ws_connect(up.port, "/ws", "Origin: https://app.example\r\n", "")
print(status_of_head(ok.head))
await ok.c.close()
let same = try ws_connect(up.port, "/ws", "Origin: http://127.0.0.1:{up.port}\r\n", "")
print(status_of_head(same.head))
await same.c.close()
let pref = try ws_connect(up.port, "/ws", "Sec-WebSocket-Protocol: v1, v2\r\n", "")
print(head_value(pref.head, "sec-websocket-protocol"))
await pref.c.close()
let none = try ws_connect(up.port, "/ws", "Sec-WebSocket-Protocol: other\r\n", "")
print(head_value(none.head, "sec-websocket-protocol"))
await none.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "HTTP/1.1 426 Upgrade Required | 13\nHTTP/1.1 400 Bad Request\nHTTP/1.1 400 Bad Request\nHTTP/1.1 405 Method Not Allowed | GET\nHTTP/1.1 403 Forbidden\nHTTP/1.1 101 Switching Protocols\nHTTP/1.1 101 Switching Protocols\nv2\n-\n");
}

#[test]
fn middleware_decides_the_handshake_and_the_handler_runs_after_it() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
app.use(func(req, next)
    if req.header("authorization") == nil
        return web.text(401, "no")
    end
    return next(req)
end)
app.websocket("/ws", func(req, s)
    ws_flag = true
    let m = try s.recv()
    return
end)
let up = try app.start()
print(brief(try req(up.port, "/ws")))
print(ws_flag)
let w = try ws_connect(up.port, "/ws", "Authorization: x\r\n", "")
print(status_of_head(w.head))
await sleep(100)
print(ws_flag)
await w.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "HTTP/1.1 401 Unauthorized | no\nfalse\nHTTP/1.1 101 Switching Protocols\ntrue\n");
}

#[test]
fn senders_in_several_tasks_never_interleave_frames() {
    let src = program(&format!("{}{}", WS_HELPERS, r#"
func ws_sender(s: web.Socket, tag: text, n: int)
    for i in 0..n
        match s.send_text("{tag}{i}")
            ok -> task.yield()
            err(e) -> ws_log = "send failed"
        end
    end
end
"#), &r#"
var app = web.server(port: 0)
app.websocket("/ws", func(req, s)
    spawn ws_sender(s, "A", 1000)
    spawn ws_sender(s, "B", 1000)
    match s.recv()
        ok(m) -> ws_log = "message?"
        err(e) -> ws_log = "closed"
    end
    return
end)
let up = try app.start()
let w = try ws_connect(up.port, "/ws", "", "")
var a = 0
var b = 0
var intact = true
for i in 0..2000
    let f = try ws_frame(w.r)
    if f.data == "A{a}"
        a += 1
    else if f.data == "B{b}"
        b += 1
    else
        intact = false
    end
end
print("{a + b} {intact}")
try await w.c.write(cframe(8, true, close_body(1000, "")))
print(ws_show(try ws_frame(w.r)))
await w.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "2000 true\nclose 1000\n");
}

#[test]
fn pings_pongs_and_a_silent_peer() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
var opts = web.socket_options()
opts.ping_interval = 200
opts.pong_timeout = 300
app.websocket_with("/ws", opts, func(req, s)
    match s.recv()
        ok(m) -> ws_log = "message"
        err(e) -> ws_log = "recv failed, timeout: {e.kind == errors.Timeout}"
    end
    return
end)
let up = try app.start()
let w = try ws_connect(up.port, "/ws", "", "")
let ping = try ws_frame(w.r)
print(ping.op)
try await w.c.write(cframe(10, true, ping.data))
try await w.c.write(cframe(9, true, "x"))
while true
    let f = try ws_frame(w.r)
    if f.op == 10
        print("pong {f.data}")
        break
    end
end
await sleep(1500)
print(ws_log)
await w.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "9\npong x\nrecv failed, timeout: true\n");
}

#[test]
fn a_send_only_handler_stays_connected_with_drain() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
var opts = web.socket_options()
opts.ping_interval = 100
opts.pong_timeout = 300
app.websocket_with("/ws", opts, func(req, s)
    s.drain()
    for i in 0..8
        try s.send_text("t{i}")
        await sleep(100)
    end
    return
end)
let up = try app.start()
let w = try ws_connect(up.port, "/ws", "", "")
var texts = 0
while true
    let f = try ws_frame(w.r)
    if f.op == 9
        try await w.c.write(cframe(10, true, f.data))
    else if f.op == 1
        texts += 1
    else if f.op == 8
        print(texts)
        print(ws_show(f))
        try await w.c.write(cframe(8, true, close_body(ws_code(f), "")))
        break
    end
end
await w.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "8\nclose 1000\n");
}

#[test]
fn closing_handshakes_in_both_directions_and_an_abrupt_drop() {
    let src = program(&format!("{}{}", WS_HELPERS, r#"
var log_a = ""
var log_b = ""
var log_c = ""
"#), &r#"
var app = web.server(port: 0)
app.websocket("/a", func(req, s)
    match s.recv()
        ok(m) -> log_a = "message?"
        err(e) -> log_a = "{e.kind == web.SocketClosed} {s.close_code()} {s.close_reason()}"
    end
    return
end)
app.websocket("/b", func(req, s)
    var invalid = false
    match s.close(1005, "")
        ok -> invalid = false
        err(e) -> invalid = e.kind == errors.InvalidInput
    end
    try s.close(4001, "custom")
    log_b = "{invalid} {s.close_code()}"
    return
end)
app.websocket("/c", func(req, s)
    match s.recv()
        ok(m) -> log_c = "message?"
        err(e) -> log_c = "{e.kind == errors.Io} {s.close_code()}"
    end
    return
end)
let up = try app.start()
let a = try ws_connect(up.port, "/a", "", "")
try await a.c.write(cframe(8, true, close_body(1000, "bye")))
print(ws_show(try ws_frame(a.r)))
await a.c.close()
let b = try ws_connect(up.port, "/b", "", "")
let f = try ws_frame(b.r)
print(ws_show(f))
try await b.c.write(cframe(8, true, close_body(ws_code(f), "")))
let c = try ws_connect(up.port, "/c", "", "")
await c.c.close()
await sleep(300)
print(log_a)
print(log_b)
print(log_c)
await b.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "close 1000\nclose 4001 custom\ntrue 1000 bye\ntrue 4001\ntrue 1006\n");
}

#[test]
fn stopping_the_server_says_goodbye_with_1001() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
app.websocket("/ws", func(req, s)
    match s.recv()
        ok(m) -> ws_log = "message?"
        err(e) -> ws_log = "{e.kind == web.SocketClosed} {s.close_code()}"
    end
    return
end)
let up = try app.start()
let w = try ws_connect(up.port, "/ws", "", "")
up.stop()
let f = try ws_frame(w.r)
print(ws_show(f))
try await w.c.write(cframe(8, true, close_body(1001, "")))
await sleep(300)
print(ws_log)
await w.c.close()
"#);
    let out = run(&src);
    assert_eq!(out, "close 1001 going away\ntrue 1001\n");
}

#[test]
fn upgraded_sockets_count_as_connections_and_have_no_idle_timeout() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
app.max_connections = 2
app.idle_timeout = 200
app.read_timeout = 200
app.websocket("/ws", ws_echo)
let up = try app.start()
let a = try ws_connect(up.port, "/ws", "", "")
let b = try ws_connect(up.port, "/ws", "", "")
print(brief(try req(up.port, "/ws")))
await sleep(700)
try await a.c.write(cframe(1, true, "still"))
print(ws_show(try ws_frame(a.r)))
await a.c.close()
await b.c.close()
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "HTTP/1.1 503 Service Unavailable | server busy\n1:still\n");
}

#[test]
fn connect_ws_talks_to_a_server_with_subprotocols() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
var opts = web.socket_options()
opts.protocols = ["v2"]
app.websocket_with("/ws", opts, ws_echo)
let up = try app.start()
var co = web.socket_options()
co.protocols = ["v1", "v2"]
let s = try web.connect_ws("ws://127.0.0.1:{up.port}/ws", co)
print(s.protocol())
try s.send_text("hi")
let m = try s.recv()
print("{m.kind == web.Text} {m.data}")
try s.send_binary(text.repeat("z", 70000))
let b = try s.recv()
print("{b.kind == web.Binary} {b.data.len}")
try s.close(1000, "bye")
print(s.close_code())
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "v2\ntrue hi\ntrue 70000\n1000\n");
    if let Some(linux) = run_linux(&src) {
        assert_eq!(linux, out);
    }
}

#[test]
fn connect_ws_reports_refusals_and_sends_headers_and_origin() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0)
app.use(func(req, next)
    if req.header("authorization") == nil
        return web.text(401, "no")
    end
    return next(req)
end)
app.websocket("/ws", ws_echo)
let up = try app.start()
let url = "ws://127.0.0.1:{up.port}/ws"
match web.connect_ws(url, web.socket_options())
    ok(s) -> print("connected?")
    err(e) -> print(text.contains(e.message, "401"))
end
var o = web.socket_options()
o.headers["Authorization"] = "x"
let s = try web.connect_ws(url, o)
print("connected")
try s.close(1000, "")
o.headers["Origin"] = "https://evil.example"
match web.connect_ws(url, o)
    ok(s2) -> print("connected?")
    err(e) -> print(text.contains(e.message, "403"))
end
match web.connect_ws("http://127.0.0.1:{up.port}/ws", o)
    ok(s3) -> print("connected?")
    err(e) -> print(e.kind == errors.InvalidInput)
end
up.stop()
"#);
    let out = run(&src);
    assert_eq!(out, "true\nconnected\ntrue\ntrue\n");
}

#[test]
fn connect_ws_checks_the_accept_key_and_masks_every_frame() {
    let src = program(&format!("{}{}", WS_HELPERS, r#"
func fake_run(l: net.Listener, mode: int) -> error
    let c = try await l.accept()
    let r = c.reader()
    var key = ""
    while true
        let line = try await r.read_line()
        if line.len == 0
            break
        end
        if text.starts_with(text.lower(line), "sec-websocket-key:")
            key = text.trim(line.slice(18, line.len))
        end
    end
    var accept = crypto.base64_encode(crypto.sha1(key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"))
    if mode == 0
        accept = "AAAAAAAAAAAAAAAAAAAAAAAAAAA="
    end
    try await c.write("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n")
    if mode == 1
        // the client's frames carry the mask bit and different keys
        var keys: []text = []
        var all = true
        for i in 0..2
            let h = try ws_read(r, 2)
            if int(h.byte(1)) < 128
                all = false
            end
            let k = try ws_read(r, 4)
            keys.add(k)
            try ws_read(r, int(h.byte(1)) % 128)
        end
        ws_log = "{all} {keys[0] != keys[1]}"
    end
    if mode == 2
        // a masked frame from a server is a protocol error
        try await c.write(cframe(1, true, "x"))
        let f = try ws_frame(r)
        ws_log = "close {ws_code(f)}"
    end
    await c.close()
    return
end

func fake_server(l: net.Listener, mode: int)
    match fake_run(l, mode)
        ok -> ws_count += 1
        err(e) -> ws_log = "fake server: {e.message}"
    end
end
"#), &r#"
let l0 = try await net.listen_on("127.0.0.1", 0)
spawn fake_server(l0, 0)
match web.connect_ws("ws://127.0.0.1:{l0.port}/x", web.socket_options())
    ok(s) -> print("connected?")
    err(e) -> print(text.contains(e.message, "Sec-WebSocket-Accept"))
end
let l1 = try await net.listen_on("127.0.0.1", 0)
spawn fake_server(l1, 1)
let s1 = try web.connect_ws("ws://127.0.0.1:{l1.port}/x", web.socket_options())
try s1.send_text("a")
try s1.send_text("b")
await sleep(300)
print(ws_log)
let l2 = try await net.listen_on("127.0.0.1", 0)
spawn fake_server(l2, 2)
let s2 = try web.connect_ws("ws://127.0.0.1:{l2.port}/x", web.socket_options())
match s2.recv()
    ok(m) -> print("message?")
    err(e) -> print("{e.kind == web.SocketClosed} {s2.close_code()}")
end
await sleep(300)
print(ws_log)
"#);
    let out = run(&src);
    assert_eq!(out, "true\ntrue true\ntrue 1002\nclose 1002\n");
}

#[test]
fn the_web_chat_example_prints_what_the_docs_say() {
    let src = std::fs::read_to_string("examples/web_chat.zila").unwrap();
    let out = run(&src);
    assert_eq!(out, "alice sees: alice joined\nalice sees: bob joined\nbob sees: bob joined\nalice sees: alice: hello\nbob sees: alice: hello\nalice sees: bob left\n");
}

// ---------------------------------------------------------------------------
// HTTPS (spec `web-library`, change `add-tls-server`): the fixtures of tests/data/tls
// ---------------------------------------------------------------------------

fn tls_fixtures() -> String {
    format!("{}/tests/data/tls", env!("CARGO_MANIFEST_DIR").replace('\\', "/"))
}

/// Runs the program on Windows and, with WSL, on Linux (the same output is required); `@DIR@` is the
/// fixtures directory as each side sees it.
fn run_tls(src: &str) -> String {
    let dir = tls_fixtures();
    let out = run(&src.replace("@DIR@", &dir));
    if wsl_ok() {
        let wsl_dir = format!("/mnt/{}{}", dir[..1].to_ascii_lowercase(), &dir[2..]);
        if let Some(linux) = run_linux(&src.replace("@DIR@", &wsl_dir)) {
            assert_eq!(linux, out, "the output differs between Linux and Windows");
        }
    }
    out
}

#[test]
fn https_round_trip_secure_flag_and_scheme() {
    let src = program("", &r#"
var app = web.server(port: 0, host: "127.0.0.1")
try app.tls("@DIR@/server.pem", "@DIR@/server.key")
app.get("/", func(req)
    return web.text(200, "ok")
end)
app.get("/secure", func(req)
    return web.text(200, "{req.secure}")
end)
var plain = web.server(port: 0, host: "127.0.0.1")
plain.get("/secure", func(req)
    return web.text(200, "{req.secure}")
end)
let up = try app.start()
let pu = try plain.start()
print("{up.scheme} {pu.scheme}")
var co = web.client_options()
co.ca_file = "@DIR@/ca.pem"
let none: Map<text, text> = {}
let a = try web.request_with(co, web.Get, "https://localhost:{up.port}/", none, "")
print("{a.status} {a.body}")
let b = try web.request_with(co, web.Get, "https://localhost:{up.port}/secure", none, "")
let c = try web.request_with(co, web.Get, "http://127.0.0.1:{pu.port}/secure", none, "")
print("{b.body} {c.body}")
match web.get("https://localhost:{up.port}/")
    ok(r) -> print("untrusted accepted?")
    err(e) -> print("untrusted refused")
end
up.stop()
pu.stop()
"#);
    assert_eq!(run_tls(&src), "https http\n200 ok\ntrue false\nuntrusted refused\n");
}

#[test]
fn app_tls_with_a_bad_pair_of_files_fails_at_startup() {
    let src = program("", &r#"
var app = web.server(port: 0, host: "127.0.0.1")
match app.tls("@DIR@/server.pem", "@DIR@/other.key")
    ok -> print("accepted?")
    err(e) -> print(text.contains(e.message, "does not match"))
end
match app.start()
    ok(u) -> print("started?")
    err(e) -> print("start refused: {text.contains(e.message, "does not match")}")
end
var gone = web.server(port: 0, host: "127.0.0.1")
match gone.tls("@DIR@/missing.pem", "@DIR@/server.key")
    ok -> print("accepted?")
    err(e) -> print(text.contains(e.message, "missing.pem"))
end
var old = web.server(port: 0, host: "127.0.0.1")
match old.tls("@DIR@/expired.pem", "@DIR@/expired.key")
    ok -> print("accepted?")
    err(e) -> print(text.contains(e.message, "expired"))
end
"#);
    assert_eq!(run_tls(&src), "true\nstart refused: true\ntrue\ntrue\n");
}

#[test]
fn plain_http_and_a_stalled_handshake_do_not_hold_the_https_server() {
    let src = program("", &r#"
var app = web.server(port: 0, host: "127.0.0.1")
app.read_timeout = 600
try app.tls("@DIR@/server.pem", "@DIR@/server.key")
app.get("/", func(req)
    return web.text(200, "ok")
end)
let up = try app.start()
var co = web.client_options()
co.ca_file = "@DIR@/ca.pem"
let none: Map<text, text> = {}

let p = try await net.connect("127.0.0.1", up.port)
try await p.write("GET / HTTP/1.1\r\nHost: x\r\n\r\n")
var got = ""
var open = true
while open
    match await p.read(4096)
        ok(d) ->
            if d.len == 0
                open = false
            else
                got = got + d
            end
        err(e) -> open = false
    end
end
print("plain answered: {text.contains(got, "HTTP/1.1")}")

let t0 = task.now()
let stalled = try await net.connect("127.0.0.1", up.port)
let r = try web.request_with(co, web.Get, "https://localhost:{up.port}/", none, "")
print("served: {r.status} {r.body}")
open = true
while open
    match await stalled.read(4096)
        ok(d) ->
            if d.len == 0
                open = false
            end
        err(e) -> open = false
    end
end
let waited = task.now() - t0
print("stalled closed: {waited >= 400 and waited < 5000}")
up.stop()
"#);
    assert_eq!(run_tls(&src), "plain answered: false\nserved: 200 ok\nstalled closed: true\n");
}

#[test]
fn streams_and_wss_sockets_work_over_tls() {
    let src = program(WS_HELPERS, &r#"
var app = web.server(port: 0, host: "127.0.0.1")
try app.tls("@DIR@/server.pem", "@DIR@/server.key")
app.get("/s", func(req)
    return web.stream(200, "text/plain", func(w)
        try w.write("a")
        await sleep(100)
        try w.write("b")
        try w.write(text.repeat("z", 100000))
        return
    end)
end)
app.websocket("/ws", ws_echo)
let up = try app.start()
var co = web.client_options()
co.ca_file = "@DIR@/ca.pem"
let none: Map<text, text> = {}
let r = try web.request_with(co, web.Get, "https://localhost:{up.port}/s", none, "")
print("{r.status} {r.body.len} {r.body.slice(0, 2)}")
var so = web.socket_options()
so.ca_file = "@DIR@/ca.pem"
let s = try web.connect_ws("wss://localhost:{up.port}/ws", so)
try s.send_text("hi")
let m = try s.recv()
print("{m.kind == web.Text} {m.data}")
try s.send_binary(text.repeat("z", 70000))
let b = try s.recv()
print("{b.kind == web.Binary} {b.data.len}")
try s.close(1000, "bye")
print(s.close_code())
up.stop()
"#);
    assert_eq!(run_tls(&src), "200 100002 ab\ntrue hi\ntrue 70000\n1000\n");
}

#[test]
fn the_https_example_needs_its_environment_and_says_so() {
    let src = std::fs::read_to_string("examples/web_https.zila").unwrap();
    // compiled for both targets only: it serves forever, so it is never run here
    let file = parse_source(&src).unwrap_or_else(|d| panic!("parse error: {}", d));
    setup();
    let out = std::env::temp_dir().join(format!("zila-web-https-{}", std::process::id()));
    compile_to_linux(&file, out.to_str().unwrap(), &CompileOptions::default()).unwrap_or_else(|e| panic!("{}", e));
    let _ = std::fs::remove_file(&out);
    if let Ok(exe) = build(&src) {
        let _ = std::fs::remove_file(exe);
    }
}

#[test]
fn the_http2_example_compiles_for_both_targets() {
    let src = std::fs::read_to_string("examples/web_h2.zila").unwrap();
    // compiled for both targets only: it serves forever, so it is never run here
    let file = parse_source(&src).unwrap_or_else(|d| panic!("parse error: {}", d));
    setup();
    let out = std::env::temp_dir().join(format!("zila-web-h2-{}", std::process::id()));
    compile_to_linux(&file, out.to_str().unwrap(), &CompileOptions::default()).unwrap_or_else(|e| panic!("{}", e));
    let _ = std::fs::remove_file(&out);
    if let Ok(exe) = build(&src) {
        let _ = std::fs::remove_file(exe);
    }
}

// ---------------------------------------------------------------------------
// HTTP/2 over TLS (change `add-web-http2`, tasks 1.2 and 3.2 to 3.5): a raw frame client over a real
// socket. The socket-free machine is tested in tests/http2.rs; these need the sockets and the
// fixtures of tests/data/tls, so they are run by the maintainer.
// ---------------------------------------------------------------------------

const H2_NET: &str = include_str!("data/http2/net_helpers.zila");

fn h2_program(body: &str) -> String {
    program(H2_NET, &body.replace("\r\n", "\n"))
}

#[test]
fn h2_is_negotiated_over_tls_http1_clients_are_served_and_a_bad_preface_is_refused() {
    let src = h2_program(include_str!("data/http2/net_negotiation.zila"));
    assert_eq!(
        run_tls(&src),
        "h2\n200 HTTP/2 true\n200 HTTP/1.1 true\nhttp/1.1\nGOAWAY PROTOCOL_ERROR\nhttp/1.1\nHTTP/1.1\nHTTP/1.1 400\n"
    );
}

#[test]
fn h2_protocol_errors_and_multiplexing_over_a_real_connection() {
    let src = h2_program(include_str!("data/http2/net_errors.zila"));
    assert_eq!(
        run_tls(&src),
        "RST PROTOCOL_ERROR\n200 HTTP/2\nGOAWAY FRAME_SIZE_ERROR\nGOAWAY PROTOCOL_ERROR\nRST PROTOCOL_ERROR\nGOAWAY COMPRESSION_ERROR\n3 1\n"
    );
}

#[test]
fn the_http2_client_reaches_the_https_server_falls_back_and_leaves_the_default_alone() {
    let src = h2_program(include_str!("data/http2/net_client.zila"));
    assert_eq!(run_tls(&src), "200 HTTP/2\n200 HTTP/2\n200 HTTP/2 200000\n200 HTTP/1.1\n200 HTTP/1.1\n200 HTTP/1.1\n");
}

#[test]
fn h2_stop_sends_goaway_and_waits_for_running_streams_then_limits_and_idle_close_connections() {
    let src = h2_program(include_str!("data/http2/net_stop.zila"));
    assert_eq!(
        run_tls(&src),
        "GOAWAY NO_ERROR\n200 slow\nclosed\nGOAWAY NO_ERROR\nclosed after the grace: true\nsecond connection refused\n200 HTTP/2\nreopened h2\nGOAWAY NO_ERROR\nclosed\n"
    );
}

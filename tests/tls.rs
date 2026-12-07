//! TLS client (`use tls`). A real HTTPS request is made to a public host; the test is skipped when
//! there is no network or no native toolchain. Bad certificates are checked against badssl.com.

use zila::{compile_to_native, parse_source};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static N: AtomicUsize = AtomicUsize::new(0);

fn run(src: &str) -> Option<String> {
    let file = parse_source(src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = std::env::temp_dir().join(format!("zila-tls-test-{}-{}.exe", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    match compile_to_native(&file, exe.to_str().unwrap()) {
        Ok(()) => {}
        Err(e) if e.contains("could not find Visual Studio") || e.contains("vcvars64") => {
            eprintln!("no native toolchain: skipping");
            return None;
        }
        Err(e) => panic!("compile error: {}", e),
    }
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_file(&exe);
    Some(String::from_utf8_lossy(&out.stdout).replace('\r', "") + &String::from_utf8_lossy(&out.stderr).replace('\r', ""))
}

fn online() -> bool {
    use std::net::ToSocketAddrs;
    "example.com:443".to_socket_addrs().map(|mut a| a.next().is_some()).unwrap_or(false)
}

#[test]
fn https_request() {
    if !online() {
        eprintln!("offline: skipping");
        return;
    }
    let src = r#"package main

use tls

func main() -> error
    let conn = try await tls.connect("example.com", 443)
    try await conn.write("GET / HTTP/1.1\r\nHost: example.com\r\nConnection: close\r\n\r\n")
    var all = ""
    while true
        // a server may drop the connection after its reply without close_notify: that ends the
        // read with an error (the data may have been cut), which this test accepts
        let part = match await conn.read(4096)
            ok(p) -> p
            err(e) -> ""
        end
        if part.len == 0
            break
        end
        all = all + part
    end
    print(all.slice(0, 15))
    print(all.len > 500)
    return
end
"#;
    let Some(out) = run(src) else { return };
    assert!(out.starts_with("HTTP/1.1 200 OK") || out.starts_with("HTTP/1.1 "), "{}", out);
    assert!(out.contains("true"), "{}", out);
}

#[test]
fn bad_certificates_are_refused() {
    if !online() {
        return;
    }
    let src = r#"package main

use tls

func main() -> error
    match await tls.connect("expired.badssl.com", 443)
        ok(c) -> print("unexpected success")
        err(e) -> print("refused")
    end
    return
end
"#;
    let Some(out) = run(src) else { return };
    assert_eq!(out.trim(), "refused");
}

// ---------------------------------------------------------------------------
// Upgrading an open connection, ALPN and a private CA. They need the TLS servers of
// `tests/docker` (`docker compose -f tests/docker/compose.yml up -d --wait`, then source
// `tests/docker/env.ps1`); without `ZILA_TEST_CA` they print a skip line.
// ---------------------------------------------------------------------------

fn ca_path() -> Option<String> {
    match std::env::var("ZILA_TEST_CA") {
        Ok(p) if !p.is_empty() => Some(p.replace('\\', "/")),
        _ => {
            eprintln!("skipped: set ZILA_TEST_CA (see tests/docker/README.md) to run this test");
            None
        }
    }
}

const SSL_REQUEST: &str = "crypto.from_bytes([0, 0, 0, 8, 4, 210, 22, 47])";

fn postgres_program(upgrade: &str) -> String {
    format!(
        r#"package main

use net
use tls
use crypto

func main() -> error
    let raw = try await net.connect("127.0.0.1", 55432)
    try await raw.write({ssl})
    let answer = try await raw.read(1)
    print(answer)
{upgrade}
    return
end
"#,
        ssl = SSL_REQUEST,
        upgrade = upgrade
    )
}

#[test]
fn upgrade_starts_tls_after_a_plain_greeting() {
    let Some(ca) = ca_path() else { return };
    // after the upgrade, a Startup message gets an authentication request ('R') back, encrypted
    let tail = r#"    let opts = tls.Options{ alpn: [], require_alpn: false, ca_file: "@CA@" }
    let conn = try await tls.upgrade_with(raw, "localhost", opts)
    let startup = crypto.from_bytes([0, 0, 0, 32, 0, 3, 0, 0]) + "user" + crypto.from_bytes([0]) + "app" + crypto.from_bytes([0]) + "database" + crypto.from_bytes([0]) + "shop" + crypto.from_bytes([0, 0])
    try await conn.write(startup)
    let reply = try await conn.read(1)
    print(reply)
    print(conn.protocol() == "")"#
        .replace("@CA@", &ca);
    let Some(out) = run(&postgres_program(&tail)) else { return };
    assert_eq!(out.replace('\r', ""), "S\nR\ntrue\n", "{}", out);
}

#[test]
fn upgrade_fails_for_an_untrusted_or_wrongly_named_certificate_and_closes() {
    let Some(ca) = ca_path() else { return };
    // no CA file: the development CA is not trusted by the system
    let untrusted = "    match await tls.upgrade(raw, \"localhost\")\n        ok(c) -> print(\"unexpected success\")\n        err(e) -> print(\"refused\")\n    end\n    let after = await raw.read(1)\n    print(\"closed\")";
    let Some(out) = run(&postgres_program(untrusted)) else { return };
    assert!(out.starts_with("S\nrefused\n"), "{}", out);
    // the CA is given but the name is wrong
    let wrong = r#"    let opts = tls.Options{ alpn: [], require_alpn: false, ca_file: "@CA@" }
    match await tls.upgrade_with(raw, "wrong.example", opts)
        ok(c) -> print("unexpected success")
        err(e) -> print(e.message)
    end"#
        .replace("@CA@", &ca);
    let Some(out) = run(&postgres_program(&wrong)) else { return };
    assert!(out.starts_with("S\n") && out.contains("does not match the host name") || out.contains("not match"), "{}", out);
    assert!(!out.contains("unexpected success"), "{}", out);
}

#[test]
fn a_missing_ca_file_is_an_error_naming_the_path() {
    let Some(_ca) = ca_path() else { return };
    let tail = r#"    let opts = tls.Options{ alpn: [], require_alpn: false, ca_file: "C:/no/such/ca.pem" }
    match await tls.upgrade_with(raw, "localhost", opts)
        ok(c) -> print("unexpected success")
        err(e) -> print(e.message)
    end"#;
    let Some(out) = run(&postgres_program(tail)) else { return };
    assert!(out.contains("no/such/ca.pem"), "{}", out);
}

fn alpn_program(port: u16, alpn: &str, require: bool, ca: &str) -> String {
    format!(
        r#"package main

use tls

func main() -> error
    let opts = tls.Options{{ alpn: {alpn}, require_alpn: {require}, ca_file: "{ca}" }}
    match await tls.connect_with("localhost", {port}, opts)
        ok(conn) ->
            print("protocol=" + conn.protocol())
            try await conn.write("GET / HTTP/1.0\r\n\r\n")
            let head = try await conn.read(12)
            print(head)
        err(e) -> print(e.message)
    end
    return
end
"#
    )
}

#[test]
fn alpn_reports_the_protocol_the_server_selected() {
    let Some(ca) = ca_path() else { return };
    let Some(out) = run(&alpn_program(55444, "[\"tds/8.0\", \"http/1.1\"]", false, &ca)) else { return };
    assert!(out.starts_with("protocol=http/1.1\nHTTP/1.0 200"), "{}", out);
}

#[test]
fn alpn_required_and_absent_fails_naming_the_offered_protocols() {
    let Some(ca) = ca_path() else { return };
    // a server that ignores ALPN: connects with an empty protocol unless it is required
    let Some(out) = run(&alpn_program(55443, "[\"tds/8.0\"]", false, &ca)) else { return };
    assert!(out.starts_with("protocol=\n"), "{}", out);
    let Some(out) = run(&alpn_program(55443, "[\"tds/8.0\", \"http/1.1\"]", true, &ca)) else { return };
    assert!(out.contains("tds/8.0, http/1.1") && out.contains("none of the offered protocols"), "{}", out);
}

#[test]
fn a_private_ca_is_trusted_only_when_given_and_connect_is_unchanged() {
    let Some(ca) = ca_path() else { return };
    let with_ca = alpn_program(55443, "[]", false, &ca);
    let Some(out) = run(&with_ca) else { return };
    assert!(out.starts_with("protocol=\nHTTP/1.0 200"), "{}", out);
    let without = alpn_program(55443, "[]", false, "");
    let Some(out) = run(&without) else { return };
    assert!(out.contains("failed") && !out.contains("protocol="), "{}", out);
}

// ---------------------------------------------------------------------------
// Server side: `tls.server_config`, `tls.accept`, ALPN, close_notify, the buffered reader and
// writer. Each program listens on 127.0.0.1 (port 0) and connects to itself, so nothing reaches the
// network; they do open sockets, so the maintainer runs them (the Windows firewall may ask). The
// Linux half runs through WSL and is skipped without it; both must print the same text.
// ---------------------------------------------------------------------------

use std::process::Stdio;
use std::time::{Duration, Instant};

const SERVER_PRELUDE: &str = r#"
use tls
use net
use errors
use task
use text

// accepts one connection, reads up to 100 bytes, answers `reply`, closes; what happened as text
async func serve_ping(l: net.Listener, cfg: tls.ServerConfig, reply: text) -> text
    let raw = match await l.accept()
        ok(c) -> c
        err(e) -> return "listener: " + e.message
    end
    let conn = match await tls.accept(raw, cfg)
        ok(c) -> c
        err(e) -> return "accept failed"
    end
    let got = match await conn.read(100)
        ok(s) -> s
        err(e) -> return "read failed: " + e.message
    end
    match await conn.write(reply)
        ok -> print("")
        err(e) -> return "write failed: " + e.message
    end
    let proto = conn.protocol()
    await conn.close()
    return "server got '{got}' protocol='{proto}'"
end

func client_opts(alpn: []text) -> tls.Options
    return tls.Options{ alpn: alpn, require_alpn: false, ca_file: "@DIR@/ca.pem" }
end

func good_config(alpn: []text) -> tls.ServerConfig or error
    return tls.server_config("@DIR@/server.pem", "@DIR@/server.key", tls.ServerOptions{ alpn: alpn })
end
"#;

fn fixtures_dir() -> String {
    format!("{}/tests/data/tls", env!("CARGO_MANIFEST_DIR").replace('\\', "/"))
}

fn server_program(globals: &str, body: &str) -> String {
    let body: String = body.lines().map(|l| format!("    {}\n", l)).collect();
    format!("package main\n{}\n{}\nfunc main() -> error\n{}    return\nend\n", SERVER_PRELUDE, globals, body)
}

fn run_limited(mut cmd: Command, limit: Duration) -> String {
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
    String::from_utf8_lossy(&out.stdout).replace('\r', "") + &String::from_utf8_lossy(&out.stderr).replace('\r', "")
}

fn wsl_ok() -> bool {
    static CHECK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHECK.get_or_init(|| Command::new("wsl.exe").args(["-e", "sh", "-c", "echo ready"]).output().map(|o| String::from_utf8_lossy(&o.stdout).contains("ready")).unwrap_or(false))
}

/// Runs the program on Windows and, with WSL, on Linux; the two outputs must be the same.
fn run_both(src: &str) -> Option<String> {
    let dir = fixtures_dir();
    let windows_src = src.replace("@DIR@", &dir);
    let file = parse_source(&windows_src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = std::env::temp_dir().join(format!("zila-tls-srv-{}-{}.exe", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    match compile_to_native(&file, exe.to_str().unwrap()) {
        Ok(()) => {}
        Err(e) if e.contains("could not find Visual Studio") || e.contains("vcvars64") => {
            eprintln!("no native toolchain: skipping");
            return None;
        }
        Err(e) => panic!("compile error: {}", e),
    }
    if std::env::var("ZILA_TLS_COMPILE_ONLY").is_ok() {
        // builds both targets and runs nothing (no sockets): for checking that the programs compile
        let _ = std::fs::remove_file(&exe);
        let linux_src = src.replace("@DIR@", &dir);
        let file = parse_source(&linux_src).unwrap_or_else(|d| panic!("parse error: {}", d));
        let elf = std::env::temp_dir().join(format!("zila-tls-co-{}", std::process::id()));
        zila::codegen_x64::compile_to_linux(&file, elf.to_str().unwrap(), &zila::codegen_x64::CompileOptions::default()).unwrap_or_else(|e| panic!("linux compile error: {}", e));
        let _ = std::fs::remove_file(&elf);
        return None;
    }
    let windows = run_limited(Command::new(&exe), Duration::from_secs(60));
    let _ = std::fs::remove_file(&exe);
    if wsl_ok() {
        let wsl_dir = format!("/mnt/{}{}", dir[..1].to_ascii_lowercase(), &dir[2..]);
        let linux_src = src.replace("@DIR@", &wsl_dir);
        let file = parse_source(&linux_src).unwrap_or_else(|d| panic!("parse error: {}", d));
        let elf = std::env::temp_dir().join(format!("zila-tls-srv-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        zila::codegen_x64::compile_to_linux(&file, elf.to_str().unwrap(), &zila::codegen_x64::CompileOptions::default()).unwrap_or_else(|e| panic!("linux compile error: {}", e));
        let p = elf.to_str().unwrap().replace('\\', "/");
        let wsl = format!("/mnt/{}{}", p[..1].to_ascii_lowercase(), &p[2..]);
        let name = elf.file_name().unwrap().to_str().unwrap().to_string();
        let script = format!("cp '{}' /tmp/{n} && chmod +x /tmp/{n} && timeout 50 /tmp/{n} 2>&1; rm -f /tmp/{n}", wsl, n = name);
        let mut cmd = Command::new("wsl.exe");
        cmd.args(["-e", "sh", "-c", &script]);
        let linux = run_limited(cmd, Duration::from_secs(90));
        let _ = std::fs::remove_file(&elf);
        assert_eq!(linux, windows, "the output differs between Linux and Windows");
    } else {
        eprintln!("WSL is not available: skipping the Linux half");
    }
    Some(windows)
}

#[test]
fn server_side_compiles_for_both_targets() {
    // no sockets: only the compiler runs
    let src = server_program("", "print(\"hi\")").replace("@DIR@", &fixtures_dir());
    let file = parse_source(&src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let elf = std::env::temp_dir().join(format!("zila-tls-elf-{}", std::process::id()));
    zila::codegen_x64::compile_to_linux(&file, elf.to_str().unwrap(), &zila::codegen_x64::CompileOptions::default()).unwrap_or_else(|e| panic!("{}", e));
    let _ = std::fs::remove_file(&elf);
    let exe = std::env::temp_dir().join(format!("zila-tls-srv-compile-{}.exe", std::process::id()));
    match compile_to_native(&file, exe.to_str().unwrap()) {
        Ok(()) => {
            let _ = std::fs::remove_file(&exe);
        }
        Err(e) if e.contains("could not find Visual Studio") || e.contains("vcvars64") => {}
        Err(e) => panic!("{}", e),
    }
}

#[test]
fn tls_is_rejected_in_a_bare_metal_kernel() {
    let boot = parse_source(&std::fs::read_to_string("os/boot.zila").unwrap()).unwrap();
    let kernel = parse_source("package main\nuse tls\nfunc console_write(s: text)\nend\nfunc main()\nend\n").unwrap();
    let e = zila::codegen_x64::build_os(&boot, &kernel).unwrap_err();
    assert!(e.contains("tls") && e.contains("bare-metal"), "{}", e);
}

#[test]
fn server_config_scenarios() {
    // reads files only: no sockets
    let src = server_program(
        r#"
func attempt(label: text, cert: text, key: text)
    match tls.server_config("@DIR@/" + cert, "@DIR@/" + key, tls.ServerOptions{ alpn: [] })
        ok(c) -> print("{label}: ok")
        err(e) ->
            let msg = text.replace(e.message, "@DIR@/", "")
            print("{label}: {msg}")
    end
end
"#,
        r#"
attempt("valid", "server.pem", "server.key")
attempt("pkcs1", "server.pem", "server-pkcs1.key")
attempt("chain", "chain.pem", "server.key")
attempt("ec256", "ec.pem", "ec.key")
attempt("ec256 pkcs8", "ec.pem", "ec-pkcs8.key")
attempt("ec384", "ec384.pem", "ec384.key")
attempt("mismatch", "server.pem", "other.key")
attempt("missing", "nope.pem", "server.key")
attempt("expired", "expired.pem", "expired.key")
attempt("not a key", "server.pem", "server.pem")
"#,
    );
    let Some(out) = run_both(&src) else { return };
    let lines: Vec<&str> = out.lines().collect();
    for ok in ["valid: ok", "pkcs1: ok", "chain: ok", "ec256: ok", "ec256 pkcs8: ok", "ec384: ok"] {
        assert!(lines.contains(&ok), "{}", out);
    }
    assert!(out.contains("mismatch: TLS: the key ") && out.contains("does not match the certificate"), "{}", out);
    assert!(out.contains("missing: ") && out.contains("nope.pem"), "{}", out);
    assert!(out.contains("expired: TLS: the certificate ") && out.contains("has expired"), "{}", out);
    assert!(out.contains("not a key: TLS: the key file") && out.contains("holds no private key"), "{}", out);
}

#[test]
fn client_and_server_in_one_program() {
    let src = server_program(
        "",
        r#"
let cfg = try good_config([])
let l = try await net.listen_on("127.0.0.1", 0)
let srv = serve_ping(l, cfg, "pong")
let conn = try await tls.connect_with("localhost", l.port, client_opts([]))
try await conn.write("ping")
print("client got {try await conn.read(100)}")
print(await srv)
await conn.close()
"#,
    );
    let Some(out) = run_both(&src) else { return };
    assert_eq!(out, "client got pong\nserver got 'ping' protocol=''\n", "{}", out);
}

#[test]
fn alpn_follows_the_server_preference_and_tolerates_no_overlap() {
    let program = |server: &str, client: &str| {
        server_program(
            "",
            &format!(
                r#"
let cfg = try good_config({server})
let l = try await net.listen_on("127.0.0.1", 0)
let srv = serve_ping(l, cfg, "ok")
let conn = try await tls.connect_with("localhost", l.port, client_opts({client}))
try await conn.write("hi")
let r = try await conn.read(10)
print("client protocol='" + conn.protocol() + "'")
print(await srv)
await conn.close()
"#
            ),
        )
    };
    let Some(out) = run_both(&program("[\"h2\", \"http/1.1\"]", "[\"http/1.1\", \"h2\"]")) else { return };
    assert_eq!(out, "client protocol='h2'\nserver got 'hi' protocol='h2'\n", "{}", out);
    let Some(out) = run_both(&program("[\"h2\", \"http/1.1\"]", "[\"spdy/3\"]")) else { return };
    assert_eq!(out, "client protocol=''\nserver got 'hi' protocol=''\n", "{}", out);
    let Some(out) = run_both(&program("[\"h2\"]", "[]")) else { return };
    assert_eq!(out, "client protocol=''\nserver got 'hi' protocol=''\n", "{}", out);
}

#[test]
fn close_sends_close_notify_and_a_missing_one_is_truncation() {
    let src = server_program(
        r#"
// writes `data`, then ends the connection the polite way (`polite`) or by dropping the socket
async func end_with(l: net.Listener, cfg: tls.ServerConfig, data: text, polite: bool)
    let raw = match await l.accept()
        ok(c) -> c
        err(e) -> return
    end
    let conn = match await tls.accept(raw, cfg)
        ok(c) -> c
        err(e) -> return
    end
    match await conn.write(data)
        ok -> print("")
        err(e) -> return
    end
    if polite
        await conn.close()
    else
        await conn.raw.close()
    end
end

async func reads(l: net.Listener, polite: bool)
    let cfg = match good_config([])
        ok(c) -> c
        err(e) -> return
    end
    let t = end_with(l, cfg, "bye", polite)
    let conn = match await tls.connect_with("localhost", l.port, client_opts([]))
        ok(c) -> c
        err(e) -> return
    end
    let first = match await conn.read(100)
        ok(s) -> s
        err(e) -> "error: " + e.message
    end
    print("first='{first}'")
    let second = match await conn.read(100)
        ok(s) -> "'" + s + "'"
        err(e) -> "error: " + e.message
    end
    print("second={second}")
    await t
    // writing after close fails
    await conn.close()
    match await conn.write("late")
        ok -> print("write after close: ok")
        err(e) -> print("write after close: error")
    end
end
"#,
        r#"
let l = try await net.listen_on("127.0.0.1", 0)
await reads(l, true)
let l2 = try await net.listen_on("127.0.0.1", 0)
await reads(l2, false)
"#,
    );
    let Some(out) = run_both(&src) else { return };
    assert_eq!(
        out,
        "first='bye'\nsecond=''\nwrite after close: error\nfirst='bye'\nsecond=error: TLS: connection closed without close_notify\nwrite after close: error\n",
        "{}",
        out
    );
}

#[test]
fn the_buffered_reader_and_writer_work_over_tls() {
    let lines = server_program(
        r#"
async func lines_server(l: net.Listener, cfg: tls.ServerConfig)
    let raw = match await l.accept()
        ok(c) -> c
        err(e) -> return
    end
    let conn = match await tls.accept(raw, cfg)
        ok(c) -> c
        err(e) -> return
    end
    match await conn.write("a\nb\n")
        ok -> print("")
        err(e) -> return
    end
    await conn.close()
end
"#,
        r#"
let cfg = try good_config([])
let l = try await net.listen_on("127.0.0.1", 0)
let srv = lines_server(l, cfg)
let conn = try await tls.connect_with("localhost", l.port, client_opts([]))
let r = conn.reader()
print("line " + (try await r.read_line()))
print("line " + (try await r.read_line()))
match await r.read_line()
    ok(s) -> print("unexpected: " + s)
    err(e) -> print("end: " + e.message)
end
print(try await r.at_end())
await srv
await conn.close()
"#,
    );
    let Some(out) = run_both(&lines) else { return };
    assert_eq!(out, "line a\nline b\nend: end of file\ntrue\n", "{}", out);
    let flush = server_program(
        r#"
async func collect(l: net.Listener, cfg: tls.ServerConfig) -> text
    let raw = match await l.accept()
        ok(c) -> c
        err(e) -> return "listener: " + e.message
    end
    let conn = match await tls.accept(raw, cfg)
        ok(c) -> c
        err(e) -> return "accept failed"
    end
    let r = conn.reader()
    let all = match await r.read_all()
        ok(s) -> s
        err(e) -> "read failed: " + e.message
    end
    await conn.close()
    return "server read '{all}'"
end
"#,
        r#"
let cfg = try good_config([])
let l = try await net.listen_on("127.0.0.1", 0)
let srv = collect(l, cfg)
let conn = try await tls.connect_with("localhost", l.port, client_opts([]))
let w = conn.writer()
try await w.write("one;")
try await w.write("two;")
try await w.write("three")
try await w.flush()
await conn.close()
print(await srv)
"#,
    );
    let Some(out) = run_both(&flush) else { return };
    assert_eq!(out, "server read 'one;two;three'\n", "{}", out);
}

#[test]
fn plain_text_to_a_tls_port_and_a_stalled_handshake_fail_without_blocking_others() {
    let src = server_program(
        r#"
async func cancel_later(c: net.Conn, ms: long)
    await sleep(ms)
    c.cancel(true)
end

// accepts `n` connections; each handshake is given one second
async func handle(raw: net.Conn, cfg: tls.ServerConfig) -> text
    let timer = cancel_later(raw, 1000)
    let r = await tls.accept(raw, cfg)
    match r
        ok(conn) ->
            let got = match await conn.read(100)
                ok(s) -> s
                err(e) -> "?"
            end
            let w = await conn.write("pong")
            await conn.close()
            return "served " + got
        err(e) -> return "handshake failed"
    end
    return "?"
end

async func server_loop(l: net.Listener, cfg: tls.ServerConfig, n: int) -> []text
    var tasks: []Future<text> = []
    for i in 0..n
        let raw = match await l.accept()
            ok(c) -> c
            err(e) -> break
        end
        tasks.add(handle(raw, cfg))
    end
    var out: []text = []
    for t in tasks
        out.add(await t)
    end
    return out
end
"#,
        r#"
let cfg = try good_config([])
let l = try await net.listen_on("127.0.0.1", 0)
let srv = server_loop(l, cfg, 3)
// 1: plain HTTP to the TLS port
let plain = try await net.connect("127.0.0.1", l.port)
try await plain.write("GET / HTTP/1.1\r\nHost: x\r\n\r\n")
// 2: connects and sends nothing
let stalled = try await net.connect("127.0.0.1", l.port)
// 3: a real client is served while the others are pending
let t0 = task.now()
let conn = try await tls.connect_with("localhost", l.port, client_opts([]))
try await conn.write("ping")
print("client got {try await conn.read(100)}")
print("served quickly: {task.now() - t0 < 900}")
await conn.close()
let results = await srv
for r in results
    print(r)
end
print("handshakes gave up after the timeout: {task.now() - t0 >= 900}")
await plain.close()
await stalled.close()
"#,
    );
    let Some(out) = run_both(&src) else { return };
    assert!(out.starts_with("client got pong\nserved quickly: true\n"), "{}", out);
    assert_eq!(out.matches("handshake failed").count(), 2, "{}", out);
    assert!(out.contains("served ping") && out.ends_with("handshakes gave up after the timeout: true\n"), "{}", out);
}

#[test]
fn fifty_handshakes_at_once() {
    let src = server_program(
        r#"
async func handle(raw: net.Conn, cfg: tls.ServerConfig)
    let conn = match await tls.accept(raw, cfg)
        ok(c) -> c
        err(e) -> return
    end
    let got = match await conn.read(100)
        ok(s) -> s
        err(e) -> return
    end
    let w = await conn.write("echo " + got)
    await conn.close()
end

async func server_loop(l: net.Listener, cfg: tls.ServerConfig, n: int)
    var tasks: []Future<int> = []
    for i in 0..n
        let raw = match await l.accept()
            ok(c) -> c
            err(e) -> break
        end
        handle(raw, cfg)
    end
end

async func client(port: long, id: int) -> int
    let conn = match await tls.connect_with("localhost", port, client_opts([]))
        ok(c) -> c
        err(e) -> return 0
    end
    match await conn.write("n{id}")
        ok -> print("")
        err(e) -> return 0
    end
    let r = match await conn.read(100)
        ok(s) -> s
        err(e) -> ""
    end
    await conn.close()
    if r == "echo n{id}"
        return 1
    end
    return 0
end
"#,
        r#"
let cfg = try good_config([])
let l = try await net.listen_on("127.0.0.1", 0)
let srv = server_loop(l, cfg, 50)
var fs: []Future<int> = []
for id in 0..50
    fs.add(client(l.port, id))
end
var good = 0
for f in fs
    good += await f
end
await srv
print("correct exchanges: {good}")
"#,
    );
    let Some(out) = run_both(&src) else { return };
    assert_eq!(out, "correct exchanges: 50\n", "{}", out);
}

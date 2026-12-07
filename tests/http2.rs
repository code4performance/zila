//! The HTTP/2 connection of `use web` without sockets (add-web-http2 tasks 3.2 to 4.3): `h2_serve` runs
//! over in-memory channels, a scripted client writes raw frames and reads the server's frames back.
//! Covers the handshake, request mapping, validation errors, multiplexing, flow control, request
//! bodies and streamed responses. Nothing here opens a socket.
//!
//! The programs run in the package itself (the merge of its files compiled as `package main`
//! followed by a test body), so private functions can be called. A backslash is written `@@`.

use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Once;
use std::time::{Duration, Instant};
use zila::codegen_x64::{compile_to_linux, CompileOptions};
use zila::{compile_to_native, parse_source};

static N: AtomicUsize = AtomicUsize::new(0);
static INIT: Once = Once::new();

fn setup() {
    INIT.call_once(|| {
        let dir = std::env::temp_dir().join(format!("zila-http2-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        zila::comptime::set_cache_dir(&dir);
    });
}

fn web_source() -> String {
    let w = zila::codegen_x64::std_source("web").unwrap().replace("\r\n", "\n");
    let mut w = w.replacen("package web\n", "package main\n", 1);
    for n in ["__check_json", "__lit", "__page", "__put"] {
        w = w.replace(n, &format!("zz{}", &n[2..]));
    }
    w
}

const PRELUDE: &str = include_str!("data/http2/prelude.zila");

/// The whole program: the package, the prelude and `body`.
fn program(body: &str) -> String {
    let bs = String::from(char::from(92));
    format!("{}\n{}", web_source(), format!("{}\n{}", PRELUDE, body).replace("@@", &bs))
}

/// Runs an executable with a time limit and returns what it printed (and `[exit n]` when it failed).
fn run_limited(mut cmd: Command, limit: Duration) -> String {
    let mut child = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let start = Instant::now();
    loop {
        match child.try_wait().unwrap() {
            Some(_) => break,
            None if start.elapsed() > limit => {
                let _ = child.kill();
                let _ = child.wait();
                panic!("the program did not finish within {} s", limit.as_secs());
            }
            None => std::thread::sleep(Duration::from_millis(20)),
        }
    }
    let out = child.wait_with_output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).replace('\r', "") + &String::from_utf8_lossy(&out.stderr).replace('\r', "");
    if !out.status.success() {
        text.push_str(&format!("[exit {:?}]\n", out.status.code()));
    }
    text
}

/// Compiles the program and runs it with a time limit and returns what it printed; `None` when
/// there is no C toolchain.
fn run(body: &str) -> Option<String> {
    setup();
    let src = program(body);
    let file = parse_source(&src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = std::env::temp_dir().join(format!("zila-http2-{}-{}.exe", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    match compile_to_native(&file, exe.to_str().unwrap()) {
        Err(e) if e.contains("could not find Visual Studio") => return None,
        Err(e) => panic!("compile error: {}", e),
        Ok(_) => {}
    }
    let text = run_limited(Command::new(&exe), Duration::from_secs(60));
    let _ = std::fs::remove_file(&exe);
    Some(text)
}

fn wsl_ok() -> bool {
    static CHECK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHECK.get_or_init(|| {
        std::env::var("HTTP2_NO_LINUX").is_err()
            && Command::new("wsl.exe").args(["-e", "sh", "-c", "echo ready"]).output().map(|o| String::from_utf8_lossy(&o.stdout).contains("ready")).unwrap_or(false)
    })
}

/// The Linux half: builds the program for Linux and runs it under WSL (these programs use memory
/// only, no sockets); `None` without WSL (or with `HTTP2_NO_LINUX` set).
fn run_linux(body: &str) -> Option<String> {
    if !wsl_ok() {
        return None;
    }
    setup();
    let src = program(body);
    let file = parse_source(&src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = std::env::temp_dir().join(format!("zila-http2-{}-{}-linux", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    compile_to_linux(&file, exe.to_str().unwrap(), &CompileOptions::default()).unwrap_or_else(|e| panic!("linux compile error: {}", e));
    let p = exe.to_str().unwrap().replace('\\', "/");
    let wsl = format!("/mnt/{}{}", p[..1].to_ascii_lowercase(), &p[2..]);
    let name = exe.file_name().unwrap().to_str().unwrap().to_string();
    let script = format!("cp '{}' /tmp/{n} && chmod +x /tmp/{n} && timeout 100 /tmp/{n} 2>&1; rm -f /tmp/{n}", wsl, n = name);
    let mut cmd = Command::new("wsl.exe");
    cmd.args(["-e", "sh", "-c", &script]);
    let text = run_limited(cmd, Duration::from_secs(150));
    let _ = std::fs::remove_file(&exe);
    Some(text)
}

/// Runs a program from tests/data/http2/ and compares its output with the `.out` file beside it.
fn check(name: &str) {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/http2");
    let body = std::fs::read_to_string(dir.join(format!("{}.zila", name))).unwrap().replace("\r\n", "\n");
    let Some(out) = run(&body) else { return };
    let want_path = dir.join(format!("{}.out", name));
    if std::env::var("HTTP2_BLESS").is_ok() {
        std::fs::write(&want_path, &out).unwrap();
        return;
    }
    let want = std::fs::read_to_string(&want_path).unwrap().replace("\r\n", "\n");
    assert_eq!(out, want, "output of {} differs", name);
    // the same program built for Linux prints the same under WSL
    if let Some(linux) = run_linux(&body) {
        assert_eq!(linux, want, "output of {} differs on Linux", name);
    }
}

#[test]
fn handshake_requests_cookies_and_headers_are_mapped() {
    check("basic");
}

#[test]
fn protocol_errors_are_stream_or_connection_errors_with_the_right_codes() {
    check("errors");
}

#[test]
fn streams_are_multiplexed_limited_and_answered_in_the_order_they_finish() {
    check("mux");
}

#[test]
fn flow_control_limits_what_the_server_sends_in_both_settings_and_updates() {
    check("flow");
}

#[test]
fn request_bodies_are_buffered_or_streamed_with_credit_returned_as_they_are_read() {
    check("bodies");
}

#[test]
fn streamed_responses_sse_producer_errors_and_cancellation_work_over_data_frames() {
    check("streaming");
}

#[test]
fn floods_of_resets_acknowledgements_empty_data_and_continuations_are_cut_off_with_bounded_state() {
    check("limits");
}

#[test]
fn read_and_idle_timeouts_close_slow_requests_and_idle_connections() {
    check("timeouts");
}

#[test]
fn stop_and_a_peer_goaway_drain_the_connection_for_a_bounded_time() {
    check("shutdown");
}

#[test]
fn the_client_talks_to_the_server_connection_with_bodies_windows_and_errors() {
    check("client");
}

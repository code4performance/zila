//! HPACK (RFC 7541) and the HTTP/2 frame codec of the `web` package (spec `web-http2`), socket-free:
//! nothing here opens a socket, so this target is safe to run anywhere. The checks are Zila Lang
//! programs (tests/data/hpack/hpack_check.zila and frames_check.zila) that use only the `web`
//! package's `hpack_*` and `h2_*` functions and print `hpack ok N` / `frames ok N`, or one `FAIL
//! name` line per failed check. They read the RFC 7541 appendix C vectors from
//! tests/data/hpack/vectors.txt (the programs run with the repository as working directory).
//! Each program is built for Windows and run; the Linux half runs under WSL and is skipped
//! without it.
//!
//! Needs packages/web/hpack.zila and packages/web/http2.zila (add-web-http2 tasks 2.1-2.3, 3.1).

use zila::codegen_x64::{compile_to_linux, CompileOptions};
use zila::{compile_to_native, parse_source};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Once;

static N: AtomicUsize = AtomicUsize::new(0);
static INIT: Once = Once::new();

fn setup() {
    INIT.call_once(|| {
        let dir = std::env::temp_dir().join(format!("zila-hpack-test-cache-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        zila::comptime::set_cache_dir(&dir);
    });
}

const HPACK_CHECK: &str = include_str!("data/hpack/hpack_check.zila");
const FRAMES_CHECK: &str = include_str!("data/hpack/frames_check.zila");

fn run(src: &str) -> String {
    setup();
    let file = parse_source(src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = std::env::temp_dir().join(format!("zila-hpack-test-{}-{}.exe", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    compile_to_native(&file, exe.to_str().unwrap()).unwrap_or_else(|e| panic!("compile error: {}", e));
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_file(&exe);
    String::from_utf8_lossy(&out.stdout).replace('\r', "") + &String::from_utf8_lossy(&out.stderr).replace('\r', "")
}

fn wsl_ok() -> bool {
    Command::new("wsl.exe").args(["-e", "sh", "-c", "echo ready"]).output().map(|o| String::from_utf8_lossy(&o.stdout).contains("ready")).unwrap_or(false)
}

/// Runs the program on Linux under WSL (working directory: the repository); `None` without WSL.
fn run_linux(src: &str) -> Option<String> {
    if !wsl_ok() {
        eprintln!("WSL is not available: skipping the Linux half");
        return None;
    }
    let file = parse_source(src).unwrap();
    let exe = std::env::temp_dir().join(format!("zila-hpack-linux-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    setup();
    compile_to_linux(&file, exe.to_str().unwrap(), &CompileOptions::default()).unwrap_or_else(|e| panic!("compile error: {}", e));
    let wsl_path = |p: &str| {
        let p = p.replace('\\', "/");
        format!("/mnt/{}{}", p[..1].to_ascii_lowercase(), &p[2..])
    };
    let name = exe.file_name().unwrap().to_str().unwrap().to_string();
    let root = std::env::current_dir().unwrap();
    let script = format!(
        "cp '{}' /tmp/{n} && chmod +x /tmp/{n} && cd '{}' && /tmp/{n}",
        wsl_path(exe.to_str().unwrap()),
        wsl_path(root.to_str().unwrap()),
        n = name
    );
    let out = Command::new("wsl.exe").args(["-e", "sh", "-c", &script]).output().unwrap();
    let _ = std::fs::remove_file(&exe);
    Some(String::from_utf8_lossy(&out.stdout).replace('\r', ""))
}

fn check(src: &str, prefix: &str) {
    let out = run(src);
    assert!(out.starts_with(prefix) && !out.contains("FAIL"), "unexpected output:\n{}", out);
    eprintln!("windows: {}", out.trim());
    if let Some(linux) = run_linux(src) {
        eprintln!("linux:   {}", linux.trim());
        assert_eq!(linux, out, "Linux output differs");
    }
}

#[test]
fn hpack_integers_huffman_vectors_errors_limits_and_round_trip() {
    // RFC 7541 appendix C.1 to C.6, Huffman over all 256 bytes, every COMPRESSION_ERROR case,
    // header list size accounting, never-indexed fields, 1000 changing lists encoder -> decoder
    check(HPACK_CHECK, "hpack ok ");
}

#[test]
fn http2_frames_round_trip_with_padding_priority_and_size_and_settings_errors() {
    // every frame type built and parsed back, padding and priority fields, partial input,
    // oversized frames (also from the header alone), invalid SETTINGS, CONTINUATION splitting
    check(FRAMES_CHECK, "frames ok ");
}

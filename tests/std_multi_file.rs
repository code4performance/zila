//! A standard-library package may be several files (change `add-multi-file-std-packages`): the
//! compiler merges them like a package of a project, reports errors and definitions in the file
//! they came from, and a file of `packages/` that the compiler does not contain fails here.
//! Socket-free.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use zila::codegen_x64::{register_std_package_for_tests, std_files, std_package_check, std_package_files, std_source, std_source_for, Target};
use zila::lsp::{handle, parse_json, Json};
use zila::{compile_to_native, parse_source};

static N: AtomicUsize = AtomicUsize::new(0);

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn norm(s: &str) -> String {
    s.replace("\r\n", "\n")
}

fn files(list: &[(&str, &str)]) -> Vec<(String, String)> {
    list.iter().map(|(p, t)| (p.to_string(), t.to_string())).collect()
}

/// The `.zila` files directly in `dir` that are not `_test.zila`, sorted.
fn zila_files(dir: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter(|e| e.path().is_file()).map(|e| e.file_name().to_string_lossy().to_string()).collect())
        .unwrap_or_default();
    v.retain(|n| n.ends_with(".zila") && !n.ends_with("_test.zila"));
    v.sort();
    v
}

fn run(src: &str) -> Option<String> {
    let file = parse_source(src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = std::env::temp_dir().join(format!("zila-multi-std-{}-{}.exe", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    match compile_to_native(&file, exe.to_str().unwrap()) {
        Ok(()) => {}
        Err(e) if e.contains("could not find Visual Studio") => return None,
        Err(e) => panic!("compile error: {}", e),
    }
    let out = Command::new(&exe).output().unwrap();
    let _ = std::fs::remove_file(&exe);
    Some(String::from_utf8_lossy(&out.stdout).replace('\r', ""))
}

fn compile_error(src: &str) -> String {
    let file = parse_source(src).unwrap_or_else(|d| panic!("parse error: {}", d));
    let exe = std::env::temp_dir().join(format!("zila-multi-std-{}-{}.exe", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
    let r = compile_to_native(&file, exe.to_str().unwrap());
    let _ = std::fs::remove_file(&exe);
    r.expect_err("the program should not compile")
}

const TYPES: &str = "package mfs_two\nuse text\n\npub type Pair = record\n    pub a: int\n    pub b: int\nend\n";
const USER: &str = "package mfs_two\nuse errors\n\npub func sum(p: Pair) -> int\n    return p.a + p.b\nend\n";
const MAIN_TWO: &str = "package main\n\nuse mfs_two\n\nfunc main()\n    let p = mfs_two.Pair { a: 3, b: 4 }\n    print(\"{mfs_two.sum(p)}\")\nend\n";

#[test]
fn every_zila_file_of_an_embedded_package_directory_is_in_the_compiler() {
    let mut checked = 0;
    for e in std::fs::read_dir(root().join("packages")).unwrap().flatten() {
        if !e.path().is_dir() {
            continue;
        }
        let name = e.file_name().to_string_lossy().to_string();
        for (linux, dir) in [(false, e.path()), (true, e.path().join("linux"))] {
            let on_disk: Vec<String> = zila_files(&dir).iter().map(|f| format!("packages/{}/{}{}", name, if linux { "linux/" } else { "" }, f)).collect();
            let table: Vec<String> = std_package_files(&name, linux).map(|v| v.iter().map(|(p, _)| p.to_string()).collect()).unwrap_or_default();
            for f in &on_disk {
                assert!(table.contains(f), "{} is in the directory but not in the compiler's table (src/codegen_x64.rs)", f);
            }
            for f in &table {
                assert!(on_disk.contains(f), "{} is in the compiler's table but the file is gone", f);
            }
            assert_eq!(table, on_disk, "the table lists the files of {} in file-name order", name);
            // the embedded text is the file on disk
            for (p, text) in std_package_files(&name, linux).unwrap_or_default() {
                assert_eq!(norm(text), norm(&std::fs::read_to_string(root().join(p)).unwrap()), "{}", p);
            }
            checked += on_disk.len();
        }
    }
    assert!(checked > 10, "walked {} files", checked);
}

#[test]
fn an_embedded_library_of_one_file_is_exactly_its_file() {
    for e in std::fs::read_dir(root().join("std")).unwrap().flatten() {
        let n = e.file_name().to_string_lossy().to_string();
        let Some(name) = n.strip_suffix(".zila") else { continue };
        if name.ends_with(".linux") {
            continue;
        }
        let want = std::fs::read_to_string(e.path()).unwrap();
        assert_eq!(norm(std_source(name).unwrap_or_else(|| panic!("std/{} is not embedded", n))), norm(&want), "{}", n);
    }
    // the layout of a one-file library is the file
    let l = std_files("json", false).unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!((l[0].0.as_str(), l[0].1), ("packages/json/json.zila", 1));
}

#[test]
fn a_package_of_two_files_with_different_use_lines_builds_and_runs_in_either_order() {
    register_std_package_for_tests("mfs_two", false, files(&[("packages/mfs_two/a.zila", TYPES), ("packages/mfs_two/b.zila", USER)]));
    let merged = std_source("mfs_two").unwrap();
    assert!(merged.starts_with("package mfs_two\nuse text\nuse errors\n"), "{}", merged);
    let Some(out) = run(MAIN_TWO) else { return };
    assert_eq!(out, "7\n");
    // the same package with the files in the other order
    register_std_package_for_tests("mfs_two", false, files(&[("packages/mfs_two/b.zila", USER), ("packages/mfs_two/a.zila", TYPES)]));
    assert!(std_source("mfs_two").unwrap().starts_with("package mfs_two\nuse errors\nuse text\n"));
    assert_eq!(run(MAIN_TWO).unwrap(), "7\n");
}

#[test]
fn a_name_declared_in_two_files_names_both_files() {
    let a = "package mfs_dup\n\npub func f() -> int\n    return 1\nend\n";
    let b = "package mfs_dup\n\npub func f() -> int\n    return 2\nend\n";
    register_std_package_for_tests("mfs_dup", false, files(&[("packages/mfs_dup/a.zila", a), ("packages/mfs_dup/b.zila", b)]));
    let e = std_package_check("mfs_dup", false).unwrap_err();
    assert!(e.contains("packages/mfs_dup/a.zila") && e.contains("packages/mfs_dup/b.zila") && e.contains("'f'"), "{}", e);
}

#[test]
fn a_file_with_a_missing_or_different_package_line_names_the_file() {
    let a = "package mfs_pk\n\npub func f() -> int\n    return 1\nend\n";
    register_std_package_for_tests("mfs_pk", false, files(&[("packages/mfs_pk/a.zila", a), ("packages/mfs_pk/b.zila", "package other\n\npub func g() -> int\n    return 2\nend\n")]));
    let e = std_package_check("mfs_pk", false).unwrap_err();
    assert!(e.contains("packages/mfs_pk/b.zila") && e.contains("package other"), "{}", e);
    register_std_package_for_tests("mfs_pk", false, files(&[("packages/mfs_pk/a.zila", a), ("packages/mfs_pk/c.zila", "pub func g() -> int\n    return 2\nend\n")]));
    let e = std_package_check("mfs_pk", false).unwrap_err();
    assert!(e.contains("packages/mfs_pk/c.zila") && e.contains("no `package mfs_pk` line"), "{}", e);
}

#[test]
fn an_error_in_the_second_file_names_that_file_and_its_own_line() {
    let a = "package mfs_err\n\npub func ok() -> int\n    return 1\nend\n";
    // `bad` is on line 6 of the file, with the `package` and `use` lines above it
    let b = "package mfs_err\nuse text\n\n// padding\n\npub func bad() -> int\n    return \"not an int\"\nend\n";
    register_std_package_for_tests("mfs_err", false, files(&[("packages/mfs_err/a.zila", a), ("packages/mfs_err/b.zila", b)]));
    let layout = std_files("mfs_err", false).unwrap();
    assert_eq!(layout.iter().map(|l| l.0.as_str()).collect::<Vec<_>>(), ["packages/mfs_err/a.zila", "packages/mfs_err/b.zila"]);
    let e = compile_error("package main\n\nuse mfs_err\n\nfunc main()\n    print(\"{mfs_err.ok()}\")\n    print(\"{mfs_err.bad()}\")\nend\n");
    assert!(e.contains("packages/mfs_err/b.zila:7:"), "{}", e);
}

#[test]
fn a_linux_layer_of_two_files_replaces_the_whole_package() {
    let common = "package mfs_lin\n\npub func which() -> text\n    return \"common\"\nend\n";
    let l1 = "package mfs_lin\nuse text\n\npub type Tag = record\n    n: int\nend\n";
    let l2 = "package mfs_lin\n\npub func which() -> text\n    let t = Tag { n: 1 }\n    return \"linux{t.n}\"\nend\n";
    register_std_package_for_tests("mfs_lin", false, files(&[("packages/mfs_lin/mfs_lin.zila", common)]));
    register_std_package_for_tests("mfs_lin", true, files(&[("packages/mfs_lin/linux/a.zila", l1), ("packages/mfs_lin/linux/b.zila", l2)]));
    let win = std_source_for("mfs_lin", Target::Windows).unwrap();
    assert!(win.contains("\"common\"") && !win.contains("Tag"));
    let lin = std_source_for("mfs_lin", Target::Linux).unwrap();
    assert!(lin.contains("type Tag") && lin.contains("linux{t.n}") && !lin.contains("\"common\""), "{}", lin);
    assert!(lin.starts_with("package mfs_lin\nuse text\n"));
    assert_eq!(std_files("mfs_lin", true).unwrap().len(), 2);
    // and it compiles for Linux
    let file = parse_source("package main\n\nuse mfs_lin\n\nfunc main()\n    print(mfs_lin.which())\nend\n").unwrap();
    let exe = std::env::temp_dir().join(format!("zila-multi-std-lin-{}", std::process::id()));
    zila::codegen_x64::compile_to_linux(&file, exe.to_str().unwrap(), &zila::codegen_x64::CompileOptions::default()).unwrap_or_else(|e| panic!("{}", e));
    let _ = std::fs::remove_file(&exe);
}

fn send(docs: &mut HashMap<String, String>, msg: &str) -> Vec<Json> {
    let mut out: Vec<u8> = Vec::new();
    let mut shutdown = false;
    handle(&parse_json(msg).unwrap(), docs, &mut out, &mut shutdown);
    let text = String::from_utf8(out).unwrap();
    text.split("Content-Length: ").skip(1).map(|part| parse_json(part.split_once("\r\n\r\n").unwrap().1).unwrap()).collect()
}

#[test]
fn definition_into_the_second_file_of_a_package_lands_at_its_own_line() {
    let a = "package mfs_nav\n\npub func first() -> int\n    return 1\nend\n";
    // `second` is on line 6 (index 5) of its file
    let b = "package mfs_nav\nuse text\n\n// doc\n\npub func second() -> int\n    return 2\nend\n";
    register_std_package_for_tests("mfs_nav", false, files(&[("packages/mfs_nav/a.zila", a), ("packages/mfs_nav/b.zila", b)]));
    let main = "package main\n\nuse mfs_nav\n\nfunc main()\n    print(\"{mfs_nav.second()}\")\nend\n";
    let dir = std::env::temp_dir().join(format!("zila_mfs_nav_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let uri = format!("file:///{}/main.zila", dir.to_string_lossy().replace('\\', "/").trim_start_matches('/'));
    let mut docs = HashMap::new();
    let mut j = String::new();
    Json::Str(main.into()).write(&mut j);
    send(&mut docs, &format!(r#"{{"jsonrpc":"2.0","method":"textDocument/didOpen","params":{{"textDocument":{{"uri":"{}","text":{}}}}}}}"#, uri, j));
    let at = main.lines().nth(5).unwrap().find("second").unwrap() as i64 + 1;
    let msg = format!(r#"{{"jsonrpc":"2.0","id":5,"method":"textDocument/definition","params":{{"textDocument":{{"uri":"{}"}},"position":{{"line":5,"character":{}}}}}}}"#, uri, at);
    let loc = send(&mut docs, &msg).remove(0).get("result").clone();
    let target = loc.get("uri").str().unwrap_or_else(|| panic!("{:?}", loc)).to_string();
    assert!(target.ends_with("/zila-std/mfs_nav/b.zila"), "{}", target);
    let path = PathBuf::from(target.trim_start_matches("file:///").replace("%20", " "));
    let src = std::fs::read_to_string(&path).or_else(|_| std::fs::read_to_string(format!("/{}", path.display()))).unwrap();
    assert_eq!(norm(&src), b);
    let line = match loc.get("range").get("start").get("line") {
        Json::Num(n) => *n as usize,
        other => panic!("{:?}", other),
    };
    assert_eq!(line, 5);
    assert!(src.lines().nth(line).unwrap().starts_with("pub func second("));
    let _ = std::fs::remove_dir_all(&dir);
}

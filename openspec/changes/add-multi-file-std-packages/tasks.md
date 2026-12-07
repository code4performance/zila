## 1. Shared merge

- [x] 1.1 Move the body of `merge_text` (`src/package.rs`) to a function over in-memory (label, text) pairs, `merge_files(package, parts)`, with the `package` line check, the union of `use` lines and the duplicate-declaration error naming both files; `merge_text` reads the files and calls it; verify the existing package-manager tests (`cargo test --test package`, or the package tests of the crate) pass unchanged

## 2. Embedded packages as file lists

- [x] 2.1 Change `std_source` and `std_linux_source` (`src/codegen_x64.rs`) to tables of (file name, `include_str!`) lists per package, files in alphabetical order; `std_source(name)` returns the merged text computed once (`OnceLock`, leaked to `'static`) and `std_source_for` is unchanged for callers; verify every existing library builds (`cargo test` of the compiler crate without the socket and async targets) and that, for each single-file library, the merged text equals the file
- [x] 2.2 `std_files(name)` (and a Linux variant): for an embedded package the file label, first merged line and line count of each file, the same shape as `module_files`; diagnostics inside a standard-library package print the file and its own line; verify with an error planted in the second file of a test package
- [x] 2.3 Table completeness test: walk `packages/<name>/` and `packages/<name>/linux/`, skip `_test.zila`, fail naming any `.zila` file not in the table and any table entry with no file; verify it fails when a dummy file is added to `packages/web/` and passes when it is removed

## 3. Language server

- [x] 3.1 `std_file` and `std_location` (`src/lsp/navigation.rs`): write one copy per file under `zila-std/<module>/<file>` for multi-file packages (single-file libraries keep `zila-std/<module>.zila`), convert the merged line of the declaration to (file, line) with `std_files`; verify the definition tests of `tests/lsp.rs` still pass and a new one lands in the second file at its own line
- [x] 3.2 Check `--fmt`, `--tidy` and `--docs` with several files in a standard-library package: the formatter test over `packages/` still passes, `all_sources` lists the new files, and `zila --docs` of a program using such a package lists its declarations once; fix any reader of `packages/<name>/<name>.zila` that assumes one file

## 4. Tests (no sockets)

- [x] 4.1 A test-only embedded package of two files (a type in one, a function using it in the other, with different `use` lines in each) and a program that uses it; verify it builds, runs and prints the result, and that the same package with the two files swapped in order gives the same output
- [x] 4.2 Duplicate declaration across the two files fails naming both files; a file with a missing or different `package` line fails naming the file; a `_test.zila` file in the directory is left out; verify the three error and exclusion scenarios and that compile time of a program using `web` does not change beyond noise
- [x] 4.3 Linux layer of two files: the program built for Linux uses the merged `linux/` files alone (checked on the emitted source or the symbol table, not by running it); verify with the Linux target tests that do not need WSL

## 5. Documentation and wrap-up

- [x] 5.1 `docs/packages.html` (a package is a directory of files, also inside the compiler's `packages/`; how to add a file: put it in the directory and add it to the table, the test says which), and the contributor notes where `packages/` is described; verify `cargo test --test docs` passes
- [x] 5.2 `CHANGELOG.md` under Unreleased (Changed: standard-library packages may be several files); verify the changelog test passes
- [x] 5.3 Unblock `add-web-http2`: with the change built, create a scratch `packages/web/hpack.zila` containing one declaration, check `use web` sees it, and remove it; then record in `add-web-http2/tasks.md` task 1.1 that multi-file packages now work (leave its other checks to that change); verify the maintainer's usual test run (without the socket and async targets) passes, archiving is left to the maintainer (verified with the real `hpack.zila` and `http2.zila` in `packages/web/`)

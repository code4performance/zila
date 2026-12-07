## Context

`std_source(name)` in `src/codegen_x64.rs` returns one `&'static str` per standard-library name, from a `match` of `include_str!`; `std_linux_source` does the same for the Linux layers (`packages/tls/linux/tls.zila`, `packages/ui/linux/ui.zila`, `std/*.linux.zila`). Local packages go through `merge_text` in `src/package.rs`: each file has one `package <name>` line and `use` lines at the top, the merged module is the `package` line, the union of the `use` lines, then the bodies; `module_files` maps merged lines back to files, and a duplicate declaration names both files. See proposal.md.

Callers of `std_source` or `std_source_for` that must keep working: `codegen_x64.rs` (Linux/std dispatch), `codegen_x64/index.rs` (is this module standard, for visibility), `codegen_x64/layout.rs` (import resolution, std importer check), `codegen_x64/output.rs` (size report kind), `comptime.rs` (`package_source`, `register_siblings`), `comptime/check.rs` (the pure-library test), `lsp/navigation.rs` (definitions), `package.rs` (a project package may not take a std name).

## Goals / Non-Goals

**Goals:**
- Std packages and local packages behave identically when they have several files.
- Existing callers see no change: one merged source per module.
- A forgotten file cannot happen silently.

**Non-Goals:**
- Splitting `web.zila` (that is `add-web-http2` and later work), subdirectories as submodules, a language change, changing the single-file `std/*.zila` libraries beyond listing them as one-file packages.

## Decisions

**D1. A table of files per package, merged once, handed out as before.** The two `match` tables map a name to `&[(&'static str, &'static str)]`, each entry (file name, `include_str!`) in a fixed order (alphabetical by file name, as `br_files` sorts for local packages). `std_source(name)` stays and returns the merged text, computed on first use and kept in a `OnceLock<HashMap<..>>` with the merged strings leaked to `'static` (a few hundred KB, once per process, the same lifetime the `include_str!` had). Single-file libraries are one-entry lists and merge to exactly their own text, so nothing changes for them. Alternative rejected: returning a slice of files from `std_source`; all eight callers would have to merge or loop, and the backend would see several sources for one module, which it does not support.

**D2. One merge function for both kinds of package.** The body of `merge_text` that takes (file label, text) pairs, checks the `package` line, unions `use` lines and concatenates bodies moves to a function over in-memory texts (`merge_files(package, &[(label, text)])`), and `merge_text` becomes "read the files, call it". The std path calls the same function, so the rules cannot drift: a missing or wrong `package` line is an error naming the file, `use` lines are unioned in first-seen order, bodies keep file order. Alternative rejected: a second copy of the merge for `include_str!` data; the point of the change is that the two behave identically.

**D3. Duplicate declarations and file positions come from the same map.** The duplicate check that names both files today reads the (label, merged body) parts; it runs over the std parts too (at first use, so it also runs for std packages in the compiler's own tests). The file map is the same shape `module_files` returns: for each file its label, the merged line its first line is, and its number of lines; a function `std_files(name)` returns it for an embedded package. Diagnostics inside a std package use it to print `std/<file>` or `packages/<name>/<file>` and the file's own line, as for local packages.

**D4. The Linux layer is a package directory too.** `packages/<name>/linux/` holds the files of the Linux layer of `<name>`; when the target is Linux and a layer exists, it replaces the whole package (as today), it does not add to it. A layer with several files merges by D2. `std/<name>.linux.zila` stays a one-file layer. Alternative rejected: layering Linux files over the common ones file by file; today's rule is whole-package replacement and `web` needs no layer, so adding a second rule has no user.

**D5. The table is written by hand and checked by a test, not generated.** A `build.rs` that scans `packages/` would remove the table, but the repository has none, it makes the compiler's contents depend on the directory at build time (and rebuild tracking on directory listings is fiddly with Cargo), and `include_str!` paths stay greppable. A socket-free test walks `packages/<name>/` (and `linux/`), skips `_test.zila`, and fails naming any `.zila` file missing from the table, and any table entry whose file is gone. That test is what removes the silent failure. Alternatives rejected: a `macro_rules!` that expands a directory (not possible without a build script or proc macro); a build script (above).

**D6. Navigation writes one file per source file.** `std_file(module)` today writes `zila-std/<module>.zila`; it now writes `zila-std/<module>/<file>` for each file of the package (single-file libraries keep `zila-std/<module>.zila` so existing editor tabs and tests still match) and `std_location` finds the declaration in the merged parse, then converts its merged line to (file, line) with the file map of D3.

**D7. Parser spans stay merged.** The parser keeps working on the merged text; only the reporting layers (diagnostics, LSP) translate. The same approach local packages already use, so no span type changes.

## Risks / Trade-offs

- [The merged text of a std package is built at runtime on first use] -> once per process, a string concatenation of files already in memory; measured by the build-time check in task 4.2 (no regression beyond noise).
- [A std package's `use` union reorders imports relative to a single-file original] -> for single-file packages the merge output is identical to the file; verified by a test comparing every embedded single-file library with its merge.
- [Leaking merged strings] -> bounded by the number of packages; the compiler is a short-lived process or the language server, whose std set is fixed.
- [The hand-written table can lag the directory] -> D5 test fails CI.

## Migration Plan

Additive. No source of an existing program, package or std library changes. Rollback: revert the compiler commit; no file layout depends on it until `add-web-http2` adds files.

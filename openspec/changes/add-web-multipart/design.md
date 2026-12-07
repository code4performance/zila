## Context

`Request.body` is a `text` already read in full and bounded by `max_body` (default 1 MiB). `web.unescape(s, plus)` decodes percent escapes. `text` carries arbitrary bytes (the `crypto` package builds binary results in it). See proposal.md.

## Goals / Non-Goals

**Goals:**
- Correct parsing of the two form encodings, defending against the usual attacks.
- A small API: one call, one result.

**Non-Goals:**
- Streaming to disk and bodies above `max_body` (see `add-web-streaming`, which reuses `Form`).
- Nested `multipart/mixed` (obsolete; a part with that type is returned as a file whose data is the raw part).
- `Content-Transfer-Encoding` other than binary/7bit/8bit (deprecated by RFC 7578; the part is kept as is).

## Decisions

**D1. One result type for both encodings.** `read_form` returns `Form or error` for `urlencoded` and `multipart` alike, so a handler that accepts either needs no branch. A urlencoded form simply has no files. Alternative rejected: two functions — callers would have to look at `Content-Type` themselves.

**D2. A field can repeat: `values(name)` returns a list, `value(name)` returns the first.** HTML checkboxes and multi-selects repeat names. First-wins (not last-wins as `query_param`) for `value` because in multipart the first part is the one the browser ordered first; both are documented, and `values` hides the question.

**D3. Boundary handling.** The boundary comes from the `Content-Type` parameter (quoted or not, at most 70 characters per RFC 2046; longer is `400`). The parser looks for `--boundary` at line starts only, so file bytes that contain the boundary text mid-line do not end a part. Preamble and epilogue are ignored. A missing closing boundary is `400`.

**D4. File names are sanitised, not trusted.** `filename` is the part after the last `/` or `\`, with `NUL` and control characters removed, and a leading dots-only name (`.`, `..`) replaced by empty text. `filename*=UTF-8''...` (RFC 5987) wins over `filename=` when both are present. `raw_filename` keeps what the client sent so a program can log it. The library never writes a file itself in this change; the point is that the value a program would join to a directory cannot escape it.

**D5. Limits answer with the status browsers understand.** Too many parts or an oversize field is `413`; a malformed body is `400` (`InvalidInput`); a `Content-Type` that is neither form encoding is `415` (`web.UnsupportedMedia`), consistent with `read_json`. The existing `max_body` already bounds the sum.

**D6. The builder mirrors the parser.** `web.multipart(parts)` takes `[]Part` (`Part` has `name`, optional `filename`, optional `content_type`, `data`) and picks a random boundary of 32 hex characters from `crypto.random`, re-picking if it occurs in any part. It returns a record `{ content_type, body }`. Header values of a part (`name`, `filename`) have `"`, `\r`, `\n` escaped (percent-encoded as browsers do).

## Risks / Trade-offs

- [Memory: a 1 MiB body can hold many tiny parts] → `max_parts`.
- [Parsing cost on a binary body with many near-boundary lines] → linear scan, no backtracking; a test with 1 MiB of `\r\n--` repeated bounds the time.
- [Servers are expected to reject executable uploads] → out of scope; documented that content type and file name are client claims.

# datawal wire-format corpus

These fixtures freeze the v0.1 on-disk format (`WIRE_VERSION = 1`). They are consumed by
[`tests/corpus_fixtures.rs`](../corpus_fixtures.rs).

Each subdirectory is a complete datawal log directory laid out exactly
as it would appear on disk (one or more `00000NNN.dwal` segments). The
fixture is copied into a temp dir by the test harness before being
opened, so the committed bytes never change.

## Fixtures

| Subdir              | Bytes describe                                                   | Expected behaviour on open                 |
| ------------------- | ---------------------------------------------------------------- | ------------------------------------------ |
| `valid_log/`        | 3 raw appends: `alpha`, `beta`, `gamma`                          | scan returns 3 records; no tail damage     |
| `truncated_tail/`   | 3 raw appends; active segment hard-truncated by 5 bytes          | scan returns 2 records; report.tail_truncated=1 |
| `bad_crc/`          | 3 records across 3 segments; payload byte flipped in segment 2   | open returns hard error (CRC mismatch in a closed segment) |
| `unknown_version/`  | 1 record; version field overwritten with `0xCAFE`                | open returns hard error (unknown version) |
| `delete_tombstone/` | `put a=1`, `put b=2`, `put a=3`, `del b`                         | DataWal projection: 1 live key, `a=3`; underlying log has 4 framed records |
| `compact_to_output/`| output of `compact_to` from a source with deleted/overwritten keys | only 2 Put records (`keep=final`, `other=value`); no tombstones |

## Append-only policy (canon decision 21)

These fixture directories are the bytes that pin the wire-format
backward-compatibility contract: every release of the same
`WIRE_VERSION` must keep opening directories written by any prior
release, with no export/re-import step (docs/canon.md decisions
18-21). That contract is proven by
[`tests/backward_compat.rs`](../backward_compat.rs), which reopens
every fixture below through both `RecordLog::open` and `DataWal::open`.

Because of that, the corpus is **append-only across releases**:

- An existing fixture directory is never mutated, regenerated, renamed
  or deleted by a later release — not even "with identical bytes".
  A regenerated directory is indistinguishable from a format break to
  CI and to anyone reading the repo.
- A future release may add **new** fixture sets, each in a new
  directory, optionally stamped with the release that wrote them
  (see "Stamped sets when cutting a release" below).

## Stamped sets when cutting a release (optional)

When cutting a release you may capture what that release's writer
produces as a new, stamped fixture set:

```sh
cargo run -p datawal --example gen_corpus -- \
  --stamp <X.Y.Z> crates/datawal-core/tests/corpus-releases/<X.Y.Z>
```

`--stamp` writes a plain-text `WRITTEN_BY` sidecar (one line, the
given version string) into each generated fixture directory. The
`.dwal` bytes are byte-identical to an unstamped run, and the CI
corpus-drift job compares `*.dwal` SHA-256s only, so sidecars are
invisible to it.

Write stamped sets **outside** `tests/corpus/` (the suggested
`tests/corpus-releases/<X.Y.Z>/` tree lives outside the CI
drift-comparison root, which walks `tests/corpus/` recursively and
compares against a flat regeneration). Until a test references them,
stamped sets are documentation artefacts: proof of the exact bytes a
given release is known to have written.

## Regenerating

The in-tree fixtures above were written by the alpha-era generator and
are frozen by the append-only policy. **Never regenerate them in
place** during normal development — that mutates the contract bytes
(mutating an existing fixture is a wire-format break). For drift
checking, CI regenerates into a tempdir and compares SHA-256s:

```sh
cargo run -p datawal --example gen_corpus -- /tmp/corpus-check
```

Regenerating the in-tree fixtures directly is legitimate only as part
of an intentional wire-format break, which is a `WIRE_VERSION` bump
event: **bump `WIRE_VERSION`** in `crates/datawal-core/src/format.rs`,
ship the migration path required by canon decision 20, and record the
change in `CHANGELOG.md` and `docs/canon.md`. Even then, prefer adding
a new stamped set over touching the frozen one — the frozen bytes are
what prior releases shipped against.

## Why these fixtures are committed

Generating fixtures only at runtime is fine for round-trip tests, but
it cannot detect a silent regression in the writer that breaks
backwards compatibility with bytes already on disk. Committing the
exact byte sequences of v0.1 captures the format precisely so that
any future change to encoding or decoding is forced to be deliberate.

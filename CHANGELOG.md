# Changelog

All notable changes to the `datawal` crate are documented in this
file. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/)
and the crate uses [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

`datawal` is in the `0.y.z` line. While the wire format is frozen at
`WIRE_VERSION = 1`, public Rust API additions and small breaking
changes may still occur within `0.2.x` until `0.3.0`.

## [Unreleased]

### Changed

- `datawal-cli` will be published to crates.io alongside the library
  from the next release on: the release job publishes `-p datawal`
  and then `-p datawal-cli`, and the dry-run job verifies both
  packages. The stale `publish = false` (whose own comment said it
  should have been lifted at 0.1.4) is gone. `cargo install
  datawal-cli` will work once the next tag is published.

## [0.2.0] — 2026-12-12

Additive-only release: no signatures changed, no wire-format change
(`WIRE_VERSION = 1` untouched), corpus fixtures untouched. Cut as a
minor (0.1 → 0.2) because public-surface additions are a
minor-version event per this repository's contract; consumers pinned
to `^0.1` opt in deliberately.

### Added

- **Auto-rotation by byte threshold** (issue #33):
  `RecordLogOptions { rotate_after_bytes: Option<u64> }` plus
  `RecordLog::open_with(dir, options)` and `DataWal::open_with(dir,
  options)`. The threshold is checked after each successful append
  (strictly greater); records never span segments; a failed
  auto-rotation poisons the writer while the triggering record stays
  recoverable. `open()` is unchanged and delegates with defaults.
- **Ordinal inspection** (issue #34): `RecordLog::record_count()`
  (physical count as of the last full scan — a documented limit) and
  `RecordLog::nth(index)` (zero-based positional access, O(index),
  CRC-validated traversal).
- **CLI** (issue #34): `datawal stats <dir>` (record count, segment
  count, recovery summary), `datawal nth <dir> <N>`, and
  `scan --offset <N>` pagination.
- **Wire-format compatibility contract** (issue #37): binding
  decisions 18–21 in `docs/canon.md` — a release must open WALs
  written by any prior release of the same `WIRE_VERSION`;
  unsupported versions fail loudly naming the version found; a
  `WIRE_VERSION` bump requires a documented migration path; corpus
  fixtures are append-only across releases. Enforced by
  `tests/backward_compat.rs` (every fixture reopened via
  `RecordLog::open` and `DataWal::open`) and by
  `gen_corpus --stamp <X.Y.Z>` for per-release fixture sets.

## [0.1.6] — 2026-12-12

Documentation, tooling, and packaging consistency pass. No public Rust
API change; wire format (`WIRE_VERSION = 1`) unchanged; corpus fixtures
unchanged.

### Fixed

- README links to `docs/`, `formal/`, `fuzz/`, the corpus README, and
  the license files are now absolute GitHub URLs. As relative links
  they resolved to 404 on crates.io and docs.rs, where those paths do
  not exist (they are not part of the published package).
- `docs/technical-decisions.md` TD-006 misstated the frame layout as a
  "28-byte header"; the header is 24 bytes and the 28 bytes are the
  header + CRC trailer combined, as specified in `docs/canon.md` §5.

### Changed

- The stale "v0.1-pre" label (the pre-alpha codename) was replaced with
  "v0.1" / "the 0.1 line" across the crate description, rustdoc, design
  docs, and test doc comments. Historical mentions in `docs/roadmap.md`
  are intentionally preserved.
- The crates.io description no longer self-references "Core record
  store for datawal" and no longer says "v0.1-pre".
- The README layout tree is now directory-level only. The previous
  per-file tree had drifted (missing `fd_pool.rs`, `record_log_reader.rs`,
  the `datawal-cli` crate, `benches/`, `fuzz/`, `scripts/`, and most of
  the test suite; it also listed a `formal/reports/` directory that no
  longer exists). A coarse tree does not rot as files are added.
- The `tests/fixtures/` soak workloads (~2.2 MB) are excluded from the
  published crate. They are dev-only inputs for `cargo run --example
  soak` from a repository checkout; the published package previously
  carried them, dominating its size. The wire-format corpus (~20 KB)
  remains in the package.

### Added

- The published crate now ships the `LICENSE-MIT` / `LICENSE-APACHE`
  texts (symlinked into the package root); previously they existed only
  in the repository, not in the distributed `.crate`.
- `#![warn(missing_docs)]` is enforced; every public item is documented
  and the primary APIs carry runnable doctests.
- CI and `just test` now run doctests explicitly (`cargo test --doc`).
  `cargo test --all-targets` alone skips them.
- `just formal` now model-checks all four TLA+ models —
  `ReadWhileWrite` was missing from the recipe (CI already ran it).

## [0.1.5] — 2026-05-21

`0.1.5` is a docs-and-testing release. It adds a Linux device-mapper
power-loss simulation harness and brings the README in line with the
post-alpha state of the crate. Public Rust API unchanged; wire
format (`WIRE_VERSION = 1`) unchanged; corpus fixtures unchanged.

### Added

- **Power-loss simulation harness (Linux, device-mapper)** (issue
  [#31](https://github.com/deepcausa/datawal/issues/31)). New
  examples `power_loss_workload` and `power_loss_validate`, plus
  driver scripts `scripts/power_loss_dm_flakey.sh` and
  `scripts/power_loss_cleanup.sh`, exercise `DataWal` under
  `dm-flakey`-induced write loss on ext4. The workload appends
  `put`/`delete` ops with `fsync` after every op and mirrors them
  into an fsync-ordered JSONL oracle on a separate filesystem.
  After the dm table is flipped to `error_writes` and the volume is
  force-unmounted and remounted, the validator reopens the store
  and checks that the keydir is a per-key prefix of the oracle
  (invariants 3, 4, 5). Linux-only, root-only, **not** part of CI.
  See [`docs/power-loss-testing.md`](docs/power-loss-testing.md) for
  the harness contract and
  [`docs/power-loss-results.md`](docs/power-loss-results.md) for a
  sanitized record of a verified run.
- **`Durability evidence` section in `README.md`** linking the fuzz
  targets, `proptest` invariants, SIGKILL crash-injection suite, and
  the new `dm-flakey` harness.

### Changed

- **`README.md` aligned to post-alpha state.** Removed references to
  "alpha crate", "alpha release", "alpha limits", "not
  production-ready", and other wording inherited from
  `0.1.0-alpha.1`. Updated "What is in" / "Limits" / "Evidence
  stack" / "Formal models" to reflect `RecordLogReader`,
  `scan_iter`, the `datawal` CLI, and the four TLA+ models
  (`RecordLog`, `KeydirProjection`, `Compaction`, `ReadWhileWrite`).
  Reframed status as "pre-1.0 crate suitable for local recoverable
  logs with documented limits; not a general-purpose database".

## [0.1.4] — 2026-05-21

`0.1.4` is the first non-alpha release of `datawal`. It is suitable
for local recoverable logs where JSONL would otherwise be used, with
the documented limits in [`docs/canon.md`](docs/canon.md) and the
release-quality benchmarks in
[`docs/benchmarks/v0.1.4-reference.md`](docs/benchmarks/v0.1.4-reference.md).

This release consolidates an 8-PR quality kit accumulated since
`0.1.0-alpha.1`. The version jump from `0.1.0-alpha.1` to `0.1.4`
(skipping `0.1.1`, `0.1.2`, `0.1.3`) is intentional: each PR in the
kit was a quality increment, not a hotfix, and the `alpha` qualifier
was dropped now that the crate has been validated in active use.

### Added

- **Record-level lazy iterator on `RecordLog`** (`RecordLog::scan_iter`,
  PR #23): walks every segment as a record iterator backed by a
  segment-level buffered reader. Not zero-copy. Does not materialise
  the whole log in memory.
- **Lockless concurrent reader** (`RecordLogReader`, PR #27): opens a
  store without acquiring the cooperative single-writer lock for
  read-only inspection. Reads a snapshot at segment-id level. Formal
  model `formal/ReadWhileWrite.tla` (6 invariants) covers
  reader-while-writer correctness.
- **Keydir stores offsets, not values** (PR #28): `DataWal`'s
  in-memory keydir is now `HashMap<Vec<u8>, RecordRef>`. Values are
  loaded on demand via a private LRU fd-pool (default 16 fds, Unix
  `pread`). CRC32C is re-verified on every `get`. Memory footprint
  drops from `O(sum of value sizes)` to `O(sum of key sizes + 32
  bytes/key)`. New helper `DataWal::ref_of`.
- **`RecordLog::is_poisoned()`** (PR #25): exposes whether a prior
  write / fsync / rotate failure has poisoned the writer. A poisoned
  writer fails subsequent writes with a stable, scriptable message:
  `"datawal: writer poisoned: <reason>; drop handle and reopen"`.
- **`datawal` CLI binary** (PRs #24 and #29, this kit's closing PR):
  inspector + source-untouched maintenance commands shipped in a
  new sibling crate `datawal-cli` (binary name: `datawal`). Eight
  subcommands in two groups:
  - Inspection (read-only): `scan`, `get`, `report`, `verify`, `dump`,
    `check`.
  - Source-untouched mutations: `export`, `compact`. Both write only
    to a caller-supplied output path; the source store on disk is
    never modified.

  JSON output schema is `datawal.cli.v1` (stable). Binary keys and
  values are base64-encoded in JSON form; printable-ASCII bytes are
  rendered literally in human form, with explicit `b64:` / `hex:`
  prefixes for binary bytes. CLI does **not** offer `put` / `delete` /
  `rotate` in 0.1.x. Reserved CLI names that will never be used:
  `query`, `select`, `where`, `index`, `server`.

### Changed

- **Breaking (`DataWal`):** `get`, `items`, `compact_to`, and
  `export_jsonl` now take `&mut self` (PR #28). `items` now returns
  `Result<Vec<(Vec<u8>, Vec<u8>)>>` (was `Vec<(Vec<u8>, Vec<u8>)>`)
  because lazy value loading can surface I/O / CRC errors.
- **Public surface added (additive, non-breaking):**
  `RecordLog::scan_iter`, `RecordIter`, `RecordLog::is_poisoned`,
  `RecordLogReader`, `DataWal::ref_of`, and the four format constants
  `RecordType`, `MAX_KEY_LEN`, `MAX_PAYLOAD_LEN`, `WIRE_VERSION` were
  promoted to canonical re-exports.

### Tests

- Property-based tests for `RecordLog` recovery + multi-process lock
  contention + tmpfs disk-full + poison-writer property (PR #25;
  `proptest` pinned to 1.8.0 in `Cargo.lock` for MSRV 1.75).
- Long-running soak driver (`examples/soak.rs`, PR #26): fd-leak
  check, RSS stability over hours, final-state oracle equality
  against an in-memory replica.
- Fuzz targets for the decoder and the encode/decode roundtrip
  (under `fuzz/`).
- Crash-injection tests for `append`, `rotate`, `compact_to`,
  `export_jsonl`.
- Criterion benches under `crates/datawal-core/benches/` covering
  append, recovery, compaction, and KV `put`/`get`.

### Formal models

Four TLA+ models pinned at TLA+ tools 1.8.0 and gated in CI on every
push:
- `formal/RecordLog.tla` — valid-prefix recovery.
- `formal/KeydirProjection.tla` — KV projection correctness.
- `formal/Compaction.tla` — snapshot-style rebuild.
- `formal/ReadWhileWrite.tla` — lockless reader correctness (PR #27).

The CI job step asserts on `Model checking completed. No error has
been found.` per model and uploads the TLC logs as artifacts.

### Wire format

`WIRE_VERSION = 1`, frozen. Six on-disk corpus fixtures under
`crates/datawal-core/tests/corpus/` lock the byte layout against
drift; the `corpus` CI job regenerates them on every run and compares
SHA-256s.

### MSRV

`rust-version = 1.75.0`. CI matrix exercises `stable` and `1.75.0`.
`getrandom` is pinned to 0.3.4, `proptest` to 1.8.0, `assert_cmd` to
2.1.2, and `clap` to 4.5.20 in `Cargo.lock` to stay compatible with
Cargo 1.75 (later releases of those crates declare `edition = "2024"`
or `rust-version >= 1.85`, both unparseable on the MSRV row).

## [0.1.0-alpha.1] — 2026-05-19

- Include `README.md` in the published crate (corrects the missing
  README in `0.1.0-alpha`).

## [0.1.0-alpha] — 2026-05-19

- Initial public alpha. Append-only framed record log with valid-prefix
  recovery, CRC32C, cooperative single-writer lock, bytes-based
  last-write-wins KV projection (`DataWal`), snapshot-style
  `compact_to`, JSONL export, no in-place segment mutation.
- Wire format frozen at `WIRE_VERSION = 1`.
- Public re-exports: `RecordLog`, `Record`, `RecordRef`,
  `RecoveryReport`, `DataWal`, `CompactionStats`.

[0.2.0]: https://github.com/deepcausa/datawal/releases/tag/v0.2.0
[0.1.6]: https://github.com/deepcausa/datawal/releases/tag/v0.1.6
[0.1.5]: https://github.com/deepcausa/datawal/releases/tag/v0.1.5
[0.1.4]: https://github.com/deepcausa/datawal/releases/tag/v0.1.4
[0.1.0-alpha.1]: https://github.com/deepcausa/datawal/releases/tag/v0.1.0-alpha.1
[0.1.0-alpha]: https://github.com/deepcausa/datawal/releases/tag/v0.1.0-alpha

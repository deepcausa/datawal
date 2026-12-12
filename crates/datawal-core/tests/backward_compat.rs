//! Wire-format backward-compatibility contract (docs/canon.md decisions 18-21).
//!
//! The bytes under `tests/corpus/` were written by the alpha-era
//! generator (`examples/gen_corpus.rs`) and are append-only across
//! releases (canon 21): they will never be regenerated. This suite is
//! the release-time guarantee of canon 18 — every release sharing
//! `WIRE_VERSION = 1` must open a directory written by any prior
//! release directly, with no export/re-import step, through **both**
//! public entry points: `RecordLog::open` and `DataWal::open`.
//!
//! Division of labour with `corpus_fixtures.rs`, which must not be
//! duplicated:
//! - `corpus_fixtures.rs` freezes the *format*: which bytes encode
//!   which records, field by field, via the `RecordLog` path.
//! - this file asserts the *open contract*: the expected outcome of
//!   every fixture under every public entry point, including the
//!   `DataWal::open` reopen path (a KV handle reopening a directory a
//!   `RecordLog` handle — or the alpha-era writer — left behind) and
//!   the error-content requirement of canon 19: an unsupported
//!   version must be *named* in the failure.
//!
//! Fixtures are copied into a temp dir before being opened (opening
//! creates `.lock`), so the committed bytes never change. The two
//! entry points are exercised in sequence on the same copy: the first
//! handle is dropped before the second opens, which also proves the
//! KV path reopens a directory already touched by the log path
//! (stale `.lock` sentinel included, per canon 9).

use std::fs;
use std::path::{Path, PathBuf};

use datawal::{DataWal, RecordLog, RecordType};
use tempfile::TempDir;

fn corpus_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests")
        .join("corpus")
}

fn copy_fixture(name: &str) -> (TempDir, PathBuf) {
    let tmp = TempDir::new().expect("tempdir");
    let dst = tmp.path().join(name);
    fs::create_dir_all(&dst).expect("mkdir dst");
    let src = corpus_root().join(name);
    for entry in fs::read_dir(&src).expect("read fixture dir") {
        let entry = entry.expect("dir entry");
        let path = entry.path();
        let fname = path.file_name().expect("file name");
        // Skip any stray sentinel file from a previous open (none should ship).
        if fname == ".lock" {
            continue;
        }
        fs::copy(&path, dst.join(fname)).expect("copy fixture file");
    }
    (tmp, dst)
}

/// Run a failing-open assertion, returning the formatted error for
/// content checks. Deliberately requires only `E: Debug` so handle
/// types without `Debug` can be passed through `expect_err`-style.
fn open_err<T>(res: Result<T, anyhow::Error>, entry_point: &str, fixture: &str) -> String {
    match res {
        Ok(_) => {
            panic!("canon 18: {entry_point} on {fixture} must fail, but it opened successfully")
        }
        Err(e) => format!("{:?}", e),
    }
}

// -----------------------------------------------------------------------------
// valid_log — plain Ok reopen via both entry points (canon 18).
// -----------------------------------------------------------------------------

#[test]
fn valid_log_reopens_via_record_log_and_datawal() {
    let (_tmp, dir) = copy_fixture("valid_log");

    // Entry point 1: the log itself.
    {
        let mut log = RecordLog::open(&dir).expect("RecordLog::open must accept alpha-era bytes");
        let records = log.scan().expect("scan");
        assert_eq!(records.len(), 3);
        assert_eq!(records[0].payload, b"alpha");
        assert_eq!(records[1].payload, b"beta");
        assert_eq!(records[2].payload, b"gamma");
        for r in &records {
            assert_eq!(r.record_type, RecordType::Raw);
        }
    }

    // Entry point 2: the KV projection reopening the same directory.
    // `DataWal::open` replays the whole log to rebuild its keydir, so
    // it exercises the decoder through a second consumer. Raw records
    // are valid in the log but invisible to the KV view (canon 2),
    // while the recovery report underneath must still match.
    let kv = DataWal::open(&dir).expect("DataWal::open must accept alpha-era bytes");
    assert!(
        kv.keys().is_empty(),
        "raw-only log must project to an empty keydir"
    );
    let report = kv.log().recovery_report().expect("recovery report");
    assert_eq!(report.records_replayed, 3);
    assert_eq!(report.tail_truncated, 0);
    assert_eq!(report.tail_bytes_discarded, 0);
}

// -----------------------------------------------------------------------------
// truncated_tail — Ok with a damage report, via both entry points (canon 18 + 8).
// -----------------------------------------------------------------------------

#[test]
fn truncated_tail_reopens_via_both_entry_points_reporting_damage() {
    let (_tmp, dir) = copy_fixture("truncated_tail");

    {
        let mut log =
            RecordLog::open(&dir).expect("RecordLog::open must tolerate a truncated tail");
        let records = log.scan().expect("scan");
        assert_eq!(records.len(), 2);
        assert_eq!(records[0].payload, b"one");
        assert_eq!(records[1].payload, b"two");
        let report = log.recovery_report().expect("recovery report");
        assert_eq!(report.records_replayed, 2);
        assert_eq!(report.tail_truncated, 1);
        assert!(report.tail_bytes_discarded > 0);
    }

    // The damage lives in the record stream itself, not in a KV-side
    // index, so canon 18 covers the KV entry point equally: DataWal
    // must reopen the same damaged directory with the same report.
    let kv = DataWal::open(&dir).expect("DataWal::open must tolerate a truncated tail");
    assert!(kv.keys().is_empty(), "raw-only log has no live keys");
    let report = kv.log().recovery_report().expect("recovery report");
    assert_eq!(report.records_replayed, 2);
    assert_eq!(report.tail_truncated, 1);
    assert!(report.tail_bytes_discarded > 0);
}

// -----------------------------------------------------------------------------
// delete_tombstone — Ok with the expected live state, via both entry points.
// -----------------------------------------------------------------------------

#[test]
fn delete_tombstone_reopens_via_both_entry_points() {
    let (_tmp, dir) = copy_fixture("delete_tombstone");

    {
        let mut log = RecordLog::open(&dir).expect("RecordLog::open");
        let records = log.scan().expect("scan");
        // put alpha=1, put beta=2, put alpha=3, del beta.
        let types: Vec<RecordType> = records.iter().map(|r| r.record_type).collect();
        assert_eq!(
            types,
            vec![
                RecordType::Put,
                RecordType::Put,
                RecordType::Put,
                RecordType::Delete,
            ]
        );
    }

    let mut kv = DataWal::open(&dir).expect("DataWal::open");
    assert_eq!(kv.len(), 1);
    assert_eq!(kv.get(b"alpha").expect("get"), Some(b"3".to_vec()));
    assert!(!kv.contains_key(b"beta"));
}

// -----------------------------------------------------------------------------
// compact_to_output — Ok with the expected compacted state, via both entry points.
// -----------------------------------------------------------------------------

#[test]
fn compact_to_output_reopens_via_both_entry_points() {
    let (_tmp, dir) = copy_fixture("compact_to_output");

    {
        let mut log = RecordLog::open(&dir).expect("RecordLog::open");
        let records = log.scan().expect("scan");
        assert_eq!(records.len(), 2);
        for r in &records {
            assert_eq!(r.record_type, RecordType::Put);
        }
    }

    let mut kv = DataWal::open(&dir).expect("DataWal::open");
    assert_eq!(kv.len(), 2);
    assert_eq!(kv.get(b"keep").expect("get"), Some(b"final".to_vec()));
    assert_eq!(kv.get(b"other").expect("get"), Some(b"value".to_vec()));
    assert!(!kv.contains_key(b"gone"));
}

// -----------------------------------------------------------------------------
// bad_crc — hard Err via both entry points (canon 8: CRC error in a sealed
// segment; canon 18: "open fails" is the contract, not silent tolerance).
// -----------------------------------------------------------------------------

#[test]
fn bad_crc_fails_both_entry_points_loudly() {
    let (_tmp, dir) = copy_fixture("bad_crc");

    // Corrupted CLOSED segment (fixture has 3 segments; the flip is in
    // segment 2) — never tail-tolerated.
    let msg_log = open_err(RecordLog::open(&dir), "RecordLog::open", "bad_crc");
    let msg_kv = open_err(DataWal::open(&dir), "DataWal::open", "bad_crc");

    for (entry_point, msg) in [("RecordLog::open", &msg_log), ("DataWal::open", &msg_kv)] {
        let lower = msg.to_lowercase();
        assert!(
            lower.contains("crc") || lower.contains("mismatch") || lower.contains("corrupt"),
            "{entry_point}: error did not mention CRC corruption: {msg}"
        );
    }
}

// -----------------------------------------------------------------------------
// unknown_version — hard Err via both entry points, and canon 19 requires
// the error to NAME the offending version (0xCAFE = 51966, see corpus README).
// -----------------------------------------------------------------------------

#[test]
fn unknown_version_fails_both_entry_points_naming_the_version() {
    let (_tmp, dir) = copy_fixture("unknown_version");

    let msg_log = open_err(RecordLog::open(&dir), "RecordLog::open", "unknown_version");
    let msg_kv = open_err(DataWal::open(&dir), "DataWal::open", "unknown_version");

    for (entry_point, msg) in [("RecordLog::open", &msg_log), ("DataWal::open", &msg_kv)] {
        let lower = msg.to_lowercase();
        assert!(
            lower.contains("version") || lower.contains("unknown"),
            "{entry_point}: error did not mention an unknown version: {msg}"
        );
        // Canon 19: failing "loudly" means naming the version found.
        // DecodeError::UnknownVersion prints the decimal value of the
        // 0xCAFE version field through the whole error chain.
        assert!(
            msg.contains("51966"),
            "{entry_point}: error did not name the offending version \
             0xCAFE (51966): {msg}"
        );
    }
}

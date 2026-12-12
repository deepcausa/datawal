//! Integration tests for the ordinal inspection API (issue #34):
//! [`RecordLog::record_count`] and [`RecordLog::nth`].
//!
//! Covers the count contract (fresh open, documented staleness until a
//! full `scan()`), positional access matching `scan_iter` at every
//! position, out-of-range behaviour, segment-boundary traversal, and
//! availability of both read-only methods on a poisoned handle.

use datawal::RecordLog;
use datawal::RecordType;
use tempfile::tempdir;

/// Append `n` raw records to a fresh log in `dir` and fsync.
fn seed(dir: &std::path::Path, n: u64) {
    let mut log = RecordLog::open(dir).expect("open fresh log");
    for i in 0..n {
        log.append(format!("rec-{i}").as_bytes()).expect("append");
    }
    log.fsync().expect("seed fsync");
}

// ---------------------------------------------------------------------------
// record_count
// ---------------------------------------------------------------------------

#[test]
fn count_after_fresh_open_with_appends() {
    let dir = tempdir().unwrap();
    seed(dir.path(), 37);

    // The recovery scan at `open` counts every record on disk.
    let log = RecordLog::open(dir.path()).unwrap();
    assert_eq!(log.record_count().unwrap(), 37);
}

#[test]
fn count_is_stale_until_explicit_scan() {
    let dir = tempdir().unwrap();
    let mut log = RecordLog::open(dir.path()).unwrap();
    assert_eq!(log.record_count().unwrap(), 0);

    // Appends on the live handle are NOT reflected in `record_count`
    // until the next full scan — documented limit, not a bug.
    log.append(b"a").unwrap();
    log.append(b"b").unwrap();
    assert_eq!(log.record_count().unwrap(), 0, "count must stay stale");

    log.scan().unwrap();
    assert_eq!(log.record_count().unwrap(), 2);

    log.append(b"c").unwrap();
    assert_eq!(log.record_count().unwrap(), 2, "count must stay stale");
    log.scan().unwrap();
    assert_eq!(log.record_count().unwrap(), 3);
}

// ---------------------------------------------------------------------------
// nth
// ---------------------------------------------------------------------------

#[test]
fn nth_matches_scan_iter_at_every_position() {
    let dir = tempdir().unwrap();
    let mut log = RecordLog::open(dir.path()).unwrap();
    const N: u64 = 64;
    for i in 0..N {
        log.append(format!("rec-{i}").as_bytes()).unwrap();
    }

    // Reference order: exactly what `scan_iter` yields.
    let expected: Vec<_> = log.scan_iter().unwrap().map(|r| r.unwrap()).collect();

    // `nth` reads live segments, so it must agree even though the
    // handle's `record_count` is stale (it still reflects `open`).
    assert_eq!(log.record_count().unwrap(), 0, "stale by design");
    assert_eq!(expected.len() as u64, N);
    for i in 0..N {
        let got = log
            .nth(i)
            .unwrap_or_else(|e| panic!("nth({i}) errored: {e:#}"))
            .unwrap_or_else(|| panic!("nth({i}) out of range"));
        assert_eq!(&got, &expected[i as usize], "nth({i}) mismatch");
    }
}

#[test]
fn nth_positional_equivalence_after_reopen() {
    let dir = tempdir().unwrap();
    seed(dir.path(), 12);

    // Same contract through a fresh handle, where record_count is
    // current and both reads come from the same recovery state.
    let log = RecordLog::open(dir.path()).unwrap();
    let expected: Vec<_> = log.scan_iter().unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(log.record_count().unwrap(), 12);
    for i in 0..12 {
        assert_eq!(
            log.nth(i).unwrap().unwrap(),
            expected[i as usize],
            "nth({i}) mismatch after reopen"
        );
    }
}

#[test]
fn nth_beyond_end_returns_none() {
    let dir = tempdir().unwrap();
    seed(dir.path(), 5);

    let log = RecordLog::open(dir.path()).unwrap();
    assert_eq!(log.record_count().unwrap(), 5);
    // One past the last valid index, and far beyond.
    assert!(log.nth(5).unwrap().is_none());
    assert!(log.nth(1_000).unwrap().is_none());

    // On an empty log even position 0 is out of range.
    let empty_dir = tempdir().unwrap();
    let empty = RecordLog::open(empty_dir.path()).unwrap();
    assert_eq!(empty.record_count().unwrap(), 0);
    assert!(empty.nth(0).unwrap().is_none());
}

#[test]
fn nth_across_segment_boundaries() {
    let dir = tempdir().unwrap();
    let mut log = RecordLog::open(dir.path()).unwrap();
    for i in 0..5 {
        log.append(format!("seg1-{i}").as_bytes()).unwrap();
    }
    log.rotate().unwrap();
    for i in 0..4 {
        log.append(format!("seg2-{i}").as_bytes()).unwrap();
    }
    log.fsync().unwrap();

    let all: Vec<_> = log.scan_iter().unwrap().map(|r| r.unwrap()).collect();
    assert_eq!(all.len(), 9);

    // Positions are positional across the rotation, not per segment.
    for i in 0..9u64 {
        assert_eq!(
            log.nth(i).unwrap().unwrap(),
            all[i as usize],
            "nth({i}) mismatch across segment boundary"
        );
    }
    assert_eq!(log.nth(0).unwrap().unwrap().segment, 1);
    assert_eq!(log.nth(4).unwrap().unwrap().segment, 1);
    assert_eq!(log.nth(5).unwrap().unwrap().segment, 2);
    assert_eq!(log.nth(8).unwrap().unwrap().segment, 2);
    assert!(log.nth(9).unwrap().is_none());
}

#[test]
fn nth_preserves_record_fields_and_order() {
    let dir = tempdir().unwrap();
    let mut log = RecordLog::open(dir.path()).unwrap();
    log.append_record(RecordType::Put, b"alpha", b"1").unwrap();
    log.append_record(RecordType::Delete, b"gone", b"").unwrap();
    log.append_record(RecordType::Raw, b"", b"raw-payload")
        .unwrap();
    log.fsync().unwrap();

    let put = log.nth(0).unwrap().unwrap();
    assert_eq!(put.record_type, RecordType::Put);
    assert_eq!(put.key, b"alpha");
    assert_eq!(put.payload, b"1");
    assert_eq!(put.txid, 1);

    let del = log.nth(1).unwrap().unwrap();
    assert_eq!(del.record_type, RecordType::Delete);
    assert_eq!(del.payload, b"");

    let raw = log.nth(2).unwrap().unwrap();
    assert_eq!(raw.record_type, RecordType::Raw);
    assert_eq!(raw.payload, b"raw-payload");
}

// ---------------------------------------------------------------------------
// poisoned handle
// ---------------------------------------------------------------------------

#[test]
fn read_only_ordinal_ops_work_on_poisoned_handle() {
    let dir = tempdir().unwrap();
    let mut log = RecordLog::open(dir.path()).unwrap();
    for i in 0..3 {
        log.append(format!("rec-{i}").as_bytes()).unwrap();
    }
    // Refresh the stored recovery report so `record_count` is current
    // (appends on a live handle are stale by design).
    log.scan().unwrap();
    log.fsync().unwrap();
    assert_eq!(log.record_count().unwrap(), 3);

    datawal::testing::poison_record_log_for_test(&mut log, "synthetic write failure");
    assert!(log.is_poisoned());

    // Mutating operations refuse.
    assert!(log.append(b"x").is_err());
    assert!(log.rotate().is_err());

    // Read-only ordinal operations stay available, exactly like the
    // other read-only methods in the failure model.
    assert_eq!(log.record_count().unwrap(), 3);
    assert_eq!(log.nth(0).unwrap().unwrap().payload, b"rec-0");
    assert_eq!(log.nth(2).unwrap().unwrap().payload, b"rec-2");
    assert!(log.nth(3).unwrap().is_none());
}

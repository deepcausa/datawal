//! Integration tests for byte-threshold auto-rotation (issue #33).
//!
//! Covers the five frozen behaviors: the default `None` never rotates,
//! rotation triggers strictly after the threshold is crossed, oversized
//! records land whole before rotating, `DataWal::open_with` plumbs the
//! option through, and a reopened multi-segment log recovers everything
//! in order.
//!
//! Every test uses a fresh `tempfile::tempdir()`; nothing here touches
//! the real filesystem outside of `TMPDIR`.

use datawal::format::{CRC_LEN, HEADER_LEN};
use datawal::{DataWal, RecordLog, RecordLogOptions};
use tempfile::tempdir;

/// On-wire size of a `Raw` record appended with `RecordLog::append`:
/// 24-byte header + payload + 4-byte CRC trailer (empty key).
fn raw_record_size(payload: &[u8]) -> usize {
    HEADER_LEN + payload.len() + CRC_LEN
}

// ---------------------------------------------------------------------------
// 1. default is None and never rotates
// ---------------------------------------------------------------------------
#[test]
fn default_none_never_rotates() {
    assert_eq!(RecordLogOptions::default().rotate_after_bytes, None);

    let dir = tempdir().unwrap();
    let mut log = RecordLog::open(dir.path()).unwrap();
    let payload: Vec<u8> = vec![0xAB; 37]; // 24 + 37 + 4 = 65 bytes each
    for _ in 0..64 {
        log.append(&payload).unwrap();
        assert_eq!(
            log.active_segment(),
            1,
            "default options must never auto-rotate"
        );
    }

    // Exactly one segment file on disk.
    let seg_files: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.file_name().to_string_lossy().ends_with(".dwal"))
        .collect();
    assert_eq!(seg_files.len(), 1);
}

// ---------------------------------------------------------------------------
// 2. strict threshold: exactly-at threshold does NOT rotate, crossing does
// ---------------------------------------------------------------------------
#[test]
fn exactly_at_threshold_does_not_rotate() {
    let dir = tempdir().unwrap();
    // Each 20-byte record is exactly 48 bytes on the wire.
    let inner_size = raw_record_size(&[0x11; 20]);
    assert_eq!(inner_size, 48);
    let options = RecordLogOptions {
        rotate_after_bytes: Some(inner_size as u64),
    };
    let mut log = RecordLog::open_with(dir.path(), options).unwrap();

    let payload: Vec<u8> = vec![0x11; 20];
    log.append(&payload).unwrap();
    assert_eq!(
        log.active_segment(),
        1,
        "active_size == threshold must not trigger rotation (strictly greater)"
    );

    // The next append crosses the threshold and rotates.
    log.append(&payload).unwrap();
    assert_eq!(log.active_segment(), 2);
}

// ---------------------------------------------------------------------------
// 3. oversized record lands whole in the current segment, then rotates
// ---------------------------------------------------------------------------
#[test]
fn oversized_record_lands_whole_then_rotates() {
    let dir = tempdir().unwrap();
    let options = RecordLogOptions {
        rotate_after_bytes: Some(64),
    };
    let mut log = RecordLog::open_with(dir.path(), options).unwrap();

    let payload: Vec<u8> = vec![0x22; 200]; // wire size 228 > 64
    let r = log.append(&payload).unwrap();

    // The record landed whole in segment 1; rotation happened after it.
    assert_eq!(r.segment, 1);
    assert_eq!(r.len as usize, raw_record_size(&payload));
    assert_eq!(log.active_segment(), 2);

    // Still readable in full, in order, from its original segment.
    let recs: Vec<_> = log
        .scan_iter()
        .unwrap()
        .collect::<anyhow::Result<_>>()
        .unwrap();
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].segment, 1);
    assert_eq!(recs[0].payload, payload);
}

// ---------------------------------------------------------------------------
// 4. DataWal::open_with plumbs options through to the RecordLog
// ---------------------------------------------------------------------------
#[test]
fn datawal_open_with_plumbs_rotation_through() {
    let dir = tempdir().unwrap();
    let options = RecordLogOptions {
        rotate_after_bytes: Some(128),
    };
    {
        let mut db = DataWal::open_with(dir.path(), options).unwrap();
        for i in 0..16u8 {
            db.put(&[i], &[i; 40]).unwrap();
        }
    }

    // Rotation happened while the DataWal handle was alive (each put is
    // 24 + 1 + 40 + 4 = 69 bytes; 128 is crossed after two puts).
    let log = RecordLog::open(dir.path()).unwrap();
    assert!(
        log.active_segment() > 1,
        "expected several segments on disk"
    );
    drop(log);

    // Reopen: every key put through the options-carrying handle survived.
    let mut db = DataWal::open(dir.path()).unwrap();
    assert_eq!(db.len(), 16);
    for i in 0..16u8 {
        assert_eq!(db.get(&[i]).unwrap(), Some(vec![i; 40]));
    }
}

// ---------------------------------------------------------------------------
// 5. reopen of an auto-rotated multi-segment log recovers everything
// ---------------------------------------------------------------------------
#[test]
fn reopened_multi_segment_log_recovers_everything_in_order() {
    let dir = tempdir().unwrap();
    let options = RecordLogOptions {
        rotate_after_bytes: Some(64),
    };
    let expected: Vec<Vec<u8>> = (0..100u32)
        .map(|i| format!("record-{i}").into_bytes())
        .collect();
    {
        let mut log = RecordLog::open_with(dir.path(), options).unwrap();
        for p in &expected {
            log.append(p).unwrap();
        }
        assert!(log.active_segment() > 1, "expected rotation during appends");
    }

    // Plain reopen (default options): recovery sees every segment and
    // replays the records in txid order.
    let mut log = RecordLog::open(dir.path()).unwrap();
    let recs = log.scan().unwrap();
    assert!(log.active_segment() > 1);
    let got: Vec<Vec<u8>> = recs.iter().map(|r| r.payload.clone()).collect();
    assert_eq!(got, expected);
    let txids: Vec<u64> = recs.iter().map(|r| r.txid).collect();
    assert_eq!(txids, (1..=100).collect::<Vec<u64>>());
}

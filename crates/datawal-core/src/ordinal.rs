//! Ordinal inspection API for [`RecordLog`]: physical record counting
//! and positional access (`record_count`, `nth`).
//!
//! This module is private. The inherent methods it defines on
//! [`RecordLog`] are part of the public surface once implemented
//! (issue #34, 0.2.0 line).

use anyhow::Result;

use crate::record_log::{Record, RecordLog};

impl RecordLog {
    /// Physical record count as of the last full scan.
    ///
    /// This reflects the recovery scan from `open` (or the last explicit
    /// `scan()`). Appends on a live handle are NOT counted until the next
    /// full scan — a documented limit, not a bug.
    ///
    /// The count is the same number `recovery_report().records_replayed`
    /// reports and is returned without re-reading the segments. Read-only:
    /// available on a poisoned handle.
    pub fn record_count(&self) -> Result<u64> {
        Ok(self.recovery_report()?.records_replayed)
    }

    /// Zero-based positional access: yields exactly the record that
    /// `scan_iter` would yield at position `index`, in the same order.
    /// Returns `Ok(None)` if `index` is at or beyond the record count.
    /// Cost is O(index): frames are traversed (and CRC-validated) on the
    /// way, exactly like `scan_iter`.
    ///
    /// Traversal reads the live segments, so the record at `index` is
    /// visible even if the handle's `record_count` is stale (appends
    /// since the last full scan). Any mid-stream decode or I/O error is
    /// returned as `Err`, matching `scan_iter`. Read-only: available on
    /// a poisoned handle.
    pub fn nth(&self, index: u64) -> Result<Option<Record>> {
        // `position` is `u64` so the index type stays exact on any
        // platform (and the count can exceed `usize` on 32-bit hosts).
        for (position, item) in (0_u64..).zip(self.scan_iter()?) {
            let rec = item?;
            if position == index {
                return Ok(Some(rec));
            }
        }
        Ok(None)
    }
}

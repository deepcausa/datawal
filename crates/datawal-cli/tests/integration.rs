//! Integration tests for the `datawal` binary.
//!
//! Each test constructs a fresh datawal store via the `datawal` library
//! crate, then invokes the CLI binary via `assert_cmd` against it.
//!
//! The store directory is dropped immediately before the assertion
//! step so the binary acquires the cooperative single-writer lock
//! without contention.

use std::path::Path;
use std::process::Command;

use assert_cmd::prelude::*;
use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use datawal::{DataWal, RecordLog};
use predicates::prelude::*;
use serde_json::Value;
use tempfile::TempDir;

fn bin() -> Command {
    // `CommandCargoExt::cargo_bin` is deprecated as of assert_cmd 2.1.0 in favour of
    // a `cargo::cargo_bin!` macro that was added later in the 2.2.x series. That series
    // requires Cargo edition2024 (rust 1.85), which is incompatible with the workspace's
    // MSRV of 1.75 (see `dev/0.1.4-plan.md`). Pinning to 2.1.2 in `Cargo.lock` keeps the
    // function callable; the explicit allow silences the warning under stable clippy
    // without polluting the MSRV job.
    #[allow(deprecated)]
    Command::cargo_bin("datawal").expect("datawal binary present")
}

fn populate_kv(dir: &Path, pairs: &[(&[u8], &[u8])]) {
    let mut wal = DataWal::open(dir).expect("open DataWal");
    for (k, v) in pairs {
        wal.put(k, v).expect("put");
    }
    wal.fsync().expect("fsync");
    // Drop wal here, releasing the lock.
}

fn populate_raw(dir: &Path, payloads: &[&[u8]]) {
    let mut log = RecordLog::open(dir).expect("open RecordLog");
    for p in payloads {
        log.append(p).expect("append");
    }
    log.fsync().expect("fsync");
}

fn parse_json_lines(out: &[u8]) -> Vec<Value> {
    std::str::from_utf8(out)
        .expect("utf-8 stdout")
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str::<Value>(l).expect("valid JSON line"))
        .collect()
}

// -----------------------------------------------------------------
// scan
// -----------------------------------------------------------------

#[test]
fn scan_emits_one_record_per_put() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"alpha", b"1"), (b"beta", b"22")]);

    let out = bin()
        .args(["--json", "scan"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let lines = parse_json_lines(&out);
    assert_eq!(lines.len(), 2);
    for line in &lines {
        assert_eq!(line["schema"], "datawal.cli.v1");
        assert_eq!(line["kind"], "record");
        assert_eq!(line["record_type"], "Put");
    }
    let keys: Vec<String> = lines
        .iter()
        .map(|l| l["key_base64"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(keys[0], B64.encode(b"alpha"));
    assert_eq!(keys[1], B64.encode(b"beta"));
}

#[test]
fn scan_respects_limit() {
    let tmp = TempDir::new().unwrap();
    populate_kv(
        tmp.path(),
        &[(b"a", b"1"), (b"b", b"2"), (b"c", b"3"), (b"d", b"4")],
    );

    let out = bin()
        .args(["--json", "scan", "--limit", "2"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let lines = parse_json_lines(&out);
    assert_eq!(lines.len(), 2);
}

#[test]
fn scan_human_form_is_one_line_per_record() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k1", b"v1"), (b"k2", b"v2")]);

    bin()
        .args(["scan"])
        .arg(tmp.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("type=PUT").count(2));
}

#[test]
fn scan_offset_skips_first_n_records() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"r0", b"r1", b"r2", b"r3", b"r4"]);

    let out = bin()
        .args(["--json", "scan", "--offset", "2"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let lines = parse_json_lines(&out);
    assert_eq!(lines.len(), 3);
    assert_eq!(
        lines[0]["payload_base64"],
        serde_json::Value::String(B64.encode(b"r2"))
    );
    assert_eq!(
        lines[2]["payload_base64"],
        serde_json::Value::String(B64.encode(b"r4"))
    );
}

#[test]
fn scan_offset_pages_with_limit() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"r0", b"r1", b"r2", b"r3", b"r4", b"r5"]);

    let out = bin()
        .args(["--json", "scan", "--offset", "2", "--limit", "2"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let lines = parse_json_lines(&out);
    assert_eq!(lines.len(), 2);
    assert_eq!(
        lines[0]["payload_base64"],
        serde_json::Value::String(B64.encode(b"r2"))
    );
    assert_eq!(
        lines[1]["payload_base64"],
        serde_json::Value::String(B64.encode(b"r3"))
    );
}

#[test]
fn scan_offset_zero_is_default() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"r0", b"r1"]);

    let out = bin()
        .args(["--json", "scan", "--offset", "0"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(parse_json_lines(&out).len(), 2);
}

// -----------------------------------------------------------------
// get
// -----------------------------------------------------------------

#[test]
fn get_hit_returns_value_base64() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"hello", b"world")]);

    let out = bin()
        .args(["--json", "get"])
        .arg(tmp.path())
        .args(["--key-base64", &B64.encode(b"hello")])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["schema"], "datawal.cli.v1");
    assert_eq!(v["kind"], "value");
    assert_eq!(v["value_base64"], B64.encode(b"world"));
    assert_eq!(v["value_len"], 5);
}

#[test]
fn get_miss_exits_2() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"present", b"yes")]);

    let assertion = bin()
        .args(["--json", "get"])
        .arg(tmp.path())
        .args(["--key-base64", &B64.encode(b"absent")])
        .assert()
        .code(2);
    let out = assertion.get_output().stdout.clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["kind"], "miss");
}

#[test]
fn get_accepts_key_hex() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(&[0xDE, 0xAD, 0xBE, 0xEF], b"hex-keyed")]);

    bin()
        .args(["--json", "get"])
        .arg(tmp.path())
        .args(["--key-hex", "deadbeef"])
        .assert()
        .success();
}

#[test]
fn get_rejects_bad_encoding() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", b"v")]);

    bin()
        .args(["get"])
        .arg(tmp.path())
        .args(["--key-base64", "!!!not-base64!!!"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("invalid --key-base64"));
}

#[test]
fn get_requires_a_key_arg() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", b"v")]);

    bin()
        .args(["get"])
        .arg(tmp.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "pass exactly one of --key, --key-base64, or --key-hex",
        ));
}

#[test]
fn get_accepts_key_text() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"alpha", b"1")]);

    // human form: --bytes auto and printable -> literal "1"
    let out = bin()
        .args(["get"])
        .arg(tmp.path())
        .args(["--key", "alpha"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(std::str::from_utf8(&out).unwrap().trim_end(), "1");
}

#[test]
fn clap_rejects_multiple_key_modes() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", b"v")]);

    bin()
        .args(["get"])
        .arg(tmp.path())
        .args(["--key", "k", "--key-base64", "ag=="])
        .assert()
        .failure()
        .stderr(predicate::str::contains("cannot be used with"));
}

// -----------------------------------------------------------------
// human rendering (printable vs binary)
// -----------------------------------------------------------------

#[test]
fn get_printable_value_prints_literal_text() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", b"hello")]);

    let out = bin()
        .args(["get"])
        .arg(tmp.path())
        .args(["--key", "k"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(std::str::from_utf8(&out).unwrap().trim_end(), "hello");
}

#[test]
fn get_binary_value_hints_in_auto_mode() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", &[0x00u8, 0x01, 0xFF][..])]);

    let assertion = bin()
        .args(["get"])
        .arg(tmp.path())
        .args(["--key", "k"])
        .assert()
        .success();
    let out = assertion.get_output();
    assert!(out.stdout.is_empty(), "stdout should be empty on hint path");
    let stderr = std::str::from_utf8(&out.stderr).unwrap();
    assert!(stderr.contains("binary value, 3 bytes"));
    assert!(stderr.contains("--bytes base64"));
}

#[test]
fn get_bytes_base64_emits_base64_for_binary() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", &[0x00u8, 0x01, 0xFF][..])]);

    let out = bin()
        .args(["get"])
        .arg(tmp.path())
        .args(["--key", "k", "--bytes", "base64"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(std::str::from_utf8(&out).unwrap().trim_end(), "AAH/");
}

#[test]
fn get_bytes_hex_emits_hex_for_binary() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", &[0xDEu8, 0xAD, 0xBE, 0xEF][..])]);

    let out = bin()
        .args(["get"])
        .arg(tmp.path())
        .args(["--key", "k", "--bytes", "hex"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    assert_eq!(std::str::from_utf8(&out).unwrap().trim_end(), "deadbeef");
}

#[test]
fn scan_human_renders_printable_key_payload_literally() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"alpha", b"1"), (b"beta", b"22")]);

    bin()
        .args(["scan"])
        .arg(tmp.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("key=alpha payload=1"))
        .stdout(predicate::str::contains("key=beta payload=22"));
}

#[test]
fn scan_human_quotes_key_with_spaces() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"foo bar", b"baz")]);

    bin()
        .args(["scan"])
        .arg(tmp.path())
        .assert()
        .success()
        // `key="foo bar"`; the `=` after `key` and the surrounding
        // quotes keep the field unambiguous.
        .stdout(predicate::str::contains("key=\"foo bar\""));
}

#[test]
fn scan_human_renders_binary_payload_with_b64_prefix() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", &[0x00u8, 0x01, 0xFF][..])]);

    bin()
        .args(["scan"])
        .arg(tmp.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("payload=b64:"));
}

#[test]
fn scan_bytes_hex_forces_hex_for_all_bytes() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"abc", b"xyz")]);

    bin()
        .args(["scan", "--bytes", "hex"])
        .arg(tmp.path())
        .assert()
        .success()
        // Even printable bytes are encoded once `--bytes hex` is set.
        .stdout(predicate::str::contains("key=hex:616263"))
        .stdout(predicate::str::contains("payload=hex:78797a"));
}

#[test]
fn scan_truncates_long_payload_by_default() {
    let tmp = TempDir::new().unwrap();
    // 100 ASCII chars -> truncated to 64 in auto literal form.
    let big = vec![b'A'; 100];
    populate_kv(tmp.path(), &[(b"k", &big)]);

    let out = bin()
        .args(["scan"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let s = std::str::from_utf8(&out).unwrap();
    assert!(s.contains("..."), "expected truncation marker in `{s}`");
}

#[test]
fn scan_no_truncate_emits_full_payload() {
    let tmp = TempDir::new().unwrap();
    let big = vec![b'A'; 100];
    populate_kv(tmp.path(), &[(b"k", &big)]);

    let out = bin()
        .args(["scan", "--no-truncate"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let s = std::str::from_utf8(&out).unwrap();
    // 100 As, all printable -> appears in full, no ellipsis added by us.
    assert!(s.contains(&"A".repeat(100)));
}

#[test]
fn json_output_unchanged_by_bytes_flag() {
    // `--bytes` must NOT alter the JSON schema. Always base64.
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"alpha", b"1")]);

    let out = bin()
        .args(["--json", "scan", "--bytes", "hex"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let lines = parse_json_lines(&out);
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0]["key_base64"], B64.encode(b"alpha"));
    assert_eq!(lines[0]["payload_base64"], B64.encode(b"1"));
    // No `key_hex` or `payload_hex` fields are introduced.
    assert!(lines[0].get("key_hex").is_none());
    assert!(lines[0].get("payload_hex").is_none());
}

// -----------------------------------------------------------------
// report
// -----------------------------------------------------------------

#[test]
fn report_on_clean_log() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"a", b"1"), (b"b", b"2")]);

    let out = bin()
        .args(["--json", "report"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["schema"], "datawal.cli.v1");
    assert_eq!(v["kind"], "report");
    assert_eq!(v["files_scanned"], 1);
    assert_eq!(v["records_replayed"], 2);
    assert_eq!(v["tail_truncated"], 0);
    assert_eq!(v["mid_stream_errors"], 0);
    assert_eq!(v["unsupported_versions"], 0);
}

// -----------------------------------------------------------------
// verify
// -----------------------------------------------------------------

#[test]
fn verify_clean_store_succeeds() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"x", b"1"), (b"y", b"2"), (b"z", b"3")]);

    let out = bin()
        .args(["--json", "verify"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["kind"], "verify");
    assert_eq!(v["frames_checked"], 3);
    assert_eq!(v["crc_failures"], 0);
    assert_eq!(v["tail_truncated"], 0);
}

// -----------------------------------------------------------------
// dump
// -----------------------------------------------------------------

#[test]
fn dump_emits_frame_kind_without_payload() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"raw-payload-1", b"raw-payload-2"]);

    let out = bin()
        .args(["--json", "dump"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let lines = parse_json_lines(&out);
    assert_eq!(lines.len(), 2);
    for line in &lines {
        assert_eq!(line["kind"], "frame");
        assert_eq!(line["record_type"], "Raw");
        // No payload bytes in dump output.
        assert!(line.get("payload_base64").is_none());
        assert!(line.get("payload_len").is_some());
    }
}

#[test]
fn dump_respects_limit() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"a", b"b", b"c", b"d"]);

    let out = bin()
        .args(["--json", "dump", "--limit", "2"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let lines = parse_json_lines(&out);
    assert_eq!(lines.len(), 2);
}

// -----------------------------------------------------------------
// concurrency / lock
// -----------------------------------------------------------------

#[test]
fn store_locked_by_other_process_fails_clearly() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", b"v")]);

    // Hold the lock by keeping a live `RecordLog` open.
    let _hold = RecordLog::open(tmp.path()).unwrap();

    bin()
        .args(["scan"])
        .arg(tmp.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("error"));
}

#[test]
fn nonexistent_store_dir_creates_then_reports_empty() {
    // Matches `RecordLog::open` semantics: it creates the directory
    // if missing. We do not promise the inspector refuses to create
    // — that contract belongs to the library, not the CLI.
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("fresh");

    let out = bin()
        .args(["--json", "report"])
        .arg(&dir)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["records_replayed"], 0);
}

// -----------------------------------------------------------------
// export
// -----------------------------------------------------------------

#[test]
fn export_writes_one_jsonl_line_per_live_key() {
    let tmp = TempDir::new().unwrap();
    populate_kv(
        tmp.path(),
        &[(b"alpha", b"one"), (b"beta", b"two"), (b"gamma", b"three")],
    );
    let outfile = tmp.path().join("export.jsonl");

    let out = bin()
        .args(["--json", "export"])
        .arg(tmp.path())
        .arg(&outfile)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["schema"], "datawal.cli.v1");
    assert_eq!(v["kind"], "export");
    assert_eq!(v["records_written"], 3);
    assert!(v["bytes_written"].as_u64().unwrap() > 0);
    assert_eq!(
        v["outfile"].as_str().unwrap(),
        outfile.display().to_string()
    );

    let body = std::fs::read_to_string(&outfile).unwrap();
    let lines: Vec<&str> = body.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 3);
    // Each line is valid JSON; we don't assert payload shape beyond
    // that — `DataWal::export_jsonl` owns the schema of the export
    // body, the CLI just delegates.
    for l in &lines {
        let _: Value = serde_json::from_str(l).expect("valid JSON line");
    }
}

#[test]
fn export_refuses_to_overwrite_existing_outfile() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", b"v")]);
    let outfile = tmp.path().join("existing.jsonl");
    std::fs::write(&outfile, b"do-not-clobber\n").unwrap();

    bin()
        .args(["export"])
        .arg(tmp.path())
        .arg(&outfile)
        .assert()
        .code(1)
        .stderr(predicate::str::contains(
            "refuses to overwrite existing file",
        ));

    // Source file untouched.
    let body = std::fs::read_to_string(&outfile).unwrap();
    assert_eq!(body, "do-not-clobber\n");
}

// -----------------------------------------------------------------
// compact
// -----------------------------------------------------------------

#[test]
fn compact_writes_to_empty_target_and_emits_stats() {
    let tmp = TempDir::new().unwrap();
    populate_kv(
        tmp.path(),
        &[(b"a", b"1"), (b"b", b"2"), (b"a", b"1-updated")],
    );
    let target = tmp.path().join("compacted");

    let out = bin()
        .args(["--json", "compact"])
        .arg(tmp.path())
        .arg(&target)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["schema"], "datawal.cli.v1");
    assert_eq!(v["kind"], "compact");
    // 2 live keys ("a" was overwritten, "b" was put once).
    assert_eq!(v["live_keys"], 2);
    assert_eq!(v["records_written"], 2);
    assert!(v["bytes_written"].as_u64().unwrap() > 0);

    // Target dir now contains at least one segment file.
    let mut found_segment = false;
    for entry in std::fs::read_dir(&target).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().into_string().unwrap();
        if name.ends_with(".dwal") {
            found_segment = true;
            break;
        }
    }
    assert!(found_segment, "compacted target missing .dwal segment");

    // Reopen the compacted target and confirm both live keys resolve.
    let mut reopened = DataWal::open(&target).unwrap();
    assert_eq!(
        reopened.get(b"a").unwrap().as_deref(),
        Some(b"1-updated".as_ref())
    );
    assert_eq!(reopened.get(b"b").unwrap().as_deref(), Some(b"2".as_ref()));
}

#[test]
fn compact_refuses_non_empty_target() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k", b"v")]);
    let target = tmp.path().join("dirty-target");
    std::fs::create_dir(&target).unwrap();
    std::fs::write(target.join("stray.txt"), b"hands off").unwrap();

    bin()
        .args(["compact"])
        .arg(tmp.path())
        .arg(&target)
        .assert()
        .code(1)
        .stderr(predicate::str::contains("target directory is not empty"));

    // Stray file untouched.
    assert_eq!(
        std::fs::read_to_string(target.join("stray.txt")).unwrap(),
        "hands off"
    );
}

// -----------------------------------------------------------------
// check
// -----------------------------------------------------------------

#[test]
fn check_clean_store_succeeds() {
    let tmp = TempDir::new().unwrap();
    populate_kv(
        tmp.path(),
        &[(b"alpha", b"1"), (b"beta", b"2"), (b"gamma", b"3")],
    );

    let out = bin()
        .args(["--json", "check"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["schema"], "datawal.cli.v1");
    assert_eq!(v["kind"], "check");
    assert_eq!(v["keys_checked"], 3);
    assert_eq!(v["tail_truncated"], 0);
    assert_eq!(v["tail_bytes_discarded"], 0);
    assert_eq!(v["mid_stream_errors"], 0);
    assert_eq!(v["unsupported_versions"], 0);
}

#[test]
fn check_detects_tail_truncation() {
    // Write a clean store, then append garbage to the active segment
    // so recovery surfaces a truncated tail without breaking any
    // valid frame. Exit code 2 is the documented "recoverable storage
    // state observed" code for `check`.
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k1", b"v1"), (b"k2", b"v2")]);

    // Locate the active segment (the lexicographically-greatest
    // `[0-9]{8}\.dwal` file) and append junk bytes.
    let mut segments: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "dwal").unwrap_or(false))
        .collect();
    segments.sort();
    let active = segments.last().expect("at least one segment file").clone();

    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&active)
        .unwrap();
    // 8 garbage bytes — not a valid frame header, will be truncated
    // back to the last valid record by recovery.
    f.write_all(&[0xAB; 8]).unwrap();
    f.sync_all().unwrap();
    drop(f);

    let out = bin()
        .args(["--json", "check"])
        .arg(tmp.path())
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["kind"], "check");
    assert_eq!(v["keys_checked"], 2);
    assert!(v["tail_truncated"].as_u64().unwrap() >= 1);
    assert!(v["tail_bytes_discarded"].as_u64().unwrap() >= 1);
}

// -----------------------------------------------------------------
// stats
// -----------------------------------------------------------------

#[test]
fn stats_clean_store_emits_counts() {
    let tmp = TempDir::new().unwrap();
    populate_kv(
        tmp.path(),
        &[(b"a", b"1"), (b"b", b"2"), (b"c", b"3"), (b"d", b"4")],
    );

    let out = bin()
        .args(["--json", "stats"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["schema"], "datawal.cli.v1");
    assert_eq!(v["kind"], "stats");
    assert_eq!(v["record_count"], 4);
    assert_eq!(v["segment_count"], 1);
    assert_eq!(v["records_replayed"], 4);
    assert_eq!(v["tail_truncated"], 0);
    assert_eq!(v["tail_bytes_discarded"], 0);
}

#[test]
fn stats_empty_store_reports_zero() {
    let tmp = TempDir::new().unwrap();
    let dir = tmp.path().join("fresh");

    let out = bin()
        .args(["--json", "stats"])
        .arg(&dir)
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["kind"], "stats");
    assert_eq!(v["record_count"], 0);
    assert_eq!(v["segment_count"], 1);
}

#[test]
fn stats_human_form_aligns_labels() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"x", b"y", b"z"]);

    let out = bin()
        .args(["stats"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let s = std::str::from_utf8(&out).unwrap();
    assert!(s.contains("kind:                stats"));
    assert!(s.contains("record_count:        3"));
    assert!(s.contains("segment_count:       1"));
}

#[test]
fn stats_counts_records_across_segments() {
    let tmp = TempDir::new().unwrap();
    {
        let mut log = RecordLog::open(tmp.path()).unwrap();
        log.append(b"seg1-a").unwrap();
        log.append(b"seg1-b").unwrap();
        log.rotate().unwrap();
        log.append(b"seg2-a").unwrap();
        log.append(b"seg2-b").unwrap();
        log.append(b"seg2-c").unwrap();
        log.fsync().unwrap();
    }

    let out = bin()
        .args(["--json", "stats"])
        .arg(tmp.path())
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["record_count"], 5);
    assert_eq!(v["segment_count"], 2);
}

#[test]
fn stats_detects_tail_truncation() {
    let tmp = TempDir::new().unwrap();
    populate_kv(tmp.path(), &[(b"k1", b"v1"), (b"k2", b"v2")]);

    let mut segments: Vec<_> = std::fs::read_dir(tmp.path())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|x| x == "dwal").unwrap_or(false))
        .collect();
    segments.sort();
    let active = segments.last().expect("at least one segment file").clone();

    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(&active)
        .unwrap();
    f.write_all(&[0xAB; 8]).unwrap();
    f.sync_all().unwrap();
    drop(f);

    let out = bin()
        .args(["--json", "stats"])
        .arg(tmp.path())
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();

    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["kind"], "stats");
    assert!(v["tail_truncated"].as_u64().unwrap() >= 1);
}

// -----------------------------------------------------------------
// nth
// -----------------------------------------------------------------

#[test]
fn nth_emits_scan_record_format_on_hit() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"first", b"second", b"third"]);

    let out = bin()
        .args(["--json", "nth"])
        .arg(tmp.path())
        .arg("1")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["schema"], "datawal.cli.v1");
    assert_eq!(v["kind"], "record");
    assert_eq!(v["record_type"], "Raw");
    assert_eq!(v["payload_base64"], B64.encode(b"second"));
    assert_eq!(v["txid"], 2);
}

#[test]
fn nth_human_form_matches_scan_line() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"alpha", b"beta"]);

    bin()
        .args(["nth"])
        .arg(tmp.path())
        .arg("0")
        .assert()
        .success()
        .stdout(predicate::str::contains("type=RAW"))
        .stdout(predicate::str::contains("payload=alpha"));
}

#[test]
fn nth_positional_across_segments() {
    let tmp = TempDir::new().unwrap();
    {
        let mut log = RecordLog::open(tmp.path()).unwrap();
        log.append(b"seg1-a").unwrap();
        log.append(b"seg1-b").unwrap();
        log.rotate().unwrap();
        log.append(b"seg2-a").unwrap();
        log.fsync().unwrap();
    }

    // Positions are global across segments: index 2 is seg2-a.
    let out = bin()
        .args(["--json", "nth"])
        .arg(tmp.path())
        .arg("2")
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["kind"], "record");
    assert_eq!(v["payload_base64"], B64.encode(b"seg2-a"));
    assert_eq!(v["segment"], 2);
}

#[test]
fn nth_out_of_range_exits_2() {
    let tmp = TempDir::new().unwrap();
    populate_raw(tmp.path(), &[b"only"]);

    let out = bin()
        .args(["--json", "nth"])
        .arg(tmp.path())
        .arg("1")
        .assert()
        .code(2)
        .get_output()
        .stdout
        .clone();
    let v: Value = serde_json::from_slice(&out).unwrap();
    assert_eq!(v["kind"], "nth_miss");
    assert_eq!(v["index"], 1);

    // Human form diagnostics go to stderr.
    bin()
        .args(["nth"])
        .arg(tmp.path())
        .arg("7")
        .assert()
        .code(2)
        .stderr(predicate::str::contains("out of range"));
}

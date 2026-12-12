//! Regenerate the on-disk wire-format corpus fixtures under
//! `crates/datawal-core/tests/corpus/`.
//!
//! Run from the workspace root:
//!
//! ```text
//! cargo run -p datawal --example gen_corpus
//! cargo run -p datawal --example gen_corpus -- /tmp/corpus-check
//! cargo run -p datawal --example gen_corpus -- --stamp 0.1.7 /tmp/corpus-0.1.7
//! ```
//!
//! Without arguments, fixtures are written to the in-tree corpus location.
//! With a single positional argument, fixtures are written there instead
//! (used by CI to compare against the in-tree corpus and detect wire-format
//! drift).
//!
//! `--stamp <X.Y.Z>` additionally writes a plain-text `WRITTEN_BY` sidecar
//! (one line: the given version string) into each generated fixture
//! directory. It requires an explicit output directory. It does not alter
//! the `.dwal` bytes in any way — the same generator with or without the
//! flag produces byte-identical segment files — and the CI corpus-drift
//! job only compares `*.dwal` SHA-256s, so sidecars are invisible to it.
//! Per the append-only corpus policy
//! (docs/canon.md decision 21), stamp a **new** output directory when
//! cutting a release; never regenerate existing fixture dirs in place.
//! See `tests/corpus/README.md`.
//!
//! This is **not** run as part of `cargo test`. It writes binary fixtures
//! that are then committed to the repository and consumed by
//! `tests/corpus_fixtures.rs`. Re-run only when the wire format changes
//! intentionally; otherwise the corpus is meant to stay frozen.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use datawal::{DataWal, RecordLog};

fn corpus_root_default() -> PathBuf {
    // examples/ lives next to Cargo.toml of the datawal crate.
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    crate_dir.join("tests").join("corpus")
}

fn resolve_args() -> Result<(PathBuf, Option<String>)> {
    let mut positional: Vec<String> = Vec::new();
    let mut stamp: Option<String> = None;
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--stamp" {
            if stamp.is_some() {
                anyhow::bail!("gen_corpus: --stamp given more than once");
            }
            let value = args
                .next()
                .with_context(|| "gen_corpus: --stamp requires a version string")?;
            if value.trim().is_empty() {
                anyhow::bail!("gen_corpus: --stamp version string must not be empty");
            }
            if value.chars().any(char::is_whitespace) {
                anyhow::bail!("gen_corpus: --stamp version string must be a single token");
            }
            if value.contains('/') {
                anyhow::bail!(
                    "gen_corpus: --stamp value {:?} looks like a path, not a version \
                     (missing flag value before the output dir?)",
                    value
                );
            }
            stamp = Some(value);
        } else if arg.starts_with("--") {
            anyhow::bail!("gen_corpus: unknown flag: {}", arg);
        } else {
            positional.push(arg);
        }
    }
    if positional.len() > 1 {
        anyhow::bail!("gen_corpus accepts at most one positional argument (output dir)");
    }
    if stamp.is_some() && positional.is_empty() {
        anyhow::bail!(
            "gen_corpus: --stamp requires an explicit output directory: stamped sets \
             must be written to a NEW directory (docs/canon.md decision 21); the frozen \
             in-tree corpus is never stamped in place"
        );
    }
    let root = match positional.into_iter().next() {
        Some(arg) => {
            // Resolve relative paths against CWD, so the path is unambiguous
            // even when downstream code uses with_file_name on root entries.
            let p = PathBuf::from(arg);
            if p.is_absolute() {
                p
            } else {
                env::current_dir()?.join(p)
            }
        }
        None => corpus_root_default(),
    };
    Ok((root, stamp))
}

/// Fixture directories produced by `main`, in generation order. Kept in
/// sync with the `gen_*` calls below; used to stamp each directory.
const FIXTURE_DIRS: [&str; 6] = [
    "valid_log",
    "truncated_tail",
    "bad_crc",
    "unknown_version",
    "delete_tombstone",
    "compact_to_output",
];

fn reset_dir(p: &Path) -> Result<()> {
    if p.exists() {
        fs::remove_dir_all(p).with_context(|| format!("remove {}", p.display()))?;
    }
    fs::create_dir_all(p).with_context(|| format!("create {}", p.display()))?;
    Ok(())
}

/// Write a `WRITTEN_BY` plain-text sidecar into every fixture directory
/// under `root`. Runs **after** all `.dwal` bytes are finalised, so it
/// cannot influence the generated segment files (canon decision 21).
fn write_stamps(root: &Path, stamp: &str) -> Result<()> {
    for name in FIXTURE_DIRS {
        let path = root.join(name).join("WRITTEN_BY");
        fs::write(&path, format!("{}\n", stamp))
            .with_context(|| format!("write stamp {}", path.display()))?;
    }
    eprintln!(
        "stamped {} fixture dirs with WRITTEN_BY = {}",
        FIXTURE_DIRS.len(),
        stamp
    );
    Ok(())
}

fn main() -> Result<()> {
    let (root, stamp) = resolve_args()?;
    fs::create_dir_all(&root)?;
    eprintln!("corpus root: {}", root.display());

    gen_valid_log(&root.join("valid_log"))?;
    gen_truncated_tail(&root.join("truncated_tail"))?;
    gen_bad_crc(&root.join("bad_crc"))?;
    gen_unknown_version(&root.join("unknown_version"))?;
    gen_delete_tombstone(&root.join("delete_tombstone"))?;
    gen_compact_to_output(&root.join("compact_to_output"))?;

    if let Some(stamp) = &stamp {
        write_stamps(&root, stamp)?;
    }

    eprintln!("corpus regenerated.");
    Ok(())
}

fn gen_valid_log(dir: &Path) -> Result<()> {
    reset_dir(dir)?;
    let mut log = RecordLog::open(dir)?;
    log.append(b"alpha")?;
    log.append(b"beta")?;
    log.append(b"gamma")?;
    log.fsync()?;
    log.close()?;
    // Drop sentinel .lock so the fixture is a clean static artefact.
    let _ = fs::remove_file(dir.join(".lock"));
    eprintln!("  valid_log: 3 raw records");
    Ok(())
}

fn gen_truncated_tail(dir: &Path) -> Result<()> {
    reset_dir(dir)?;
    {
        let mut log = RecordLog::open(dir)?;
        log.append(b"one")?;
        log.append(b"two")?;
        log.append(b"three")?;
        log.fsync()?;
        log.close()?;
    }
    // Hard-truncate the active segment by 5 bytes (cuts into the last record).
    let seg = dir.join("00000001.dwal");
    let len = fs::metadata(&seg)?.len();
    let new_len = len.checked_sub(5).expect("segment large enough");
    let f = fs::OpenOptions::new().write(true).open(&seg)?;
    f.set_len(new_len)?;
    let _ = fs::remove_file(dir.join(".lock"));
    eprintln!(
        "  truncated_tail: 3 appends, segment {} truncated {} -> {} bytes",
        seg.file_name().unwrap().to_string_lossy(),
        len,
        new_len
    );
    Ok(())
}

fn gen_bad_crc(dir: &Path) -> Result<()> {
    reset_dir(dir)?;
    {
        let mut log = RecordLog::open(dir)?;
        log.append(b"good")?;
        // We need the second record to live in a CLOSED segment so a CRC
        // mismatch is a hard error, not treated as tail damage on the
        // active segment.
        log.rotate()?;
        log.append(b"this-will-be-corrupted")?;
        log.rotate()?;
        log.append(b"after")?;
        log.fsync()?;
        log.close()?;
    }
    // Corrupt one byte in the middle of the payload of segment 2.
    let seg2 = dir.join("00000002.dwal");
    let mut bytes = fs::read(&seg2)?;
    let idx = 24 + 5; // inside the payload (24-byte header, key_len = 0).
    bytes[idx] ^= 0xFF;
    fs::write(&seg2, &bytes)?;
    let _ = fs::remove_file(dir.join(".lock"));
    eprintln!(
        "  bad_crc: 3 records across 3 segments; {} byte {} flipped",
        seg2.file_name().unwrap().to_string_lossy(),
        idx
    );
    Ok(())
}

fn gen_unknown_version(dir: &Path) -> Result<()> {
    reset_dir(dir)?;
    {
        let mut log = RecordLog::open(dir)?;
        log.append(b"first")?;
        log.fsync()?;
        log.close()?;
    }
    // Overwrite the version field (offset 4..6) of the only record with
    // a future, unknown version.
    let seg = dir.join("00000001.dwal");
    let mut bytes = fs::read(&seg)?;
    bytes[4] = 0xFE;
    bytes[5] = 0xCA;
    fs::write(&seg, &bytes)?;
    let _ = fs::remove_file(dir.join(".lock"));
    eprintln!("  unknown_version: 1 record with wire version 0xCAFE");
    Ok(())
}

fn gen_delete_tombstone(dir: &Path) -> Result<()> {
    reset_dir(dir)?;
    {
        let mut kv = DataWal::open(dir)?;
        kv.put(b"alpha", b"1")?;
        kv.put(b"beta", b"2")?;
        kv.put(b"alpha", b"3")?;
        kv.delete(b"beta")?;
        kv.fsync()?;
    }
    let _ = fs::remove_file(dir.join(".lock"));
    eprintln!("  delete_tombstone: alpha=3 (after overwrite), beta deleted");
    Ok(())
}

fn gen_compact_to_output(dir: &Path) -> Result<()> {
    // We need a source log first; produce one, compact_to a sibling dir,
    // and ship the compacted dir. Make the sibling location robust even
    // when `dir` is at the filesystem root (e.g. when the caller passes
    // an arbitrary tempdir path).
    let source = match dir.parent() {
        Some(parent) => parent.join("compact_to_source"),
        None => PathBuf::from("compact_to_source"),
    };
    reset_dir(&source)?;
    if dir.exists() {
        fs::remove_dir_all(dir)?;
    }
    {
        let mut kv = DataWal::open(&source)?;
        kv.put(b"keep", b"final")?;
        kv.put(b"keep", b"old")?;
        kv.put(b"keep", b"final")?;
        kv.put(b"gone", b"nope")?;
        kv.delete(b"gone")?;
        kv.put(b"other", b"value")?;
        kv.fsync()?;
        kv.compact_to(dir)?;
    }
    fs::remove_dir_all(&source)?;
    let _ = fs::remove_file(dir.join(".lock"));
    eprintln!("  compact_to_output: keep=final, other=value, gone absent");
    Ok(())
}

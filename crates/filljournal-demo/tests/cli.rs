use std::fs;
use std::path::PathBuf;
use std::process::Command;

use filljournal_demo::{SyntheticDataset, DEFAULT_SEED};

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

fn demo_bin() -> &'static str {
    env!("CARGO_BIN_EXE_filljournal-demo")
}

#[test]
fn separate_runs_with_same_seed_produce_byte_identical_stdout() {
    let run_a = Command::new(demo_bin())
        .output()
        .expect("first generator invocation should execute");
    let run_b = Command::new(demo_bin())
        .args(["--seed", &DEFAULT_SEED.to_string()])
        .output()
        .expect("second generator invocation should execute");

    assert!(
        run_a.status.success(),
        "first run failed: {:?}",
        run_a.stderr
    );
    assert!(
        run_b.status.success(),
        "second run failed: {:?}",
        run_b.stderr
    );
    assert_eq!(run_a.stdout, run_b.stdout);
    assert!(!run_a.stdout.contains(&b'\r'));

    let dataset: SyntheticDataset =
        serde_json::from_slice(&run_a.stdout).expect("stdout must be valid dataset JSON");
    assert_eq!(dataset.seed, DEFAULT_SEED);
    assert_eq!(dataset.accounts.len(), 3);
    assert!(dataset.summary.partial_fill_count > 0);
    assert!(dataset.summary.position_reversal_count > 0);
    assert!(dataset.summary.missing_fee_count > 0);
}

#[test]
fn different_seed_produces_different_bytes_via_cli() {
    let run_default = Command::new(demo_bin())
        .output()
        .expect("default seed invocation should execute");
    let run_custom = Command::new(demo_bin())
        .args(["--seed", "99999"])
        .output()
        .expect("custom seed invocation should execute");

    assert!(run_default.status.success());
    assert!(run_custom.status.success());
    assert_ne!(run_default.stdout, run_custom.stdout);
}

#[test]
fn writes_byte_identical_files_for_csv_output() {
    let pid = std::process::id();
    let path_a = TempFileGuard(std::env::temp_dir().join(format!("filljournal-demo-a-{pid}.csv")));
    let path_b = TempFileGuard(std::env::temp_dir().join(format!("filljournal-demo-b-{pid}.csv")));

    let status_a = Command::new(demo_bin())
        .args(["--format", "csv", "--output"])
        .arg(&path_a.0)
        .status()
        .expect("csv run A should execute");
    let status_b = Command::new(demo_bin())
        .args(["--format=csv", "--seed", &DEFAULT_SEED.to_string(), "-o"])
        .arg(&path_b.0)
        .status()
        .expect("csv run B should execute");

    assert!(status_a.success());
    assert!(status_b.success());

    let bytes_a = fs::read(&path_a.0).expect("read csv A");
    let bytes_b = fs::read(&path_b.0).expect("read csv B");
    assert_eq!(bytes_a, bytes_b);
    assert!(!bytes_a.contains(&b'\r'));
    assert!(bytes_a.ends_with(b"\n"));
}

#[test]
fn invalid_cli_arguments_exit_nonzero() {
    let output = Command::new(demo_bin())
        .args(["--seed", "abc"])
        .output()
        .expect("invalid seed invocation should execute");

    assert!(!output.status.success());
}

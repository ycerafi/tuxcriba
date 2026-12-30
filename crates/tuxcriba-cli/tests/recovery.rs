use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

fn test_root(label: &str) -> PathBuf {
    std::env::temp_dir().join(format!("tuxcriba-cli-{label}-{}", std::process::id()))
}

fn run(root: &PathBuf, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_tuxcriba"))
        .env("TUXCRIBA_CONFIG_DIR", root)
        .args(args)
        .output()
        .expect("failed to run tuxcriba")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn status_backups_and_repair_recover_corrupt_project() {
    let root = test_root("recovery");
    let _ = fs::remove_dir_all(&root);
    assert!(run(&root, &["init"]).status.success());

    let tux = root.join("novel.tux");
    let tux_s = tux.to_str().unwrap();
    assert!(run(&root, &["new", tux_s]).status.success());

    let status = run(&root, &["status", tux_s]);
    assert!(status.status.success());
    let text = stdout(&status);
    assert!(text.contains("tux:          valid"));
    assert!(text.contains("twin:         in sync"));
    assert!(text.contains("journal:      none"));
    assert!(text.contains("valid backups: 1"));

    let list = run(&root, &["backups", tux_s]);
    assert!(list.status.success());
    assert!(stdout(&list).contains("intact"));
    let backup_id = stdout(&list)
        .lines()
        .next()
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .to_string();

    // Corrupt the authoritative file and repair from backup.
    fs::write(&tux, "not a zip").unwrap();
    let repair = run(&root, &["repair", tux_s]);
    assert!(
        repair.status.success(),
        "{}",
        String::from_utf8_lossy(&repair.stderr)
    );
    assert!(stdout(&repair).contains("Restored backup"));
    assert!(run(&root, &["verify", tux_s]).status.success());
    assert_eq!(fs::read_to_string(root.join("novel.txt")).unwrap(), "");

    // Restoring an older backup should create a pre-restore backup first.
    let restored = run(&root, &["backups", tux_s, "--restore", &backup_id]);
    assert!(
        restored.status.success(),
        "{}",
        String::from_utf8_lossy(&restored.stderr)
    );
    assert!(stdout(&restored).contains("Restored backup"));
    let list = run(&root, &["backups", tux_s]);
    assert!(stdout(&list).contains("pre-restore"));

    fs::remove_dir_all(&root).unwrap();
}

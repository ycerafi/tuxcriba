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
fn new_verify_export_and_import() {
    let root = test_root("projects");
    let _ = fs::remove_dir_all(&root);
    assert!(run(&root, &["init"]).status.success());

    let tux = root.join("novel.tux");
    let created = run(
        &root,
        &["new", tux.to_str().unwrap(), "--title", "The Novel"],
    );
    assert!(
        created.status.success(),
        "{}",
        String::from_utf8_lossy(&created.stderr)
    );
    assert!(tux.is_file());
    assert!(root.join("novel.txt").is_file());

    let verify = run(&root, &["verify", tux.to_str().unwrap()]);
    assert!(verify.status.success());
    let text = stdout(&verify);
    assert!(text.contains("title:    The Novel"));
    assert!(text.contains("words:    0"));
    assert!(text.contains("twin:     in sync"));

    // Write a scene body into the twin? No: verify detects a stale twin.
    fs::write(root.join("novel.txt"), "outside edit\n").unwrap();
    let verify = run(&root, &["verify", tux.to_str().unwrap()]);
    assert!(stdout(&verify).contains("twin:     stale"));

    let exported = root.join("export.txt");
    let exp = run(
        &root,
        &[
            "export",
            tux.to_str().unwrap(),
            "--output",
            exported.to_str().unwrap(),
        ],
    );
    assert!(exp.status.success());
    assert_eq!(fs::read_to_string(&exported).unwrap(), "");

    let source_txt = root.join("source.txt");
    fs::write(&source_txt, "Hello world.\r\n").unwrap();
    let imported = run(
        &root,
        &[
            "import",
            source_txt.to_str().unwrap(),
            "--output",
            root.join("imported.tux").to_str().unwrap(),
        ],
    );
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    let verify = run(
        &root,
        &["verify", root.join("imported.tux").to_str().unwrap()],
    );
    assert!(stdout(&verify).contains("words:    2"));
    assert!(stdout(&verify).contains("twin:     in sync"));

    // Refuse to overwrite an existing project.
    let again = run(
        &root,
        &[
            "import",
            source_txt.to_str().unwrap(),
            "--output",
            root.join("imported.tux").to_str().unwrap(),
        ],
    );
    assert!(!again.status.success());

    fs::remove_dir_all(&root).unwrap();
}

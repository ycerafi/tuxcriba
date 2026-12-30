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
fn init_paths_and_config() {
    let root = test_root("init");
    let _ = fs::remove_dir_all(&root);

    let init = run(&root, &["init"]);
    assert!(
        init.status.success(),
        "{}",
        String::from_utf8_lossy(&init.stderr)
    );
    assert!(root.join("config.toml").is_file());
    assert!(root.join("themes").is_dir());
    assert!(root.join("fonts").is_dir());
    assert!(root.join("backups").is_dir());
    assert!(root.join("cache").is_dir());

    let paths = run(&root, &["paths"]);
    assert!(paths.status.success());
    assert!(stdout(&paths).contains(&root.display().to_string()));

    let config = run(&root, &["config"]);
    assert!(config.status.success());
    assert!(stdout(&config).contains("theme = \"Ink\""));
    assert!(stdout(&config).contains("autosave_seconds = 5"));

    fs::remove_dir_all(&root).unwrap();
}

#[test]
fn themes_list_show_and_user_override() {
    let root = test_root("themes");
    let _ = fs::remove_dir_all(&root);
    assert!(run(&root, &["init"]).status.success());

    let list = run(&root, &["themes"]);
    assert!(list.status.success());
    let text = stdout(&list);
    assert!(text.contains("Ink") && text.contains("Paper") && text.contains("Sepia"));
    assert!(text.contains("* active theme (Ink"));

    let show = run(&root, &["themes", "show", "Sepia"]);
    assert!(show.status.success());
    assert!(stdout(&show).contains("name = \"Sepia\""));

    let export = run(&root, &["themes", "export", "Ink"]);
    assert!(
        export.status.success(),
        "{}",
        String::from_utf8_lossy(&export.stderr)
    );
    let exported = root.join("themes").join("Ink.toml");
    assert!(exported.is_file());

    let mut edited = fs::read_to_string(&exported).unwrap();
    edited = edited.replace("background = \"#14161a\"", "background = \"#010203\"");
    fs::write(&exported, edited).unwrap();

    let show = run(&root, &["themes", "show", "Ink"]);
    assert!(show.status.success());
    assert!(stdout(&show).contains("background = \"#010203\""));

    let missing = run(&root, &["themes", "show", "NoSuchTheme"]);
    assert!(!missing.status.success());

    fs::remove_dir_all(&root).unwrap();
}

//! `tuxcriba` command-line entry point: paths, config, themes and project tools.

use std::path::{Path, PathBuf};

use anyhow::{bail, Context, Result};
use clap::{Parser, Subcommand};
use tuxcriba_core::{AppConfig, Paths};
use tuxcriba_storage::{
    detect_recovery_status, export_plain_text, import_plain_text, load_project, recover_project,
    verify_project, BackupManager, ProjectStore, RecoveryOutcome, TwinStatus, PROJECT_EXTENSION,
};
use tuxcriba_theme::ThemeRegistry;

#[derive(Debug, Parser)]
#[command(
    name = "tuxcriba",
    version,
    about = "Distraction-free manuscript writing"
)]
struct Cli {
    /// Override the application root directory (same as TUXCRIBA_CONFIG_DIR).
    #[arg(long, global = true)]
    config_dir: Option<PathBuf>,

    /// Optional `.tux` manuscript to open in the GUI (when no subcommand is given).
    file: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Print the resolved platform paths.
    Paths,
    /// Create the application directories and a default config.toml.
    Init,
    /// Print the effective application configuration.
    Config,
    /// Inspect or export themes.
    Themes {
        #[command(subcommand)]
        action: Option<ThemesAction>,
    },
    /// Create a new `.tux` project and its `.txt` twin.
    New {
        path: PathBuf,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        author: Option<String>,
    },
    /// Verify a `.tux` project's checksums and plain-text twin.
    Verify { path: PathBuf },
    /// Export a project's clean plain text.
    Export {
        path: PathBuf,
        #[arg(long, short)]
        output: Option<PathBuf>,
        /// Strip literal first-line indent characters from the export.
        #[arg(long)]
        strip_indent: bool,
    },
    /// Import a `.txt` or `.md` file as a new `.tux` project.
    Import {
        path: PathBuf,
        #[arg(long, short)]
        output: Option<PathBuf>,
    },
    /// Inspect crash-recovery state without changing anything.
    Status { path: PathBuf },
    /// Safely repair or recover a project (`.tux`, twin or backup pair).
    Repair { path: PathBuf },
    /// List or restore paired backups.
    Backups {
        path: PathBuf,
        /// Restore the backup with this id (creates a pre-restore backup first).
        #[arg(long)]
        restore: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum ThemesAction {
    /// List all available themes (default).
    List,
    /// Print a theme's TOML definition.
    Show { name: String },
    /// Copy a theme to the user themes directory so it can be edited.
    Export { name: String },
}

fn main() -> Result<()> {
    tracing_subscriber::fmt::init();

    let cli = Cli::parse();
    let paths = match cli.config_dir {
        Some(dir) => Paths::custom(dir),
        None => Paths::discover()?,
    };

    let Some(command) = cli.command else {
        return tuxcriba_ui::run(paths, cli.file).map_err(|e| anyhow::anyhow!("GUI error: {e}"));
    };

    match command {
        Command::Paths => {
            println!("root:    {}", paths.root().display());
            println!("config:  {}", paths.config_file().display());
            println!("recent:  {}", paths.recent_file().display());
            println!("themes:  {}", paths.themes_dir().display());
            println!("fonts:   {}", paths.fonts_dir().display());
            println!("backups: {}", paths.backups_dir().display());
            println!("cache:   {}", paths.cache_dir().display());
        }
        Command::Init => {
            paths.ensure_dirs()?;
            let config = AppConfig::load(&paths.config_file())?;
            println!("Ready at {}", paths.root().display());
            println!("Active theme: {}", config.theme);
        }
        Command::Config => {
            let config = AppConfig::load(&paths.config_file())?;
            print!("{}", toml::to_string_pretty(&config)?);
        }
        Command::Themes { action } => {
            let registry = ThemeRegistry::with_user_dir(&paths.themes_dir())?;
            match action.unwrap_or(ThemesAction::List) {
                ThemesAction::List => {
                    let active = AppConfig::load(&paths.config_file())?.theme;
                    let dark = registry.is_dark(&active);
                    for theme in registry.iter() {
                        let marker = if theme.name == active { " *" } else { "" };
                        let mode = match theme.mode {
                            tuxcriba_theme::ThemeMode::Dark => "dark",
                            tuxcriba_theme::ThemeMode::Light => "light",
                        };
                        println!(
                            "{:<20} {:<6} {}{}",
                            theme.name, mode, theme.description, marker
                        );
                    }
                    println!(
                        "\n* active theme ({active}, {})",
                        if dark { "dark" } else { "light" }
                    );
                }
                ThemesAction::Show { name } => {
                    let theme = registry
                        .get(&name)
                        .with_context(|| format!("unknown theme {name:?}"))?;
                    print!("{}", theme.to_toml()?);
                }
                ThemesAction::Export { name } => {
                    if registry.get(&name).is_none() {
                        bail!("unknown theme {name:?}");
                    }
                    let path = registry.export(&name, &paths.themes_dir())?;
                    println!("Exported theme to {}", path.display());
                }
            }
        }
        Command::New {
            path,
            title,
            author,
        } => {
            let config = AppConfig::load(&paths.config_file())?;
            let tux_path = ensure_tux_extension(&path);
            if tux_path.exists() {
                bail!("{} already exists", tux_path.display());
            }
            let derived_title = title.unwrap_or_else(|| {
                tux_path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "Untitled".into())
            });
            let mut project = tuxcriba_core::Project::new(derived_title);
            project.author = author.unwrap_or_default();
            project.settings.plain_text.strip_indent = config.strip_indent_in_plain_text;
            let store = ProjectStore::new(&tux_path, paths.clone(), config.clone());
            let record = store.save(&project, "initial")?;
            println!("Created {}", record.tux_path.display());
            println!("Plain-text twin: {}", record.txt_path.display());
        }
        Command::Verify { path } => {
            let report = verify_project(&path)?;
            println!("title:    {}", report.title);
            println!("format:   v{}", report.format_version);
            println!("scenes:   {}", report.scenes);
            println!("words:    {}", report.words);
            println!(
                "twin:     {} ({})",
                twin_label(report.twin_status),
                report.twin_path.display()
            );
        }
        Command::Export {
            path,
            output,
            strip_indent,
        } => {
            let (mut project, _) = load_project(&path)?;
            if strip_indent {
                project.settings.plain_text.strip_indent = true;
            }
            let out = output.unwrap_or_else(|| path.with_extension("txt"));
            export_plain_text(&project, &out)?;
            println!("Exported {}", out.display());
        }
        Command::Import { path, output } => {
            let project = import_plain_text(&path)?;
            let tux_path = output.unwrap_or_else(|| path.with_extension(PROJECT_EXTENSION));
            if tux_path.exists() {
                bail!("{} already exists", tux_path.display());
            }
            let config = AppConfig::load(&paths.config_file())?;
            let mut project = project;
            project.settings.plain_text.strip_indent = config.strip_indent_in_plain_text;
            let store = ProjectStore::new(&tux_path, paths.clone(), config.clone());
            let record = store.save(&project, "import")?;
            println!("Imported into {}", record.tux_path.display());
            println!("Plain-text twin: {}", record.txt_path.display());
        }
        Command::Status { path } => {
            let status = detect_recovery_status(&path, &paths)?;
            let journal = match status.journal {
                Some(tuxcriba_storage::JournalState::InProgress) => "in progress",
                Some(tuxcriba_storage::JournalState::Committed) => "committed",
                None if status.journal_corrupt => "corrupt",
                None => "none",
            };
            let twin = match status.twin_status {
                Some(TwinStatus::Match) => "in sync",
                Some(TwinStatus::Stale) => "stale",
                Some(TwinStatus::Missing) => "missing",
                None => "unknown",
            };
            println!(
                "tux:          {}",
                if status.tux_valid {
                    "valid"
                } else {
                    "corrupt or missing"
                }
            );
            println!("twin:         {twin}");
            println!("journal:      {journal}");
            println!("stale temps:  {}", status.stale_temp_files);
            println!("valid backups: {}", status.valid_backups);
        }
        Command::Repair { path } => {
            let config = AppConfig::load(&paths.config_file())?;
            let outcome = recover_project(&path, &paths, &config)?;
            match outcome {
                RecoveryOutcome::Healthy => println!("Project is healthy; nothing to repair."),
                RecoveryOutcome::RecoveredFromTux {
                    twin_repaired,
                    interrupted_save,
                } => println!(
                    "Recovered from .tux (interrupted save: {interrupted_save}, twin repaired: {twin_repaired})"
                ),
                RecoveryOutcome::RestoredFromBackup { backup_id } => {
                    println!("Restored backup {backup_id}")
                }
                RecoveryOutcome::RebuiltFromPlainText { txt_path } => {
                    println!("Rebuilt project from {}", txt_path.display())
                }
            }
        }
        Command::Backups { path, restore } => {
            let config = AppConfig::load(&paths.config_file())?;
            let store = ProjectStore::new(&path, paths.clone(), config.clone());
            let backups = store.backups()?;
            if let Some(backup_id) = restore {
                let target = backups
                    .iter()
                    .find(|b| b.meta.id == backup_id)
                    .with_context(|| format!("unknown backup {backup_id:?}"))?;
                if let Ok((project, _)) = load_project(&path) {
                    BackupManager::new(&paths, config.backup_retention).create(
                        &project,
                        &path,
                        "pre-restore",
                    )?;
                }
                BackupManager::new(&paths, config.backup_retention).restore(target, &path)?;
                println!("Restored backup {}", target.meta.id);
            } else {
                if backups.is_empty() {
                    println!("No backups found for {}", path.display());
                } else {
                    for b in &backups {
                        println!(
                            "{:<28} {:<12} {:>6} words  {}",
                            b.meta.id,
                            b.meta.reason,
                            b.meta.word_count,
                            if b.intact { "intact" } else { "corrupt" }
                        );
                    }
                }
            }
        }
    }

    Ok(())
}

fn ensure_tux_extension(path: &Path) -> PathBuf {
    if path.extension().and_then(|e| e.to_str()) == Some(PROJECT_EXTENSION) {
        path.to_path_buf()
    } else {
        path.with_extension(PROJECT_EXTENSION)
    }
}

fn twin_label(status: TwinStatus) -> &'static str {
    match status {
        TwinStatus::Match => "in sync",
        TwinStatus::Stale => "stale",
        TwinStatus::Missing => "missing",
    }
}

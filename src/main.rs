mod build_info;
mod checks;
mod config;
mod console;
mod current;
mod engine;
mod files;
mod host;
mod included_process;
mod launchers;
mod model;
mod settings_files;
mod source;
mod system_path;
mod terminal;
mod tool_version;
mod tui;
mod user_path;
mod workflow;

use anyhow::{ensure, Context, Result};
use std::path::PathBuf;
fn main() {
  let arguments: Vec<String> = std::env::args().skip(1).collect();
  if arguments.first().is_some_and(|s| s == "--internal-path-update") {
    if let Err(error) = system_path::helper(&arguments) {
      eprintln!("PATH update failed: {error:#}");
      std::process::exit(1);
    }
    return;
  }
  if std::env::args().skip(1).collect::<Vec<_>>() == ["--version"] {
    println!("{}", tool_version::identity("doinstall"));
    return;
  }
  let default_panic = std::panic::take_hook();
  std::panic::set_hook(Box::new(move |info| {
    if !console::report_worker_panic(info) {
      default_panic(info);
    }
  }));
  // TUI cancellation returns through backend cleanup. During an included tool,
  // plain interruption lets its owned process tree stop and its journal persist.
  // Other plain phases retain immediate interruption and activation retry records.
  if let Err(error) = ctrlc::set_handler(|| {
    if !console::request_tui_cancel() && !included_process::request_cancel() {
      console::canceled();
      std::process::exit(130);
    }
  }) {
    console::error(&error.into());
    std::process::exit(1);
  }
  if let Err(error) = run() {
    if error.is::<console::Canceled>() || error.is::<included_process::Cancelled>() {
      console::canceled();
      std::process::exit(130);
    }
    console::error(&error);
    std::process::exit(1);
  }
}
fn run() -> Result<()> {
  let arguments: Vec<String> = std::env::args().skip(1).collect();
  let mut options = config::Options::parse(arguments)?;
  if options.help {
    println!(
      "{}\n  --version                    Show version and exit\n",
      tool_version::identity("doinstall")
    );
    println!(
            "doinstall [install|uninstall] [--config FILE]\n  --interactive | --non-interactive  Override installer.yaml prompt mode\n  --plain                      Use line prompts instead of the interactive dialog\n  --install-dir ABSOLUTE_PATH   Installation root\n  --bin-dir ABSOLUTE_PATH       Enable an additional command in this directory\n  --additional-command         Enable the additional command (default: false)\n  --add-to-path                Add the selected command directory to user PATH (Windows)\n  --set NAME=VALUE              Override a YAML input\n  --profile NAME               Select environment defaults\n  --prune-old-versions          Keep new and previously active builds\n  --desktop-shortcuts --start-menu-shortcuts --local-shortcuts\n  --shortcut-name NAME         Name for shortcuts using ${{shortcut-name}}, without extension\n  --start-menu-nested          Nest Windows shortcuts under name/name.lnk\n  --leave-settings | --remove-settings  Uninstall settings policy\n  --validate                   Validate package without installing or prompting\nInteractive by default; use --non-interactive for automation. Rollback and version switching are not supported."
        );
    println!(
      "\nInteractive dialog presentation (best effort; no persistent terminal settings):\n  --terminal-title TEXT        Override the application Setup/Uninstall title\n  --terminal-icon FILE         Classic Windows console icon (.ico/.exe/.dll, first icon)\n  --terminal-size COLSxROWS     Preferred minimum viewport; never shrink (default: 80x24)\n  --terminal-font-size PIXELS   Optional classic Windows console font height (6..72)\n  --no-terminal-customization  Keep the terminal's title, icon, size and font"
    );
    return Ok(());
  }
  let executable = std::env::current_exe()?;
  let config_file = match &options.config {
    Some(path) => files::absolute(path, &std::env::current_dir()?)?,
    None => executable.with_file_name(files::installer_yaml_name(
      executable
        .file_name()
        .and_then(|n| n.to_str())
        .context("Installer filename is not UTF-8")?,
    )),
  };
  if options.uninstall {
    ensure!(
      !options.validate,
      "--validate checks an installer package and cannot be used with uninstall"
    );
    let root = if let Some(value) = options.values.get("install-dir") {
      PathBuf::from(config::text(value)?)
    } else {
      ensure!(
        executable
          .parent()
          .and_then(|p| p.file_name())
          .is_some_and(|n| n == "installer"),
        "Package uninstall requires --install-dir"
      );
      executable
        .parent()
        .and_then(|p| p.parent())
        .context("Cannot locate installation root")?
        .to_path_buf()
    };
    let root = files::absolute(&root, &std::env::current_dir()?)?;
    if !options.plain && options.interactive != Some(false) {
      let package: model::Package = files::read_yaml(&root.join("installer/installer.yaml"))?;
      if options.prompts(&package)? {
        return tui::uninstall(root, package, options);
      }
    }
    engine::uninstall(&root, &options)
  } else {
    ensure!(!options.settings_explicit, "Settings flags are only valid with uninstall");
    let mut authored: serde_json::Value = files::read_yaml(&config_file)?;
    // Producer filename preferences carry no destination actions. Accept the
    // same authored online recipe directly; packaged snapshots omit this block.
    if let Some(metadata) = authored
      .as_object_mut()
      .context("Installer YAML must be a mapping")?
      .remove("packaging")
    {
      for (key, value) in metadata.as_object().context("packaging must be a mapping")? {
        ensure!(
          ["installer-name", "launcher-name"].contains(&key.as_str()),
          "Unknown packaging field: {key}"
        );
        files::name(value.as_str().context("Packaging filenames must be strings")?)?;
      }
    }
    let package: model::Package = serde_json::from_value(authored)?;
    if package.source.is_some()
      && !options.values.contains_key("install-dir")
      && let Some(management) = config_file.parent()
      && management.file_name().is_some_and(|s| s == "installer")
      && management.join("installation.yaml").exists()
    {
      let root = management.parent().context("Installed recipe has no application root")?;
      let receipt = engine::load_receipt(root)?;
      ensure!(receipt.app_id == package.application.id, "Installed recipe identity mismatch");
      options
        .values
        .insert("install-dir".into(), root.to_string_lossy().to_string().into());
    }
    if !options.plain
      && package.source.is_none()
      && package.runtime.activation.is_none()
      && package.runtime.path.is_none()
      && options.prompts(&package)?
    {
      return tui::install(config_file, package, options);
    }
    engine::install(&config_file, package, &options)
  }
}

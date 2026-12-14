use crate::{
  console, files,
  model::{Input, Package},
  user_path,
};
use anyhow::{bail, ensure, Context, Result};
use serde_json::Value;
use std::{
  collections::BTreeMap,
  io::{BufRead, IsTerminal, Write},
  path::{Path, PathBuf},
};

#[derive(Clone, Default, Debug)]
pub struct Options {
  pub uninstall: bool,
  pub plain: bool,
  pub interactive: Option<bool>,
  pub validate: bool,
  pub config: Option<PathBuf>,
  pub profile: Option<String>,
  pub remove_settings: bool,
  pub settings_explicit: bool,
  pub values: BTreeMap<String, Value>,
  pub help: bool,
  pub terminal: TerminalOptions,
  /// In-process freeze after an online recipe's choices; never a CLI input.
  pub resolved_values: Option<BTreeMap<String, Value>>,
}

/// Session-only presentation preferences, never installer inputs or receipt data.
#[derive(Clone, Default, Debug, PartialEq, Eq)]
pub struct TerminalOptions {
  pub title: Option<String>,
  pub icon: Option<PathBuf>,
  pub size: Option<(u16, u16)>,
  pub font_size: Option<u16>,
  pub disabled: bool,
}
impl Options {
  pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self> {
    let mut result = Self::default();
    let mut args = args.into_iter();
    let mut action = None;
    while let Some(arg) = args.next() {
      match arg.as_str() {
        "install" | "uninstall" => {
          ensure!(action.is_none(), "Specify only one action: install or uninstall");
          result.uninstall = arg == "uninstall";
          action = Some(arg);
        }
        "--help" | "-h" => result.help = true,
        "--interactive" | "--non-interactive" => {
          ensure!(result.interactive.is_none(), "Specify only one interaction flag");
          result.interactive = Some(arg == "--interactive");
        }
        "--validate" => result.validate = true,
        "--plain" => result.plain = true,
        "--no-terminal-customization" => {
          ensure!(!result.terminal.disabled, "Duplicate --no-terminal-customization");
          result.terminal.disabled = true;
        }
        "--terminal-title" => {
          ensure!(result.terminal.title.is_none(), "Duplicate --terminal-title");
          result.terminal.title = Some(argument_value(&mut args, &arg)?);
        }
        "--terminal-icon" => {
          ensure!(result.terminal.icon.is_none(), "Duplicate --terminal-icon");
          result.terminal.icon = Some(argument_value(&mut args, &arg)?.into());
        }
        "--terminal-size" => {
          ensure!(result.terminal.size.is_none(), "Duplicate --terminal-size");
          let value = argument_value(&mut args, &arg)?;
          let (columns, rows) = value.split_once('x').context("--terminal-size requires COLUMNSxROWS")?;
          let columns: u16 = columns.parse().context("Invalid terminal column count")?;
          let rows: u16 = rows.parse().context("Invalid terminal row count")?;
          ensure!(
            (50..=500).contains(&columns) && (14..=200).contains(&rows),
            "Terminal size must be 50..500 columns by 14..200 rows"
          );
          result.terminal.size = Some((columns, rows));
        }
        "--terminal-font-size" => {
          ensure!(result.terminal.font_size.is_none(), "Duplicate --terminal-font-size");
          let value: u16 = argument_value(&mut args, &arg)?.parse().context("Invalid terminal font size")?;
          ensure!((6..=72).contains(&value), "Terminal font size must be 6..72 pixels");
          result.terminal.font_size = Some(value);
        }
        "--config" => {
          ensure!(result.config.is_none(), "Duplicate --config");
          result.config = Some(argument_value(&mut args, &arg)?.into());
        }
        "--profile" => {
          ensure!(result.profile.is_none(), "Duplicate --profile");
          result.profile = Some(argument_value(&mut args, &arg)?);
        }
        "--remove-settings" | "--leave-settings" => {
          ensure!(!result.settings_explicit, "Specify only one settings flag");
          result.settings_explicit = true;
          result.remove_settings = arg == "--remove-settings";
        }
        "--set" => {
          let item = argument_value(&mut args, &arg)?;
          let (name, value) = item.split_once('=').context("--set requires name=value")?;
          ensure!(!name.is_empty(), "--set requires a nonempty input name");
          ensure!(
            result.values.insert(name.into(), Value::String(value.into())).is_none(),
            "Duplicate input: {name}"
          );
        }
        "--install-dir" | "--bin-dir" | "--shortcut-name" => {
          let value = argument_value(&mut args, &arg)?;
          ensure!(
            result.values.insert(arg[2..].into(), value.into()).is_none(),
            "Duplicate input: {arg}"
          );
        }
        "--prune-old-versions"
        | "--desktop-shortcuts"
        | "--start-menu-shortcuts"
        | "--local-shortcuts"
        | "--additional-command"
        | "--start-menu-nested"
        | "--add-to-path" => {
          ensure!(
            result.values.insert(arg[2..].into(), true.into()).is_none(),
            "Duplicate input: {arg}"
          );
        }
        _ => bail!("Unknown argument: {arg}. Use --help."),
      }
    }
    Ok(result)
  }
  pub fn prompts(&self, package: &Package) -> Result<bool> {
    let interactive = !self.validate && self.interactive.unwrap_or(package.runtime.interactive);
    ensure!(
      !interactive || (std::io::stdin().is_terminal() && std::io::stdout().is_terminal()),
      "Interactive installation requires a terminal. Use --non-interactive for unattended execution."
    );
    Ok(interactive)
  }
}
// A following option is a missing value, not a filename or input value.
pub fn argument_value(args: &mut impl Iterator<Item = String>, option: &str) -> Result<String> {
  let value = args.next().with_context(|| format!("{option} requires a value"))?;
  ensure!(
    !value.is_empty() && !value.starts_with("--"),
    "{option} requires a value; got {value:?}"
  );
  Ok(value)
}
pub fn platform() -> &'static str {
  if cfg!(windows) {
    "windows"
  } else if cfg!(target_os = "macos") {
    "macos"
  } else {
    "linux"
  }
}
pub fn architecture() -> &'static str {
  if cfg!(target_arch = "aarch64") {
    "arm64"
  } else {
    "x64"
  }
}
pub fn text(value: &Value) -> Result<String> {
  match value {
    Value::String(s) => Ok(s.clone()),
    Value::Bool(v) => Ok(v.to_string()),
    Value::Number(v) => Ok(v.to_string()),
    _ => bail!("Input must be a scalar"),
  }
}
pub fn builtins() -> Result<BTreeMap<String, String>> {
  let home =
    std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).context("Home directory is unavailable")?;
  let local = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| format!("{home}/.local/share"));
  let config = std::env::var("XDG_CONFIG_HOME").unwrap_or_else(|_| format!("{home}/.config"));
  // Keep config-home's existing XDG contract. app-data follows the native
  // roaming configuration location on Windows and XDG configuration on Unix.
  let app_data =
    application_data_directory(&home, std::env::var("APPDATA").ok(), std::env::var("XDG_CONFIG_HOME").ok())?;
  Ok(BTreeMap::from([
    ("home".into(), home),
    ("local-app-data".into(), local),
    ("config-home".into(), config),
    ("app-data".into(), app_data),
    ("user-program-files".into(), crate::checks::user_program_files()?),
  ]))
}

fn application_data_directory(home: &str, roaming: Option<String>, xdg: Option<String>) -> Result<String> {
  let selected = if cfg!(windows) { roaming } else { xdg };
  let path = selected.filter(|value| !value.is_empty() && Path::new(value).is_absolute());
  let fallback = if cfg!(windows) {
    "AppData/Roaming"
  } else {
    ".config"
  };
  let path = path.unwrap_or_else(|| Path::new(home).join(fallback).to_string_lossy().into_owned());
  ensure!(Path::new(&path).is_absolute(), "Application data directory must be absolute");
  Ok(path)
}
pub fn expand(value: &str, values: &BTreeMap<String, Value>) -> Result<String> {
  let mut output = value.to_string();
  for (key, value) in builtins()? {
    output = output.replace(&format!("${{{key}}}"), &value);
  }
  // A bounded expansion supports input references and rejects cycles/missing values.
  for _ in 0..values.len() + 1 {
    let previous = output.clone();
    for (key, value) in values {
      output = output.replace(&format!("${{{key}}}"), &text(value)?);
    }
    if output == previous {
      break;
    }
  }
  ensure!(!output.contains("${"), "Unresolved value: {output}");
  Ok(output)
}

pub fn expand_input(input: &Input, value: &str, values: &BTreeMap<String, Value>) -> Result<String> {
  if input.expand {
    expand(value, values)
  } else {
    Ok(value.to_owned())
  }
}
pub fn validate(package: &Package) -> Result<()> {
  ensure!(package.schema == 1, "Unsupported schema: {}", package.schema);
  files::name(&package.application.id)?;
  crate::checks::validate(package)?;
  if !package.application.version.is_empty() {
    crate::build_info::version_component(&package.application.version).map_err(anyhow::Error::msg)?;
  }
  if let Some(build) = &package.application.build {
    crate::build_info::Stamp::parse(&build.stamp).map_err(anyhow::Error::msg)?;
    if let Some(commit) = &build.commit {
      ensure!(
        commit.len() >= 7 && commit.len() <= 64 && commit.chars().all(|c| c.is_ascii_hexdigit()),
        "Build commit must be a Git hexadecimal revision (at least seven characters)"
      );
    }
    ensure!(
      !build.dirty || build.commit.is_some(),
      "A dirty build marker requires a Git revision"
    );
  }
  ensure!(!package.application.name.trim().is_empty(), "application.name is required");
  ensure!(
    ["windows", "linux", "macos"].contains(&package.platform.as_str()),
    "Unsupported target platform."
  );
  ensure!(
    ["x64", "arm64"].contains(&package.architecture.as_str()),
    "Unsupported target architecture."
  );
  ensure!(
    !package.runtime.commands.is_empty()
      || !package.runtime.shortcuts.is_empty()
      || !package.runtime.lifecycle.is_empty(),
    "At least one command, shortcut, or lifecycle action is required"
  );
  for command in &package.runtime.commands {
    files::name(&command.name)?;
    ensure!(
      !["app", "installer"].contains(&command.name.to_ascii_lowercase().as_str()),
      "Command name is reserved by the installation layout"
    );
    files::relative(&command.executable)?;
    ensure!(!command.name.ends_with(".exe"), "Command names omit .exe");
  }
  for shortcut in &package.runtime.shortcuts {
    ensure!(
      !shortcut.arguments.iter().any(|a| a.contains('\0')),
      "Shortcut arguments cannot contain NUL"
    );
    files::relative(&shortcut.executable)?;
    // Validate the template's shape now and its expanded name before staging.
    files::shortcut_name(&shortcut.name)?;
    if let Some(icon) = &shortcut.icon {
      files::relative(icon)?;
    }
    if let Some(dir) = &shortcut.working_directory {
      files::relative(dir)?;
    }
  }
  crate::workflow::validate(package)?;
  crate::settings_files::validate(package)?;
  for (name, input) in &package.runtime.inputs {
    ensure!(
      input.expand || (input.kind == "string" && !standard_inputs().contains_key(name)),
      "expand: false is only supported for custom string inputs: {name}"
    );
  }
  Ok(())
}
pub fn standard_inputs() -> BTreeMap<String, Input> {
  let mut result = BTreeMap::new();
  for name in [
    "prune-old-versions",
    "desktop-shortcuts",
    "start-menu-shortcuts",
    "start-menu-nested",
    "local-shortcuts",
    "additional-command",
    "add-to-path",
    "confirm-install",
    "windows-terminal-profile",
    "windows-terminal-default",
  ] {
    result.insert(
      name.into(),
      Input {
        group_index: None,
        expand: true,
        kind: "boolean".into(),
        required: true,
        prompt: Some(name.replace('-', " ")),
        default: Some((name == "confirm-install" || (name == "add-to-path" && cfg!(windows))).into()),
        choices: vec![],
      },
    );
  }
  result.insert(
    "shortcut-name".into(),
    Input {
      group_index: None,
      expand: true,
      kind: "string".into(),
      required: true,
      prompt: Some("Shortcut name (without extension)".into()),
      default: None,
      choices: vec![],
    },
  );
  for name in [
    "install-dir",
    "bin-dir",
    "desktop-dir",
    "start-menu-dir",
    "windows-terminal-fragments-dir",
    "windows-terminal-settings-file",
  ] {
    result.insert(
      name.into(),
      Input {
        group_index: None,
        expand: true,
        kind: "path".into(),
        required: name == "install-dir",
        prompt: Some(name.replace('-', " ")),
        default: None,
        choices: vec![],
      },
    );
  }
  for (name, prompt) in [
    ("install-dir", "Install application in"),
    ("additional-command", "Place an additional command in another directory?"),
    ("bin-dir", "Additional command directory"),
    ("add-to-path", "Add this directory to your user PATH?"),
    ("confirm-install", "Install with these settings?"),
    ("start-menu-shortcuts", "Create a Start Menu shortcut?"),
    ("start-menu-nested", "Place it inside a folder with the same name?"),
    ("windows-terminal-profile", "Add a profile to Windows Terminal?"),
    ("windows-terminal-default", "Make it Windows Terminal's default profile?"),
  ] {
    result.get_mut(name).unwrap().prompt = Some(prompt.into());
  }
  result.get_mut("prune-old-versions").unwrap().prompt = None;
  result.get_mut("windows-terminal-fragments-dir").unwrap().prompt = None;
  result.get_mut("windows-terminal-settings-file").unwrap().prompt = None;
  result
}
pub fn resolve(package: &Package, options: &Options) -> Result<BTreeMap<String, Value>> {
  if let Some(values) = &options.resolved_values {
    return Ok(values.clone());
  }
  resolve_with_io(
    package,
    options,
    options.prompts(package)?,
    &mut std::io::stdin().lock(),
    &mut std::io::stdout(),
    user_path::contains,
  )
}
// The dialog needs unresolved defaults so required empty inputs remain editable.
// Both presentations use the same precedence; validation still happens in resolve.
pub fn default_values(package: &Package, options: &Options) -> Result<BTreeMap<String, Value>> {
  let mut inputs = standard_inputs();
  inputs.extend(package.runtime.inputs.clone());
  for key in package
    .runtime
    .values
    .keys()
    .chain(options.values.keys())
    .chain(package.runtime.defaults.values().flat_map(|v| v.keys()))
    .chain(package.runtime.profiles.values().flat_map(|p| p.values.keys()))
  {
    ensure!(inputs.contains_key(key), "Unknown input: {key}");
  }
  let home = builtins()?;
  let home_path = &home["home"];
  let local = &home["local-app-data"];
  let terminal_paths = if package.runtime.windows_terminal.is_some() {
    Some(crate::windows_terminal::default_paths()?)
  } else {
    None
  };
  let root = if cfg!(windows) {
    Path::new(local)
      .join("Programs")
      .join(&package.application.id)
      .to_string_lossy()
      .into_owned()
  } else {
    format!("{home_path}/.local/lib/{}", package.application.id)
  };
  let mut values = BTreeMap::from([
    ("install-dir".into(), root.into()),
    ("shortcut-name".into(), package.application.name.clone().into()),
    ("desktop-dir".into(), format!("{home_path}/Desktop").into()),
  ]);
  if let Some((fragments, settings)) = terminal_paths {
    values.insert(
      "windows-terminal-fragments-dir".into(),
      fragments.to_string_lossy().into_owned().into(),
    );
    values.insert(
      "windows-terminal-settings-file".into(),
      settings.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default().into(),
    );
  }
  if cfg!(windows) {
    let roaming = std::env::var("APPDATA").context("APPDATA is unavailable")?;
    values.insert(
      "start-menu-dir".into(),
      format!("{roaming}/Microsoft/Windows/Start Menu/Programs").into(),
    );
  } else if !cfg!(target_os = "macos") {
    values.insert(
      "start-menu-dir".into(),
      format!(
        "{}/applications",
        std::env::var("XDG_DATA_HOME").unwrap_or_else(|_| format!("{home_path}/.local/share"))
      )
      .into(),
    );
  }
  for (key, input) in &inputs {
    if let Some(default) = &input.default {
      values.insert(key.clone(), default.clone());
    }
  }
  for layer in ["common", platform()] {
    if let Some(defaults) = package.runtime.defaults.get(layer) {
      values.extend(defaults.clone());
    }
  }
  let detected = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
  let matches: Vec<_> = package
    .runtime
    .profiles
    .iter()
    .filter(|(_, p)| p.detect.iter().any(|d| detected.split(':').any(|s| s.eq_ignore_ascii_case(d))))
    .collect();
  let profile = if let Some(name) = &options.profile {
    Some(package.runtime.profiles.get(name).context("Unknown --profile")?)
  } else {
    ensure!(matches.len() <= 1, "Multiple environment profiles match; specify --profile");
    matches.first().map(|(_, p)| *p)
  };
  if let Some(profile) = profile {
    values.extend(profile.values.clone());
  }
  values.extend(package.runtime.values.clone());
  if package.runtime.path.is_some() {
    values.insert("add-to-path".into(), false.into());
  }
  values.extend(options.values.clone());
  if options.values.contains_key("bin-dir") && !options.values.contains_key("additional-command") {
    values.insert("additional-command".into(), true.into());
  }
  Ok(values)
}
fn resolve_with_io(
  package: &Package,
  options: &Options,
  interactive: bool,
  reader: &mut impl BufRead,
  writer: &mut impl Write,
  on_path: impl Fn(&Path) -> Result<bool>,
) -> Result<BTreeMap<String, Value>> {
  let mut inputs = standard_inputs();
  inputs.extend(package.runtime.inputs.clone());
  let mut values = default_values(package, options)?;
  let leading = [
    "install-dir",
    "additional-command",
    "bin-dir",
    "add-to-path",
    "desktop-shortcuts",
    "start-menu-shortcuts",
    "local-shortcuts",
    "shortcut-name",
    "start-menu-nested",
    "windows-terminal-profile",
    "windows-terminal-default",
  ];
  let mut order = leading.to_vec();
  order.extend(inputs.keys().map(String::as_str).filter(|key| !leading.contains(key)));
  for key in order {
    let input = &inputs[key];
    ensure!(
      ["string", "path", "boolean", "choice"].contains(&input.kind.as_str()),
      "Invalid input type: {key}"
    );
    let allowed = match key {
      "desktop-shortcuts" => package.runtime.shortcuts.iter().any(|s| s.desktop),
      "start-menu-shortcuts" => package.runtime.shortcuts.iter().any(|s| s.start_menu),
      "local-shortcuts" => package.runtime.shortcuts.iter().any(|s| s.local),
      "desktop-dir" => enabled(&values, "desktop-shortcuts"),
      "start-menu-dir" => enabled(&values, "start-menu-shortcuts"),
      "start-menu-nested" => {
        cfg!(windows)
          && enabled(&values, "start-menu-shortcuts")
          && package.runtime.shortcuts.iter().any(|s| s.start_menu)
      }
      "shortcut-name" => {
        (enabled(&values, "start-menu-shortcuts")
          || enabled(&values, "desktop-shortcuts")
          || enabled(&values, "local-shortcuts"))
          && package.runtime.shortcuts.iter().any(|s| s.name.contains("${shortcut-name}"))
      }
      "bin-dir" => enabled(&values, "additional-command"),
      "add-to-path" => cfg!(windows) && package.runtime.path.is_none(),
      "windows-terminal-profile" => package.runtime.windows_terminal.is_some(),
      "windows-terminal-default" => {
        package.runtime.windows_terminal.is_some() && enabled(&values, "windows-terminal-profile")
      }
      "confirm-install" => false,
      _ => true,
    };
    if key == "bin-dir" && !values.contains_key(key) {
      // Compute this after the install-dir answer. BIN is deliberately ignored:
      // the suggested command directory is the selected installation's parent.
      let root = path(&values, "install-dir")?;
      values.insert(
        key.into(),
        root
          .parent()
          .context("Installation needs a parent directory")?
          .to_string_lossy()
          .into_owned()
          .into(),
      );
    }
    let already_on_path = key == "add-to-path" && cfg!(windows) && on_path(&command_directory(&values)?)?;
    if already_on_path {
      if interactive {
        writeln!(writer, "  {} is already on PATH.", command_directory(&values)?.display())?;
      }
      // No prompt and no registry write when the selected directory is present.
      values.insert(key.into(), false.into());
    }
    if interactive
      && !options.values.contains_key(key)
      && !(key == "additional-command" && options.values.contains_key("bin-dir"))
      && allowed
      && !already_on_path
    {
      let default = values
        .get(key)
        .map(text)
        .transpose()?
        .map(|v| expand_input(input, &v, &values))
        .transpose()?
        .unwrap_or_default();
      let answer = loop {
        let answer = console::ask(input, &default, reader, writer)?;
        if key == "shortcut-name"
          && let Err(error) = files::shortcut_name(&expand(&answer, &values)?)
        {
          writeln!(writer, "  {error}")?;
          continue;
        }
        break answer;
      };
      values.insert(key.into(), answer.into());
    }
    if let Some(value) = values.get(key) {
      let raw = expand_input(input, &text(value)?, &values)?;
      if key == "shortcut-name" && allowed {
        files::shortcut_name(&raw)?;
      }
      ensure!(!input.required || !raw.trim().is_empty(), "Required input is empty: {key}");
      let converted = if input.kind == "boolean" {
        match raw.as_str() {
          "true" => Value::Bool(true),
          "false" => Value::Bool(false),
          _ => bail!("{key} must be true or false"),
        }
      } else {
        Value::String(raw.clone())
      };
      ensure!(
        input.kind != "choice" || input.choices.contains(&raw),
        "Invalid choice for {key}: {raw}"
      );
      ensure!(
        ![
          "desktop-shortcuts",
          "start-menu-shortcuts",
          "start-menu-nested",
          "local-shortcuts",
          "add-to-path",
          "windows-terminal-profile",
          "windows-terminal-default"
        ]
        .contains(&key)
          || allowed
          || converted != Value::Bool(true),
        "{key} is not allowed by installer.yaml"
      );
      values.insert(key.into(), converted);
    } else {
      ensure!(!input.required, "Missing required input: {key}. Use --set {key}=VALUE");
    }
    if interactive && key == "install-dir" {
      writeln!(writer)?;
    }
  }
  if package.runtime.windows_terminal.is_none() {
    values.retain(|key, _| !key.starts_with("windows-terminal-"));
  }
  Ok(values)
}
pub fn path(values: &BTreeMap<String, Value>, name: &str) -> Result<PathBuf> {
  let value = text(values.get(name).with_context(|| format!("Missing required input: {name}"))?)?;
  let path = Path::new(&value);
  ensure!(path.is_absolute(), "{name} must be absolute: {value}");
  files::absolute(path, &std::env::current_dir()?)
}
pub fn enabled(values: &BTreeMap<String, Value>, key: &str) -> bool {
  values.get(key) == Some(&Value::Bool(true))
}
pub fn command_directory(values: &BTreeMap<String, Value>) -> Result<PathBuf> {
  path(
    values,
    if enabled(values, "additional-command") {
      "bin-dir"
    } else {
      "install-dir"
    },
  )
}

#[cfg(test)]
mod tests {
  use super::*;
  use serde_json::json;
  #[test]
  fn application_data_uses_roaming_or_xdg_and_rejects_relative_environment_paths() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home").to_string_lossy().into_owned();
    let roaming = temp.path().join("redirected roaming").to_string_lossy().into_owned();
    let xdg = temp.path().join("xdg").to_string_lossy().into_owned();
    let selected = application_data_directory(&home, Some(roaming.clone()), Some(xdg.clone())).unwrap();
    assert_eq!(selected, if cfg!(windows) { roaming } else { xdg });
    for value in [None, Some(String::new()), Some("relative/path".into())] {
      let selected = application_data_directory(&home, value.clone(), value).unwrap();
      assert_eq!(
        Path::new(&selected),
        Path::new(&home).join(if cfg!(windows) {
          "AppData/Roaming"
        } else {
          ".config"
        })
      );
    }
    assert!(application_data_directory("relative/home", None, None).is_err());
  }
  #[cfg(windows)]
  #[test]
  fn setup_resolves_user_programs_even_on_a_fresh_profile() {
    let values = builtins().expect("resolve setup defaults before the first user application is installed");
    assert!(std::path::Path::new(&values["user-program-files"]).is_absolute());
  }

  fn package() -> Package {
    serde_json::from_value(json!({"schema":1,"application":{"id":"test","name":"Test","version":"1"},
      "platform":platform(),"architecture":architecture(),"payload":"payload","runtime":{"commands":[{"name":"test","executable":"test.exe"}]}})).unwrap()
  }
  #[test]
  fn interaction_flags_override_yaml_and_reject_conflicts() {
    assert!(package().runtime.interactive);
    assert_eq!(Options::parse(["--non-interactive".into()]).unwrap().interactive, Some(false));
    assert_eq!(Options::parse(["--interactive".into()]).unwrap().interactive, Some(true));
    assert!(Options::parse(["--interactive".into(), "--non-interactive".into()]).is_err());
    let mut package = package();
    package.runtime.interactive = false;
    assert!(!Options::default().prompts(&package).unwrap());
    package.runtime.interactive = true;
    assert!(!Options {
      validate: true,
      ..Options::default()
    }
    .prompts(&package)
    .unwrap());
  }

  #[test]
  fn literal_string_inputs_survive_plain_prompt_defaults_and_answers() {
    let mut package = package();
    package.runtime.inputs.insert(
      "filename".into(),
      serde_json::from_value(json!({
        "type":"string", "expand":false,"required":true,"prompt":"Filename", "default":"${HOST}-${date:yyyyMMdd}.txt"
      }))
      .unwrap(),
    );
    let options = Options {
      values: [
        ("install-dir".into(), json!(std::env::temp_dir().join("literal-input-test"))),
        ("add-to-path".into(), json!(false)),
        ("additional-command".into(), json!(false)),
      ]
      .into(),
      ..Options::default()
    };
    let mut prompts = Vec::new();
    let values = resolve_with_io(&package, &options, true, &mut &b"\n"[..], &mut prompts, |_| Ok(false)).unwrap();
    assert_eq!(values["filename"], "${HOST}-${date:yyyyMMdd}.txt");
    assert!(String::from_utf8(prompts).unwrap().contains("${HOST}-${date:yyyyMMdd}.txt"));
    let values = resolve_with_io(
      &package,
      &options,
      true,
      &mut &b"${OTHER}-${date:yyyy}.txt\n"[..],
      &mut Vec::new(),
      |_| Ok(false),
    )
    .unwrap();
    assert_eq!(values["filename"], "${OTHER}-${date:yyyy}.txt");
  }
  #[test]
  fn optional_command_defaults_to_no_and_parent_follows_install_answer() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("custom app 日本語");
    let answers = format!("{}\n\n{}", root.display(), if cfg!(windows) { "n\n" } else { "" });
    let mut output = Vec::new();
    let values = resolve_with_io(
      &package(),
      &Options::default(),
      true,
      &mut answers.as_bytes(),
      &mut output,
      |_| Ok(false),
    )
    .unwrap();
    assert!(!enabled(&values, "additional-command"));
    assert_eq!(
      path(&values, "bin-dir").unwrap(),
      files::absolute(temp.path(), temp.path()).unwrap()
    );
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("[y/N]"));
    assert!(!output.contains("Additional command directory ["));
  }
  #[cfg(windows)]
  #[test]
  fn selected_parent_already_on_path_skips_path_question() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("custom app");
    let parent = files::absolute(temp.path(), temp.path()).unwrap();
    let answers = format!("{}\ny\n\n", root.display());
    let mut output = Vec::new();
    let values = resolve_with_io(
      &package(),
      &Options::default(),
      true,
      &mut answers.as_bytes(),
      &mut output,
      |directory| {
        assert_eq!(directory, parent);
        Ok(true)
      },
    )
    .unwrap();
    assert!(enabled(&values, "additional-command"));
    assert!(!enabled(&values, "add-to-path"));
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("is already on PATH"));
    assert!(!output.contains("Add this directory"));
  }
  #[test]
  fn shortcut_names_reject_reserved_names_traversal_extensions_and_unsafe_characters() {
    for name in [
      "",
      ".",
      "..",
      "CON",
      "con.txt",
      "COM¹",
      "NUL",
      "a/b",
      "a\\b",
      "a:b",
      "name.",
      "name ",
      "a\tname",
      "Probe.lnk",
      "x.desktop",
    ] {
      assert!(files::shortcut_name(name).is_err(), "Accepted {name:?}");
    }
    for name in ["Build Tools", "日本語 café", "Build.v2", "dotask"] {
      files::shortcut_name(name).unwrap();
    }
  }
  #[cfg(windows)]
  #[test]
  fn start_menu_questions_retry_invalid_names_and_allow_nesting() {
    let temp = tempfile::tempdir().unwrap();
    let mut package = package();
    package.runtime.shortcuts =
      serde_json::from_value(json!([{"name":"${shortcut-name}","executable":"test.exe","start-menu":true}])).unwrap();
    let options = Options {
      values: BTreeMap::from([
        (
          "install-dir".into(),
          temp.path().join("app").to_string_lossy().into_owned().into(),
        ),
        ("additional-command".into(), false.into()),
        ("add-to-path".into(), false.into()),
        (
          "start-menu-dir".into(),
          temp.path().join("menu").to_string_lossy().into_owned().into(),
        ),
      ]),
      ..Options::default()
    };
    let mut output = Vec::new();
    let values = resolve_with_io(
      &package,
      &options,
      true,
      &mut "y\nCON\n../escape\nBuild Tools 日本語\ny\n".as_bytes(),
      &mut output,
      |_| Ok(false),
    )
    .unwrap();
    assert_eq!(values["shortcut-name"], "Build Tools 日本語");
    assert!(enabled(&values, "start-menu-nested"));
    let output = String::from_utf8(output).unwrap();
    assert!(output.contains("Reserved shortcut name"));
    assert!(output.contains("Invalid shortcut name"));
    assert!(output.contains("[y/N]"));
  }
}

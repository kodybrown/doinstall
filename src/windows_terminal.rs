//! Per-user Terminal fragments and narrowly edited JSONC default-profile settings.
use crate::{config, console, engine, files, model::*};
use anyhow::{ensure, Context, Result};
use jsonc_parser::{cst::CstRootNode, ParseOptions};
use std::{
  collections::BTreeMap,
  fs,
  path::{Path, PathBuf},
};

pub fn validate(package: &Package) -> Result<()> {
  let Some(policy) = &package.runtime.windows_terminal else {
    return Ok(());
  };
  ensure!(
    package.platform == "windows" && package.runtime.activation.is_some(),
    "Windows Terminal integration requires Windows current activation"
  );
  let guid = policy
    .guid
    .strip_prefix('{')
    .and_then(|s| s.strip_suffix('}'))
    .context("Terminal GUID must have braces")?;
  let parts: Vec<_> = guid.split('-').collect();
  ensure!(
    parts.len() == 5
      && parts
        .iter()
        .zip([8, 4, 4, 4, 12])
        .all(|(p, n)| p.len() == n && p.bytes().all(|c| c.is_ascii_hexdigit()))
      && guid.chars().any(|c| c != '0' && c != '-'),
    "Invalid Terminal profile GUID"
  );
  ensure!(
    !policy.name.trim().is_empty() && policy.name.len() <= 256 && !policy.name.chars().any(char::is_control),
    "Invalid Terminal profile name"
  );
  files::relative(&policy.executable)?;
  if let Some(icon) = &policy.icon {
    if icon.starts_with("ms-appx:///") {
      ensure!(!icon.chars().any(char::is_control), "Invalid Terminal icon URI");
    } else {
      files::relative(icon)?;
    }
  }
  Ok(())
}

pub fn default_paths() -> Result<(PathBuf, Option<PathBuf>)> {
  #[cfg(windows)]
  let local = {
    use windows::Win32::{
      System::Com::CoTaskMemFree,
      UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    };
    // Resolve in the original user's process, independently of elevation.
    unsafe {
      let value = SHGetKnownFolderPath(&FOLDERID_LocalAppData, KF_FLAG_DEFAULT, None)?;
      let text = value.to_string();
      CoTaskMemFree(Some(value.0.cast()));
      PathBuf::from(text?)
    }
  };
  #[cfg(not(windows))]
  let local = PathBuf::from(config::builtins()?["local-app-data"].clone());
  let settings = [
    "Packages/Microsoft.WindowsTerminal_8wekyb3d8bbwe/LocalState/settings.json",
    "Packages/Microsoft.WindowsTerminalPreview_8wekyb3d8bbwe/LocalState/settings.json",
    "Microsoft/Windows Terminal/settings.json",
  ]
  .into_iter()
  .map(|p| local.join(p))
  .find(|p| p.is_file());
  Ok((local.join("Microsoft/Windows Terminal/Fragments/DoInstall"), settings))
}

fn document(bytes: &[u8]) -> Result<(CstRootNode, bool)> {
  ensure!(bytes.len() <= 8 * 1024 * 1024, "Terminal settings exceed 8 MiB");
  let text = std::str::from_utf8(bytes).context("Terminal settings must be UTF-8")?;
  let bom = text.starts_with('\u{feff}');
  let options = ParseOptions {
    allow_comments: true,
    allow_trailing_commas: true,
    allow_loose_object_property_names: false,
    allow_missing_commas: false,
    allow_single_quoted_strings: false,
    allow_hexadecimal_numbers: false,
    allow_unary_plus_numbers: false,
    allow_bare_decimal_point_numbers: false,
    allow_non_finite_numbers: false,
    allow_extended_string_escapes: false,
  };
  let root = CstRootNode::parse(text.trim_start_matches('\u{feff}'), &options)
    .context("Invalid Terminal JSONC; settings were not rewritten")?;
  let object = root.object_value().context("Terminal settings must be a JSON object")?;
  ensure!(
    object
      .properties()
      .iter()
      .filter(|p| p.decoded_name().is_some_and(|n| n == "defaultProfile"))
      .count()
      <= 1,
    "Duplicate defaultProfile settings are ambiguous"
  );
  Ok((root, bom))
}

fn default_profile(bytes: &[u8]) -> Result<Option<String>> {
  let (root, _) = document(bytes)?;
  root
    .object_value()
    .unwrap()
    .get("defaultProfile")
    .map(|p| {
      p.to_serde_value()
        .and_then(|v| v.as_str().map(str::to_owned))
        .context("defaultProfile must be a string")
    })
    .transpose()
}

fn edit_default(bytes: &[u8], value: Option<&str>) -> Result<Vec<u8>> {
  let (root, bom) = document(bytes)?;
  let object = root.object_value().unwrap();
  match (object.get("defaultProfile"), value) {
    (Some(property), Some(value)) => property.set_value(jsonc_parser::json!(value)),
    (None, Some(value)) => {
      object.append("defaultProfile", jsonc_parser::json!(value));
    }
    (Some(property), None) => property.remove(),
    (None, None) => (),
  }
  let output = format!("{}{}", if bom { "\u{feff}" } else { "" }, root);
  document(output.as_bytes())?;
  Ok(output.into_bytes())
}

fn persist(root: &Path, receipt: &mut Receipt, state: &WindowsTerminalReceipt) -> Result<()> {
  receipt.windows_terminal = Some(state.clone());
  files::write_yaml(&root.join("installer/pending.yaml"), receipt)
}

fn fragment_owned(state: &WindowsTerminalReceipt) -> Result<()> {
  let path = Path::new(&state.fragment.path);
  files::safe_path(path)?;
  if path.exists() {
    let hash = files::file_hash(path)?;
    ensure!(
      state.fragment.hash.as_ref() == Some(&hash) || state.fragment_previous_hash.as_ref() == Some(&hash),
      "Windows Terminal fragment is unowned or modified: {}",
      path.display()
    );
  }
  Ok(())
}

fn backup_path(root: &Path, name: &str) -> Result<PathBuf> {
  files::name(name)?;
  ensure!(
    name.starts_with("windows-terminal-backup-") && name.ends_with(".jsonc"),
    "Invalid Terminal backup name"
  );
  let path = root.join("installer").join(name);
  files::safe_path(&path)?;
  Ok(path)
}

fn replace_unchanged(path: &Path, before: &[u8], after: &[u8]) -> Result<()> {
  files::safe_path(path)?;
  ensure!(fs::read(path)? == before, "Terminal settings changed concurrently; rerun setup");
  files::write_atomic(path, after)
}

fn lock_files(paths: impl IntoIterator<Item = PathBuf>) -> Result<Vec<fs::File>> {
  let mut ordered = BTreeMap::new();
  for path in paths {
    files::safe_path(&path)?;
    ensure!(path.is_absolute(), "Terminal settings paths must be absolute");
    ordered.insert(path.to_string_lossy().to_lowercase(), path);
  }
  ordered.values().map(|path| engine::lock(path)).collect()
}

pub fn apply(root: &Path, package: &Package, receipt: &mut Receipt) -> Result<()> {
  if !config::enabled(&receipt.values, "windows-terminal-profile") {
    return Ok(());
  }
  let policy = package
    .runtime
    .windows_terminal
    .as_ref()
    .context("No Windows Terminal policy")?;
  let activation = package.runtime.activation.as_ref().context("Missing current activation")?;
  let selected = root.join(&activation.name);
  let executable = selected.join(&policy.executable);
  let directory = config::path(&receipt.values, "windows-terminal-fragments-dir")?;
  ensure!(
    !files::overlaps(root, &directory),
    "Terminal fragments must be outside the installation"
  );
  files::safe_path(&directory)?;
  let path = directory.join(format!("{}.json", package.application.id));
  let mut locked = vec![path.clone()];
  if config::enabled(&receipt.values, "windows-terminal-default")
    && receipt
      .values
      .get("windows-terminal-settings-file")
      .and_then(serde_json::Value::as_str)
      .is_some_and(|s| !s.is_empty())
  {
    locked.push(config::path(&receipt.values, "windows-terminal-settings-file")?);
  }
  let _locks = lock_files(locked)?;
  let mut profile = serde_json::json!({"guid":policy.guid,"name":policy.name,"commandline":crate::launchers::quote_windows(executable.to_str().context("Invalid Terminal executable path")?)});
  if let Some(icon) = &policy.icon {
    profile["icon"] = if icon.starts_with("ms-appx:///") {
      icon.clone()
    } else {
      selected.join(icon).to_string_lossy().into_owned()
    }
    .into();
  }
  let bytes = serde_json::to_vec_pretty(&serde_json::json!({"profiles":[profile]}))?;
  let hash = files::hash(&bytes);
  let mut state = if let Some(state) = &receipt.windows_terminal {
    ensure!(
      state.guid.eq_ignore_ascii_case(&policy.guid) && Path::new(&state.fragment.path) == path,
      "An owned Terminal profile cannot change GUID or fragment location"
    );
    fragment_owned(state)?;
    state.clone()
  } else {
    files::safe_path(&path)?;
    ensure!(
      !path.exists(),
      "Refusing an unowned Windows Terminal fragment: {}",
      path.display()
    );
    WindowsTerminalReceipt {
      guid: policy.guid.clone(),
      fragment: OwnedFile {
        path: path.to_string_lossy().into_owned(),
        hash: Some(hash.clone()),
        link: None,
      },
      fragment_previous_hash: None,
      defaults: BTreeMap::new(),
      backups: BTreeMap::new(),
    }
  };
  if state.fragment.hash.as_ref() != Some(&hash) {
    state.fragment_previous_hash = state.fragment.hash.clone();
    state.fragment.hash = Some(hash.clone());
  }
  persist(root, receipt, &state)?;
  fs::create_dir_all(&directory)?;
  if !path.exists() || files::file_hash(&path)? != hash {
    files::write_atomic(&path, &bytes)?;
  }
  state.fragment_previous_hash = None;
  persist(root, receipt, &state)?;
  console::message(&format!("Added Windows Terminal profile: {}", policy.name));
  if config::enabled(&receipt.values, "windows-terminal-default") {
    let settings = config::path(&receipt.values, "windows-terminal-settings-file").context(
      "Windows Terminal settings were not found. Open Terminal once, or set windows-terminal-settings-file.",
    )?;
    ensure!(
      !files::overlaps(root, &settings) && !files::overlaps(&directory, &settings),
      "Terminal settings overlap managed files"
    );
    files::safe_path(&settings)?;
    let original = fs::read(&settings).with_context(|| {
      format!(
        "Read Terminal settings {}. Open Terminal once before selecting a default profile.",
        settings.display()
      )
    })?;
    let previous = default_profile(&original)?;
    if previous.as_deref().is_none_or(|p| !p.eq_ignore_ascii_case(&policy.guid)) {
      let updated = edit_default(&original, Some(&policy.guid))?;
      let hash = files::hash(&original);
      let name = format!("windows-terminal-backup-{hash}.jsonc");
      let backup = backup_path(root, &name)?;
      if backup.exists() {
        ensure!(state.backups.get(&name) == Some(&hash), "Refusing an unowned Terminal backup");
        files::verify_file(&backup, &hash)?;
      }
      state.backups.insert(name, hash);
      persist(root, receipt, &state)?;
      if !backup.exists() {
        files::write_atomic(&backup, &original)?;
      }
      state
        .defaults
        .insert(settings.to_string_lossy().into_owned(), TerminalDefault { previous });
      persist(root, receipt, &state)?;
      replace_unchanged(&settings, &original, &updated)?;
    }
    console::message("Set Windows Terminal's default profile. Reopen Terminal to use it.");
  }
  Ok(())
}

/// Validate all owned files before uninstall changes either the application or
/// Terminal. Later user default selections are not installer-owned settings.
pub fn preflight_remove(root: &Path, receipt: &Receipt) -> Result<()> {
  let Some(state) = &receipt.windows_terminal else {
    return Ok(());
  };
  fragment_owned(state)?;
  for (name, hash) in &state.backups {
    let path = backup_path(root, name)?;
    if path.exists() {
      files::verify_file(&path, hash)?;
    }
  }
  for settings in state.defaults.keys() {
    let path = Path::new(settings);
    files::safe_path(path)?;
    if path.exists() {
      default_profile(&fs::read(path)?)?;
    }
  }
  Ok(())
}

pub fn remove(root: &Path, receipt: &mut Receipt) -> Result<()> {
  let Some(state) = receipt.windows_terminal.clone() else {
    return Ok(());
  };
  let _locks =
    lock_files(std::iter::once(PathBuf::from(&state.fragment.path)).chain(state.defaults.keys().map(PathBuf::from)))?;
  preflight_remove(root, receipt)?;
  for (settings, change) in &state.defaults {
    let path = Path::new(settings);
    if path.exists() {
      let original = fs::read(path)?;
      if default_profile(&original)?
        .as_deref()
        .is_some_and(|p| p.eq_ignore_ascii_case(&state.guid))
      {
        let updated = edit_default(&original, change.previous.as_deref())?;
        replace_unchanged(path, &original, &updated)?;
        console::message("Restored the previous Windows Terminal default profile.");
      }
    }
  }
  let fragment = Path::new(&state.fragment.path);
  // Recheck immediately before deleting: another editor is not bound by our lock.
  fragment_owned(&state)?;
  if fragment.exists() {
    fs::remove_file(fragment)?;
  }
  for (name, hash) in &state.backups {
    let path = backup_path(root, name)?;
    if path.exists() {
      files::verify_file(&path, hash)?;
      fs::remove_file(path)?;
    }
  }
  receipt.windows_terminal = None;
  files::write_yaml(&root.join("installer/installation.yaml"), receipt)?;
  Ok(())
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn default_edits_preserve_comments_unknown_settings_bom_and_crlf() {
    let original =
      "\u{feff}{\r\n  // keep this\r\n  \"defaultProfile\" : \"old\", // selected\r\n  \"unknown\": [1,2,],\r\n}\r\n";
    let changed = edit_default(original.as_bytes(), Some("new")).unwrap();
    assert_eq!(
      String::from_utf8(changed.clone()).unwrap(),
      original.replace("\"old\"", "\"new\"")
    );
    assert_eq!(edit_default(&changed, Some("old")).unwrap(), original.as_bytes());
    assert!(default_profile(b"{\"defaultProfile\":1}").is_err());
    assert!(default_profile(b"{\"defaultProfile\":\"a\",\"defaultProfile\":\"b\"}").is_err());
    assert!(edit_default(b"[]", Some("new")).is_err());
    assert!(edit_default(b"{defaultProfile: 'bad'}", Some("new")).is_err());
    assert!(edit_default(b"{\"a\":1 \"b\":2}", Some("new")).is_err());
  }
}

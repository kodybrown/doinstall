//! Typed online/current policies and bounded validation of the installed executable.
use crate::{config, console, files, model::*};
use anyhow::{ensure, Context, Result};
use std::{
  fs,
  path::Path,
  process::{Command, Stdio},
  time::Duration,
};

pub fn validate(package: &Package) -> Result<()> {
  crate::windows_terminal::validate(package)?;
  if package.runtime.register_with_windows {
    ensure!(
      package.platform == "windows" && package.runtime.lifecycle.is_empty(),
      "runtime.register-with-windows requires a Windows package supporting uninstall"
    );
    for text in [
      &package.application.name,
      &package.application.version,
      &package.application.author,
    ] {
      ensure!(
        !text.chars().any(char::is_control) && text.encode_utf16().count() < 32768,
        "Invalid Windows registration name, version or author"
      );
    }
  }
  for relative in &package.runtime.preserve_files {
    let path = files::relative(relative)?;
    ensure!(
      path
        .extension()
        .is_some_and(|s| ["ps1", "json", "yaml", "yml", "toml", "ini", "conf", "txt"]
          .iter()
          .any(|ext| s.eq_ignore_ascii_case(ext))),
      "preserve-files accepts explicit configuration/profile filenames"
    );
    ensure!(
      !package
        .runtime
        .commands
        .iter()
        .any(|c| c.executable.eq_ignore_ascii_case(relative))
        && !package
          .runtime
          .tools
          .values()
          .any(|t| t.executable.eq_ignore_ascii_case(relative)),
      "An executable entry point cannot be mutable configuration"
    );
    ensure!(
      !["installer.yaml", "installation.yaml"].contains(&relative.as_str()),
      "Reserved mutable filename"
    );
  }
  ensure!(
    package.source.is_some() || !package.payload.is_empty(),
    "Specify exactly one of source or payload"
  );
  if let Some(source) = &package.source {
    ensure!(
      package.platform == "windows" && package.architecture == "x64",
      "Online sources currently support Windows x64"
    );
    if let Some(resolved) = &package.resolved_source {
      ensure!(
        !package.payload.is_empty() && package.application.version == resolved.version,
        "Resolved source version/payload mismatch"
      );
    } else {
      ensure!(
        package.application.version.is_empty() && package.payload.is_empty(),
        "An online recipe resolves application.version and payload itself"
      );
    }
    ensure!(
      source.kind == "github-release" && source.release == "latest-stable",
      "Unsupported release source or channel"
    );
    let parts: Vec<_> = source.repository.split('/').collect();
    ensure!(
      parts.len() == 2
        && parts.iter().all(|s| !s.is_empty()
          && s.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
          && *s != "."
          && *s != ".."),
      "repository must be owner/repository"
    );
    ensure!(
      source.version.from == "tag" && source.archive == "zip",
      "Release version must come from the tag; archive must be zip"
    );
    ensure!(
      source.checksum.algorithm == "sha256" && source.checksum.from == "asset-digest",
      "A SHA-256 release asset digest is required"
    );
    if let Some(fallback) = &source.checksum.fallback {
      files::name(&fallback.asset)?;
      ensure!(fallback.format == "sha256sum", "Unsupported checksum file format");
    }
    let example = source
      .asset
      .replace("${version}", "1.2.3")
      .replace("${architecture}", &package.architecture);
    files::name(&example)?;
    ensure!(
      !example.contains("${") && example.ends_with(".zip"),
      "Asset must be an exact ZIP filename template"
    );
  } else {
    ensure!(
      !package.application.version.is_empty(),
      "application.version is required for a payload"
    );
  }
  if let Some(activation) = &package.runtime.activation {
    ensure!(
      package.platform == "windows"
        && package.architecture == "x64"
        && activation.kind == "current"
        && activation.link == "junction"
        && activation.on_manual_change == "prompt",
      "Unsupported activation policy"
    );
    files::name(&activation.name)?;
    ensure!(
      !["app", "installer"].contains(&activation.name.to_ascii_lowercase().as_str()),
      "Reserved activation directory name"
    );
    ensure!(
      !package
        .runtime
        .commands
        .iter()
        .any(|c| c.name.eq_ignore_ascii_case(&activation.name)),
      "Activation directory conflicts with a command"
    );
  }
  if let Some(path) = &package.runtime.path {
    ensure!(
      package.platform == "windows" && ["system", "user"].contains(&path.scope.as_str()),
      "Unsupported PATH scope"
    );
    ensure!(
      path.elevation == "when-needed" && path.position.otherwise == "append",
      "Unsupported PATH placement or elevation policy"
    );
    files::name(&path.position.before_command)?;
    if let Some(text) = &path.position.before_path_containing {
      ensure!(
        !text.trim().is_empty() && text.len() <= 256 && !text.chars().any(char::is_control),
        "before-path-containing must be nonempty text without control characters"
      );
    }
    ensure!(
      !package.runtime.values.contains_key("add-to-path")
        && !package.runtime.defaults.values().any(|v| v.contains_key("add-to-path"))
        && !package.runtime.profiles.values().any(|v| v.values.contains_key("add-to-path")),
      "runtime.path conflicts with add-to-path"
    );
    let activation = package
      .runtime
      .activation
      .as_ref()
      .context("runtime.path requires current activation")?;
    ensure!(
      path.directory == format!("${{install-dir}}/{}", activation.name),
      "PATH must expose this installation's current directory"
    );
  }
  if let Some(validation) = &package.runtime.validation {
    ensure!(
      !validation
        .environment
        .iter()
        .any(|(k, v)| k.is_empty() || k.contains(['=', '\0']) || v.contains('\0')),
      "Invalid validation environment"
    );
    ensure!(
      (1..=120).contains(&validation.timeout_seconds),
      "Validation timeout must be 1..120 seconds"
    );
    files::relative(&validation.executable)?;
    for file in &validation.required_files {
      files::relative(file)?;
    }
    ensure!(
      !validation.arguments.iter().any(|s| s.contains('\0')),
      "Invalid validation argument"
    );
    ensure!(
      validation.expected_stdout.len() <= 65536,
      "Validation output expectation is too large"
    );
  }
  if let Some(preflight) = &package.runtime.preflight {
    for rule in &preflight.installed_applications {
      ensure!(
        package.platform == "windows"
          && rule.kind == "windows-installer"
          && rule.action == "offer-keep-or-manual-uninstall",
        "Unsupported installed-application check"
      );
      ensure!(
        !rule.r#match.display_name_prefix.is_empty() && !rule.r#match.publisher.is_empty(),
        "Installed-application checks require name and publisher"
      );
    }
  }
  Ok(())
}

pub fn user_program_files() -> Result<String> {
  #[cfg(windows)]
  {
    use windows::Win32::{
      System::Com::CoTaskMemFree,
      UI::Shell::{FOLDERID_UserProgramFiles, SHGetKnownFolderPath, KF_FLAG_DEFAULT},
    };
    // The shell allocates this string. Resolve it in the original user's process,
    // before any alternate administrator credentials can change the identity.
    unsafe {
      let value = SHGetKnownFolderPath(&FOLDERID_UserProgramFiles, KF_FLAG_DEFAULT, None)?;
      let result = value.to_string().context("Invalid user Programs folder");
      CoTaskMemFree(Some(value.0.cast()));
      result
    }
  }
  #[cfg(not(windows))]
  {
    Ok(format!("{}/.local/lib", std::env::var("HOME")?))
  }
}

pub fn validate_files(package: &Package, directory: &Path) -> Result<()> {
  if let Some(policy) = &package.runtime.windows_terminal {
    ensure!(
      directory.join(files::relative(&policy.executable)?).is_file(),
      "Missing Windows Terminal executable"
    );
    if let Some(icon) = &policy.icon
      && !icon.starts_with("ms-appx:///")
    {
      ensure!(
        directory.join(files::relative(icon)?).is_file(),
        "Missing Windows Terminal profile icon"
      );
    }
  }
  if let Some(validation) = &package.runtime.validation {
    for relative in &validation.required_files {
      let path = directory.join(files::relative(relative)?);
      files::safe_path(&path)?;
      ensure!(path.is_file(), "Missing required payload file: {relative}");
    }
  }
  Ok(())
}

pub fn validate_execution(package: &Package, directory: &Path) -> Result<()> {
  let Some(validation) = &package.runtime.validation else {
    return Ok(());
  };
  let output = tempfile::NamedTempFile::new()?;
  let errors = tempfile::NamedTempFile::new()?;
  let expand = |s: &str| -> Result<String> {
    let text = s.replace("${version}", &package.application.version);
    ensure!(!text.contains("${"), "Unresolved validation value: {text}");
    Ok(text)
  };
  let mut command = Command::new(directory.join(&validation.executable));
  command
    .args(validation.arguments.iter().map(|s| expand(s)).collect::<Result<Vec<_>>>()?)
    .current_dir(directory)
    .stdin(Stdio::null())
    .stdout(Stdio::from(output.reopen()?))
    .stderr(Stdio::from(errors.reopen()?));
  for (key, value) in &validation.environment {
    command.env(key, expand(value)?);
  }
  let status =
    crate::included_process::run_timeout(&mut command, Some(Duration::from_secs(validation.timeout_seconds)))?;
  ensure!(status == 0, "Installed executable validation failed (exit {status})");
  ensure!(output.as_file().metadata()?.len() <= 65536, "Validation output exceeded 64 KiB");
  let actual = fs::read_to_string(output.path()).context("Validation output is not UTF-8")?;
  ensure!(
    actual.trim() == expand(&validation.expected_stdout)?,
    "Installed executable reported an unexpected version: {}",
    actual.trim()
  );
  Ok(())
}

pub fn confirm(prompt: &str, options: &config::Options, package: &Package) -> Result<()> {
  if let Some(result) = console::confirm_operation(prompt) {
    return result;
  }
  ensure!(options.prompts(package)?, "{prompt} Rerun interactively to make this choice.");
  console::confirm(
    &Input {
      expand: true,
      group_index: None,
      kind: "boolean".into(),
      required: true,
      prompt: Some(prompt.into()),
      default: None,
      choices: vec![],
    },
    false,
  )
}

pub fn preflight(package: &Package, options: &config::Options) -> Result<()> {
  let Some(preflight) = &package.runtime.preflight else {
    return Ok(());
  };
  for rule in &preflight.installed_applications {
    for name in installed_applications(&rule.r#match)? {
      console::diagnostic(&format!("Existing MSI installation: {name}. To remove it, open Windows Settings > Apps > Installed apps, select that exact entry, and choose Uninstall. Close its running processes first. Existing shortcuts/tasks using its absolute path require updating."));
      if console::in_operation() || options.prompts(package)? {
        confirm(
          &format!("Existing MSI installation: {name}.\nKeep it and continue with a separate installation?\nTo remove it manually, cancel setup, open Windows Settings > Apps > Installed apps, uninstall that entry, then rerun setup."),
          options,
          package,
        )?;
      } else {
        console::diagnostic("Keeping the existing MSI installation; the configured system PATH may select this separate installation first.");
      }
    }
  }
  Ok(())
}

#[cfg(not(windows))]
fn installed_applications(_: &InstalledApplicationMatch) -> Result<Vec<String>> {
  Ok(vec![])
}

#[cfg(windows)]
fn installed_applications(rule: &InstalledApplicationMatch) -> Result<Vec<String>> {
  use windows::{
    core::{w, PCWSTR, PWSTR},
    Win32::{
      Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS},
      System::Registry::*,
    },
  };
  let mut result = std::collections::BTreeSet::new();
  for base in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
    for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
      let mut key = HKEY::default();
      let status = unsafe {
        RegOpenKeyExW(
          base,
          w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall"),
          None,
          KEY_READ | view,
          &mut key,
        )
      };
      if status == ERROR_FILE_NOT_FOUND {
        continue;
      }
      status.ok()?;
      let root = crate::user_path::RegistryKey(key);
      for index in 0..10000 {
        let mut name = [0u16; 256];
        let mut length = name.len() as u32;
        let status = unsafe {
          RegEnumKeyExW(
            root.0,
            index,
            Some(PWSTR(name.as_mut_ptr())),
            &mut length,
            None,
            None,
            None,
            None,
          )
        };
        if status == ERROR_NO_MORE_ITEMS {
          break;
        }
        status.ok()?;
        let mut child = HKEY::default();
        unsafe {
          RegOpenKeyExW(root.0, PCWSTR(name.as_ptr()), None, KEY_READ | view, &mut child).ok()?;
        }
        let child = crate::user_path::RegistryKey(child);
        if crate::user_path::registry_dword(child.0, w!("WindowsInstaller"))? != Some(1) {
          continue;
        }
        let display = crate::user_path::registry_text(child.0, w!("DisplayName"))?.unwrap_or_default();
        let publisher = crate::user_path::registry_text(child.0, w!("Publisher"))?.unwrap_or_default();
        if display.to_lowercase().starts_with(&rule.display_name_prefix.to_lowercase())
          && publisher.eq_ignore_ascii_case(&rule.publisher)
        {
          result.insert(display);
        }
      }
    }
  }
  Ok(result.into_iter().collect())
}

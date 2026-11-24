//! Elevate only a validated, receipt-owned PATH update. Application code stays unelevated.
use crate::{config, files, model::*};
use anyhow::{ensure, Context, Result};
use std::path::{Path, PathBuf};

pub fn apply(root: &Path, package: &Package, options: &config::Options) -> Result<()> {
  let Some(policy) = &package.runtime.path else {
    return Ok(());
  };
  if options.values.get("add-to-path").is_some_and(|v| v == false || v == "false") {
    return Ok(());
  }
  ensure!(
    !options.values.contains_key("add-to-path"),
    "Use runtime.path instead of add-to-path; false is accepted only as an explicit opt-out"
  );
  let activation = package.runtime.activation.as_ref().context("Missing current activation")?;
  let directory = root.join(&activation.name);
  #[cfg(windows)]
  {
    let system = policy.scope == "system";
    if !crate::user_path::apply_policy(&directory, &policy.position.before_command, system, false)? {
      return Ok(());
    }
    match crate::user_path::apply_policy(&directory, &policy.position.before_command, system, true) {
      Ok(_) => (),
      Err(error) if system && access_denied(&error) => {
        crate::console::message("Administrator approval is needed to update the system PATH.");
        elevate(&directory, &policy.position.before_command)
          .with_context(|| format!("System PATH update was not completed ({error:#})"))?;
      }
      Err(error) => return Err(error),
    }
    crate::user_path::broadcast();
    crate::console::message(&format!(
      "Configured {} PATH: {}. Reopen your terminal to use it.",
      policy.scope,
      directory.display()
    ));
    Ok(())
  }
  #[cfg(not(windows))]
  {
    let _ = (policy, directory);
    anyhow::bail!("Automatic PATH policies require Windows")
  }
}

#[cfg(windows)]
fn access_denied(error: &anyhow::Error) -> bool {
  let expected = windows::core::HRESULT::from_win32(windows::Win32::Foundation::ERROR_ACCESS_DENIED.0);
  error.chain().any(|cause| {
    cause
      .downcast_ref::<windows::core::Error>()
      .is_some_and(|e| e.code() == expected)
  })
}

#[cfg(all(windows, test))]
mod tests {
  #[test]
  fn elevation_is_only_requested_for_access_denied() {
    let native = windows::core::Error::from_hresult(windows::core::HRESULT::from_win32(
      windows::Win32::Foundation::ERROR_ACCESS_DENIED.0,
    ));
    assert!(super::access_denied(
      &anyhow::Error::new(native).context("Open environment key")
    ));
    assert!(!super::access_denied(&anyhow::anyhow!("PATH exceeds the environment limit")));
  }
}

/// This internal operation accepts no registry path, script, or executable to
/// launch. Both arguments must match the validated installation's own policy.
pub fn helper(arguments: &[String]) -> Result<()> {
  ensure!(arguments.len() == 3, "Invalid internal PATH operation");
  let directory = PathBuf::from(&arguments[1]);
  ensure!(directory.is_absolute(), "PATH directory must be absolute");
  let root = directory.parent().context("Invalid current directory")?;
  files::safe_path(root)?;
  let pending = root.join("installer/pending.yaml");
  let receipt_file = if pending.exists() {
    pending
  } else {
    root.join("installer/installation.yaml")
  };
  files::safe_path(&receipt_file)?;
  let receipt: Receipt = files::read_yaml(&receipt_file)?;
  ensure!(receipt.root == root.to_string_lossy(), "PATH update root mismatch");
  let current = receipt.current.as_ref().context("Installation does not own current")?;
  ensure!(
    directory == root.join(&current.name),
    "PATH update must use the owned activation directory"
  );
  let expected = receipt.builds.get(&current.target).context("Unowned current build")?;
  crate::engine::read_build(root, &current.target, expected, false)?;
  let package: Package = files::read_yaml(&root.join("app").join(&current.target).join("installer.yaml"))?;
  crate::checks::validate(&package)?;
  ensure!(
    package.runtime.activation.as_ref().is_some_and(|a| a.name == current.name),
    "Receipt activation name does not match the recipe"
  );
  let policy = package.runtime.path.as_ref().context("No PATH policy")?;
  ensure!(
    policy.scope == "system" && policy.position.before_command == arguments[2],
    "Internal PATH arguments do not match the recipe"
  );
  crate::current::verify_selected(root, current)?;
  #[cfg(windows)]
  {
    crate::user_path::apply_policy(&directory, &arguments[2], true, true)?;
    crate::user_path::broadcast();
    Ok(())
  }
  #[cfg(not(windows))]
  anyhow::bail!("System PATH updates require Windows")
}

#[cfg(windows)]
fn elevate(directory: &Path, command: &str) -> Result<()> {
  use windows::{
    core::{w, PCWSTR},
    Win32::{
      Foundation::CloseHandle,
      System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
      UI::{
        Shell::{ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW},
        WindowsAndMessaging::SW_HIDE,
      },
    },
  };
  let executable: Vec<u16> = std::env::current_exe()?
    .as_os_str()
    .to_string_lossy()
    .encode_utf16()
    .chain(Some(0))
    .collect();
  let parameters = [
    "--internal-path-update",
    directory.to_str().context("Invalid PATH directory")?,
    command,
  ]
  .iter()
  .map(|s| crate::launchers::quote_windows(s))
  .collect::<Vec<_>>()
  .join(" ");
  let parameters: Vec<u16> = parameters.encode_utf16().chain(Some(0)).collect();
  unsafe {
    let mut info = SHELLEXECUTEINFOW {
      cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
      fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
      lpVerb: w!("runas"),
      lpFile: PCWSTR(executable.as_ptr()),
      lpParameters: PCWSTR(parameters.as_ptr()),
      nShow: SW_HIDE.0,
      ..Default::default()
    };
    ShellExecuteExW(&mut info).context("Administrator approval canceled or unavailable")?;
    struct Handle(windows::Win32::Foundation::HANDLE);
    impl Drop for Handle {
      fn drop(&mut self) {
        unsafe {
          let _ = CloseHandle(self.0);
        }
      }
    }
    let process = Handle(info.hProcess);
    ensure!(!process.0.is_invalid(), "Elevation returned no process handle");
    let _ = WaitForSingleObject(process.0, INFINITE);
    let mut code = 1;
    GetExitCodeProcess(process.0, &mut code)?;
    ensure!(code == 0, "Elevated PATH update failed (exit {code})");
    Ok(())
  }
}

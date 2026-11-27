//! Receipt-owned directory activation. Never traverse a junction while deleting it.
use crate::{checks, config, files, model::*};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
  fs,
  path::{Path, PathBuf},
};

#[derive(Debug)]
pub struct RevertedValidation(pub anyhow::Error);
impl std::fmt::Display for RevertedValidation {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    write!(f, "Activation validation failed; restored the previous selection: {:#}", self.0)
  }
}
impl std::error::Error for RevertedValidation {}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Transaction {
  name: String,
  before: Option<String>,
  after: String,
}
fn target_path(root: &Path, id: &str) -> Result<PathBuf> {
  files::name(id)?;
  let target = root.join("app").join(id);
  files::safe_path(&target)?;
  Ok(target)
}
fn target_id(root: &Path, target: &Path) -> Result<String> {
  let physical = files::absolute(target, root)?;
  let relative = physical
    .strip_prefix(root.join("app"))
    .context("current must target an owned build beneath app/")?;
  ensure!(relative.components().count() == 1, "current must target one build directory");
  let id = relative.to_str().context("Invalid current target")?.to_owned();
  files::name(&id)?;
  Ok(id)
}

#[cfg(windows)]
fn read_link(path: &Path) -> Result<Option<PathBuf>> {
  match fs::symlink_metadata(path) {
    Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
    Err(error) => Err(error.into()),
    Ok(_) => {
      ensure!(
        junction::exists(path)?,
        "Expected a junction, refusing existing file/directory at {}",
        path.display()
      );
      Ok(Some(junction::get_target(path)?))
    }
  }
}
#[cfg(not(windows))]
fn read_link(_: &Path) -> Result<Option<PathBuf>> {
  anyhow::bail!("Junction activation requires Windows")
}
#[cfg(windows)]
fn create(target: &Path, link: &Path) -> Result<()> {
  junction::create(target, link).context("Create current junction")
}
#[cfg(not(windows))]
fn create(_: &Path, _: &Path) -> Result<()> {
  anyhow::bail!("Junction activation requires Windows")
}
fn unlink(root: &Path, path: &Path, expected: &str) -> Result<()> {
  if let Some(target) = read_link(path)? {
    ensure!(
      target_id(root, &target)? == expected,
      "Activation junction changed: {}",
      path.display()
    );
    #[cfg(windows)]
    {
      junction::delete(path)?;
      // Deleting the reparse point leaves its ordinary empty directory. Remove
      // only that directory; never recursively delete through the link.
      fs::remove_dir(path)?;
    }
  }
  Ok(())
}

pub fn reconcile(root: &Path, old: &mut Receipt, package: &Package, options: &config::Options) -> Result<()> {
  let Some(activation) = &package.runtime.activation else {
    ensure!(
      old.current.is_none(),
      "An installation using current requires its original activation policy"
    );
    return Ok(());
  };
  let recorded = old
    .current
    .as_ref()
    .context("Existing installation does not own a current junction")?;
  ensure!(recorded.name == activation.name, "Cannot rename an owned activation directory");
  if root.join("installer/current-pending.yaml").exists() || root.join("installer/pending.yaml").exists() {
    return Ok(());
  }
  let path = root.join(&activation.name);
  let target = read_link(&path)?.context("Owned current junction is missing")?;
  let selected = target_id(root, &target)?;
  let expected = old.builds.get(&selected).context("current targets an unowned build")?;
  crate::engine::read_build(root, &selected, expected, false)?;
  if selected != recorded.target {
    let snapshot: Package = files::read_yaml(&target_path(root, &selected)?.join("installer.yaml"))?;
    crate::console::message(&format!("Manually selected version: {}", snapshot.application.version));
    checks::confirm(
      &format!(
        "Manually selected version: {}.\nInstall and activate the requested version instead of this manual selection?",
        snapshot.application.version
      ),
      options,
      package,
    )?;
    old.active = selected.clone();
    old.current = Some(CurrentReceipt {
      name: activation.name.clone(),
      target: selected,
    });
  }
  Ok(())
}

fn junction_directory(path: &Path) -> Result<bool> {
  #[cfg(windows)]
  {
    Ok(junction::exists(path)?)
  }
  #[cfg(not(windows))]
  {
    let _ = path;
    Ok(false)
  }
}

pub fn preflight(root: &Path, package: &Package, old: Option<&Receipt>) -> Result<()> {
  let Some(activation) = &package.runtime.activation else {
    return Ok(());
  };
  files::safe_path(root)?;
  if root.join("installer/current-pending.yaml").exists() {
    return Ok(());
  }
  let actual = read_link(&root.join(&activation.name))?;
  if old.is_none() {
    ensure!(actual.is_none(), "Unowned current junction already exists");
  }
  if let Some(target) = actual {
    let id = target_id(root, &target)?;
    ensure!(
      old.is_some_and(|r| r.builds.contains_key(&id)),
      "current targets an unowned build"
    );
  }
  Ok(())
}

/// A transaction survives the two renames. Only its original target and the
/// verified requested build are eligible during recovery; unrelated state stops.
pub fn activate(
  root: &Path,
  package: &Package,
  receipt: &Receipt,
  before: Option<&CurrentReceipt>,
  recovering: bool,
) -> Result<()> {
  let Some(current) = &receipt.current else {
    return Ok(());
  };
  let management = root.join("installer");
  let journal = management.join("current-pending.yaml");
  let next = management.join("current-new");
  let previous = management.join("current-old");
  let link = root.join(&current.name);
  let transaction = if journal.exists() {
    files::safe_path(&journal)?;
    let transaction: Transaction = files::read_yaml(&journal)?;
    ensure!(
      transaction.name == current.name && transaction.after == current.target,
      "Retry the original current activation to recover"
    );
    transaction
  } else {
    ensure!(
      fs::symlink_metadata(&next).is_err() && fs::symlink_metadata(&previous).is_err(),
      "Unowned activation staging entries exist"
    );
    let actual_before = read_link(&link)?.map(|p| target_id(root, &p)).transpose()?;
    if let Some(actual) = &actual_before {
      ensure!(
        before.is_some_and(|p| p.target == *actual) || (recovering && *actual == current.target),
        "current changed after preflight"
      );
    }
    let transaction = Transaction {
      name: current.name.clone(),
      before: if recovering && actual_before.as_deref() == Some(&current.target) {
        receipt.previous.clone()
      } else {
        actual_before
      },
      after: current.target.clone(),
    };
    files::write_yaml(&journal, &transaction)?;
    transaction
  };
  for staging in [&next, &previous, &link] {
    if fs::symlink_metadata(staging).is_ok() && !junction_directory(staging)? {
      ensure!(
        staging.is_dir() && fs::read_dir(staging)?.next().transpose()?.is_none(),
        "Unexpected activation staging contents"
      );
      fs::remove_dir(staging)?;
    }
  }
  for id in transaction.before.iter().chain(Some(&transaction.after)) {
    let expected = receipt
      .builds
      .get(id)
      .context("Activation transaction references an unowned build")?;
    crate::engine::read_build(root, id, expected, false)?;
  }
  let actual = read_link(&link)?.map(|p| target_id(root, &p)).transpose()?;
  ensure!(
    actual
      .as_ref()
      .is_none_or(|id| Some(id) == transaction.before.as_ref() || *id == transaction.after),
    "current changed during activation"
  );
  if actual.as_deref() != Some(&transaction.after) {
    ensure_not_running(root)?;
    if read_link(&next)?.is_none() {
      create(&target_path(root, &transaction.after)?, &next)?;
    }
    ensure!(
      target_id(root, &read_link(&next)?.context("Missing staged junction")?)? == transaction.after,
      "Staged current target changed"
    );
    if let Some(actual) = &actual {
      ensure!(read_link(&previous)?.is_none(), "Previous activation junction already exists");
      ensure!(
        Some(actual) == transaction.before.as_ref(),
        "Unexpected previous current target"
      );
      fs::rename(&link, &previous).context("Close shells using current before activation")?;
    }
    fs::rename(&next, &link).context("Activate current junction; retry the installer to recover")?;
  }
  if let Err(error) = checks::validate_execution(package, &link) {
    unlink(root, &link, &transaction.after)?;
    if let Some(id) = &transaction.before {
      if read_link(&previous)?.is_some() {
        fs::rename(&previous, &link)?;
      } else {
        create(&target_path(root, id)?, &link)?;
      }
    }
    unlink(root, &next, &transaction.after)?;
    fs::remove_file(&journal)?;
    return Err(RevertedValidation(error).into());
  }
  if let Some(id) = &transaction.before {
    unlink(root, &previous, id)?;
  }
  unlink(root, &next, &transaction.after)?;
  fs::remove_file(journal)?;
  Ok(())
}

pub fn remove(root: &Path, receipt: &Receipt) -> Result<()> {
  if let Some(current) = &receipt.current
    && let Some(target) = read_link(&root.join(&current.name))?
  {
    let id = target_id(root, &target)?;
    let expected = receipt.builds.get(&id).context("current points outside owned builds")?;
    crate::engine::read_build(root, &id, expected, false)?;
    unlink(root, &root.join(&current.name), &id)?;
  }
  Ok(())
}

pub fn verify_selected(root: &Path, current: &CurrentReceipt) -> Result<()> {
  let actual = read_link(&root.join(&current.name))?.context("current junction is missing")?;
  ensure!(
    target_id(root, &actual)? == current.target,
    "current does not select its recorded build"
  );
  Ok(())
}

pub fn ensure_not_running(root: &Path) -> Result<()> {
  #[cfg(windows)]
  {
    use windows::Win32::{
      Foundation::{CloseHandle, HANDLE},
      System::{Diagnostics::ToolHelp::*, Threading::*},
    };
    struct Handle(HANDLE);
    impl Drop for Handle {
      fn drop(&mut self) {
        unsafe {
          let _ = CloseHandle(self.0);
        }
      }
    }
    unsafe {
      let snapshot = Handle(CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?);
      let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
      };
      let mut next = Process32FirstW(snapshot.0, &mut entry);
      while next.is_ok() {
        if let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, entry.th32ProcessID) {
          let process = Handle(process);
          let mut buffer = vec![0u16; 32768];
          let mut length = buffer.len() as u32;
          if QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            windows::core::PWSTR(buffer.as_mut_ptr()),
            &mut length,
          )
          .is_ok()
          {
            let path = PathBuf::from(String::from_utf16(&buffer[..length as usize])?);
            ensure!(
              !files::contains(root, &path) || files::contains(&root.join("installer"), &path),
              "Close the running application (PID {}) before changing current: {}",
              entry.th32ProcessID,
              path.display()
            );
          }
        }
        next = Process32NextW(snapshot.0, &mut entry);
      }
    }
  }
  #[cfg(not(windows))]
  let _ = root;
  Ok(())
}

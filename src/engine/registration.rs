//! Per-user Programs and Features entries. The key is derived from the
//! installation, never supplied by a package, command line, or receipt path.
use crate::{files, model::Package};
use anyhow::{ensure, Context, Result};
use std::{collections::BTreeMap, path::Path, ptr::null_mut};
use windows::{
  core::{Owned, HSTRING, PCWSTR, PWSTR},
  Win32::{
    Foundation::{ERROR_FILE_NOT_FOUND, HANDLE},
    Storage::FileSystem::{CommitTransaction, CreateTransaction},
    System::Registry::*,
  },
};

// Hash the exact names, types and bytes in sorted order. An unexpected value
// (including a hidden flag or a different uninstall command) blocks removal.
type Values = BTreeMap<String, (u32, Vec<u8>)>;
const UNINSTALL: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall";

// On a new profile the shared container may not exist. Creating it inside the
// first application's transaction hides it from concurrent registrations
// until activation commits. Only the application-specific key belongs in it.
fn ensure_uninstall_parent() -> Result<()> {
  let mut parent = Owned::<HKEY>::default();
  unsafe {
    RegCreateKeyExW(
      HKEY_CURRENT_USER,
      &HSTRING::from(UNINSTALL),
      None,
      PCWSTR::null(),
      REG_OPTION_NON_VOLATILE,
      KEY_READ,
      None,
      &mut *parent,
      None,
    )
    .ok()
    .context("Open or create the per-user Uninstall registry parent")
  }
}

fn entries(root: &Path, package: &Package, build: &Path) -> Result<Values> {
  let app = &package.application;
  let runtime = &package.runtime;
  let icon = runtime
    .shortcuts
    .first()
    .map(|s| s.icon.as_ref().unwrap_or(&s.executable))
    .or_else(|| runtime.commands.first().map(|c| &c.executable))
    .context("Windows registration requires an application entry point")?;
  let icon = build.join(icon).to_string_lossy().replace('/', "\\");
  let installer = root.join("installer").join(super::engine_name());
  let command = format!("\"{}\" uninstall", installer.display());
  let mut values = Values::new();
  for (name, value) in [
    ("DisplayName", app.name.clone()),
    ("DisplayVersion", app.version.clone()),
    ("Publisher", app.author.clone()),
    ("InstallLocation", root.display().to_string()),
    ("DisplayIcon", format!("\"{icon}\",0")),
    ("UninstallString", format!("{command} --interactive")),
    ("QuietUninstallString", format!("{command} --non-interactive --leave-settings")),
  ] {
    let bytes: Vec<_> = value.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
    ensure!(
      bytes.len() <= 65536 && !value.contains('\0'),
      "Invalid Windows registration value: {name}"
    );
    values.insert(name.into(), (REG_SZ.0, bytes));
  }
  for name in ["NoModify", "NoRepair"] {
    values.insert(name.into(), (REG_DWORD.0, 1u32.to_le_bytes().to_vec()));
  }
  Ok(values)
}

fn read(key: HKEY) -> Result<Values> {
  let mut children = 0;
  let mut count = 0;
  unsafe {
    RegQueryInfoKeyW(
      key,
      None,
      None,
      None,
      Some(&mut children),
      None,
      None,
      Some(&mut count),
      None,
      None,
      None,
      None,
    )
    .ok()?;
  }
  // Bound the read even for foreign keys. The digest checks the exact set.
  ensure!(children == 0 && count <= 32, "Unrecognized Windows registration contents");
  let mut values = Values::new();
  let mut data = vec![0u8; 65536];
  for index in 0..count {
    let mut name = [0u16; 64];
    let mut length = name.len() as u32;
    let mut size = data.len() as u32;
    let mut kind = 0;
    unsafe {
      RegEnumValueW(
        key,
        index,
        Some(PWSTR(name.as_mut_ptr())),
        &mut length,
        None,
        Some(&mut kind),
        Some(data.as_mut_ptr()),
        Some(&mut size),
      )
      .ok()?;
    }
    values.insert(
      String::from_utf16(&name[..length as usize])?,
      (kind, data[..size as usize].to_vec()),
    );
  }
  Ok(values)
}

fn digest(values: &Values) -> Result<String> {
  Ok(files::hash(&serde_json::to_vec(values)?))
}

/// Stage all changes before touching application files. Closing an uncommitted
/// transaction discards them, including on failed activation or process exit.
pub(super) struct Registration {
  pub hash: Option<String>,
  transaction: Option<Owned<HANDLE>>,
}

impl Registration {
  pub fn prepare(
    root: &Path,
    app_id: &str,
    previous: Option<&str>,
    pending: Option<&str>,
    target: Option<(&Package, &Path)>,
  ) -> Result<Self> {
    let mut result = Self {
      hash: None,
      transaction: None,
    };
    if previous.is_none() && pending.is_none() && target.is_none() {
      return Ok(result);
    }
    let desired = target.map(|(package, build)| entries(root, package, build)).transpose()?;
    result.hash = desired.as_ref().map(digest).transpose()?;
    files::name(app_id)?;
    let location = files::hash(root.to_string_lossy().to_lowercase().as_bytes());
    let path = HSTRING::from(format!(r"{UNINSTALL}\DoInstall.{app_id}.{}", &location[..16]));
    if desired.is_some() {
      ensure_uninstall_parent()?;
    }
    let tx = unsafe { Owned::new(CreateTransaction(null_mut(), null_mut(), 0, 0, 0, 0, PCWSTR::null())?) };
    let mut key = Owned::<HKEY>::default();
    let access = KEY_READ | KEY_SET_VALUE;
    let status = unsafe { RegOpenKeyTransactedW(HKEY_CURRENT_USER, &path, None, access, &mut *key, *tx, None) };
    if status == ERROR_FILE_NOT_FOUND {
      if desired.is_none() {
        return Ok(result);
      }
      let mut disposition = REG_CREATE_KEY_DISPOSITION::default();
      unsafe {
        RegCreateKeyTransactedW(
          HKEY_CURRENT_USER,
          &path,
          None,
          PCWSTR::null(),
          REG_OPTION_NON_VOLATILE,
          access,
          None,
          &mut *key,
          Some(&mut disposition),
          *tx,
          None,
        )
        .ok()
        .context("Create application-specific Windows registration")?;
      }
      ensure!(disposition == REG_CREATED_NEW_KEY, "Windows registration appeared during setup");
    } else {
      status.ok()?;
      ensure!(previous.is_some() || pending.is_some(), "Unowned Windows registration: {path}");
      let actual = digest(&read(*key)?)?;
      ensure!(
        [previous, pending].contains(&Some(actual.as_str())),
        "Windows registration changed: {path}"
      );
      if result.hash.as_ref() == Some(&actual) {
        return Ok(result);
      }
    }
    if let Some(values) = desired {
      for (name, (kind, data)) in values {
        unsafe { RegSetValueExW(*key, &HSTRING::from(name), None, REG_VALUE_TYPE(kind), Some(&data)).ok()? };
      }
    } else {
      drop(key);
      unsafe { RegDeleteKeyTransactedW(HKEY_CURRENT_USER, &path, 0, None, *tx, None).ok()? };
    }
    result.transaction = Some(tx);
    Ok(result)
  }

  pub fn commit(self) -> Result<()> {
    if let Some(tx) = self.transaction {
      unsafe { CommitTransaction(*tx).context("Commit Windows application registration")? };
    }
    Ok(())
  }
}

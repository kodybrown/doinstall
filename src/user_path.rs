use anyhow::Result;
use std::path::Path;

#[cfg(not(windows))]
pub fn contains(_: &Path) -> Result<bool> {
  Ok(false)
}
#[cfg(not(windows))]
pub fn add(_: &Path) -> Result<bool> {
  anyhow::bail!("Automatic user PATH changes are supported only on Windows")
}

#[cfg(windows)]
mod windows_path {
  use super::*;
  use crate::files;
  use anyhow::{ensure, Context};
  use windows::{
    core::{w, PCWSTR},
    Win32::{
      Foundation::{ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, LPARAM, WPARAM},
      System::{
        Environment::ExpandEnvironmentStringsW,
        Registry::{
          RegCloseKey, RegCreateKeyExW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
          HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE, REG_EXPAND_SZ, REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE,
        },
      },
      UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE},
    },
  };

  pub(crate) struct Registry(pub(crate) HKEY);
  impl Drop for Registry {
    fn drop(&mut self) {
      unsafe {
        let _ = RegCloseKey(self.0);
      }
    }
  }
  #[derive(Default)]
  struct PathValue {
    text: String,
    kind: REG_VALUE_TYPE,
  }
  impl Registry {
    fn open(base: HKEY, subkey: PCWSTR, writable: bool) -> Result<Option<Self>> {
      let mut key = HKEY::default();
      let status = unsafe {
        if writable {
          RegCreateKeyExW(
            base,
            subkey,
            None,
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_READ | KEY_SET_VALUE,
            None,
            &mut key,
            None,
          )
        } else {
          RegOpenKeyExW(base, subkey, None, KEY_READ, &mut key)
        }
      };
      if status == ERROR_FILE_NOT_FOUND && !writable {
        return Ok(None);
      }
      status.ok().context("Open persistent PATH registry key")?;
      Ok(Some(Self(key)))
    }
    fn read(&self) -> Result<PathValue> {
      // Another process may grow PATH between the length query and read.
      // Retry that race rather than truncating or replacing somebody's entries.
      for _ in 0..3 {
        let mut kind = REG_VALUE_TYPE::default();
        let mut size = 0;
        let status = unsafe { RegQueryValueExW(self.0, w!("Path"), None, Some(&mut kind), None, Some(&mut size)) };
        if status == ERROR_FILE_NOT_FOUND {
          return Ok(PathValue {
            text: String::new(),
            kind: REG_EXPAND_SZ,
          });
        }
        status.ok().context("Read persistent PATH length")?;
        ensure!(kind == REG_SZ || kind == REG_EXPAND_SZ, "Persistent PATH is not a string");
        ensure!(size % 2 == 0, "Persistent PATH has invalid UTF-16 data");
        let mut buffer = vec![0u16; (size / 2) as usize];
        let status = unsafe {
          RegQueryValueExW(
            self.0,
            w!("Path"),
            None,
            Some(&mut kind),
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
          )
        };
        if status == ERROR_MORE_DATA {
          continue;
        }
        status.ok().context("Read persistent PATH")?;
        ensure!(kind == REG_SZ || kind == REG_EXPAND_SZ, "Persistent PATH changed type");
        ensure!(size % 2 == 0, "Persistent PATH has invalid UTF-16 data");
        buffer.truncate((size / 2) as usize);
        if buffer.last() == Some(&0) {
          buffer.pop();
        }
        let text = String::from_utf16(&buffer).context("Persistent PATH has invalid UTF-16")?;
        ensure!(!text.contains('\0'), "Persistent PATH contains an embedded NUL");
        return Ok(PathValue { text, kind });
      }
      anyhow::bail!("Persistent PATH is changing; retry installation")
    }
    fn append(&self, directory: &Path) -> Result<bool> {
      let mut value = self.read()?;
      if matches(&value, directory)? {
        return Ok(false);
      }
      let directory = directory.to_string_lossy();
      ensure!(
        !directory.contains([';', '\0', '%']),
        "Command directory cannot be represented safely in PATH"
      );
      if !value.text.is_empty() && !value.text.ends_with(';') {
        value.text.push(';');
      }
      value.text.push_str(&directory);
      let data: Vec<u8> = value.text.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
      ensure!(data.len() / 2 <= 32767, "User PATH is too long");
      unsafe {
        RegSetValueExW(self.0, w!("Path"), None, value.kind, Some(&data))
          .ok()
          .context("Update user PATH")?;
      }
      Ok(true)
    }
  }
  pub(crate) fn registry_text(key: HKEY, name: PCWSTR) -> Result<Option<String>> {
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 0;
    let status = unsafe { RegQueryValueExW(key, name, None, Some(&mut kind), None, Some(&mut size)) };
    if status == ERROR_FILE_NOT_FOUND {
      return Ok(None);
    }
    status.ok()?;
    ensure!(kind == REG_SZ || kind == REG_EXPAND_SZ, "Registry value is not text");
    ensure!(size <= 65536 && size % 2 == 0, "Invalid registry string size");
    let mut buffer = vec![0u16; (size / 2) as usize];
    unsafe {
      RegQueryValueExW(
        key,
        name,
        None,
        Some(&mut kind),
        Some(buffer.as_mut_ptr().cast()),
        Some(&mut size),
      )
      .ok()?;
    }
    buffer.truncate(size as usize / 2);
    if buffer.last() == Some(&0) {
      buffer.pop();
    }
    Ok(Some(String::from_utf16(&buffer)?))
  }
  pub(crate) fn registry_dword(key: HKEY, name: PCWSTR) -> Result<Option<u32>> {
    let mut kind = REG_VALUE_TYPE::default();
    let mut size = 4;
    let mut value = 0u32;
    let status = unsafe {
      RegQueryValueExW(
        key,
        name,
        None,
        Some(&mut kind),
        Some((&mut value as *mut u32).cast()),
        Some(&mut size),
      )
    };
    if status == ERROR_FILE_NOT_FOUND {
      return Ok(None);
    }
    status.ok()?;
    ensure!(
      kind == windows::Win32::System::Registry::REG_DWORD && size == 4,
      "Invalid registry DWORD"
    );
    Ok(Some(value))
  }

  fn normalized(value: &str) -> String {
    value
      .trim()
      .trim_matches('"')
      .replace('/', "\\")
      .trim_end_matches('\\')
      .to_lowercase()
  }
  fn reordered(value: &PathValue, directory: &Path, position: &crate::model::PathPosition) -> Result<String> {
    let target = directory.to_str().context("PATH directory is not Unicode")?;
    ensure!(
      !target.contains([';', '\0', '%']),
      "Installation directory cannot be represented safely in PATH"
    );
    let expand_entry = |entry: &str| -> Result<String> {
      if value.kind == REG_EXPAND_SZ {
        expand(entry.trim())
      } else {
        Ok(entry.trim().into())
      }
    };
    let mut entries = Vec::new();
    for entry in value.text.split(';') {
      if !value.text.is_empty() && normalized(&expand_entry(entry)?) != normalized(target) {
        entries.push(entry.to_owned());
      }
    }
    let index = entries
      .iter()
      .position(|entry| {
        let expanded = expand_entry(entry).ok();
        // A related command family may use another executable name, or its
        // directory may no longer exist. Match the raw/expanded path as well.
        position.before_path_containing.as_ref().is_some_and(|text| {
          let text = text.to_lowercase();
          entry.to_lowercase().contains(&text)
            || expanded.as_ref().is_some_and(|value| value.to_lowercase().contains(&text))
        }) || expanded.is_some_and(|s| Path::new(s.trim_matches('"')).join(&position.before_command).is_file())
      })
      .unwrap_or(entries.len());
    entries.insert(index, target.into());
    Ok(entries.join(";"))
  }
  pub(crate) fn reorder_key(key: HKEY, directory: &Path, position: &crate::model::PathPosition) -> Result<bool> {
    // The key is borrowed; its caller retains ownership.
    let key = std::mem::ManuallyDrop::new(Registry(key));
    let original = key.read()?;
    let desired = reordered(&original, directory, position)?;
    if desired == original.text {
      return Ok(false);
    }
    let current = key.read()?;
    ensure!(
      current.text == original.text && current.kind == original.kind,
      "PATH changed concurrently; retry"
    );
    let data: Vec<u8> = desired.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
    ensure!(data.len() / 2 <= 32767, "PATH exceeds the Windows environment limit");
    unsafe {
      RegSetValueExW(key.0, w!("Path"), None, original.kind, Some(&data)).ok()?;
    }
    Ok(true)
  }
  pub(crate) fn apply_policy(
    directory: &Path,
    position: &crate::model::PathPosition,
    system: bool,
    write: bool,
  ) -> Result<bool> {
    let (base, name) = if system {
      (
        HKEY_LOCAL_MACHINE,
        w!("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment"),
      )
    } else {
      (HKEY_CURRENT_USER, w!("Environment"))
    };
    let Some(key) = Registry::open(base, name, write)? else {
      return Ok(true);
    };
    if !write {
      let value = key.read()?;
      return Ok(reordered(&value, directory, position)? != value.text);
    }
    reorder_key(key.0, directory, position)
  }
  pub(crate) fn broadcast() {
    unsafe {
      let _ = SendMessageTimeoutW(
        HWND_BROADCAST,
        WM_SETTINGCHANGE,
        WPARAM(0),
        LPARAM(w!("Environment").as_ptr() as isize),
        SMTO_ABORTIFHUNG,
        1000,
        None,
      );
    }
  }
  fn expand(value: &str) -> Result<String> {
    let source: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    let size = unsafe { ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), None) };
    ensure!(size != 0, "Cannot expand a PATH entry");
    let mut buffer = vec![0; size as usize];
    let written = unsafe { ExpandEnvironmentStringsW(PCWSTR(source.as_ptr()), Some(&mut buffer)) };
    ensure!(written != 0 && written <= size, "Environment changed while reading PATH");
    String::from_utf16(&buffer[..written as usize - 1]).context("Invalid expanded PATH entry")
  }
  fn matches(value: &PathValue, directory: &Path) -> Result<bool> {
    let directory = files::absolute(directory, &std::env::current_dir()?)?;
    for entry in value.text.split(';').filter(|entry| !entry.trim().is_empty()) {
      let expanded = if value.kind == REG_EXPAND_SZ {
        expand(entry.trim())?
      } else {
        entry.trim().into()
      };
      let entry = Path::new(expanded.trim_matches('"'));
      if entry.is_absolute()
        && let Ok(path) = files::absolute(entry, &std::env::current_dir()?)
        && path.to_string_lossy().eq_ignore_ascii_case(&directory.to_string_lossy())
      {
        return Ok(true);
      }
    }
    Ok(false)
  }
  pub fn contains(directory: &Path) -> Result<bool> {
    // Consult persisted user and system PATH, not a possibly stale terminal's
    // process environment. Neither registry value is printed or rewritten here.
    for (base, key) in [
      (HKEY_CURRENT_USER, w!("Environment")),
      (
        HKEY_LOCAL_MACHINE,
        w!("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment"),
      ),
    ] {
      if let Some(key) = Registry::open(base, key, false)?
        && matches(&key.read()?, directory)?
      {
        return Ok(true);
      }
    }
    Ok(false)
  }
  pub fn add(directory: &Path) -> Result<bool> {
    if contains(directory)? {
      return Ok(false);
    }
    let key = Registry::open(HKEY_CURRENT_USER, w!("Environment"), true)?.context("User environment is unavailable")?;
    let added = key.append(directory)?;
    if added {
      // Existing processes keep their environment. Notify Explorer so newly
      // launched applications can pick up the changed user PATH.
      unsafe {
        let _ = SendMessageTimeoutW(
          HWND_BROADCAST,
          WM_SETTINGCHANGE,
          WPARAM(0),
          LPARAM(w!("Environment").as_ptr() as isize),
          SMTO_ABORTIFHUNG,
          1000,
          None,
        );
      }
    }
    Ok(added)
  }

  #[cfg(test)]
  mod tests {
    use super::*;
    #[test]
    fn powershell_precedence_includes_legacy_missing_and_case_insensitive_path_references() {
      let target = Path::new(r"C:\Users\test\AppData\Local\Programs\PowerShell\current");
      let position = crate::model::PathPosition {
        before_command: "pwsh.exe".into(),
        before_path_containing: Some("PowerShell".into()),
        otherwise: "append".into(),
      };
      for kind in [REG_SZ, REG_EXPAND_SZ] {
        for related in [
          r"%SystemRoot%\System32\WindowsPowerShell\v1.0\",
          r"C:\missing\pOwErShElL-old",
        ] {
          let original = format!(
            r"C:\Users\test\Bin;%SystemRoot%\System32;{related};C:\unrelated;;{}",
            target.display()
          );
          let desired = reordered(
            &PathValue {
              text: original,
              kind,
            },
            target,
            &position,
          )
          .unwrap();
          assert_eq!(
            desired,
            format!(
              r"C:\Users\test\Bin;%SystemRoot%\System32;{};{related};C:\unrelated;",
              target.display()
            )
          );
          assert_eq!(
            reordered(
              &PathValue {
                text: desired.clone(),
                kind
              },
              target,
              &position
            )
            .unwrap(),
            desired
          );
        }
      }
    }
    #[test]
    fn ordered_path_policy_uses_a_disposable_key_and_preserves_unrelated_entries() {
      use windows::Win32::System::Registry::RegDeleteTreeW;
      let fixture = tempfile::tempdir().unwrap();
      let old = fixture.path().join("old");
      let target = fixture.path().join("current");
      std::fs::create_dir(&old).unwrap();
      std::fs::create_dir(&target).unwrap();
      std::fs::write(old.join("probe.exe"), "fixture").unwrap();
      let name = format!(
        "Software\\doinstall-tests\\ordered-{}",
        fixture.path().file_name().unwrap().to_string_lossy()
      );
      let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
      let key = Registry::open(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()), true).unwrap().unwrap();
      let position = crate::model::PathPosition {
        before_command: "probe.exe".into(),
        before_path_containing: None,
        otherwise: "append".into(),
      };
      for kind in [REG_SZ, REG_EXPAND_SZ] {
        let original = format!(
          "C:\\unrelated;%USERPROFILE%\\Bin;{};{}\\;{}",
          old.display(),
          target.display(),
          target.display().to_string().to_uppercase()
        );
        let data: Vec<u8> = original.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
        unsafe {
          RegSetValueExW(key.0, w!("Path"), None, kind, Some(&data)).ok().unwrap();
        }
        assert!(reorder_key(key.0, &target, &position).unwrap());
        let actual = key.read().unwrap();
        assert_eq!(actual.kind, kind);
        assert_eq!(
          actual.text,
          format!("C:\\unrelated;%USERPROFILE%\\Bin;{};{}", target.display(), old.display())
        );
        assert!(!reorder_key(key.0, &target, &position).unwrap());
      }
      drop(key);
      unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())).ok().unwrap();
      }
    }
    #[test]
    fn registry_append_preserves_type_entries_and_is_idempotent() {
      use windows::Win32::System::Registry::RegDeleteTreeW;
      let fixture = tempfile::tempdir().unwrap();
      let name = format!(
        "Software\\doinstall-tests\\{}",
        fixture.path().file_name().unwrap().to_string_lossy()
      );
      let wide: Vec<u16> = name.encode_utf16().chain(Some(0)).collect();
      // This test exercises the real registry API in its own disposable key.
      // It never opens HKCU\Environment for writing or broadcasts a change.
      let key = Registry::open(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr()), true).unwrap().unwrap();
      for kind in [REG_SZ, REG_EXPAND_SZ] {
        let original = "%USERPROFILE%\\existing;C:\\tools;";
        let data: Vec<u8> = original.encode_utf16().chain(Some(0)).flat_map(u16::to_le_bytes).collect();
        unsafe {
          RegSetValueExW(key.0, w!("Path"), None, kind, Some(&data)).ok().unwrap();
        }
        assert!(key.append(fixture.path()).unwrap());
        let value = key.read().unwrap();
        assert_eq!(value.kind, kind);
        assert_eq!(value.text, format!("{original}{}", fixture.path().display()));
        assert!(!key.append(fixture.path()).unwrap());
        assert_eq!(key.read().unwrap().text, value.text);
      }
      drop(key);
      unsafe {
        RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(wide.as_ptr())).ok().unwrap();
      }
    }
    #[test]
    fn path_matching_handles_expansion_quotes_case_and_trailing_separator() {
      let home = std::env::var("USERPROFILE").unwrap();
      let value = PathValue {
        text: "\"%USERPROFILE%\\\";C:\\unrelated".into(),
        kind: REG_EXPAND_SZ,
      };
      assert!(matches(&value, Path::new(&home.to_uppercase())).unwrap());
      assert!(!matches(&value, &Path::new(&home).join("not-a-path-entry")).unwrap());
    }
  }
}

#[cfg(windows)]
pub use windows_path::{add, contains};
#[cfg(windows)]
pub(crate) use windows_path::{apply_policy, broadcast, registry_dword, registry_text, Registry as RegistryKey};

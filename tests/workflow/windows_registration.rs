use super::Fixture;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{fs, process::Command};
use windows::{
  core::{Owned, HSTRING},
  Win32::{Foundation::ERROR_FILE_NOT_FOUND, System::Registry::*},
};

// Each fixture has a unique temporary root. Never adopt or clean up a key that
// existed before the test, even when an assertion fails.
struct TestKey(HSTRING);
impl TestKey {
  fn new(f: &Fixture) -> Self {
    let hash = format!("{:x}", Sha256::digest(f.root.to_string_lossy().to_lowercase().as_bytes()));
    let path = HSTRING::from(format!(
      r"Software\Microsoft\Windows\CurrentVersion\Uninstall\DoInstall.probe.{}",
      &hash[..16]
    ));
    assert!(!Self::exists_at(&path));
    Self(path)
  }
  fn exists_at(path: &HSTRING) -> bool {
    let mut key = Owned::<HKEY>::default();
    let status = unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ, &mut *key) };
    if status == ERROR_FILE_NOT_FOUND {
      return false;
    }
    status.ok().unwrap();
    true
  }
  fn exists(&self) -> bool {
    Self::exists_at(&self.0)
  }
  fn text(&self, name: &str) -> String {
    let mut buffer = [0u16; 2048];
    let mut size = size_of_val(&buffer) as u32;
    unsafe {
      RegGetValueW(
        HKEY_CURRENT_USER,
        &self.0,
        &HSTRING::from(name),
        RRF_RT_REG_SZ,
        None,
        Some(buffer.as_mut_ptr().cast()),
        Some(&mut size),
      )
      .ok()
      .unwrap();
    }
    String::from_utf16(&buffer[..size as usize / 2 - 1]).unwrap()
  }
  fn set(&self, name: &str, value: &str) {
    let data: Vec<u16> = value.encode_utf16().chain(Some(0)).collect();
    unsafe {
      RegSetKeyValueW(
        HKEY_CURRENT_USER,
        &self.0,
        &HSTRING::from(name),
        REG_SZ.0,
        Some(data.as_ptr().cast()),
        (data.len() * 2) as u32,
      )
      .ok()
      .unwrap();
    }
  }
  fn remove(&self) {
    unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &self.0).ok().unwrap() };
  }
}
impl Drop for TestKey {
  fn drop(&mut self) {
    unsafe {
      let _ = RegDeleteKeyW(HKEY_CURRENT_USER, &self.0);
    }
  }
}

#[test]
fn opt_in_is_packaged_and_only_the_developer_can_change_it() {
  let f = Fixture::new();
  let key = TestKey::new(&f);
  f.good(&[]);
  assert!(!key.exists());
  let active = f.receipt()["active"].clone();
  f.configure(|p| p["runtime"]["register-with-windows"] = false.into());
  f.good(&[]);
  assert_eq!(f.receipt()["active"], active);
  assert!(!key.exists());
  f.configure(|p| p["runtime"]["register-with-windows"] = true.into());
  let delivery = f._temp.path().join("delivery");
  f.good(&["package", "--output", delivery.to_str().unwrap()]);
  let shipped: Value =
    serde_saphyr::from_str(&fs::read_to_string(delivery.join("probe-setup-v1.0.0.yaml")).unwrap()).unwrap();
  assert_eq!(shipped["runtime"]["register-with-windows"], true);
  f.good(&["--validate"]);
  for args in [
    vec!["--register-with-windows"],
    vec!["--set", "register-with-windows=false"],
  ] {
    assert!(!f.run(&args).status.success());
  }
  assert!(!key.exists());
  f.good(&[]);
  assert!(key.exists());
  assert!(f.receipt()["values"].get("register-with-windows").is_none());
  f.configure(|p| {
    p["runtime"].as_object_mut().unwrap().remove("register-with-windows");
  });
  f.good(&[]);
  assert!(!key.exists());
  assert!(f.receipt().get("windows-registration-hash").is_none());
  assert!(f.uninstall(&[]).status.success());
}

#[test]
fn entry_tracks_upgrades_retry_and_retained_uninstall() {
  let f = Fixture::new();
  let key = TestKey::new(&f);
  fs::write(f.payload.join("app.ico"), b"probe").unwrap();
  f.configure(|p| {
    p["application"]["author"] = "Example 日本語".into();
    p["runtime"]["register-with-windows"] = true.into();
    p["runtime"]["shortcuts"][0]["icon"] = "app.ico".into();
  });
  f.good(&[]);
  let management = f.root.join("installer");
  let engine = management.join("installer.exe");
  let receipt = management.join("installation.yaml");
  let original = fs::read(&receipt).unwrap();
  assert_eq!(key.text("DisplayName"), "Probe");
  assert_eq!(key.text("Publisher"), "Example 日本語");
  assert_eq!(key.text("InstallLocation"), f.root.to_str().unwrap());
  assert_eq!(key.text("DisplayVersion"), "1.0.0");
  let icon = f.root.join("app").join(f.receipt()["active"].as_str().unwrap()).join("app.ico");
  assert_eq!(key.text("DisplayIcon"), format!("\"{}\",0", icon.display()));
  assert_eq!(
    key.text("UninstallString"),
    format!("\"{}\" uninstall --interactive", engine.display())
  );
  let quiet = key.text("QuietUninstallString");
  assert_eq!(
    quiet,
    format!("\"{}\" uninstall --non-interactive --leave-settings", engine.display())
  );
  f.good(&[]);
  assert_eq!(fs::read(&receipt).unwrap(), original);
  f.update("2.0.0");
  f.configure(|p| p["runtime"]["shortcuts"] = serde_json::json!([]));
  f.good(&[]);
  assert_eq!(key.text("DisplayVersion"), "2.0.0");
  assert!(key.text("DisplayIcon").ends_with("\\probe.exe\",0"));
  // Simulate interruption between committing the key and replacing the receipt.
  fs::copy(&receipt, management.join("pending.yaml")).unwrap();
  fs::write(&receipt, original).unwrap();
  f.good(&[]);
  assert!(!management.join("pending.yaml").exists());
  assert_eq!(key.text("DisplayVersion"), "2.0.0");
  key.remove();
  f.good(&[]);
  assert_eq!(key.text("DisplayVersion"), "2.0.0");
  let result = Command::new(engine)
    .args(["uninstall", "--non-interactive", "--leave-settings"])
    .output()
    .unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!key.exists());
  assert!(!f.root.exists());
}

#[test]
fn refuses_unowned_or_modified_registration_before_changing_files() {
  let f = Fixture::new();
  let key = TestKey::new(&f);
  f.configure(|p| p["runtime"]["register-with-windows"] = true.into());
  key.set("DisplayName", "Foreign");
  assert!(!f.run(&[]).status.success());
  assert_eq!(key.text("DisplayName"), "Foreign");
  assert!(!f.root.exists());
  key.remove();
  f.good(&[]);
  let original = f.receipt();
  key.set("Publisher", "Changed");
  f.update("2.0.0");
  assert!(!f.run(&[]).status.success());
  assert!(!f.uninstall(&[]).status.success());
  assert_eq!(key.text("Publisher"), "Changed");
  assert_eq!(original, f.receipt());
  assert!(!f.root.join("installer/pending.yaml").exists());
  key.set("Publisher", "");
  key.set("Extra", "Foreign");
  assert!(!f.uninstall(&[]).status.success());
  assert_eq!(key.text("Extra"), "Foreign");
  key.remove();
  assert!(f.uninstall(&[]).status.success());
}

#[test]
fn failed_current_activation_does_not_publish_a_new_version() {
  let f = Fixture::new();
  let key = TestKey::new(&f);
  f.enable_current();
  fs::copy(
    std::path::PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32/cmd.exe"),
    f.payload.join("probe.exe"),
  )
  .unwrap();
  fs::write(f.payload.join("validate.cmd"), "@echo Verified\r\n").unwrap();
  f.configure(|p| {
    p["runtime"]["register-with-windows"] = true.into();
    p["runtime"]["validation"]["arguments"] = serde_json::json!(["/d", "/c", "validate.cmd"]);
    p["runtime"]["validation"]["expected-stdout"] = "Verified".into();
  });
  f.good(&[]);
  assert!(key.text("DisplayIcon").ends_with("\\current\\probe.exe\",0"));
  f.update("2.0.0");
  fs::write(
    f.payload.join("validate.cmd"),
    "@if /I \"%CD:~-7%\"==\"current\" (echo Incorrect) else (echo Verified)\r\n",
  )
  .unwrap();
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("Activation validation failed"));
  assert_eq!(key.text("DisplayVersion"), "1.0.0");
  assert!(f.uninstall(&[]).status.success());
  assert!(!key.exists());
}

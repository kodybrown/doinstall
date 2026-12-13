mod support;
#[cfg(windows)]
#[path = "workflow/windows_registration.rs"]
mod windows_registration;
use serde_json::{json, Value};
use std::{
  fs,
  path::PathBuf,
  process::{Command, Output},
};

struct Fixture {
  _temp: tempfile::TempDir,
  root: PathBuf,
  config: PathBuf,
  payload: PathBuf,
  bin: PathBuf,
}
impl Fixture {
  #[cfg(windows)]
  fn enable_terminal(&self, make_default: bool) -> (PathBuf, PathBuf, Vec<u8>) {
    let fragments = self._temp.path().join("Terminal fragments");
    let settings = self._temp.path().join("Terminal/settings.json");
    fs::create_dir(settings.parent().unwrap()).unwrap();
    let original =
      b"\xef\xbb\xbf{\r\n  // user's choices\r\n  \"defaultProfile\": \"Old profile\",\r\n  \"unknown\": 1,\r\n}\r\n"
        .to_vec();
    fs::write(&settings, &original).unwrap();
    self.configure(|p| {
      p["runtime"]["windows-terminal"] = json!({"guid":"{3f7fefb3-6fe0-4ae3-9dfd-86c77f5ec1bb}","name":"Probe (DoInstall)","executable":"probe.exe","icon":"ms-appx:///ProfileIcons/pwsh.png"});
      p["runtime"]["values"]["windows-terminal-profile"] = true.into();
      p["runtime"]["values"]["windows-terminal-default"] = make_default.into();
      p["runtime"]["values"]["windows-terminal-fragments-dir"] = fragments.to_string_lossy().into_owned().into();
      p["runtime"]["values"]["windows-terminal-settings-file"] = settings.to_string_lossy().into_owned().into();
    });
    (fragments.join("probe.json"), settings, original)
  }
  #[cfg(windows)]
  fn enable_current(&self) {
    let output = Command::new(env!("CARGO_BIN_EXE_doinstall")).arg("--version").output().unwrap();
    let expected = String::from_utf8(output.stdout).unwrap().trim().to_owned();
    self.configure(|value| {
      value["runtime"]["activation"] = json!({"kind":"current","name":"current","link":"junction","on-manual-change":"prompt"});
      value["runtime"]["validation"] = json!({"required-files":["probe.exe"],"executable":"probe.exe","arguments":["--version"],"expected-stdout":expected,"timeout-seconds":5});
    });
  }
  fn new() -> Self {
    let temp = support::temporary();
    let root = temp.path().join("installed app 日本語");
    let bin = temp.path().join("commands");
    let payload = temp.path().join("payload");
    fs::create_dir(&payload).unwrap();
    let executable = if cfg!(windows) { "probe.exe" } else { "probe" };
    // Use a real executable to exercise native shims and argument forwarding.
    fs::copy(env!("CARGO_BIN_EXE_doinstall"), payload.join(executable)).unwrap();
    let config = temp.path().join("probe.yaml");
    let package = json!({ "schema":1, "application":{"id":"probe","name":"Probe","version":"1.0.0"},
        "platform":if cfg!(windows){"windows"}else if cfg!(target_os="macos"){"macos"}else{"linux"},
        "architecture":if cfg!(target_arch="aarch64"){"arm64"}else{"x64"}, "payload":"payload",
        "runtime":{"commands":[{"name":"probe","executable":executable}],
        "shortcuts":[{"name":"Probe","executable":executable,"terminal":true,"local":true,"desktop":true,"start-menu":true}],
        "values":{"install-dir":root,"bin-dir":bin,"additional-command":true,"add-to-path":false},
        "settings":[temp.path().join("settings").to_str().unwrap()]}
    });
    fs::write(&config, serde_saphyr::to_string(&package).unwrap()).unwrap();
    Self {
      _temp: temp,
      root,
      config,
      payload,
      bin,
    }
  }
  fn run(&self, args: &[&str]) -> Output {
    if args.first() == Some(&"package") {
      return Command::new(env!("CARGO_BIN_EXE_doinstall-builder"))
        .arg("--installer")
        .arg(env!("CARGO_BIN_EXE_doinstall"))
        .arg("--config")
        .arg(&self.config)
        .args(&args[1..])
        .output()
        .unwrap();
    }
    let mut command = Command::new(env!("CARGO_BIN_EXE_doinstall"));
    if !args.iter().any(|arg| ["--interactive", "--non-interactive"].contains(arg)) {
      command.arg("--non-interactive");
    }
    command.arg("--config").arg(&self.config).args(args).output().unwrap()
  }
  fn good(&self, args: &[&str]) {
    let result = self.run(args);
    assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  }
  fn receipt(&self) -> Value {
    serde_saphyr::from_str(&fs::read_to_string(self.root.join("installer/installation.yaml")).unwrap()).unwrap()
  }
  fn update(&self, version: &str) {
    let mut config: Value = serde_saphyr::from_str(&fs::read_to_string(&self.config).unwrap()).unwrap();
    config["application"]["version"] = version.into();
    fs::write(&self.config, serde_saphyr::to_string(&config).unwrap()).unwrap();
  }
  fn configure(&self, change: impl FnOnce(&mut Value)) {
    let mut config: Value = serde_saphyr::from_str(&fs::read_to_string(&self.config).unwrap()).unwrap();
    change(&mut config);
    fs::write(&self.config, serde_saphyr::to_string(&config).unwrap()).unwrap();
  }
  fn uninstall(&self, args: &[&str]) -> Output {
    let mut all = vec!["uninstall", "--install-dir", self.root.to_str().unwrap()];
    all.extend(args);
    self.run(&all)
  }
}

#[test]
fn windows_registration_is_a_windows_only_package_policy() {
  let f = Fixture::new();
  f.configure(|p| {
    p["platform"] = "linux".into();
    p["runtime"]["register-with-windows"] = true.into();
  });
  let result = f.run(&["--validate"]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("runtime.register-with-windows"));
  f.configure(|p| {
    p["platform"] = "windows".into();
    p["runtime"]["lifecycle"] = json!({"prepare":[{"tool":"example"}]});
  });
  let result = f.run(&["--validate"]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("supporting uninstall"));
  assert!(!f.root.exists());
}

#[cfg(windows)]
#[test]
fn terminal_default_requires_registration_and_restores_an_absent_default() {
  let f = Fixture::new();
  let (_, settings, _) = f.enable_terminal(true);
  assert!(!f.run(&["--set", "windows-terminal-profile=false"]).status.success());
  assert!(!f.root.exists());
  let original = "{\r\n  // settings without an explicit default\r\n  \"unknown\": 42,\r\n}\r\n";
  fs::write(&settings, original).unwrap();
  f.good(&[]);
  assert!(fs::read_to_string(&settings).unwrap().contains("defaultProfile"));
  assert!(f.uninstall(&[]).status.success());
  assert_eq!(fs::read_to_string(&settings).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn terminal_registration_is_repeatable_follows_current_and_keeps_settings_unchanged() {
  let f = Fixture::new();
  let (fragment, settings, original) = f.enable_terminal(false);
  f.good(&[]);
  let first = fs::read(&fragment).unwrap();
  let data: Value = serde_json::from_slice(&first).unwrap();
  assert_eq!(data["profiles"].as_array().unwrap().len(), 1);
  assert!(data["profiles"][0]["commandline"]
    .as_str()
    .unwrap()
    .contains("current\\probe.exe"));
  assert_eq!(fs::read(&settings).unwrap(), original);
  f.update("2.0.0");
  f.good(&[]);
  f.good(&[]);
  assert_eq!(fs::read(&fragment).unwrap(), first);
  assert_eq!(fs::read(&settings).unwrap(), original);
  assert!(f.uninstall(&[]).status.success());
  assert!(!fragment.exists());
  assert_eq!(fs::read(&settings).unwrap(), original);
}

#[cfg(windows)]
#[test]
fn terminal_default_edit_is_backed_up_and_uninstall_restores_only_its_owned_setting() {
  let f = Fixture::new();
  let (fragment, settings, original) = f.enable_terminal(true);
  f.good(&[]);
  let guid = "{3f7fefb3-6fe0-4ae3-9dfd-86c77f5ec1bb}";
  let expected = String::from_utf8(original.clone()).unwrap().replace("Old profile", guid);
  assert_eq!(fs::read_to_string(&settings).unwrap(), expected);
  let receipt = f.receipt();
  let backups = receipt["windows-terminal"]["backups"].as_object().unwrap();
  assert_eq!(backups.len(), 1);
  assert_eq!(
    fs::read(f.root.join("installer").join(backups.keys().next().unwrap())).unwrap(),
    original
  );
  f.good(&[]);
  assert_eq!(f.receipt()["windows-terminal"]["backups"].as_object().unwrap().len(), 1);
  fs::write(&settings, expected.replace("\"unknown\": 1", "\"unknown\": 42")).unwrap();
  assert!(f.uninstall(&[]).status.success());
  assert!(!fragment.exists());
  assert_eq!(
    fs::read_to_string(&settings).unwrap(),
    String::from_utf8(original)
      .unwrap()
      .replace("\"unknown\": 1", "\"unknown\": 42")
  );
}

#[cfg(windows)]
#[test]
fn terminal_later_user_default_is_preserved_and_unchecked_options_skip_changes() {
  let f = Fixture::new();
  let (fragment, settings, _) = f.enable_terminal(true);
  f.good(&[]);
  let original_fragment = fs::read(&fragment).unwrap();
  fs::write(&settings, "{ /* user */ \"defaultProfile\": \"User choice\" }").unwrap();
  f.configure(|p| {
    p["runtime"]["values"]["windows-terminal-default"] = false.into();
    p["runtime"]["values"]["windows-terminal-profile"] = false.into();
  });
  f.good(&[]);
  assert_eq!(fs::read(&fragment).unwrap(), original_fragment);
  assert!(f.uninstall(&[]).status.success());
  assert_eq!(
    fs::read_to_string(&settings).unwrap(),
    "{ /* user */ \"defaultProfile\": \"User choice\" }"
  );
}

#[cfg(windows)]
#[test]
fn terminal_malformed_settings_and_modified_or_unowned_fragments_are_not_overwritten() {
  let f = Fixture::new();
  let (fragment, settings, original) = f.enable_terminal(true);
  fs::create_dir_all(fragment.parent().unwrap()).unwrap();
  fs::write(&fragment, "user-owned fragment").unwrap();
  assert!(!f.run(&[]).status.success());
  assert_eq!(fs::read_to_string(&fragment).unwrap(), "user-owned fragment");
  assert_eq!(fs::read(&settings).unwrap(), original);
  fs::remove_file(&fragment).unwrap();
  fs::write(&settings, "{ invalid JSONC").unwrap();
  assert!(!f.run(&[]).status.success());
  assert!(f.root.join("current/probe.exe").is_file());
  assert!(!f.root.join("installer/pending.yaml").exists());
  assert_eq!(fs::read_to_string(&settings).unwrap(), "{ invalid JSONC");
  fs::write(&settings, &original).unwrap();
  f.good(&[]);
  let owned = fs::read(&fragment).unwrap();
  fs::write(&fragment, "user edit").unwrap();
  assert!(!f.uninstall(&[]).status.success());
  assert!(f.root.join("current/probe.exe").is_file());
  fs::write(&fragment, owned).unwrap();
  assert!(f.uninstall(&[]).status.success());
}

#[cfg(windows)]
#[test]
fn current_start_menu_shortcut_and_embedded_icon_follow_the_junction_across_updates() {
  use windows::{
    core::{Interface, PCWSTR},
    Win32::{
      System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, IPersistFile, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED,
        STGM_READ,
      },
      UI::Shell::{IShellLinkW, ShellLink, SLGP_RAWPATH},
    },
  };
  fn read_shortcut(path: &std::path::Path) -> (PathBuf, PathBuf, i32, PathBuf) {
    unsafe {
      CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
      let result = {
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
        let persist: IPersistFile = link.cast().unwrap();
        let filename: Vec<u16> = path.to_str().unwrap().encode_utf16().chain(Some(0)).collect();
        persist.Load(PCWSTR(filename.as_ptr()), STGM_READ).unwrap();
        let mut target = vec![0u16; 32768];
        let mut icon = vec![0u16; 32768];
        let mut work = vec![0u16; 32768];
        let mut index = -1;
        link.GetPath(&mut target, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32).unwrap();
        link.GetIconLocation(&mut icon, &mut index).unwrap();
        link.GetWorkingDirectory(&mut work).unwrap();
        let path = |buffer: &[u16]| {
          PathBuf::from(String::from_utf16(&buffer[..buffer.iter().position(|c| *c == 0).unwrap()]).unwrap())
        };
        (path(&target), path(&icon), index, path(&work))
      };
      CoUninitialize();
      result
    }
  }
  let f = Fixture::new();
  let menu = f._temp.path().join("Disposable Start Menu");
  fs::create_dir(&menu).unwrap();
  fs::write(menu.join("unrelated.txt"), "keep").unwrap();
  f.configure(|p| {
    p["runtime"]["shortcuts"] =
      json!([{"name":"PowerShell","executable":"probe.exe","icon":"probe.exe","terminal":true,"start-menu":true}]);
    p["runtime"]["values"]["start-menu-dir"] = menu.to_string_lossy().into_owned().into();
    p["runtime"]["values"]["start-menu-shortcuts"] = true.into();
  });
  for version in ["1.0.0", "2.0.0"] {
    f.update(version);
    f.good(&[]);
    let (target, icon, index, work) = read_shortcut(&menu.join("PowerShell.lnk"));
    assert_eq!(target, f.root.join("current/probe.exe"));
    assert_eq!(work, f.root.join("current"));
    assert_eq!(icon, target);
    assert_eq!(index, 0);
  }
  assert!(f.uninstall(&[]).status.success());
  assert!(!menu.join("PowerShell.lnk").exists());
  assert_eq!(fs::read_to_string(menu.join("unrelated.txt")).unwrap(), "keep");
}

#[test]
fn current_installs_updates_reuses_and_uninstalls_without_touching_path() {
  let f = Fixture::new();
  let executable = if cfg!(windows) { "probe.exe" } else { "probe" };
  fs::create_dir(f.payload.join("server")).unwrap();
  fs::rename(f.payload.join(executable), f.payload.join("server").join(executable)).unwrap();
  f.configure(|p| {
    p["runtime"]["commands"][0]["executable"] = format!("server/{executable}").into();
    p["runtime"]["shortcuts"] = json!([]);
  });
  f.good(&[]);
  let first = f.receipt()["active"].as_str().unwrap().to_owned();
  #[cfg(windows)]
  assert!(junction::exists(f.root.join("current")).unwrap());
  #[cfg(unix)]
  assert_eq!(fs::read_link(f.root.join("current")).unwrap(), f.root.join("app").join(&first));
  assert_eq!(
    fs::canonicalize(f.root.join("current")).unwrap(),
    fs::canonicalize(f.root.join("app").join(&first)).unwrap()
  );
  let check_commands = || {
    for location in [&f.root, &f.bin] {
      #[cfg(windows)]
      assert_eq!(
        fs::read_to_string(location.join("probe.shim")).unwrap(),
        format!(
          "path = \"{}\"\n",
          f.root.join("current").join("server").join(executable).display()
        )
      );
      #[cfg(unix)]
      assert_eq!(
        fs::read_link(location.join("probe")).unwrap(),
        f.root.join("current/server/probe")
      );
    }
  };
  check_commands();
  f.good(&[]);
  assert_eq!(f.receipt()["active"], first);
  f.update("2.0.0");
  f.good(&[]);
  let second = f.receipt()["active"].as_str().unwrap().to_owned();
  assert_ne!(first, second);
  assert!(f.root.join("app").join(&first).is_dir());
  assert_eq!(f.receipt()["previous"], first);
  assert_eq!(
    fs::canonicalize(f.root.join("current")).unwrap(),
    fs::canonicalize(f.root.join("app").join(second)).unwrap()
  );
  assert_eq!(f.receipt()["current"]["target"], f.receipt()["active"]);
  check_commands();
  f.update("3.0.0");
  f.good(&["--prune-old-versions"]);
  assert!(!f.root.join("app").join(first).exists());
  check_commands();
  assert!(Command::new(f.bin.join(executable))
    .arg("--help")
    .output()
    .unwrap()
    .status
    .success());
  assert!(!f.root.join("installer/current-old").exists());
  let result = f.uninstall(&[]);
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!f.root.exists());
}

#[test]
fn current_update_creates_a_missing_unowned_link_but_never_adopts_one() {
  let f = Fixture::new();
  f.good(&[]);
  // Reproduce a valid receipt with direct commands and no activation link.
  let mut receipt = f.receipt();
  receipt.as_object_mut().unwrap().remove("current");
  let build = f.root.join("app").join(receipt["active"].as_str().unwrap());
  for file in receipt["launchers"].as_array_mut().unwrap() {
    let path = PathBuf::from(file["path"].as_str().unwrap());
    #[cfg(windows)]
    if path.extension().unwrap() == "shim" {
      use sha2::{Digest, Sha256};
      let contents = format!("path = \"{}\"\n", build.join("probe.exe").display());
      fs::write(&path, &contents).unwrap();
      file["hash"] = format!("{:x}", Sha256::digest(contents)).into();
    }
    #[cfg(unix)]
    {
      fs::remove_file(&path).unwrap();
      std::os::unix::fs::symlink(build.join("probe"), &path).unwrap();
      file["link"] = build.join("probe").to_str().unwrap().into();
    }
  }
  let record = f.root.join("installer/installation.yaml");
  fs::write(&record, serde_saphyr::to_string(&receipt).unwrap()).unwrap();
  f.update("2.0.0");
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("Unowned current link"));
  assert_eq!(f.receipt(), receipt);
  assert!(!f.root.join("installer/pending.yaml").exists());
  #[cfg(windows)]
  fs::remove_dir(f.root.join("current")).unwrap();
  #[cfg(unix)]
  fs::remove_file(f.root.join("current")).unwrap();
  f.good(&[]);
  assert_eq!(f.receipt()["previous"], receipt["active"]);
  assert_eq!(f.receipt()["current"]["target"], f.receipt()["active"]);
  #[cfg(windows)]
  assert!(fs::read_to_string(f.bin.join("probe.shim"))
    .unwrap()
    .contains("current\\probe.exe"));
  #[cfg(unix)]
  assert_eq!(fs::read_link(f.bin.join("probe")).unwrap(), f.root.join("current/probe"));
  assert!(f.uninstall(&[]).status.success());
}

#[test]
fn current_command_name_collision_is_rejected_before_installation() {
  let f = Fixture::new();
  f.configure(|p| p["runtime"]["commands"][0]["name"] = "current".into());
  assert!(!f.run(&[]).status.success());
  assert!(!f.root.exists());
}

#[cfg(target_os = "macos")]
#[test]
fn current_gui_shortcut_keeps_the_bundle_path_across_upgrades() {
  let f = Fixture::new();
  fs::create_dir(f.payload.join("Probe.app")).unwrap();
  f.configure(|p| {
    p["runtime"]["shortcuts"] = json!([{"name":"Probe","executable":"Probe.app","terminal":false,"local":true}]);
  });
  for version in ["1.0.0", "2.0.0"] {
    f.update(version);
    f.good(&["--local-shortcuts"]);
    assert_eq!(
      fs::read_link(f.root.join("Probe.alias")).unwrap(),
      f.root.join("current/Probe.app")
    );
    assert!(f.root.join("Probe.alias").is_dir());
  }
  assert!(f.uninstall(&[]).status.success());
}

#[cfg(windows)]
#[test]
fn current_manual_selection_is_preserved_until_interactive_confirmation() {
  let f = Fixture::new();
  f.enable_current();
  f.good(&[]);
  let first = f.receipt()["active"].as_str().unwrap().to_owned();
  f.update("2.0.0");
  f.good(&[]);
  junction::delete(f.root.join("current")).unwrap();
  fs::remove_dir(f.root.join("current")).unwrap();
  junction::create(f.root.join("app").join(&first), f.root.join("current")).unwrap();
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("manual selection"));
  assert_eq!(
    fs::canonicalize(f.root.join("current")).unwrap(),
    fs::canonicalize(f.root.join("app").join(first)).unwrap()
  );
}

#[test]
fn current_rejects_unknown_directory_and_foreign_target_without_modification() {
  for foreign in [false, true] {
    let f = Fixture::new();
    f.good(&[]);
    #[cfg(windows)]
    fs::remove_dir(f.root.join("current")).unwrap();
    #[cfg(unix)]
    fs::remove_file(f.root.join("current")).unwrap();
    if foreign {
      #[cfg(windows)]
      junction::create(&f.payload, f.root.join("current")).unwrap();
      #[cfg(unix)]
      std::os::unix::fs::symlink(&f.payload, f.root.join("current")).unwrap();
    } else {
      fs::create_dir(f.root.join("current")).unwrap();
      fs::write(f.root.join("current/keep"), "preserve").unwrap();
    }
    let result = f.run(&[]);
    assert!(!result.status.success());
    assert!(f.payload.join(if cfg!(windows) { "probe.exe" } else { "probe" }).is_file());
    if !foreign {
      assert_eq!(fs::read_to_string(f.root.join("current/keep")).unwrap(), "preserve");
    }
  }
}

#[test]
fn current_recovers_interruption_before_publishing_the_staged_link() {
  let f = Fixture::new();
  f.good(&[]);
  let first = f.receipt()["active"].as_str().unwrap().to_owned();
  f.update("2.0.0");
  f.good(&[]);
  let receipt = f.receipt();
  let second = receipt["active"].as_str().unwrap();
  let management = f.root.join("installer");
  fs::write(management.join("pending.yaml"), serde_saphyr::to_string(&receipt).unwrap()).unwrap();
  fs::rename(f.root.join("current"), management.join("current-new")).unwrap();
  #[cfg(windows)]
  junction::create(f.root.join("app").join(&first), management.join("current-old")).unwrap();
  #[cfg(unix)]
  std::os::unix::fs::symlink(f.root.join("app").join(&first), f.root.join("current")).unwrap();
  fs::write(
    management.join("current-pending.yaml"),
    serde_saphyr::to_string(&json!({"name":"current","before":first,"after":second})).unwrap(),
  )
  .unwrap();
  f.good(&[]);
  assert_eq!(f.receipt()["active"], second);
  assert_eq!(
    fs::canonicalize(f.root.join("current")).unwrap(),
    fs::canonicalize(f.root.join("app").join(second)).unwrap()
  );
  assert!(!management.join("pending.yaml").exists());
  assert!(!management.join("current-pending.yaml").exists());
  assert!(!management.join("current-old").exists());
}

#[cfg(windows)]
#[test]
fn current_failed_validation_preserves_the_active_build_and_path_opt_out_is_available() {
  let f = Fixture::new();
  f.enable_current();
  f.configure(|value| {
    value["runtime"]["values"].as_object_mut().unwrap().remove("add-to-path");
    value["runtime"]["path"] = json!({"scope":"system","directory":"${install-dir}/current","position":{"before-command":"probe.exe","otherwise":"append"},"elevation":"when-needed"});
  });
  f.good(&["--set", "add-to-path=false"]);
  let active = f.receipt()["active"].clone();
  f.update("2.0.0");
  f.configure(|value| value["runtime"]["validation"]["expected-stdout"] = "wrong-version".into());
  let result = f.run(&["--set", "add-to-path=false"]);
  assert!(!result.status.success());
  assert_eq!(f.receipt()["active"], active);
  assert!(!f.root.join("installer/pending.yaml").exists());
}

#[cfg(windows)]
#[test]
fn current_configuration_allowlist_is_copied_forward_and_retained_on_uninstall() {
  let f = Fixture::new();
  f.enable_current();
  fs::write(f.payload.join("profile.ps1"), "original defaults").unwrap();
  f.configure(|value| value["runtime"]["preserve-files"] = json!(["profile.ps1"]));
  f.good(&[]);
  fs::write(f.root.join("current/profile.ps1"), "my custom profile").unwrap();
  f.update("2.0.0");
  f.good(&[]);
  assert_eq!(
    fs::read_to_string(f.root.join("current/profile.ps1")).unwrap(),
    "my custom profile"
  );
  let build = f.receipt()["active"].as_str().unwrap().to_owned();
  let preserved = f.root.join("app").join(&build).join("profile.ps1");
  let mut permissions = fs::metadata(&preserved).unwrap().permissions();
  let original_permissions = permissions.clone();
  permissions.set_readonly(true);
  fs::set_permissions(&preserved, permissions).unwrap();
  let result = f.uninstall(&[]);
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!f.root.join("current").exists());
  assert_eq!(
    fs::read_to_string(f.root.join("app").join(build).join("profile.ps1")).unwrap(),
    "my custom profile"
  );
  fs::set_permissions(preserved, original_permissions).unwrap();
}

#[cfg(windows)]
#[test]
fn current_post_activation_validation_failure_restores_receipts_and_allows_a_fixed_update() {
  let f = Fixture::new();
  f.enable_current();
  let cmd = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32/cmd.exe");
  fs::copy(cmd, f.payload.join("probe.exe")).unwrap();
  fs::write(f.payload.join("validate.cmd"), "@echo Verified\r\n").unwrap();
  f.configure(|value| {
    value["runtime"]["validation"]["arguments"] = json!(["/d", "/c", "validate.cmd"]);
    value["runtime"]["validation"]["expected-stdout"] = "Verified".into();
  });
  f.good(&[]);
  let first = f.receipt()["active"].clone();
  f.update("2.0.0");
  fs::write(
    f.payload.join("validate.cmd"),
    "@if /I \"%CD:~-7%\"==\"current\" (echo Incorrect) else (echo Verified)\r\n",
  )
  .unwrap();
  let result = f.run(&[]);
  assert!(!result.status.success(), "Expected validation through the junction to fail");
  assert!(String::from_utf8_lossy(&result.stderr).contains("Activation validation failed"));
  assert_eq!(f.receipt()["active"], first);
  assert!(!f.root.join("installer/pending.yaml").exists());
  assert!(!f.root.join("installer/current-pending.yaml").exists());
  let result = f.run(&["--validate"]);
  assert!(result.status.success());
  fs::write(f.payload.join("validate.cmd"), "@echo Verified\r\n").unwrap();
  f.good(&[]);
  assert_ne!(f.receipt()["active"], first);
}

#[cfg(windows)]
#[test]
fn current_validation_timeout_leaves_a_fresh_installation_uncreated() {
  let f = Fixture::new();
  f.enable_current();
  let cmd = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32/cmd.exe");
  fs::copy(cmd, f.payload.join("probe.exe")).unwrap();
  fs::write(f.payload.join("validate.cmd"), "@ping -n 6 127.0.0.1 >nul\r\n").unwrap();
  f.configure(|value| {
    value["runtime"]["validation"]["arguments"] = json!(["/d", "/c", "validate.cmd"]);
    value["runtime"]["validation"]["timeout-seconds"] = 1.into();
  });
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("124"));
  assert!(!f.root.exists());
}

#[cfg(windows)]
#[test]
fn current_retained_installer_can_reuse_its_own_running_executable() {
  let f = Fixture::new();
  f.enable_current();
  f.configure(|value| value["payload"] = f.payload.to_string_lossy().to_string().into());
  f.good(&[]);
  let result = Command::new(f.root.join("installer/installer.exe"))
    .arg("--non-interactive")
    .output()
    .unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!f.root.join("installer/pending.yaml").exists());
}

#[cfg(windows)]
#[test]
fn current_failed_first_activation_cleans_owned_state_and_allows_a_fresh_retry() {
  let f = Fixture::new();
  f.enable_current();
  fs::write(f.payload.join("application.json"), "bundled defaults").unwrap();
  let mut permissions = fs::metadata(f.payload.join("application.json")).unwrap().permissions();
  permissions.set_readonly(true);
  fs::set_permissions(f.payload.join("application.json"), permissions).unwrap();
  let cmd = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32/cmd.exe");
  fs::copy(cmd, f.payload.join("probe.exe")).unwrap();
  fs::write(
    f.payload.join("validate.cmd"),
    "@if /I \"%CD:~-7%\"==\"current\" (echo Incorrect) else (echo Verified)\r\n",
  )
  .unwrap();
  f.configure(|value| {
    value["runtime"]["preserve-files"] = json!(["APPLICATION.json"]);
    value["runtime"]["validation"]["arguments"] = json!(["/d", "/c", "validate.cmd"]);
    value["runtime"]["validation"]["expected-stdout"] = "Verified".into();
  });
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("Activation validation failed"));
  assert!(
    !f.root.exists(),
    "A failed first activation must not leave an unrecognized installation"
  );
  fs::write(f.payload.join("validate.cmd"), "@echo Verified\r\n").unwrap();
  f.good(&[]);
}

#[cfg(windows)]
#[test]
fn current_failed_first_activation_preserves_configuration_changed_by_the_application() {
  let f = Fixture::new();
  f.enable_current();
  fs::write(f.payload.join("application.json"), "bundled defaults").unwrap();
  let cmd = PathBuf::from(std::env::var("SystemRoot").unwrap()).join("System32/cmd.exe");
  fs::copy(cmd, f.payload.join("probe.exe")).unwrap();
  fs::write(
    f.payload.join("validate.cmd"),
    "@if /I \"%CD:~-7%\"==\"current\" (echo Changed>application.json & echo Incorrect) else (echo Verified)\r\n",
  )
  .unwrap();
  f.configure(|value| {
    value["runtime"]["preserve-files"] = json!(["application.json"]);
    value["runtime"]["validation"]["arguments"] = json!(["/d", "/c", "validate.cmd"]);
    value["runtime"]["validation"]["expected-stdout"] = "Verified".into();
  });
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert!(!f.root.join("current").exists());
  assert!(!f.root.join("installer/installation.yaml").exists());
  let build = fs::read_dir(f.root.join("app")).unwrap().next().unwrap().unwrap().path();
  assert_eq!(fs::read_to_string(build.join("application.json")).unwrap().trim(), "Changed");
  assert!(!build.join("probe.exe").exists());
}
#[test]
fn installation_root_accepts_a_precreated_empty_directory() {
  let f = Fixture::new();
  fs::create_dir(&f.root).unwrap();
  assert!(fs::read_dir(&f.root).unwrap().next().is_none());
  f.good(&[]);
  let first = f.receipt()["active"].clone();
  f.good(&[]);
  assert_eq!(f.receipt()["active"], first);
  f.update("2.0.0");
  f.good(&[]);
  assert_eq!(f.receipt()["previous"], first);
  let result = f.uninstall(&[]);
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!f.root.exists());
}

#[test]
fn installation_root_rejects_unowned_contents_including_hidden_files_and_empty_children() {
  for kind in ["hidden", "empty-child", "invalid-receipt"] {
    let f = Fixture::new();
    fs::create_dir(&f.root).unwrap();
    let retained = match kind {
      "hidden" => {
        let path = f.root.join(".keep");
        fs::write(&path, "preserve").unwrap();
        path
      }
      "empty-child" => {
        let path = f.root.join("empty child");
        fs::create_dir(&path).unwrap();
        path
      }
      _ => {
        let path = f.root.join("installer/installation.yaml");
        fs::create_dir(path.parent().unwrap()).unwrap();
        fs::write(&path, "invalid receipt").unwrap();
        path
      }
    };
    let result = f.run(&[]);
    assert!(!result.status.success(), "{kind}");
    assert!(String::from_utf8_lossy(&result.stderr).contains("no valid installation.yaml receipt"));
    assert!(retained.exists());
    assert!(!f.root.join("app").exists());
    assert!(!f.bin.exists());
    if kind == "hidden" {
      assert_eq!(fs::read_to_string(retained).unwrap(), "preserve");
    } else if kind == "invalid-receipt" {
      assert_eq!(fs::read_to_string(retained).unwrap(), "invalid receipt");
    } else {
      assert!(fs::read_dir(retained).unwrap().next().is_none());
    }
  }
}

#[test]
fn installation_root_rejects_a_regular_file_without_mutation() {
  let f = Fixture::new();
  fs::write(&f.root, "preserve").unwrap();
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert_eq!(fs::read_to_string(&f.root).unwrap(), "preserve");
  assert!(!f.bin.exists());
}

#[test]
fn install_repeat_update_prune_and_uninstall_preserve_settings() {
  let f = Fixture::new();
  let settings = f._temp.path().join("settings");
  fs::create_dir(&settings).unwrap();
  fs::write(settings.join("user.yaml"), "keep").unwrap();
  f.good(&[]);
  let first = f.receipt()["active"].clone();
  f.good(&[]);
  assert_eq!(f.receipt()["previous"], Value::Null);
  f.update("2.0.0");
  f.good(&[]);
  assert_eq!(f.receipt()["previous"], first);
  let second = f.receipt()["active"].clone();
  f.update("3.0.0");
  f.good(&["--prune-old-versions"]);
  assert_eq!(f.receipt()["previous"], second);
  assert_eq!(f.receipt()["builds"].as_object().unwrap().len(), 2);
  let command = f.root.join(if cfg!(windows) { "probe.exe" } else { "probe" });
  assert!(Command::new(command).arg("--help").output().unwrap().status.success());
  let result = f.uninstall(&[]);
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!f.root.exists());
  assert!(settings.join("user.yaml").exists());
}

#[test]
fn terminal_preferences_leave_validation_and_unattended_streams_plain() {
  let fixture = Fixture::new();
  let presentation = [
    "--terminal-title",
    "Example Setup",
    "--terminal-size",
    "100x30",
    "--terminal-font-size",
    "20",
    "--terminal-icon",
    "unavailable icon.ico",
  ];
  let mut validate = vec!["--validate"];
  validate.extend(presentation);
  let result = fixture.run(&validate);
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!fixture.root.exists());
  assert!(!result.stdout.contains(&0x1b) && !result.stderr.contains(&0x1b));
  let result = fixture.run(&presentation);
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!result.stdout.contains(&0x1b) && !result.stderr.contains(&0x1b));
  let receipt = fixture.receipt();
  assert!(!receipt["values"].to_string().contains("terminal-"));
  let result = fixture.uninstall(&presentation);
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!fixture.root.exists());
}
#[test]
fn validate_and_bad_inputs_do_not_install() {
  let f = Fixture::new();
  f.good(&["--validate"]);
  assert!(!f.root.exists());
  for args in [
    &["--set", "unknown=x"][..],
    &["--set", "prune-old-versions=maybe"],
    &["--rollback"],
    &["--interactive"],
  ] {
    assert!(!f.run(args).status.success());
    assert!(!f.root.exists());
  }
}
#[cfg(windows)]
#[test]
fn retained_uninstaller_launched_through_junction_removes_owned_files() {
  let f = Fixture::new();
  f.good(&[]);
  let alias = f._temp.path().join("junction alias");
  let linked = Command::new("cmd.exe")
    .args(["/d", "/c", "mklink", "/J"])
    .arg(&alias)
    .arg(&f.root)
    .output()
    .unwrap();
  assert!(linked.status.success(), "{linked:?}");
  // Windows may report current_exe with the invocation's junction spelling,
  // while the installer canonicalizes its root. Both identify the same file.
  let result = Command::new(alias.join("installer/installer.exe"))
    .arg("uninstall")
    .arg("--non-interactive")
    .output()
    .unwrap();
  fs::remove_dir(&alias).unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!f.root.exists());
  assert!(!f.bin.join("probe.exe").exists());
}
#[test]
fn modified_owned_files_and_unowned_commands_are_protected() {
  let f = Fixture::new();
  fs::create_dir(&f.bin).unwrap();
  let launcher = f.bin.join(if cfg!(windows) { "probe.exe" } else { "probe" });
  fs::write(&launcher, "unowned").unwrap();
  assert!(!f.run(&[]).status.success());
  assert!(!f.root.exists());
  assert_eq!(fs::read_to_string(&launcher).unwrap(), "unowned");
  fs::remove_file(launcher).unwrap();
  f.good(&[]);
  let active = f.receipt()["active"].as_str().unwrap().to_string();
  let executable = f
    .root
    .join("app")
    .join(active)
    .join(if cfg!(windows) { "probe.exe" } else { "probe" });
  fs::write(&executable, "modified").unwrap();
  assert!(!f.run(&[]).status.success());
  assert!(!f.uninstall(&[]).status.success());
  assert!(f.root.join("installer/installation.yaml").exists());
}
#[test]
fn uninstall_removes_settings_only_when_requested() {
  let f = Fixture::new();
  f.good(&[]);
  let settings = f._temp.path().join("settings");
  fs::create_dir(&settings).unwrap();
  fs::write(settings.join("preferences"), "remove").unwrap();
  let result = f.uninstall(&["--remove-settings"]);
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!settings.exists());
}
#[test]
fn zip_payload_preserves_permissions_and_refuses_traversal() {
  use std::io::Write;
  let f = Fixture::new();
  let archive = f._temp.path().join("payload.zip");
  let exe = if cfg!(windows) { "probe.exe" } else { "probe" };
  let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
  zip
    .start_file(exe, zip::write::SimpleFileOptions::default().unix_permissions(0o755))
    .unwrap();
  zip.write_all(&fs::read(f.payload.join(exe)).unwrap()).unwrap();
  zip.finish().unwrap();
  let mut package: Value = serde_saphyr::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
  package["payload"] = "payload.zip".into();
  fs::write(&f.config, serde_saphyr::to_string(&package).unwrap()).unwrap();
  let output = f._temp.path().join("zip-delivery");
  f.good(&["package", "--output", output.to_str().unwrap()]);
  assert_eq!(fs::read(output.join("payload.zip")).unwrap(), fs::read(&archive).unwrap());
  f.good(&[]);
  assert!(f.uninstall(&[]).status.success());
  let mut zip = zip::ZipWriter::new(fs::File::create(&archive).unwrap());
  zip.start_file("../escape", zip::write::SimpleFileOptions::default()).unwrap();
  zip.write_all(b"bad").unwrap();
  zip.finish().unwrap();
  assert!(!f.run(&[]).status.success());
  let invalid_output = f._temp.path().join("invalid-zip-delivery");
  assert!(!f
    .run(&["package", "--output", invalid_output.to_str().unwrap()])
    .status
    .success());
  assert!(!invalid_output.exists());
  assert!(!f._temp.path().join("escape").exists());
  // Mutating the source archive never changes the completed independent package.
  let artifact = output.join(if cfg!(windows) {
    "probe-setup-v1.0.0.exe"
  } else {
    "probe-setup-v1.0.0"
  });
  let result = Command::new(artifact).arg("--validate").output().unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
}
#[test]
fn current_local_and_external_shortcuts_are_independent() {
  let f = Fixture::new();
  let desktop = f._temp.path().join("desktop");
  let arg = format!("desktop-dir={}", desktop.display());
  f.good(&["--local-shortcuts", "--desktop-shortcuts", "--set", &arg]);
  let extension = if cfg!(windows) {
    "lnk"
  } else if cfg!(target_os = "macos") {
    "command"
  } else {
    "desktop"
  };
  assert!(f.root.join(format!("Probe.{extension}")).exists());
  assert!(desktop.join(format!("Probe.{extension}")).exists());
  #[cfg(unix)]
  for location in [&f.root, &desktop] {
    let shortcut = fs::read_to_string(location.join(format!("Probe.{extension}"))).unwrap();
    assert!(shortcut.contains(f.root.join("current/probe").to_str().unwrap()));
  }
  assert!(f.uninstall(&[]).status.success());
  assert!(!desktop.join(format!("Probe.{extension}")).exists());
}
#[test]
fn payload_links_are_rejected() {
  let f = Fixture::new();
  let link = f.payload.join("redirect");
  #[cfg(windows)]
  {
    if std::os::windows::fs::symlink_file(&f.config, &link).is_err() {
      return;
    }
  }
  #[cfg(unix)]
  std::os::unix::fs::symlink(&f.config, &link).unwrap();
  assert!(!f.run(&[]).status.success());
  assert!(!f.root.exists());
}
#[test]
fn retained_engine_uninstalls_without_original_package() {
  let f = Fixture::new();
  f.good(&[]);
  fs::remove_file(&f.config).unwrap();
  fs::remove_dir_all(&f.payload).unwrap();
  let engine = f.root.join("installer").join(if cfg!(windows) {
    "installer.exe"
  } else {
    "installer"
  });
  let output = Command::new(engine).args(["uninstall", "--non-interactive"]).output().unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert!(!f.root.exists());
}

#[test]
fn inputs_require_values_and_follow_explicit_precedence() {
  let f = Fixture::new();
  let mut package: Value = serde_saphyr::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
  package["runtime"]["inputs"] = json!({"channel":{"type":"choice","required":true,"choices":["stable","preview"]}});
  fs::write(&f.config, serde_saphyr::to_string(&package).unwrap()).unwrap();
  assert!(!f.run(&[]).status.success());
  assert!(!f.root.exists());
  package["runtime"]["defaults"] = json!({"common":{"channel":"preview"}});
  package["runtime"]["profiles"] = json!({"test":{"values":{"channel":"stable"}}});
  package["runtime"]["values"]["channel"] = "preview".into();
  fs::write(&f.config, serde_saphyr::to_string(&package).unwrap()).unwrap();
  f.good(&["--profile", "test"]);
  assert_eq!(f.receipt()["values"]["channel"], "preview");
  f.good(&["--profile", "test", "--set", "channel=stable"]);
  assert_eq!(f.receipt()["values"]["channel"], "stable");
}

#[test]
fn package_snapshot_runs_after_source_is_removed() {
  let f = Fixture::new();
  let output = f._temp.path().join("delivery");
  f.good(&["package", "--output", output.to_str().unwrap()]);
  let source: Value = serde_saphyr::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
  let shipped: Value =
    serde_saphyr::from_str(&fs::read_to_string(output.join("probe-setup-v1.0.0.yaml")).unwrap()).unwrap();
  // Serialization makes omitted defaults explicit, but preserves every supplied
  // runtime field under the same mapping.
  for key in ["commands", "values", "settings"] {
    assert_eq!(shipped["runtime"][key], source["runtime"][key]);
  }
  for (key, value) in source["runtime"]["shortcuts"][0].as_object().unwrap() {
    assert_eq!(&shipped["runtime"]["shortcuts"][0][key], value);
  }
  assert!(shipped.get("build-steps").is_none());
  assert!(shipped.get("commands").is_none());
  fs::remove_dir_all(&f.payload).unwrap();
  fs::remove_file(&f.config).unwrap();
  let engine = output.join(if cfg!(windows) {
    "probe-setup-v1.0.0.exe"
  } else {
    "probe-setup-v1.0.0"
  });
  let result = Command::new(&engine)
    .arg("--non-interactive")
    .current_dir(f._temp.path())
    .output()
    .unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(f.root.join("installer/installation.yaml").exists());
}

#[test]
fn current_modified_older_build_is_retained_by_pruning() {
  let f = Fixture::new();
  f.good(&[]);
  let first = f.receipt()["active"].as_str().unwrap().to_string();
  f.update("2.0.0");
  f.good(&[]);
  fs::write(
    f.root
      .join("app")
      .join(&first)
      .join(if cfg!(windows) { "probe.exe" } else { "probe" }),
    "modified",
  )
  .unwrap();
  f.update("3.0.0");
  f.good(&["--prune-old-versions"]);
  assert!(f.receipt()["builds"].get(&first).is_some());
}

#[test]
fn previous_formats_and_migration_flags_are_rejected_without_mutation() {
  let f = Fixture::new();
  fs::create_dir(&f.root).unwrap();
  fs::create_dir(&f.bin).unwrap();
  let receipt = f.root.join(".dotask-install.json");
  let old = r#"{"Schema":1,"AppId":"probe","ActiveDirectory":"old-build"}"#;
  fs::write(&receipt, old).unwrap();
  let launcher = f.bin.join(if cfg!(windows) { "probe.exe" } else { "probe" });
  fs::write(&launcher, "previous launcher").unwrap();
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("Choose a fresh install-dir"));
  let result = f.run(&["--migrate-legacy"]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("Unknown argument"));
  let result = f.uninstall(&[]);
  assert!(!result.status.success());
  assert_eq!(fs::read_to_string(&receipt).unwrap(), old);
  assert_eq!(fs::read_to_string(&launcher).unwrap(), "previous launcher");
  assert_eq!(fs::read_dir(&f.root).unwrap().count(), 1);
}

#[test]
fn yaml_shortcut_permissions_cannot_be_overridden() {
  let f = Fixture::new();
  let mut package: Value = serde_saphyr::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
  package["runtime"]["shortcuts"] = json!([]);
  fs::write(&f.config, serde_saphyr::to_string(&package).unwrap()).unwrap();
  assert!(!f.run(&["--desktop-shortcuts"]).status.success());
  assert!(!f.root.exists());
}

#[test]
fn empty_payload_directories_survive_packaging_and_installation() {
  let f = Fixture::new();
  fs::create_dir(f.payload.join("empty working directory")).unwrap();
  f.good(&[]);
  let build = f.receipt()["active"].as_str().unwrap().to_string();
  assert!(f.root.join("app").join(build).join("empty working directory").is_dir());
  assert!(f.uninstall(&[]).status.success());
}

#[cfg(windows)]
#[test]
fn pruning_retains_locked_old_build_without_partial_deletion() {
  use std::os::windows::fs::OpenOptionsExt;
  let f = Fixture::new();
  fs::write(f.payload.join("a-file.txt"), "must survive").unwrap();
  f.good(&[]);
  let first = f.receipt()["active"].as_str().unwrap().to_string();
  let directory = f.root.join("app").join(&first);
  let held = fs::OpenOptions::new()
    .read(true)
    .share_mode(1)
    .open(directory.join("probe.exe"))
    .unwrap();
  f.update("2.0.0");
  f.good(&[]);
  f.update("3.0.0");
  f.good(&["--prune-old-versions"]);
  assert!(directory.join("a-file.txt").exists());
  assert!(f.receipt()["builds"].get(&first).is_some());
  drop(held);
  assert!(f.uninstall(&[]).status.success());
}

#[cfg(windows)]
#[test]
fn current_update_keeps_in_use_shim_and_sidecar_unchanged() {
  use std::os::windows::fs::OpenOptionsExt;
  let f = Fixture::new();
  f.good(&[]);
  let before = fs::read_to_string(f.bin.join("probe.shim")).unwrap();
  let sidecar = fs::OpenOptions::new()
    .read(true)
    .share_mode(1)
    .open(f.bin.join("probe.shim"))
    .unwrap();
  let held = fs::OpenOptions::new()
    .read(true)
    .share_mode(1)
    .open(f.bin.join("probe.exe"))
    .unwrap();
  f.update("2.0.0");
  f.good(&[]);
  assert_eq!(before, fs::read_to_string(f.bin.join("probe.shim")).unwrap());
  drop(sidecar);
  drop(held);
  assert!(f.uninstall(&[]).status.success());
}

#[test]
fn root_only_install_and_parent_command_directory_preserve_unowned_files() {
  for additional in [false, true] {
    let f = Fixture::new();
    let mut package: Value = serde_saphyr::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
    package["runtime"]["values"]["additional-command"] = additional.into();
    package["runtime"]["values"].as_object_mut().unwrap().remove("bin-dir");
    fs::write(&f.config, serde_saphyr::to_string(&package).unwrap()).unwrap();
    let unrelated = f._temp.path().join("another application.exe");
    fs::write(&unrelated, "keep").unwrap();
    f.good(&[]);
    let name = if cfg!(windows) { "probe.exe" } else { "probe" };
    assert!(f.root.join(name).exists());
    assert_eq!(f._temp.path().join(name).exists(), additional);
    assert_eq!(f.receipt()["values"]["additional-command"], additional);
    f.good(&[]);
    f.update("2.0.0");
    f.good(&[]);
    assert!(Command::new(f.root.join(name)).arg("--help").output().unwrap().status.success());
    assert!(f.uninstall(&[]).status.success());
    assert!(!f.root.exists());
    assert!(!f._temp.path().join(name).exists());
    assert_eq!(fs::read_to_string(unrelated).unwrap(), "keep");
  }
}

#[test]
fn default_interaction_requires_terminal_and_yaml_can_select_unattended() {
  let f = Fixture::new();
  let output = Command::new(env!("CARGO_BIN_EXE_doinstall"))
    .args(["--config", f.config.to_str().unwrap()])
    .output()
    .unwrap();
  assert!(!output.status.success());
  assert!(String::from_utf8_lossy(&output.stderr).contains("--non-interactive"));
  assert!(!f.root.exists());
  let mut package: Value = serde_saphyr::from_str(&fs::read_to_string(&f.config).unwrap()).unwrap();
  package["runtime"]["interactive"] = false.into();
  fs::write(&f.config, serde_saphyr::to_string(&package).unwrap()).unwrap();
  let output = Command::new(env!("CARGO_BIN_EXE_doinstall"))
    .args(["--config", f.config.to_str().unwrap()])
    .output()
    .unwrap();
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert!(f.root.exists());
  assert!(f.uninstall(&[]).status.success());
}

#[test]
fn updating_can_move_disable_and_enable_an_owned_additional_command() {
  let f = Fixture::new();
  f.good(&[]);
  let first = f.receipt()["active"].clone();
  let receipt_path = f.root.join("installer/installation.yaml");
  let mut receipt = f.receipt();
  // Reproduce a current-schema receipt from before the optional command input.
  // Ownership comes from launcher inventory, not that preference's presence.
  receipt["values"].as_object_mut().unwrap().remove("additional-command");
  fs::write(&receipt_path, serde_saphyr::to_string(&receipt).unwrap()).unwrap();
  let name = if cfg!(windows) { "probe.exe" } else { "probe" };
  let parent = f._temp.path();
  fs::write(f.bin.join("user-owned.txt"), "keep").unwrap();
  f.good(&["--bin-dir", parent.to_str().unwrap()]);
  assert!(!f.bin.join(name).exists());
  assert!(parent.join(name).exists());
  assert_eq!(fs::read_to_string(f.bin.join("user-owned.txt")).unwrap(), "keep");
  assert_eq!(f.receipt()["active"], first);
  f.good(&["--set", "additional-command=false"]);
  assert!(!parent.join(name).exists());
  assert!(f.root.join(name).exists());
  f.good(&[]);
  assert!(f.bin.join(name).exists());
  assert!(f.uninstall(&[]).status.success());
}

#[test]
fn moving_additional_command_refuses_unowned_or_modified_launchers_before_mutation() {
  let f = Fixture::new();
  f.good(&[]);
  let before = fs::read(f.root.join("installer/installation.yaml")).unwrap();
  let name = if cfg!(windows) { "probe.exe" } else { "probe" };
  let destination = f._temp.path().join(name);
  fs::write(&destination, "unowned").unwrap();
  assert!(!f.run(&["--bin-dir", f._temp.path().to_str().unwrap()]).status.success());
  assert_eq!(fs::read(f.root.join("installer/installation.yaml")).unwrap(), before);
  assert_eq!(fs::read_to_string(&destination).unwrap(), "unowned");
  assert!(f.bin.join(name).exists());
  fs::remove_file(&destination).unwrap();
  fs::write(f.bin.join(name), "modified").unwrap();
  assert!(!f.run(&["--bin-dir", f._temp.path().to_str().unwrap()]).status.success());
  assert!(!destination.exists());
  assert_eq!(fs::read(f.root.join("installer/installation.yaml")).unwrap(), before);
}

#[cfg(windows)]
#[test]
fn interrupted_command_move_requires_same_destinations_and_recovers() {
  use std::os::windows::fs::OpenOptionsExt;
  let f = Fixture::new();
  f.good(&[]);
  let held = fs::OpenOptions::new()
    .read(true)
    .share_mode(1)
    .open(f.bin.join("probe.exe"))
    .unwrap();
  let parent = f._temp.path().to_str().unwrap();
  assert!(!f.run(&["--bin-dir", parent]).status.success());
  assert!(f.root.join("installer/pending.yaml").exists());
  let changed = f.run(&["--set", "additional-command=false"]);
  assert!(!changed.status.success());
  assert!(String::from_utf8_lossy(&changed.stderr).contains("original package and locations"));
  drop(held);
  f.good(&["--bin-dir", parent]);
  assert!(!f.root.join("installer/pending.yaml").exists());
  assert!(!f.bin.join("probe.exe").exists());
  assert!(f._temp.path().join("probe.exe").exists());
  assert!(f.uninstall(&[]).status.success());
}

#[cfg(windows)]
#[test]
fn named_start_menu_shortcuts_can_move_between_flat_and_owned_nested_folders() {
  let f = Fixture::new();
  let menu = f._temp.path().join("Start Menu 日本語");
  f.configure(|p| {
    p["runtime"]["shortcuts"] = json!([{"name":"${shortcut-name}","executable":"probe.exe","start-menu":true}]);
    p["runtime"]["values"]["start-menu-dir"] = menu.to_string_lossy().into_owned().into();
    p["runtime"]["values"]["start-menu-shortcuts"] = true.into();
  });
  let custom = "Build Tools 日本語";
  f.good(&["--shortcut-name", custom]);
  assert!(menu.join(format!("{custom}.lnk")).exists());
  f.good(&["--shortcut-name", custom, "--start-menu-nested"]);
  assert!(!menu.join(format!("{custom}.lnk")).exists());
  assert!(menu.join(custom).join(format!("{custom}.lnk")).exists());
  f.good(&["--shortcut-name", "Renamed", "--start-menu-nested"]);
  assert!(!menu.join(custom).exists());
  assert!(menu.join("Renamed/Renamed.lnk").exists());
  fs::write(menu.join("Renamed/user-owned.txt"), "keep").unwrap();
  assert!(f.uninstall(&[]).status.success());
  assert!(!menu.join("Renamed/Renamed.lnk").exists());
  assert!(menu.join("Renamed/user-owned.txt").exists());
}

#[cfg(windows)]
#[test]
fn uninstall_removes_only_installer_created_empty_shortcut_folders() {
  for existing in [false, true] {
    let f = Fixture::new();
    let menu = f._temp.path().join("menu");
    let directory = menu.join("Probe");
    if existing {
      fs::create_dir_all(&directory).unwrap();
    }
    f.configure(|p| {
      p["runtime"]["shortcuts"] = json!([{"name":"${shortcut-name}","executable":"probe.exe","start-menu":true}]);
      p["runtime"]["values"]["start-menu-dir"] = menu.to_string_lossy().into_owned().into();
      p["runtime"]["values"]["start-menu-shortcuts"] = true.into();
      p["runtime"]["values"]["start-menu-nested"] = true.into();
    });
    f.good(&[]);
    assert!(directory.join("Probe.lnk").exists());
    assert!(f.uninstall(&[]).status.success());
    assert_eq!(directory.exists(), existing);
    assert!(menu.exists());
  }
}

#[test]
fn named_package_and_installed_build_use_the_app_version_and_optional_revision() {
  for commit in [None, Some("abcdef71234567890123456789012345678901234")] {
    let f = Fixture::new();
    f.configure(|p| {
      p["application"]["version"] = "2.7.3-rc.1+build.5".into();
      p["application"]["build"] = json!({"stamp":"26279-0612","commit":commit,"dirty":false});
    });
    let packages = f._temp.path().join("packages");
    let result = f._temp.path().join("result.json");
    f.good(&[
      "package",
      "--output-parent",
      packages.to_str().unwrap(),
      "--result-file",
      result.to_str().unwrap(),
    ]);
    let result: Value = serde_json::from_str(&fs::read_to_string(&result).unwrap()).unwrap();
    let artifact = PathBuf::from(result["FilePath"].as_str().unwrap());
    let suffix = if commit.is_some() { "-abcdef7" } else { "" };
    let identity = format!("2.7.3-rc.1+build.5-26279-0612{suffix}");
    assert_eq!(
      artifact.parent().unwrap().file_name().unwrap(),
      format!("probe-{identity}").as_str()
    );
    let install = Command::new(&artifact).arg("--non-interactive").output().unwrap();
    assert!(install.status.success(), "{}", String::from_utf8_lossy(&install.stderr));
    assert_eq!(f.receipt()["active"], identity);
    assert!(f.root.join("app").join(identity).is_dir());
    f.good(&["package", "--output-parent", packages.to_str().unwrap()]);
    assert_eq!(fs::read_dir(&packages).unwrap().count(), 1);
    assert!(f.uninstall(&[]).status.success());
  }
}

#[test]
fn named_identity_collision_refuses_changed_contents_and_preserves_existing_build() {
  let f = Fixture::new();
  f.configure(|p| p["application"]["build"] = json!({"stamp":"26279-0612"}));
  let packages = f._temp.path().join("packages");
  f.good(&["package", "--output-parent", packages.to_str().unwrap()]);
  f.good(&[]);
  let before = fs::read(f.root.join("installer/installation.yaml")).unwrap();
  fs::write(f.payload.join("changed.txt"), "different payload").unwrap();
  assert!(!f
    .run(&["package", "--output-parent", packages.to_str().unwrap()])
    .status
    .success());
  let result = f.run(&[]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("different contents"));
  assert_eq!(fs::read(f.root.join("installer/installation.yaml")).unwrap(), before);
  assert!(!f.root.join("installer/pending.yaml").exists());
}

#[test]
fn arbitrary_version_text_is_preserved_and_unsafe_path_characters_are_encoded() {
  let f = Fixture::new();
  f.configure(|p| {
    p["application"]["version"] = "Release 2026/10:preview".into();
    p["application"]["build"] = json!({"stamp":"26279-0612"});
  });
  f.good(&[]);
  let identity = f.receipt()["active"].as_str().unwrap().to_string();
  assert_eq!(identity, "Release%202026%2F10%3Apreview-26279-0612");
  let snapshot: Value =
    serde_saphyr::from_str(&fs::read_to_string(f.root.join("app").join(identity).join("installer.yaml")).unwrap())
      .unwrap();
  assert_eq!(snapshot["application"]["version"], "Release 2026/10:preview");
  assert!(f.uninstall(&[]).status.success());
}

#[test]
fn installer_rejects_build_commands_and_source_only_sections() {
  let f = Fixture::new();
  for args in [&["package"][..], &["__config"], &["--output", "unused"]] {
    let result = Command::new(env!("CARGO_BIN_EXE_doinstall"))
      .arg("--config")
      .arg(&f.config)
      .args(args)
      .output()
      .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Unknown argument"));
    assert!(!f.root.exists());
  }
  f.configure(|p| p["build-steps"] = json!([{ "run": "build" }]));
  let result = f.run(&["--validate"]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("build-steps"));
  assert!(!f.root.exists());
}

#[test]
fn runtime_fields_at_root_are_rejected_before_installing() {
  let f = Fixture::new();
  f.configure(|p| p["interactive"] = false.into());
  let result = f.run(&["--validate"]);
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("interactive"));
  assert!(!f.root.exists());
}

#[test]
fn builder_resolves_relative_paths_and_reports_an_absolute_artifact() {
  let f = Fixture::new();
  let executable = if cfg!(windows) {
    "installer-source.exe"
  } else {
    "installer-source"
  };
  fs::copy(env!("CARGO_BIN_EXE_doinstall"), f._temp.path().join(executable)).unwrap();
  let result = Command::new(env!("CARGO_BIN_EXE_doinstall-builder"))
    .current_dir(f._temp.path())
    .args([
      "--installer",
      executable,
      "--config",
      "probe.yaml",
      "--output",
      "delivery",
      "--result-file",
      "result.json",
    ])
    .output()
    .unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  let report: Value = serde_json::from_slice(&fs::read(f._temp.path().join("result.json")).unwrap()).unwrap();
  let artifact = PathBuf::from(report["FilePath"].as_str().unwrap());
  assert!(artifact.is_absolute() && artifact.is_file());
  let result = Command::new(artifact)
    .args(["--non-interactive", "--validate"])
    .output()
    .unwrap();
  assert!(result.status.success(), "{}", String::from_utf8_lossy(&result.stderr));
  assert!(!f.root.exists());
}

#[test]
fn builder_refuses_result_paths_that_mutate_inputs_or_packages() {
  let f = Fixture::new();
  let before = fs::read(&f.config).unwrap();
  let output = f._temp.path().join("delivery");
  for result in [
    f.config.clone(),
    f.payload.join("report.json"),
    output.join("installer.yaml"),
    f._temp.path().join("missing/report.json"),
  ] {
    let result = f.run(&[
      "package",
      "--output",
      output.to_str().unwrap(),
      "--result-file",
      result.to_str().unwrap(),
    ]);
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("Result file"));
    assert!(!output.exists());
    assert_eq!(fs::read(&f.config).unwrap(), before);
    assert!(!f.payload.join("report.json").exists());
  }
  f.configure(|p| p["application"]["build"] = json!({"stamp":"26279-0612"}));
  let named = output.join("probe-1.0.0-26279-0612/probe-setup-v1.0.0.yaml");
  let result = f.run(&[
    "package",
    "--output-parent",
    output.to_str().unwrap(),
    "--result-file",
    named.to_str().unwrap(),
  ]);
  assert!(!result.status.success());
  assert!(!output.exists());
  f.good(&["package", "--output-parent", output.to_str().unwrap()]);
  let before = fs::read(&named).unwrap();
  let result = f.run(&[
    "package",
    "--output-parent",
    output.to_str().unwrap(),
    "--result-file",
    named.to_str().unwrap(),
  ]);
  assert!(!result.status.success());
  assert_eq!(fs::read(&named).unwrap(), before);
}

#[test]
fn ambiguous_cli_arguments_fail_before_installation() {
  let f = Fixture::new();
  for args in [
    vec!["install", "uninstall"],
    vec!["uninstall", "install"],
    vec!["--config", "--validate"],
    vec!["--profile", "one", "--profile", "two"],
    vec!["--set", "=value"],
    vec!["--set", "additional-command=false", "--additional-command"],
    vec!["--additional-command", "--set", "additional-command=false"],
  ] {
    let result = f.run(&args);
    assert!(!result.status.success(), "Accepted {args:?}");
    assert!(!f.root.exists());
  }
  let result = Command::new(env!("CARGO_BIN_EXE_doinstall-builder"))
    .args(["--installer", "--config", "unused.yaml"])
    .output()
    .unwrap();
  assert!(!result.status.success());
  assert!(String::from_utf8_lossy(&result.stderr).contains("--installer requires a value"));
}

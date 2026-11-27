//! Online recipes are packaged and validated offline. No test writes real PATH.
#![cfg(windows)]
mod support;
use serde_json::{json, Value};
use std::{
  fs,
  path::{Path, PathBuf},
  process::{Command, Output},
};

fn recipe(directory: &Path) -> PathBuf {
  let config = directory.join("installer.yaml");
  let value = json!({"schema":1,"application":{"id":"online-probe","name":"Online Probe"},"platform":"windows","architecture":"x64",
    "packaging":{"installer-name":"runtime.exe","launcher-name":"probe-setup.exe"},
    "source":{"kind":"github-release","repository":"owner/application","release":"latest-stable","version":{"from":"tag","strip-prefix":"v"},"asset":"App-${version}-win-${architecture}.zip","archive":"zip","checksum":{"algorithm":"sha256","from":"asset-digest","fallback":{"asset":"hashes.sha256","format":"sha256sum"}}},
    "runtime":{"interactive":false,"commands":[{"name":"probe","executable":"probe.exe"}],"activation":{"kind":"current","name":"current","link":"junction","on-manual-change":"prompt"},"path":{"scope":"system","directory":"${install-dir}/current","position":{"before-command":"probe.exe","otherwise":"append"},"elevation":"when-needed"}}
  });
  fs::write(&config, serde_saphyr::to_string(&value).unwrap()).unwrap();
  config
}
fn runtime(config: &Path, args: &[&str]) -> Output {
  Command::new(env!("CARGO_BIN_EXE_doinstall"))
    .arg("--config")
    .arg(config)
    .args(args)
    .output()
    .unwrap()
}

#[cfg(windows)]
#[test]
fn online_recipe_validation_is_offline_and_rejects_conflicting_or_unknown_policies() {
  let temp = support::temporary();
  let config = recipe(temp.path());
  let output = runtime(&config, &["--validate"]);
  assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
  assert!(String::from_utf8_lossy(&output.stdout).contains("Valid online installer recipe"));
  let original: Value = serde_saphyr::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
  for change in 0..5 {
    let mut value = original.clone();
    match change {
      0 => value["payload"] = "also-a-payload".into(),
      1 => value["runtime"]["values"] = json!({"add-to-path":true}),
      2 => value["source"]["checksum"]["algorithm"] = "md5".into(),
      3 => value["runtime"]["activation"]["on-manual-change"] = "silently-overwrite".into(),
      _ => value["runtime"]["path"]["position"]["before-path-containing"] = "".into(),
    }
    fs::write(&config, serde_saphyr::to_string(&value).unwrap()).unwrap();
    assert!(!runtime(&config, &["--validate"]).status.success());
  }
}

#[cfg(windows)]
#[test]
fn online_nonempty_unowned_root_fails_before_any_network_download() {
  let temp = support::temporary();
  let config = recipe(temp.path());
  let root = temp.path().join("unowned");
  fs::create_dir(&root).unwrap();
  fs::write(root.join("keep.txt"), "preserve").unwrap();
  let output = runtime(
    &config,
    &[
      "--non-interactive",
      "--install-dir",
      root.to_str().unwrap(),
      "--set",
      "add-to-path=false",
    ],
  );
  assert!(!output.status.success());
  assert!(String::from_utf8_lossy(&output.stderr).contains("no valid installation.yaml receipt"));
  assert_eq!(fs::read_to_string(root.join("keep.txt")).unwrap(), "preserve");
  assert!(!root.join("app").exists());
}

#[cfg(windows)]
#[test]
fn online_single_executable_delivery_reuses_owned_files_and_preserves_unrelated_content() {
  let temp = support::temporary();
  let config = recipe(temp.path());
  fs::write(temp.path().join("README.md"), "fixture documentation").unwrap();
  let output = temp.path().join("packages");
  let delivery = temp.path().join("deliveries");
  let result = temp.path().join("result.json");
  let package = || {
    Command::new(env!("CARGO_BIN_EXE_doinstall-builder"))
      .args([
        "--installer",
        env!("CARGO_BIN_EXE_doinstall"),
        "--launcher-template",
        env!("CARGO_BIN_EXE_doinstall-launcher"),
      ])
      .arg("--config")
      .arg(&config)
      .arg("--self-extracting")
      .arg("--output-parent")
      .arg(&output)
      .arg("--distribution-dir")
      .arg(&delivery)
      .arg("--result-file")
      .arg(&result)
      .output()
      .unwrap()
  };
  let first = package();
  assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
  let report: Value = serde_json::from_slice(&fs::read(&result).unwrap()).unwrap();
  let executable = PathBuf::from(report["FilePath"].as_str().unwrap());
  assert_eq!(executable, delivery.join("probe-setup.exe"));
  assert!(delivery.join("SHA256SUMS").is_file());
  assert!(delivery.join("installer.yaml").is_file());
  let validate = Command::new(&executable).arg("--validate").output().unwrap();
  assert!(validate.status.success(), "{}", String::from_utf8_lossy(&validate.stderr));
  fs::write(delivery.join("unrelated.txt"), "keep").unwrap();
  assert!(package().status.success());
  assert_eq!(fs::read_to_string(delivery.join("unrelated.txt")).unwrap(), "keep");
  let mut renamed: Value = serde_saphyr::from_str(&fs::read_to_string(&config).unwrap()).unwrap();
  renamed["packaging"]["launcher-name"] = "renamed-setup.exe".into();
  fs::write(&config, serde_saphyr::to_string(&renamed).unwrap()).unwrap();
  let rename = package();
  assert!(rename.status.success(), "{}", String::from_utf8_lossy(&rename.stderr));
  assert!(delivery.join("renamed-setup.exe").is_file());
  assert!(
    executable.is_file(),
    "Previously delivered filenames are retained conservatively"
  );
  assert_eq!(fs::read_dir(&output).unwrap().count(), 2);
  let staging = fs::read_dir(&output)
    .unwrap()
    .map(|entry| entry.unwrap().path())
    .find(|path| path.join("renamed-setup.exe").is_file())
    .unwrap();
  fs::write(staging.join("unexpected.txt"), "unowned staging file").unwrap();
  let unexpected = package();
  assert!(!unexpected.status.success());
  assert!(String::from_utf8_lossy(&unexpected.stderr).contains("unexpected files"));
  fs::remove_file(staging.join("unexpected.txt")).unwrap();
  fs::write(delivery.join("README.md"), "user edit").unwrap();
  let modified = package();
  assert!(!modified.status.success());
  assert!(String::from_utf8_lossy(&modified.stderr).contains("modified delivery"));
  assert_eq!(fs::read_to_string(delivery.join("README.md")).unwrap(), "user edit");
}

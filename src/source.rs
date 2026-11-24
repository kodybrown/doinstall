//! Resolve one GitHub release into a pinned, checksum-verified payload.
#[cfg(any(windows, test))]
use crate::files;
use crate::{config, model::*};
use anyhow::Result;
#[cfg(any(windows, test))]
use anyhow::{ensure, Context};
#[cfg(any(windows, test))]
use serde::Deserialize;
use std::path::Path;

#[derive(Debug, Deserialize)]
#[cfg(any(windows, test))]
struct Release {
  id: u64,
  tag_name: String,
  draft: bool,
  prerelease: bool,
  assets: Vec<Asset>,
}
#[derive(Debug, Deserialize)]
#[cfg(any(windows, test))]
struct Asset {
  id: u64,
  name: String,
  browser_download_url: String,
  digest: Option<String>,
  size: u64,
}
#[cfg(any(windows, test))]
fn digest(text: &str) -> Result<String> {
  let value = text.strip_prefix("sha256:").context("Release asset digest is not SHA-256")?;
  ensure!(
    value.len() == 64 && value.bytes().all(|b| b.is_ascii_hexdigit()),
    "Invalid SHA-256 digest"
  );
  Ok(value.to_ascii_lowercase())
}
#[cfg(any(windows, test))]
fn checksum(text: &str, filename: &str) -> Result<String> {
  let mut found = None;
  for line in text.lines() {
    let Some((hash, file)) = line.split_once(char::is_whitespace) else {
      continue;
    };
    if file.trim_start().trim_start_matches('*') == filename {
      ensure!(found.is_none(), "Duplicate checksum for {filename}");
      found = Some(digest(&format!("sha256:{hash}"))?);
    }
  }
  found.with_context(|| format!("No published SHA-256 checksum for {filename}"))
}
#[cfg(any(windows, test))]
fn select<'a>(package: &Package, release: &'a Release) -> Result<(&'a Asset, String)> {
  let source = package.source.as_ref().context("Missing release source")?;
  ensure!(
    !release.draft && !release.prerelease && release.id != 0,
    "Expected a published stable release"
  );
  let version = release
    .tag_name
    .strip_prefix(&source.version.strip_prefix)
    .context("Unexpected release tag prefix")?
    .to_owned();
  crate::build_info::version_component(&version).map_err(anyhow::Error::msg)?;
  ensure!(!version.contains("${"), "Invalid release version");
  let name = source
    .asset
    .replace("${version}", &version)
    .replace("${architecture}", &package.architecture);
  files::name(&name)?;
  let matches: Vec<_> = release.assets.iter().filter(|a| a.name == name).collect();
  ensure!(matches.len() == 1, "Expected exactly one release asset named {name}");
  let asset = matches[0];
  ensure!(
    asset.id != 0 && asset.size > 0 && asset.size <= 1024 * 1024 * 1024,
    "Invalid or oversized release asset"
  );
  validate_url(&source.repository, &asset.browser_download_url)?;
  Ok((asset, version))
}
#[cfg(any(windows, test))]
fn validate_url(repository: &str, url: &str) -> Result<()> {
  ensure!(
    url.starts_with(&format!("https://github.com/{repository}/releases/download/"))
      && !url.contains(['\r', '\n', '\0']),
    "Download URL must belong to the configured GitHub repository"
  );
  Ok(())
}

pub struct Acquired {
  pub package: Package,
  pub _temporary: tempfile::TempDir,
}

#[cfg(not(windows))]
pub fn acquire(_: &Path, _: Package, _: &config::Options) -> Result<Acquired> {
  anyhow::bail!("Online installation currently requires Windows x64")
}

#[cfg(windows)]
pub fn acquire(_: &Path, mut package: Package, options: &config::Options) -> Result<Acquired> {
  use reqwest::blocking::Client;
  use std::{
    fs,
    io::{Read, Write},
    time::Duration,
  };
  crate::host::validate(&package)?;
  let source = package.source.clone().context("Missing release source")?;
  let values = config::resolve(&package, options)?;
  let root = config::path(&values, "install-dir")?;
  files::safe_path(&root)?;
  if root.is_dir() && std::fs::read_dir(&root)?.next().transpose()?.is_some() {
    let recorded = root.join("installer/installation.yaml");
    ensure!(recorded.is_file(), "Existing nonempty installation directory has no valid installation.yaml receipt; choose a missing or empty directory");
    let receipt = crate::engine::load_receipt(&root)?;
    ensure!(
      receipt.app_id == package.application.id,
      "Installation belongs to a different application"
    );
  }
  let pending = root.join("installer/pending.yaml");
  // A recovery attempt must use the committed pending artifact, even when the
  // repository has published a newer "latest" release in the meantime.
  let pinned = if pending.exists() {
    files::safe_path(&pending)?;
    let receipt: Receipt = files::read_yaml(&pending)?;
    ensure!(
      receipt.root == root.to_string_lossy() && receipt.app_id == package.application.id,
      "Pending online installation identity mismatch"
    );
    let expected = receipt.builds.get(&receipt.active).context("Pending build is not recorded")?;
    crate::engine::read_build(&root, &receipt.active, expected, false)?;
    let frozen: Package = files::read_yaml(&root.join("app").join(&receipt.active).join("installer.yaml"))?;
    ensure!(
      serde_json::to_value(&frozen.source)? == serde_json::to_value(&package.source)?,
      "Retry the original online recipe to recover this installation"
    );
    Some(frozen.resolved_source.context("Pending installation has no pinned release")?)
  } else {
    None
  };
  let client = Client::builder()
    .https_only(true)
    .connect_timeout(Duration::from_secs(20))
    .timeout(Duration::from_secs(600))
    .user_agent(concat!("doinstall/", env!("CARGO_PKG_VERSION")))
    .redirect(reqwest::redirect::Policy::custom(|attempt| {
      if attempt.previous().len() >= 8 {
        return attempt.error("Too many download redirects");
      }
      if attempt.url().scheme() != "https"
        || !matches!(
          attempt.url().host_str(),
          Some(
            "github.com" | "api.github.com" | "release-assets.githubusercontent.com" | "objects.githubusercontent.com"
          )
        )
      {
        return attempt.error("Unexpected GitHub download redirect");
      }
      attempt.follow()
    }))
    .build()?;
  fn text(client: &Client, url: &str) -> Result<String> {
    let mut response = client
      .get(url)
      .header("Accept", "application/vnd.github+json")
      .send()?
      .error_for_status()
      .context("GitHub request failed (check connectivity or API rate limit)")?;
    let mut bytes = Vec::new();
    response.by_ref().take(8 * 1024 * 1024 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= 8 * 1024 * 1024, "Release metadata exceeds 8 MiB");
    String::from_utf8(bytes).context("Release metadata is not UTF-8")
  }
  let resolved = if let Some(pinned) = pinned {
    validate_url(&source.repository, &pinned.url)?;
    digest(&format!("sha256:{}", pinned.sha256))?;
    pinned
  } else {
    crate::console::checkpoint("Resolving the latest stable release...", true)?;
    let release: Release = serde_json::from_str(&text(
      &client,
      &format!("https://api.github.com/repos/{}/releases/latest", source.repository),
    )?)?;
    let (asset, version) = select(&package, &release)?;
    let sha256 = if let Some(value) = &asset.digest {
      digest(value)?
    } else {
      let fallback = source
        .checksum
        .fallback
        .as_ref()
        .context("GitHub supplied no digest and no checksum fallback is configured")?;
      let matches: Vec<_> = release.assets.iter().filter(|a| a.name == fallback.asset).collect();
      ensure!(matches.len() == 1, "Expected exactly one checksum asset");
      validate_url(&source.repository, &matches[0].browser_download_url)?;
      checksum(&text(&client, &matches[0].browser_download_url)?, &asset.name)?
    };
    ResolvedSource {
      release_id: release.id,
      asset_id: asset.id,
      tag: release.tag_name.clone(),
      version,
      asset: asset.name.clone(),
      url: asset.browser_download_url.clone(),
      sha256,
    }
  };
  // Fail rather than silently replacing a selected newer SemVer release.
  let installed = root.join("installer/installation.yaml");
  if installed.exists() && !pending.exists() {
    let receipt: Receipt = files::read_yaml(&installed)?;
    let snapshot: Package = files::read_yaml(&root.join("app").join(&receipt.active).join("installer.yaml"))?;
    fn numeric(version: &str) -> Option<Vec<u64>> {
      version
        .split('.')
        .map(str::parse)
        .collect::<std::result::Result<Vec<_>, _>>()
        .ok()
    }
    if let (Some(old), Some(new)) = (numeric(&snapshot.application.version), numeric(&resolved.version)) {
      ensure!(
        new >= old,
        "Latest release is older than the installed active version; refusing an automatic downgrade"
      );
    }
  }
  let temporary = files::temporary()?;
  if installed.exists() {
    files::safe_path(&installed)?;
    let receipt: Receipt = files::read_yaml(&installed)?;
    ensure!(
      receipt.root == root.to_string_lossy() && receipt.app_id == package.application.id,
      "Installed application identity mismatch"
    );
    for (id, expected) in &receipt.builds {
      files::name(id)?;
      files::safe_path(&root.join("app").join(id).join("installer.yaml"))?;
      let snapshot: Package = files::read_yaml(&root.join("app").join(id).join("installer.yaml"))?;
      if snapshot.resolved_source.as_ref() == Some(&resolved) {
        let build = crate::engine::read_build(&root, id, expected, false)?;
        let cached = temporary.path().join(format!("cached-{id}"));
        fs::create_dir(&cached)?;
        // Mutable overlays cannot reconstruct the original verified ZIP. Reuse
        // only a byte-identical immutable payload; otherwise fetch it afresh.
        if files::copy_payload(&root.join("app").join(id), &cached, &build.files).is_ok() {
          package.payload = cached.to_string_lossy().into();
          package.application.version = resolved.version.clone();
          package.resolved_source = Some(resolved);
          crate::console::message("Reusing the verified installed release payload.");
          return Ok(Acquired {
            package,
            _temporary: temporary,
          });
        }
      }
    }
  }
  let archive = temporary.path().join("download.zip");
  crate::console::message(&format!("Downloading {} {}", package.application.name, resolved.version));
  let mut response = client.get(&resolved.url).send()?.error_for_status()?;
  let mut file = fs::OpenOptions::new().create_new(true).write(true).open(&archive)?;
  let mut total = 0u64;
  let mut buffer = [0u8; 65536];
  loop {
    crate::console::checkpoint("Downloading verified release...", true)?;
    let count = response.read(&mut buffer)?;
    if count == 0 {
      break;
    }
    total += count as u64;
    ensure!(total <= 1024 * 1024 * 1024, "Download exceeds 1 GiB");
    file.write_all(&buffer[..count])?;
  }
  file.sync_all()?;
  ensure!(
    files::file_hash(&archive)? == resolved.sha256,
    "Downloaded release SHA-256 mismatch"
  );
  let payload = temporary.path().join("payload");
  fs::create_dir(&payload)?;
  files::extract(&archive, &payload)?;
  package.payload = payload.to_string_lossy().into();
  package.application.version = resolved.version.clone();
  package.resolved_source = Some(resolved);
  Ok(Acquired {
    package,
    _temporary: temporary,
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  #[test]
  fn stable_release_selection_requires_an_exact_asset_and_valid_repository_url() {
    let mut package: Package = serde_json::from_value(serde_json::json!({"schema":1,"application":{"id":"test","name":"Test"},"platform":"windows","architecture":"x64", "source":{"kind":"github-release","repository":"owner/repo","release":"latest-stable","version":{"from":"tag","strip-prefix":"v"},"asset":"App-${version}-win-${architecture}.zip","archive":"zip","checksum":{"algorithm":"sha256","from":"asset-digest"}},"runtime":{"commands":[{"name":"app","executable":"app.exe"}]}})).unwrap();
    let mut release: Release = serde_json::from_value(serde_json::json!({"id":1,"tag_name":"v1.2.3","draft":false,"prerelease":false,"assets":[{"id":2,"name":"App-1.2.3-win-x64.zip","browser_download_url":"https://github.com/owner/repo/releases/download/v1.2.3/App-1.2.3-win-x64.zip","digest":null,"size":100}]})).unwrap();
    assert_eq!(select(&package, &release).unwrap().1, "1.2.3");
    assert!(select(&package, &release).unwrap().0.digest.is_none());
    package.architecture = "arm64".into();
    assert!(select(&package, &release).is_err());
    package.architecture = "x64".into();
    release.prerelease = true;
    assert!(select(&package, &release).is_err());
    release.prerelease = false;
    release.assets[0].browser_download_url = "https://github.com/another/repo/releases/download/v1/app.zip".into();
    assert!(select(&package, &release).is_err());
  }
  #[test]
  fn checksums_require_one_exact_valid_asset_and_reject_duplicates() {
    let hash = "a".repeat(64);
    assert_eq!(checksum(&format!("{hash}  app.zip\r\n"), "app.zip").unwrap(), hash);
    assert_eq!(checksum(&format!("{hash} *app.zip\n"), "app.zip").unwrap(), hash);
    assert!(checksum(&format!("{hash}  other.zip"), "app.zip").is_err());
    assert!(checksum(&format!("{hash}  app.zip\n{hash}  app.zip"), "app.zip").is_err());
    assert!(checksum("broken  app.zip", "app.zip").is_err());
    assert!(digest(&format!("md5:{hash}")).is_err());
    assert!(validate_url("owner/repo", "https://github.com.evil/owner/repo/releases/download/v1/app.zip").is_err());
  }
}

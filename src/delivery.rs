//! Publish the builder's exact output inventory; retain unrelated delivery files.
use crate::{files, packaging};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use std::{
  collections::BTreeMap,
  fs,
  path::{Path, PathBuf},
};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Delivery {
  schema: u32,
  application: String,
  files: BTreeMap<String, String>,
}
pub fn publish(artifact: &Path, recipe: &Path, destination: &Path) -> Result<PathBuf> {
  let parent = artifact.parent().context("Artifact has no directory")?;
  let (package, _) = packaging::read(recipe)?;
  ensure!(
    !files::overlaps(parent, destination) && !files::overlaps(recipe, destination),
    "Delivery overlaps package or recipe inputs"
  );
  files::safe_path(destination)?;
  let _lock = crate::engine::lock(destination)?;
  let ledger = destination.join(".doinstall-delivery.json");
  files::safe_path(&ledger)?;
  let previous: Option<Delivery> = if ledger.exists() {
    Some(serde_json::from_slice(&fs::read(&ledger)?)?)
  } else {
    None
  };
  if let Some(previous) = &previous {
    ensure!(
      previous.schema == 1 && previous.application == package.application.id,
      "Delivery directory belongs to another application"
    );
  }
  let mut sources: BTreeMap<String, PathBuf> = files::delivery_inventory(parent)?
    .keys()
    .map(|p| (p.clone(), parent.join(p)))
    .collect();
  for name in ["README.md", "LICENSE.md", "installer.yaml"] {
    let source = recipe.parent().unwrap().join(name);
    if source.is_file() && !sources.contains_key(name) {
      sources.insert(name.into(), source);
    }
  }
  let hashes = sources
    .iter()
    .map(|(name, source)| {
      files::safe_path(source)?;
      Ok((name.clone(), files::file_hash(source)?))
    })
    .collect::<Result<BTreeMap<_, _>>>()?;
  let sums: String = hashes.iter().map(|(name, hash)| format!("{hash}  {name}\n")).collect();
  let mut contents: BTreeMap<String, Vec<u8>> = sources
    .iter()
    .map(|(name, source)| Ok((name.clone(), fs::read(source)?)))
    .collect::<Result<_>>()?;
  contents.insert("SHA256SUMS".into(), sums.into_bytes());
  let mut owned = hashes;
  owned.insert("SHA256SUMS".into(), files::hash(&contents["SHA256SUMS"]));
  // Preflight the complete batch before replacing any previously delivered file.
  for (name, bytes) in &contents {
    let target = destination.join(files::relative(name)?);
    files::safe_path(&target)?;
    if target.exists() {
      let actual = files::file_hash(&target)?;
      ensure!(
        actual == files::hash(bytes) || previous.as_ref().and_then(|r| r.files.get(name)) == Some(&actual),
        "Refusing to overwrite an unowned or modified delivery file: {name}"
      );
    }
  }
  fs::create_dir_all(destination)?;
  for (name, bytes) in contents {
    let target = destination.join(&name);
    if target.is_file() && files::file_hash(&target)? == owned[&name] {
      continue;
    }
    fs::create_dir_all(target.parent().unwrap())?;
    files::write_atomic(&target, &bytes)?;
    ensure!(
      files::file_hash(&target)? == owned[&name],
      "Delivery copy verification failed: {name}"
    );
  }
  files::write_atomic(
    &ledger,
    &serde_json::to_vec_pretty(&Delivery {
      schema: 1,
      application: package.application.id,
      files: owned,
    })?,
  )?;
  let delivered = destination.join(artifact.file_name().context("Artifact has no filename")?);
  println!("Delivered installer: {}", delivered.display());
  Ok(delivered)
}

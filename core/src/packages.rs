use crate::archives::is_safe_name;
use crate::tool::ToolError;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::NaiveDate;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use semver::{Version, VersionReq};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

const FORMAT: u32 = 1;
const KEPT_VERSIONS: usize = 3;
const MAX_ID_LENGTH: usize = 64;
pub const MAX_PACKAGE_BYTES: u64 = 5_000_000;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Signed {
    content: String,
    signature: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Details {
    pub id: String,
    pub name: String,
    pub description: String,
    pub icon: String,
    pub category: String,
    pub version: Version,
    pub min_app: Version,
    #[serde(default)]
    pub dependencies: BTreeMap<String, VersionReq>,
    pub source: String,
    pub licence: String,
    #[serde(default)]
    pub permissions: Vec<String>,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Listing {
    #[serde(flatten)]
    pub details: Details,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub version: Version,
    pub url: String,
    pub bytes: u64,
    pub sha256: String,
    #[serde(default)]
    pub notes: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Catalog {
    pub format: u32,
    pub serial: u64,
    pub expires: NaiveDate,
    #[serde(default)]
    pub packages: Vec<Listing>,
    #[serde(default)]
    pub app: Vec<Release>,
    #[serde(default)]
    pub revoked: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub format: u32,
    #[serde(flatten)]
    pub details: Details,
    pub tools: Vec<serde_json::Value>,
}

#[derive(Serialize)]
pub struct Installed {
    pub id: String,
    pub enabled: bool,
    pub versions: Vec<Version>,
    pub bytes: u64,
    pub manifest: Option<Manifest>,
    pub problem: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct Choice {
    version: Version,
    enabled: bool,
}

type State = BTreeMap<String, Choice>;

pub struct Store {
    folder: PathBuf,
    publisher: VerifyingKey,
    app: Version,
}

fn refuse(reason: impl Into<String>) -> ToolError {
    ToolError::Package(reason.into())
}

pub fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn message(purpose: &str, content: &str) -> Vec<u8> {
    format!("universal {purpose} {FORMAT}\n{content}").into_bytes()
}

pub fn sign(purpose: &str, content: &str, key: &SigningKey) -> Vec<u8> {
    let signature = STANDARD.encode(key.sign(&message(purpose, content)).to_bytes());
    let signed = Signed {
        content: content.to_owned(),
        signature,
    };
    serde_json::to_vec(&signed).unwrap_or_default()
}

fn open<T: DeserializeOwned>(
    publisher: &VerifyingKey,
    purpose: &str,
    bytes: &[u8],
) -> Result<T, ToolError> {
    let signed: Signed =
        serde_json::from_slice(bytes).map_err(|_| refuse("This is not a UNIVERSAL package"))?;
    if serde_json::to_vec(&signed).ok().as_deref() != Some(bytes) {
        return Err(refuse("The package file was changed"));
    }
    let signature = STANDARD
        .decode(&signed.signature)
        .ok()
        .and_then(|bytes| Signature::from_slice(&bytes).ok())
        .ok_or_else(|| refuse("The signature cannot be read"))?;
    publisher
        .verify_strict(&message(purpose, &signed.content), &signature)
        .map_err(|_| refuse("The signature is wrong, so it was refused"))?;
    serde_json::from_str(&signed.content).map_err(|error| refuse(error.to_string()))
}

fn write_file(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let waiting = path.with_extension("new");
    let mut file = File::create(&waiting)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(waiting, path)
}

fn read_optional(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn check_id(id: &str) -> Result<(), ToolError> {
    let known = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    if id.len() <= MAX_ID_LENGTH && id.chars().all(known) && is_safe_name(id) {
        Ok(())
    } else {
        Err(refuse("The package has an invalid name"))
    }
}

impl Store {
    pub fn new(folder: PathBuf, publisher: &str, app: &str) -> Result<Self, ToolError> {
        let key: Option<[u8; 32]> = STANDARD
            .decode(publisher)
            .ok()
            .and_then(|bytes| bytes.try_into().ok());
        let publisher = key
            .and_then(|key| VerifyingKey::from_bytes(&key).ok())
            .ok_or_else(|| refuse("The publisher key is invalid"))?;
        let app = Version::parse(app).map_err(|error| refuse(error.to_string()))?;
        fs::create_dir_all(&folder)?;
        Ok(Self {
            folder,
            publisher,
            app,
        })
    }

    pub fn catalog(&self) -> Result<Option<Catalog>, ToolError> {
        read_optional(&self.folder.join("catalog.json"))?
            .map(|bytes| self.open_catalog(&bytes))
            .transpose()
    }

    fn open_catalog(&self, bytes: &[u8]) -> Result<Catalog, ToolError> {
        let catalog: Catalog = open(&self.publisher, "catalog", bytes)?;
        if catalog.format != FORMAT {
            return Err(refuse(
                "The package list needs a newer version of UNIVERSAL",
            ));
        }
        Ok(catalog)
    }

    pub fn accept_catalog(&self, bytes: &[u8]) -> Result<Catalog, ToolError> {
        let catalog = self.open_catalog(bytes)?;
        let known = self.catalog().ok().flatten();
        let path = self.folder.join("catalog.json");
        if let Some(known) = known {
            if known.serial > catalog.serial {
                return Err(refuse("The package list is older than the one you have"));
            }
            if known.serial == catalog.serial && fs::read(&path)? != bytes {
                return Err(refuse("The package list was changed without a new number"));
            }
        }
        write_file(&path, bytes)?;
        Ok(catalog)
    }

    fn revoked(&self) -> Result<HashSet<String>, ToolError> {
        let catalog = self.catalog()?;
        Ok(catalog.map_or_else(HashSet::new, |catalog| {
            catalog.revoked.into_iter().collect()
        }))
    }

    fn state(&self) -> Result<State, ToolError> {
        match read_optional(&self.folder.join("installed.json"))? {
            Some(bytes) => {
                serde_json::from_slice(&bytes).map_err(|error| refuse(error.to_string()))
            }
            None => Ok(State::new()),
        }
    }

    fn save_state(&self, state: &State) -> Result<(), ToolError> {
        let bytes = serde_json::to_vec(state).map_err(|error| refuse(error.to_string()))?;
        Ok(write_file(&self.folder.join("installed.json"), &bytes)?)
    }

    fn package_path(&self, id: &str, version: &Version) -> PathBuf {
        self.folder.join(id).join(format!("{version}.unvp"))
    }

    fn open_package(&self, bytes: &[u8]) -> Result<Manifest, ToolError> {
        let manifest: Manifest = open(&self.publisher, "package", bytes)?;
        check_id(&manifest.details.id)?;
        if self.revoked()?.contains(&sha256(bytes)) {
            return Err(refuse("The publisher withdrew this version"));
        }
        if manifest.format != FORMAT || manifest.details.min_app > self.app {
            return Err(refuse(format!(
                "{} needs UNIVERSAL {} or newer",
                manifest.details.name, manifest.details.min_app
            )));
        }
        Ok(manifest)
    }

    fn check_dependencies(&self, details: &Details, state: &State) -> Result<(), ToolError> {
        for (id, needed) in &details.dependencies {
            if !state
                .get(id)
                .is_some_and(|found| needed.matches(&found.version))
            {
                return Err(refuse(format!("{} needs {id} {needed}", details.name)));
            }
        }
        Ok(())
    }

    fn check_dependents(&self, state: &State, id: &str) -> Result<(), ToolError> {
        for (other, choice) in state.iter().filter(|(other, _)| *other != id) {
            let Ok(bytes) = fs::read(self.package_path(other, &choice.version)) else {
                continue;
            };
            let Ok(manifest) = open::<Manifest>(&self.publisher, "package", &bytes) else {
                continue;
            };
            let Some(needed) = manifest.details.dependencies.get(id) else {
                continue;
            };
            if !state
                .get(id)
                .is_some_and(|found| needed.matches(&found.version))
            {
                return Err(refuse(format!(
                    "{} needs {id} {needed}. Remove it first",
                    manifest.details.name
                )));
            }
        }
        Ok(())
    }

    pub fn plan(&self, id: &str, version: &Version) -> Result<Vec<Listing>, ToolError> {
        let catalog = self
            .catalog()?
            .ok_or_else(|| refuse("Load the package list first"))?;
        let exact = catalog
            .packages
            .iter()
            .find(|listing| listing.details.id == id && listing.details.version == *version)
            .ok_or_else(|| refuse(format!("{id} {version} is not in the package list")))?;
        let mut plan = Vec::new();
        self.add_to_plan(&catalog, exact, &self.state()?, &mut Vec::new(), &mut plan)?;
        Ok(plan)
    }

    fn add_to_plan(
        &self,
        catalog: &Catalog,
        listing: &Listing,
        state: &State,
        open: &mut Vec<String>,
        plan: &mut Vec<Listing>,
    ) -> Result<(), ToolError> {
        let details = &listing.details;
        if open.contains(&details.id) {
            return Err(refuse("The packages need each other in a circle"));
        }
        open.push(details.id.clone());
        for (id, needed) in &details.dependencies {
            let ready = |found: &Version| needed.matches(found);
            let planned = plan
                .iter()
                .any(|other| other.details.id == *id && ready(&other.details.version));
            if planned || state.get(id).is_some_and(|found| ready(&found.version)) {
                continue;
            }
            let best = catalog
                .packages
                .iter()
                .filter(|other| {
                    other.details.id == *id
                        && ready(&other.details.version)
                        && other.details.min_app <= self.app
                        && !catalog.revoked.contains(&other.sha256)
                })
                .max_by(|a, b| a.details.version.cmp(&b.details.version))
                .ok_or_else(|| refuse(format!("{} needs {id} {needed}", details.name)))?;
            self.add_to_plan(catalog, best, state, open, plan)?;
        }
        open.pop();
        plan.push(listing.clone());
        Ok(())
    }

    pub fn install(&self, bytes: &[u8], listing: Option<&Listing>) -> Result<Manifest, ToolError> {
        if bytes.len() as u64 > MAX_PACKAGE_BYTES {
            return Err(refuse("The package is too large"));
        }
        let manifest = self.open_package(bytes)?;
        if listing.is_some_and(|listing| {
            listing.details != manifest.details || listing.sha256 != sha256(bytes)
        }) {
            return Err(refuse("The package does not match the package list"));
        }
        let details = &manifest.details;
        let mut state = self.state()?;
        self.check_dependencies(details, &state)?;
        let enabled = state.get(&details.id).is_none_or(|choice| choice.enabled);
        let choice = Choice {
            version: details.version.clone(),
            enabled,
        };
        state.insert(details.id.clone(), choice);
        self.check_dependents(&state, &details.id)?;
        fs::create_dir_all(self.folder.join(&details.id))?;
        write_file(&self.package_path(&details.id, &details.version), bytes)?;
        self.save_state(&state)?;
        self.forget_old_versions(&details.id, &details.version)?;
        Ok(manifest)
    }

    fn versions(&self, id: &str) -> Result<Vec<Version>, ToolError> {
        let mut versions: Vec<Version> = fs::read_dir(self.folder.join(id))?
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                Version::parse(name.strip_suffix(".unvp")?).ok()
            })
            .collect();
        versions.sort_by(|a, b| b.cmp(a));
        Ok(versions)
    }

    fn forget_old_versions(&self, id: &str, active: &Version) -> Result<(), ToolError> {
        let others = self
            .versions(id)?
            .into_iter()
            .filter(|found| found != active);
        for old in others.skip(KEPT_VERSIONS - 1) {
            fs::remove_file(self.package_path(id, &old))?;
        }
        Ok(())
    }

    pub fn installed(&self) -> Result<Vec<Installed>, ToolError> {
        let state = self.state()?;
        state
            .iter()
            .map(|(id, choice)| {
                let bytes = read_optional(&self.package_path(id, &choice.version))?;
                let opened = bytes
                    .as_deref()
                    .ok_or_else(|| refuse("The package file is missing"))
                    .and_then(|bytes| {
                        let manifest = self.open_package(bytes)?;
                        let details = &manifest.details;
                        if details.id != *id || details.version != choice.version {
                            return Err(refuse("The package file was replaced"));
                        }
                        self.check_dependencies(details, &state)?;
                        Ok(manifest)
                    });
                let (manifest, problem) = match opened {
                    Ok(manifest) => (Some(manifest), None),
                    Err(error) => (None, Some(error.to_string())),
                };
                Ok(Installed {
                    id: id.clone(),
                    enabled: choice.enabled,
                    versions: self.versions(id).unwrap_or_default(),
                    bytes: bytes.map_or(0, |bytes| bytes.len() as u64),
                    manifest,
                    problem,
                })
            })
            .collect()
    }

    pub fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), ToolError> {
        let mut state = self.state()?;
        let choice = state
            .get_mut(id)
            .ok_or_else(|| refuse(format!("{id} is not installed")))?;
        choice.enabled = enabled;
        self.save_state(&state)
    }

    pub fn use_version(&self, id: &str, version: &Version) -> Result<(), ToolError> {
        check_id(id)?;
        let bytes = fs::read(self.package_path(id, version))?;
        self.install(&bytes, None).map(|_| ())
    }

    pub fn remove(&self, id: &str) -> Result<(), ToolError> {
        let mut state = self.state()?;
        if state.remove(id).is_none() {
            return Err(refuse(format!("{id} is not installed")));
        }
        self.check_dependents(&state, id)?;
        self.save_state(&state)?;
        for version in self.versions(id).unwrap_or_default() {
            fs::remove_file(self.package_path(id, &version))?;
        }
        Ok(())
    }

    pub fn release(&self, version: &Version) -> Result<Release, ToolError> {
        let catalog = self
            .catalog()?
            .ok_or_else(|| refuse("Load the package list first"))?;
        catalog
            .app
            .into_iter()
            .find(|release| {
                release.version == *version && !catalog.revoked.contains(&release.sha256)
            })
            .ok_or_else(|| refuse(format!("Version {version} is not available")))
    }
}

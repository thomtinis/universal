use super::{locked, refuse};
use crate::tool::ToolError;
use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha1::Sha1;
use sha2::{Sha256, Sha512};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

const LARGEST: u64 = 10_000_000;
const LETTERS: &[u8; 32] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Algorithm {
    #[default]
    #[serde(rename = "SHA1")]
    Sha1,
    #[serde(rename = "SHA256")]
    Sha256,
    #[serde(rename = "SHA512")]
    Sha512,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub name: String,
    pub secret: String,
    pub digits: u32,
    pub period: u64,
    pub algorithm: Algorithm,
}

#[derive(Debug, Clone, Serialize)]
pub struct Code {
    pub name: String,
    pub code: String,
    pub period: u64,
    pub left: u64,
}

fn decode_secret(text: &str) -> Result<Vec<u8>, ToolError> {
    let wrong = || refuse("The secret key contains letters that are not allowed");
    let mut bytes = Vec::new();
    let (mut held, mut bits) = (0_u32, 0);
    for letter in text.bytes().filter(|letter| !b" -=".contains(letter)) {
        let value = LETTERS
            .iter()
            .position(|known| *known == letter.to_ascii_uppercase())
            .ok_or_else(wrong)?;
        held = (held << 5) | value as u32;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            bytes.push((held >> bits) as u8);
            held &= (1 << bits) - 1;
        }
    }
    if bytes.is_empty() {
        return Err(refuse("Enter the secret key of the account"));
    }
    Ok(bytes)
}

fn digest<M: Mac + KeyInit>(key: &[u8], counter: u64) -> Result<Vec<u8>, ToolError> {
    let mut mac =
        <M as KeyInit>::new_from_slice(key).map_err(|_| refuse("The key is not valid"))?;
    mac.update(&counter.to_be_bytes());
    Ok(mac.finalize().into_bytes().to_vec())
}

impl Account {
    pub fn read(text: &str) -> Result<Self, ToolError> {
        let text = text.trim();
        if !text.to_ascii_lowercase().starts_with("otpauth://") {
            return Err(refuse("This is not an otpauth address"));
        }
        let address =
            url::Url::parse(text).map_err(|_| refuse("This is not an otpauth address"))?;
        if address.host_str() != Some("totp") {
            return Err(refuse("Only codes that change with the time are supported"));
        }
        let label = percent_encoding::percent_decode_str(address.path().trim_start_matches('/'))
            .decode_utf8_lossy()
            .into_owned();
        let value = |name: &str| {
            address
                .query_pairs()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.into_owned())
        };
        let number = |name: &str, usual: u64| {
            value(name).map_or(Ok(usual), |value| {
                value
                    .parse()
                    .map_err(|_| refuse(format!("The value {name} is not a number")))
            })
        };
        let name = match value("issuer") {
            Some(issuer) if !label.starts_with(&issuer) => format!("{issuer}: {label}"),
            _ => label,
        };
        Self {
            name,
            secret: value("secret").unwrap_or_default(),
            digits: u32::try_from(number("digits", 6)?).unwrap_or(0),
            period: number("period", 30)?,
            algorithm: match value("algorithm")
                .unwrap_or_default()
                .to_uppercase()
                .as_str()
            {
                "" | "SHA1" => Algorithm::Sha1,
                "SHA256" => Algorithm::Sha256,
                "SHA512" => Algorithm::Sha512,
                _ => return Err(refuse("This account uses an unknown method")),
            },
        }
        .check()
    }

    pub fn check(self) -> Result<Self, ToolError> {
        decode_secret(&self.secret)?;
        if self.name.trim().is_empty() {
            return Err(refuse("Enter a name for the account"));
        }
        if !(6..=8).contains(&self.digits) || !(10..=300).contains(&self.period) {
            return Err(refuse("Codes need 6 to 8 digits and 10 to 300 seconds"));
        }
        Ok(self)
    }

    pub fn code(&self, seconds: u64) -> Result<String, ToolError> {
        let key = decode_secret(&self.secret)?;
        let counter = seconds / self.period.max(1);
        let digest = match self.algorithm {
            Algorithm::Sha1 => digest::<Hmac<Sha1>>(&key, counter),
            Algorithm::Sha256 => digest::<Hmac<Sha256>>(&key, counter),
            Algorithm::Sha512 => digest::<Hmac<Sha512>>(&key, counter),
        }?;
        let at = usize::from(digest[digest.len() - 1] & 15);
        let number = u32::from_be_bytes([
            digest[at] & 127,
            digest[at + 1],
            digest[at + 2],
            digest[at + 3],
        ]);
        let digits = self.digits as usize;
        Ok(format!(
            "{:0digits$}",
            number % 10_u32.pow(self.digits.min(9))
        ))
    }
}

pub struct Vault {
    _lock: File,
    path: PathBuf,
    password: String,
    accounts: Vec<Account>,
}

fn hold(path: &Path) -> Result<File, ToolError> {
    let lock = File::create(path.with_extension("lock"))?;
    lock.try_lock().map_err(|_| {
        refuse("The vault is open in another UNIVERSAL window. Lock it there first")
    })?;
    Ok(lock)
}

impl Vault {
    pub fn create(path: &Path, password: &str) -> Result<Self, ToolError> {
        locked::check_password(password)?;
        if path.exists() {
            return Err(refuse("There is already a vault"));
        }
        let vault = Self {
            _lock: hold(path)?,
            path: path.into(),
            password: password.into(),
            accounts: Vec::new(),
        };
        vault.save(&vault.accounts)?;
        Ok(vault)
    }

    pub fn open(path: &Path, password: &str) -> Result<Self, ToolError> {
        let lock = hold(path)?;
        let file = File::open(path)?;
        if file.metadata()?.len() > LARGEST {
            return Err(refuse("The vault is damaged"));
        }
        let mut text = Vec::new();
        locked::unseal(file, &mut text, password, &AtomicBool::new(false))?;
        Ok(Self {
            _lock: lock,
            path: path.into(),
            password: password.into(),
            accounts: serde_json::from_slice(&text).map_err(|_| refuse("The vault is damaged"))?,
        })
    }

    fn save(&self, accounts: &[Account]) -> Result<(), ToolError> {
        let text = serde_json::to_vec(accounts).map_err(|error| refuse(error.to_string()))?;
        let fresh = self.path.with_extension("new");
        let mut file = File::create(&fresh)?;
        locked::seal(
            &mut text.as_slice(),
            &mut file,
            &self.password,
            &AtomicBool::new(false),
        )?;
        file.flush()?;
        file.sync_all()?;
        drop(file);
        fs::rename(fresh, &self.path)?;
        Ok(())
    }

    pub fn add(&mut self, account: Account) -> Result<(), ToolError> {
        let account = account.check()?;
        if self.accounts.iter().any(|known| known.name == account.name) {
            return Err(refuse("There is already an account with this name"));
        }
        let mut accounts = self.accounts.clone();
        accounts.push(account);
        self.save(&accounts)?;
        self.accounts = accounts;
        Ok(())
    }

    pub fn remove(&mut self, name: &str) -> Result<(), ToolError> {
        let mut accounts = self.accounts.clone();
        accounts.retain(|account| account.name != name);
        self.save(&accounts)?;
        self.accounts = accounts;
        Ok(())
    }

    pub fn codes(&self, seconds: u64) -> Result<Vec<Code>, ToolError> {
        self.accounts
            .iter()
            .map(|account| {
                Ok(Code {
                    name: account.name.clone(),
                    code: account.code(seconds)?,
                    period: account.period,
                    left: account.period - seconds % account.period,
                })
            })
            .collect()
    }
}

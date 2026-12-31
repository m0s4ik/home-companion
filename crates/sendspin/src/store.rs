// SPDX-License-Identifier: GPL-3.0-or-later
// SPDX-FileCopyrightText: 2026 Andrea Mattera

//! What the player keeps from one start to the next, in one file only its owner can read: its
//! identity, the keys of the servers it is paired with, the servers somebody said yes to.
//!
//! The file is written whole beside the old one and then takes its place, so a power cut leaves one or
//! the other. A file that cannot be understood is put aside and not overwritten: with a new
//! identity the player is a new player for every server.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::keys::{Identity, Secret, id_bytes, to_base64};
use crate::msg::MAX_DELAY_MS;

/// Servers with a yes kept.
const MAX_APPROVED: usize = 16;
/// The file is a couple of kilobytes; more than this is not ours.
const MAX_FILE: u64 = 64 * 1024;

/// A pairing: the server and the key made for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub server_id: String,
    pub psk: Secret,
}

/// A server somebody said yes to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Approved {
    pub server_id: String,
    /// The name it had then: what the yes was said to.
    pub name: String,
}

/// What a session needs to know of the player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vault {
    pub identity: Identity,
    /// The key in the pairing token.
    pub pairing_psk: Secret,
    /// The oldest first.
    pub records: Vec<Record>,
    /// The servers that may play here without being paired, the oldest first.
    pub approved: Vec<Approved>,
    /// The last server that played.
    pub last_server: Option<String>,
    pub output_delay_ms: u16,
}

/// The file. The keys are base64url.
#[derive(Serialize, Deserialize)]
struct Written {
    version: u32,
    private_key: String,
    pairing_psk: String,
    #[serde(default)]
    records: Vec<WrittenRecord>,
    #[serde(default)]
    approved: Vec<Approved>,
    #[serde(default)]
    last_server: Option<String>,
    #[serde(default)]
    output_delay_ms: u16,
}

#[derive(Serialize, Deserialize)]
struct WrittenRecord {
    server_id: String,
    psk: String,
}

const VERSION: u32 = 1;

fn random_error<E>(_: E) -> io::Error {
    io::Error::other("no random numbers from the system")
}

impl Vault {
    /// A new player.
    pub fn generate() -> io::Result<Vault> {
        Ok(Vault {
            identity: Identity::generate().map_err(random_error)?,
            pairing_psk: Secret::generate().map_err(random_error)?,
            records: Vec::new(),
            approved: Vec::new(),
            last_server: None,
            output_delay_ms: 0,
        })
    }

    fn read(w: Written) -> Option<Vault> {
        let secret = |s: &str| id_bytes(s).map(Secret::new);
        let records = w.records.iter().map(|r| {
            id_bytes(&r.server_id)?;
            Some(Record {
                server_id: r.server_id.clone(),
                psk: secret(&r.psk)?,
            })
        });
        (w.version == VERSION).then_some(Vault {
            identity: Identity::new(secret(&w.private_key)?),
            pairing_psk: secret(&w.pairing_psk)?,
            records: records.collect::<Option<_>>()?,
            approved: w.approved,
            last_server: w.last_server,
            output_delay_ms: w.output_delay_ms.min(MAX_DELAY_MS),
        })
    }

    fn written(&self) -> Written {
        let secret = |s: &Secret| to_base64(s.expose());
        Written {
            version: VERSION,
            private_key: secret(self.identity.secret()),
            pairing_psk: secret(&self.pairing_psk),
            records: self
                .records
                .iter()
                .map(|r| WrittenRecord {
                    server_id: r.server_id.clone(),
                    psk: secret(&r.psk),
                })
                .collect(),
            approved: self.approved.clone(),
            last_server: self.last_server.clone(),
            output_delay_ms: self.output_delay_ms,
        }
    }

    pub fn is_approved(&self, server_id: &str) -> bool {
        self.approved.iter().any(|s| s.server_id == server_id)
    }
}

/// The vault and its file.
#[derive(Debug)]
pub struct Store {
    path: PathBuf,
    vault: Vault,
}

fn read_file(path: &Path) -> io::Result<Vec<u8>> {
    let file = File::open(path)?;
    if file.metadata()?.permissions().mode() & 0o077 != 0 {
        // Somebody copied it by hand: only the owner may read it.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    let mut text = Vec::new();
    file.take(MAX_FILE).read_to_end(&mut text)?;
    Ok(text)
}

impl Store {
    /// Reads the file, or makes a new player when there is none. An error is one of the disk: then
    /// nothing was written.
    pub fn open(path: &Path) -> io::Result<Store> {
        let vault = match read_file(path) {
            Ok(text) => serde_json::from_slice(&text).ok().and_then(Vault::read),
            Err(e) if e.kind() == io::ErrorKind::NotFound => None,
            Err(e) => return Err(e),
        };
        if let Some(vault) = vault {
            let path = path.to_path_buf();
            return Ok(Store { path, vault });
        }
        if path.exists() {
            let aside = path.with_extension("bad");
            fs::rename(path, &aside)?;
            log::warn!(
                "sendspin: {} cannot be read, put aside as {}: this is a new player for every server",
                path.display(),
                aside.display()
            );
        }
        let store = Store {
            path: path.to_path_buf(),
            vault: Vault::generate()?,
        };
        store.save()?;
        Ok(store)
    }

    pub fn vault(&self) -> &Vault {
        &self.vault
    }

    /// Changes something and writes it, if it changed.
    fn change(&mut self, f: impl FnOnce(&mut Vault)) -> io::Result<()> {
        let before = self.vault.clone();
        f(&mut self.vault);
        if self.vault == before {
            return Ok(());
        }
        self.save()
    }

    /// Somebody said yes to this server.
    pub fn approve(&mut self, server_id: &str, name: &str) -> io::Result<()> {
        self.change(|v| {
            if v.is_approved(server_id) {
                return;
            }
            if v.approved.len() >= MAX_APPROVED {
                v.approved.remove(0);
            }
            v.approved.push(Approved {
                server_id: server_id.into(),
                name: name.into(),
            });
        })
    }

    /// The yes to a server is taken back, and its pairing.
    ///
    /// A connection that is open does not know: who calls this closes it, with
    /// [`Goodbye::UserRequest`](crate::msg::Goodbye::UserRequest), or the server goes on playing.
    pub fn forget(&mut self, server_id: &str) -> io::Result<()> {
        self.change(|v| {
            v.approved.retain(|s| s.server_id != server_id);
            v.records.retain(|r| r.server_id != server_id);
            v.last_server.take_if(|s| s == server_id);
        })
    }

    /// The server asked to be forgotten.
    pub fn unpair(&mut self, server_id: &str) -> io::Result<()> {
        self.change(|v| v.records.retain(|r| r.server_id != server_id))
    }

    pub fn set_last_server(&mut self, server_id: &str) -> io::Result<()> {
        self.change(|v| v.last_server = Some(server_id.to_string()))
    }

    pub fn set_output_delay(&mut self, ms: u16) -> io::Result<()> {
        self.change(|v| v.output_delay_ms = ms.min(MAX_DELAY_MS))
    }

    fn save(&self) -> io::Result<()> {
        let text = serde_json::to_vec_pretty(&self.vault.written()).map_err(io::Error::other)?;
        let new = self.path.with_extension("new");
        // What a power cut left; `create_new` then never follows a link nor keeps another's mode.
        match fs::remove_file(&new) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => return Err(e),
            _ => {}
        }
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&new)?;
        file.write_all(&text)?;
        file.sync_all()?;
        fs::rename(&new, &self.path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory of its own, gone at the end.
    struct Dir(PathBuf);

    impl Dir {
        fn new(name: &str) -> Dir {
            let d = std::env::temp_dir().join(format!("sendspin-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&d);
            fs::create_dir_all(&d).unwrap();
            Dir(d)
        }

        fn file(&self) -> PathBuf {
            self.0.join("sendspin.json")
        }
    }

    impl Drop for Dir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn mode(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn the_player_is_the_same_after_a_restart() {
        let dir = Dir::new("same");
        let mut store = Store::open(&dir.file()).unwrap();
        assert_eq!(mode(&dir.file()), 0o600);
        store.approve("one", "One").unwrap();
        store.approve("one", "Another name").unwrap();
        store.approve("two", "Two").unwrap();
        store.set_last_server("one").unwrap();
        store.set_output_delay(9000).unwrap();
        store
            .change(|v| {
                v.records.push(Record {
                    server_id: v.identity.id(),
                    psk: Secret::new([5; 32]),
                });
            })
            .unwrap();
        let again = Store::open(&dir.file()).unwrap();
        assert_eq!(again.vault(), store.vault());
        let names = again.vault().approved.iter().map(|s| s.name.as_str());
        assert_eq!(names.collect::<Vec<_>>(), ["One", "Two"]);
        assert_eq!(again.vault().output_delay_ms, MAX_DELAY_MS);
        assert!(!dir.file().with_extension("new").exists());

        let id = store.vault().identity.id();
        store.unpair("another").unwrap();
        assert_eq!(store.vault().records.len(), 1);
        store.unpair(&id).unwrap();
        assert!(store.vault().records.is_empty());
        store.forget("one").unwrap();
        let again = Store::open(&dir.file()).unwrap();
        assert!(!again.vault().is_approved("one") && again.vault().is_approved("two"));
        assert_eq!(again.vault().last_server, None);
        assert_eq!(again.vault().identity.id(), id);
    }

    #[test]
    fn a_file_open_to_others_is_closed() {
        let dir = Dir::new("mode");
        Store::open(&dir.file()).unwrap();
        fs::set_permissions(dir.file(), fs::Permissions::from_mode(0o644)).unwrap();
        Store::open(&dir.file()).unwrap();
        assert_eq!(mode(&dir.file()), 0o600);
    }

    #[test]
    fn a_broken_file_is_put_aside_not_lost() {
        let dir = Dir::new("broken");
        let good = Store::open(&dir.file()).unwrap();
        let text = fs::read_to_string(dir.file()).unwrap();
        for broken in [
            &text[..text.len() / 2],
            "",
            &text.replace("\"version\": 1", "\"version\": 2"),
            &text.replace(&to_base64(good.vault().pairing_psk.expose()), "short"),
        ] {
            fs::write(dir.file(), broken).unwrap();
            let new = Store::open(&dir.file()).unwrap();
            assert_ne!(new.vault().identity, good.vault().identity);
            let aside = fs::read_to_string(dir.file().with_extension("bad")).unwrap();
            assert_eq!(aside, broken);
        }
    }

    #[test]
    fn a_disk_that_does_not_answer_makes_no_new_player() {
        let dir = Dir::new("disk");
        // A directory where the file should be: it opens, it does not read.
        fs::create_dir(dir.file()).unwrap();
        assert!(Store::open(&dir.file()).is_err());
        assert!(dir.file().is_dir());
        assert!(Store::open(&dir.0.join("not/there")).is_err());
    }

    #[test]
    fn the_list_of_a_yes_has_an_end() {
        let dir = Dir::new("many");
        let mut store = Store::open(&dir.file()).unwrap();
        for n in 0..MAX_APPROVED + 2 {
            store.approve(&n.to_string(), "").unwrap();
        }
        assert_eq!(store.vault().approved.len(), MAX_APPROVED);
        assert!(!store.vault().is_approved("1") && store.vault().is_approved("2"));
    }
}

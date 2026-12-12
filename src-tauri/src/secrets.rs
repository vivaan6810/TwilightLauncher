//! Microsoft tokens of Java-only accounts live in the OS keychain: the Secret Service on Linux
//! (through oo7, no system library) and Credential Manager on Windows. `state.json` then keeps
//! only `secrets_in_keychain`. When no keychain answers, tokens stay in `state.json` as before,
//! so a missing or locked keychain never signs anyone out. Linked Horizon accounts keep their
//! secrets in Horizon's own keychain entries and never pass through here.
use std::{future::Future, pin::Pin, time::Duration};

use serde::{Deserialize, Serialize};

use crate::AppContext;
use twilight_core::models::AccountType;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tokens {
    pub access_token: Option<String>,
    pub refresh_token: Option<String>,
}

pub type Pending<'a, T> = Pin<Box<dyn Future<Output = Result<T, String>> + Send + 'a>>;

pub trait SecretStore: Send + Sync {
    fn get<'a>(&'a self, key: &'a str) -> Pending<'a, Option<String>>;
    fn set<'a>(&'a self, key: &'a str, value: &'a str) -> Pending<'a, ()>;
    fn delete<'a>(&'a self, key: &'a str) -> Pending<'a, ()>;
}

/// A keychain can wait on an unlock prompt or a stuck service; never wait longer than this.
const LIMIT: Duration = Duration::from_secs(15);

async fn bounded<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::time::timeout(LIMIT, work).await.unwrap_or_else(|_| Err("The system keychain did not answer.".into()))
}

pub async fn load(store: &dyn SecretStore, account_id: &str) -> Result<Option<Tokens>, String> {
    match bounded(store.get(account_id)).await? {
        None => Ok(None),
        Some(text) => serde_json::from_str(&text).map(Some).map_err(|_| "The saved sign-in in the keychain is unreadable.".into()),
    }
}

async fn save(store: &dyn SecretStore, account_id: &str, tokens: &Tokens) -> Result<(), String> {
    let text = serde_json::to_string(tokens).map_err(|_| "Could not prepare the sign-in for the keychain.")?;
    bounded(store.set(account_id, &text)).await
}

pub async fn forget(store: &dyn SecretStore, account_id: &str) -> Result<(), String> {
    bounded(store.delete(account_id)).await
}

/// Move one account's current tokens into the keychain and drop them from `state.json`. On any
/// keychain failure the tokens are written to `state.json` instead, exactly as before.
pub async fn secure(ctx: &AppContext, account_id: &str) {
    let Some(tokens) = ({
        let Ok(state) = ctx.state.lock() else { return };
        state.accounts.iter().find(|a| a.id == account_id && eligible(a))
            .map(|a| Tokens { access_token: a.access_token.clone(), refresh_token: a.refresh_token.clone() })
    }) else { return };
    let empty = tokens.access_token.is_none() && tokens.refresh_token.is_none();
    let stored = if empty { forget(ctx.secrets.as_ref(), account_id).await } else { save(ctx.secrets.as_ref(), account_id, &tokens).await };
    if let Err(reason) = &stored {
        eprintln!("[accounts] keychain: unavailable, sign-in kept in launcher state ({reason})");
    }
    let Ok(mut state) = ctx.state.lock() else { return };
    let mut next = state.clone();
    let Some(account) = next.accounts.iter_mut().find(|a| a.id == account_id) else { return };
    // A newer renewal changed the tokens meanwhile; it secures its own copy.
    if account.access_token != tokens.access_token || account.refresh_token != tokens.refresh_token { return; }
    let in_keychain = stored.is_ok() && !empty;
    if account.secrets_in_keychain == in_keychain { return; }
    account.secrets_in_keychain = in_keychain;
    if twilight_core::save_state(&ctx.paths, &next).is_ok() { *state = next; }
}

/// Load tokens kept in the keychain into memory (never into `state.json`). Returns whether the
/// account now has tokens in memory.
pub async fn hydrate(ctx: &AppContext, account_id: &str) -> Result<bool, String> {
    let needed = ctx.state.lock().map_err(|_| "Accounts unavailable.")?.accounts.iter()
        .find(|a| a.id == account_id)
        .is_some_and(|a| a.secrets_in_keychain && a.access_token.is_none() && a.refresh_token.is_none());
    if !needed { return Ok(true); }
    let Some(tokens) = load(ctx.secrets.as_ref(), account_id).await? else { return Ok(false) };
    let mut state = ctx.state.lock().map_err(|_| "Accounts unavailable.")?;
    if let Some(account) = state.accounts.iter_mut().find(|a| a.id == account_id && a.secrets_in_keychain) {
        if account.access_token.is_none() && account.refresh_token.is_none() {
            account.access_token = tokens.access_token;
            account.refresh_token = tokens.refresh_token;
        }
    }
    Ok(true)
}

/// At startup: move tokens still in `state.json` into the keychain, and load the rest.
pub async fn startup(ctx: &AppContext) {
    let ids: Vec<(String, bool)> = match ctx.state.lock() {
        Ok(state) => state.accounts.iter().filter(|a| eligible(a)).map(|a| (a.id.clone(), a.secrets_in_keychain)).collect(),
        Err(_) => return,
    };
    for (id, in_keychain) in ids {
        if in_keychain {
            if let Err(reason) = hydrate(ctx, &id).await {
                eprintln!("[accounts] keychain: could not load a saved sign-in ({reason})");
            }
        } else {
            secure(ctx, &id).await;
        }
    }
}

fn eligible(account: &twilight_core::models::Account) -> bool {
    account.account_type == AccountType::Microsoft
        && !account.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX)
}

const SERVICE: &str = "io.vivo6810.TwilightLauncher";

/// The platform keychain.
pub fn system() -> Box<dyn SecretStore> {
    Box::new(SystemStore)
}

pub struct SystemStore;

#[cfg(target_os = "linux")]
impl SystemStore {
    fn attributes(key: &str) -> [(&'static str, String); 2] {
        [("application", SERVICE.to_owned()), ("account", key.to_owned())]
    }
}

#[cfg(target_os = "linux")]
impl SecretStore for SystemStore {
    fn get<'a>(&'a self, key: &'a str) -> Pending<'a, Option<String>> {
        Box::pin(async move {
            let keyring = oo7::Keyring::new().await.map_err(|_| "No Secret Service is available.")?;
            let items = keyring.search_items(&Self::attributes(key)).await.map_err(|_| "The keychain could not be searched.")?;
            let Some(item) = items.first() else { return Ok(None) };
            if item.is_locked().await.unwrap_or(true) {
                item.unlock().await.map_err(|_| "The keychain is locked.")?;
            }
            let secret = item.secret().await.map_err(|_| "The keychain item could not be read.")?;
            String::from_utf8(secret.as_bytes().to_vec()).map(Some).map_err(|_| "The keychain item is not text.".into())
        })
    }

    fn set<'a>(&'a self, key: &'a str, value: &'a str) -> Pending<'a, ()> {
        Box::pin(async move {
            let keyring = oo7::Keyring::new().await.map_err(|_| "No Secret Service is available.")?;
            keyring.create_item("Twilight Launcher Microsoft sign-in", &Self::attributes(key), oo7::Secret::text(value), true)
                .await.map_err(|_| "The keychain refused the sign-in.".into())
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> Pending<'a, ()> {
        Box::pin(async move {
            let keyring = oo7::Keyring::new().await.map_err(|_| "No Secret Service is available.")?;
            keyring.delete(&Self::attributes(key)).await.map_err(|_| "The keychain item could not be removed.".into())
        })
    }
}

/// Credential Manager stores at most 2560 bytes per credential (UTF-16), so long tokens are kept
/// in pieces: the first under the account's key with the piece count, the rest under `key.N`.
#[cfg(any(windows, test))]
const PIECE: usize = 1000;

#[cfg(any(windows, test))]
fn split_pieces(value: &str) -> Vec<String> {
    let mut pieces = Vec::new();
    let mut rest = value;
    while !rest.is_empty() {
        let mut end = rest.len().min(PIECE);
        while !rest.is_char_boundary(end) { end -= 1; }
        pieces.push(rest[..end].to_owned());
        rest = &rest[end..];
    }
    if pieces.is_empty() { pieces.push(String::new()); }
    let count = pieces.len();
    pieces[0] = format!("{count}\n{}", pieces[0]);
    pieces
}

#[cfg(any(windows, test))]
fn piece_key(key: &str, n: usize) -> String {
    if n == 0 { key.to_owned() } else { format!("{key}.{n}") }
}

/// The piece count and the first piece's text.
#[cfg(any(windows, test))]
fn first_piece(text: &str) -> Option<(usize, &str)> {
    let (count, rest) = text.split_once('\n')?;
    let count = count.parse().ok().filter(|n| (1..=64).contains(n))?;
    Some((count, rest))
}

#[cfg(windows)]
impl SecretStore for SystemStore {
    fn get<'a>(&'a self, key: &'a str) -> Pending<'a, Option<String>> {
        let key = key.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || -> Result<Option<String>, String> {
                let read = |n: usize| -> Result<Option<String>, String> {
                    let entry = keyring::Entry::new(SERVICE, &piece_key(&key, n)).map_err(|_| "Credential Manager is unavailable.")?;
                    match entry.get_password() {
                        Ok(value) => Ok(Some(value)),
                        Err(keyring::Error::NoEntry) => Ok(None),
                        Err(_) => Err("Credential Manager could not be read.".into()),
                    }
                };
                let Some(first) = read(0)? else { return Ok(None) };
                let (count, text) = first_piece(&first).ok_or("The saved sign-in is damaged.")?;
                let mut value = text.to_owned();
                for n in 1..count {
                    value.push_str(&read(n)?.ok_or("The saved sign-in is incomplete.")?);
                }
                Ok(Some(value))
            }).await.map_err(|_| "Credential Manager could not be read.".to_string())?
        })
    }

    fn set<'a>(&'a self, key: &'a str, value: &'a str) -> Pending<'a, ()> {
        let (key, value) = (key.to_owned(), value.to_owned());
        Box::pin(async move {
            tokio::task::spawn_blocking(move || -> Result<(), String> {
                let previous = keyring::Entry::new(SERVICE, &key).ok().and_then(|e| e.get_password().ok())
                    .and_then(|text| first_piece(&text).map(|(count, _)| count)).unwrap_or(1);
                let pieces = split_pieces(&value);
                // Later pieces first, so a reader never sees a new count with old pieces.
                for (n, piece) in pieces.iter().enumerate().rev() {
                    keyring::Entry::new(SERVICE, &piece_key(&key, n)).and_then(|e| e.set_password(piece))
                        .map_err(|_| "Credential Manager refused the sign-in.")?;
                }
                for n in pieces.len()..previous {
                    let _ = keyring::Entry::new(SERVICE, &piece_key(&key, n)).and_then(|e| e.delete_credential());
                }
                Ok(())
            }).await.map_err(|_| "Credential Manager refused the sign-in.".to_string())?
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> Pending<'a, ()> {
        let key = key.to_owned();
        Box::pin(async move {
            tokio::task::spawn_blocking(move || -> Result<(), String> {
                let count = keyring::Entry::new(SERVICE, &key).ok().and_then(|e| e.get_password().ok())
                    .and_then(|text| first_piece(&text).map(|(count, _)| count)).unwrap_or(1);
                for n in 0..count {
                    match keyring::Entry::new(SERVICE, &piece_key(&key, n)).and_then(|e| e.delete_credential()) {
                        Ok(()) | Err(keyring::Error::NoEntry) => {}
                        Err(_) => return Err("Credential Manager could not remove the sign-in.".into()),
                    }
                }
                Ok(())
            }).await.map_err(|_| "Credential Manager could not remove the sign-in.".to_string())?
        })
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
impl SecretStore for SystemStore {
    fn get<'a>(&'a self, _: &'a str) -> Pending<'a, Option<String>> { Box::pin(async { Err("No supported keychain.".into()) }) }
    fn set<'a>(&'a self, _: &'a str, _: &'a str) -> Pending<'a, ()> { Box::pin(async { Err("No supported keychain.".into()) }) }
    fn delete<'a>(&'a self, _: &'a str) -> Pending<'a, ()> { Box::pin(async { Err("No supported keychain.".into()) }) }
}

/// An in-memory keychain for tests; `broken` makes every call fail like a missing keychain.
#[cfg(test)]
#[derive(Default)]
pub struct MemoryStore {
    pub items: std::sync::Mutex<std::collections::HashMap<String, String>>,
    pub broken: std::sync::atomic::AtomicBool,
}

#[cfg(test)]
impl MemoryStore {
    fn check(&self) -> Result<(), String> {
        if self.broken.load(std::sync::atomic::Ordering::SeqCst) { Err("No Secret Service is available.".into()) } else { Ok(()) }
    }
}

#[cfg(test)]
impl SecretStore for std::sync::Arc<MemoryStore> {
    fn get<'a>(&'a self, key: &'a str) -> Pending<'a, Option<String>> {
        Box::pin(async move { self.check()?; Ok(self.items.lock().unwrap().get(key).cloned()) })
    }
    fn set<'a>(&'a self, key: &'a str, value: &'a str) -> Pending<'a, ()> {
        Box::pin(async move { self.check()?; self.items.lock().unwrap().insert(key.into(), value.into()); Ok(()) })
    }
    fn delete<'a>(&'a self, key: &'a str) -> Pending<'a, ()> {
        Box::pin(async move { self.check()?; self.items.lock().unwrap().remove(key); Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_tokens_are_split_into_credential_manager_sized_pieces() {
        let token = "a".repeat(2500);
        let pieces = split_pieces(&token);
        assert_eq!(pieces.len(), 3);
        assert!(pieces.iter().all(|piece| piece.len() <= PIECE + 3));
        let (count, first) = first_piece(&pieces[0]).unwrap();
        assert_eq!(count, 3);
        assert_eq!([first, &pieces[1], &pieces[2]].concat(), token);
        assert_eq!(piece_key("acct", 0), "acct");
        assert_eq!(piece_key("acct", 2), "acct.2");
        let short = split_pieces("x");
        assert_eq!(short, ["1\nx"]);
        assert!(first_piece("not a count").is_none());
    }
}

//! Microsoft tokens of Java-only accounts live in the OS keychain: the Secret Service on Linux
//! (through oo7, no system library) and Credential Manager on Windows. `state.json` then keeps
//! only `secrets_in_keychain`. When no keychain answers, tokens stay in `state.json` as before,
//! so a missing or locked keychain never signs anyone out. Linked Horizon accounts keep their
//! secrets in Horizon's own keychain entries and never pass through here.
use std::{future::Future, pin::Pin, time::Duration};

use serde::{Deserialize, Serialize};

use crate::AppContext;
use twilight_core::auth::keychain_eligible as eligible;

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
const LIMIT: Duration = if cfg!(test) { Duration::from_millis(200) } else { Duration::from_secs(15) };
const NO_ANSWER: &str = "The system keychain did not answer.";
/// Set when a call times out, so startup can stop trying the remaining accounts.
static LAST_TIMEOUT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

async fn bounded<T>(work: impl Future<Output = Result<T, String>>) -> Result<T, String> {
    tokio::time::timeout(LIMIT, work).await.unwrap_or_else(|_| {
        LAST_TIMEOUT.store(true, std::sync::atomic::Ordering::SeqCst);
        Err(NO_ANSWER.into())
    })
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

/// Move one account's current tokens into the keychain and drop them from `state.json`. When no
/// keychain answers, the tokens are written to `state.json` instead, exactly as before.
///
/// Every keychain write and deletion runs under `ctx.keychain_lock` and uses the tokens that are
/// current once the lock is held, so an older write can never land after a newer one. Returns an
/// error only when the keychain took the tokens but `state.json` could not be updated, which the
/// user is told about; the tokens then remain in `state.json` and migration is retried later.
pub async fn secure(ctx: &AppContext, account_id: &str) -> Result<(), Unsaved> {
    let _keychain = ctx.keychain_lock.lock().await;
    let Some(tokens) = current_tokens(ctx, account_id) else { return Ok(()) };
    let empty = tokens.access_token.is_none() && tokens.refresh_token.is_none();
    let stored = if empty { forget(ctx.secrets.as_ref(), account_id).await } else { save(ctx.secrets.as_ref(), account_id, &tokens).await };
    if let Err(reason) = &stored {
        eprintln!("[accounts] keychain: unavailable, sign-in kept in launcher state ({reason})");
        // An entry that could not be emptied must not be loaded again later.
        if empty { remember_cleanup(ctx, account_id); }
    }
    let in_keychain = stored.is_ok() && !empty;
    // The state lock is released before any further keychain call.
    let removed = {
        let mut state = ctx.state.lock().map_err(|_| Unsaved { committed: false, message: "Accounts unavailable.".into() })?;
        let mut next = state.clone();
        match next.accounts.iter_mut().find(|a| a.id == account_id) {
            None => true,
            Some(account) => {
                // A renewal changed the tokens meanwhile; its own `secure` call writes the newer ones.
                if account.access_token != tokens.access_token || account.refresh_token != tokens.refresh_token
                    || account.secrets_in_keychain == in_keychain {
                    return Ok(());
                }
                account.secrets_in_keychain = in_keychain;
                return match twilight_core::save_state(&ctx.paths, &next) {
                    Ok(()) => { *state = next; Ok(()) }
                    Err(error) if in_keychain => {
                        eprintln!("[accounts] keychain: saved, but launcher state could not be updated ({error})");
                        Err(Unsaved { committed: true, message: "Your Microsoft sign-in was saved to the system keychain, but Twilight could not update its settings file, so the sign-in is also still stored there. Free some disk space; Twilight retries on the next start.".into() })
                    }
                    Err(error) => {
                        eprintln!("[accounts] keychain: unavailable and launcher state could not be saved ({error})");
                        Err(Unsaved { committed: false, message: "Twilight could not save your Microsoft sign-in: the system keychain is unavailable and the settings file could not be written. You will need to sign in again after restarting Twilight.".into() })
                    }
                };
            }
        }
    };
    // Removed while the keychain was being written: nothing may stay behind.
    if removed && in_keychain && forget(ctx.secrets.as_ref(), account_id).await.is_err() {
        remember_cleanup(ctx, account_id);
    }
    Ok(())
}

/// Why `secure` could not finish. `committed` means the tokens are stored somewhere durable.
#[derive(Debug)]
pub struct Unsaved {
    pub committed: bool,
    pub message: String,
}

fn current_tokens(ctx: &AppContext, account_id: &str) -> Option<Tokens> {
    let state = ctx.state.lock().ok()?;
    state.accounts.iter().find(|a| a.id == account_id && eligible(a))
        .map(|a| Tokens { access_token: a.access_token.clone(), refresh_token: a.refresh_token.clone() })
}

/// Delete a removed account's keychain entry, or record it for a retry at the next start.
pub async fn remove(ctx: &AppContext, account_id: &str) {
    let _keychain = ctx.keychain_lock.lock().await;
    if let Err(reason) = forget(ctx.secrets.as_ref(), account_id).await {
        eprintln!("[accounts] keychain: could not remove a deleted account's sign-in, will retry ({reason})");
        remember_cleanup(ctx, account_id);
    }
}

/// Remove every keychain entry owned by this installation before its data directory is deleted.
pub async fn forget_all(ctx: &AppContext) -> Result<Vec<(String, Tokens)>, String> {
    // Serialize the account snapshot, key reads and deletions with sign-in/token migration so no
    // credential can be created after the list of keys to clear has been collected.
    let _keychain = ctx.keychain_lock.lock().await;
    let mut ids: std::collections::HashSet<String> = ctx.state.lock()
        .map_err(|_| "Accounts unavailable.")?
        .accounts.iter()
        .filter(|account| eligible(account))
        .map(|account| account.id.clone())
        .collect();
    ids.extend(pending_cleanup(ctx));

    // Read all entries before deleting any. If a later delete fails, restore prior entries so the
    // launcher never keeps account rows whose credentials were partially erased.
    let mut saved = Vec::new();
    for id in ids {
        if let Some(tokens) = load(ctx.secrets.as_ref(), &id).await? {
            saved.push((id, tokens));
        }
    }
    let mut removed: Vec<(String, Tokens)> = Vec::new();
    for (id, tokens) in saved {
        match forget(ctx.secrets.as_ref(), &id).await {
            Ok(()) => removed.push((id, tokens)),
            Err(error) => {
                let mut rollback_error = None;
                for (key, value) in &removed {
                    if let Err(reason) = save(ctx.secrets.as_ref(), key, value).await {
                        rollback_error.get_or_insert(reason);
                    }
                }
                let detail = rollback_error.map(|reason| format!(" Credential rollback also failed: {reason}"))
                    .unwrap_or_default();
                return Err(format!("Could not clear saved sign-ins from the system keychain: {error}.{detail}"));
            }
        }
    }
    Ok(removed)
}

/// Restore entries removed by `forget_all` when uninstall could not be scheduled.
pub async fn restore_all(ctx: &AppContext, entries: &[(String, Tokens)]) -> Result<(), String> {
    let _keychain = ctx.keychain_lock.lock().await;
    let mut failures = Vec::new();
    for (id, tokens) in entries {
        if let Err(error) = save(ctx.secrets.as_ref(), id, tokens).await {
            failures.push(format!("{id}: {error}"));
        }
    }
    if failures.is_empty() {
        Ok(())
    } else {
        Err(format!("Could not restore every saved sign-in: {}", failures.join("; ")))
    }
}

fn cleanup_file(ctx: &AppContext) -> std::path::PathBuf {
    ctx.paths.root.join("keychain-cleanup")
}

fn pending_cleanup(ctx: &AppContext) -> Vec<String> {
    std::fs::read_to_string(cleanup_file(ctx)).unwrap_or_default()
        .lines().map(str::trim).filter(|id| !id.is_empty()).map(str::to_owned).collect()
}

fn write_cleanup(ctx: &AppContext, ids: &[String]) {
    let path = cleanup_file(ctx);
    let result = if ids.is_empty() {
        match std::fs::remove_file(&path) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) }
    } else {
        std::fs::write(&path, ids.join("\n") + "\n")
    };
    if let Err(error) = result { eprintln!("[accounts] keychain: could not record pending cleanup ({error})"); }
}

fn remember_cleanup(ctx: &AppContext, account_id: &str) {
    let mut ids = pending_cleanup(ctx);
    if !ids.iter().any(|id| id == account_id) { ids.push(account_id.to_owned()); }
    write_cleanup(ctx, &ids);
}

/// Load tokens kept in the keychain into memory (never into `state.json`). Returns whether the
/// account now has tokens in memory.
pub async fn hydrate(ctx: &AppContext, account_id: &str) -> Result<bool, String> {
    // Never interleaves with a keychain write or an invalidation of this account.
    let _keychain = ctx.keychain_lock.lock().await;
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

/// At startup: retry pending deletions, move tokens still in `state.json` into the keychain, and
/// load the rest. It takes no account lock: each step serializes on `keychain_lock`, and once
/// the keychain stops answering the remaining accounts are skipped instead of waiting 15 s each.
/// Returns messages to show the user.
pub async fn startup(ctx: &AppContext) -> Vec<String> {
    let mut notices = Vec::new();
    LAST_TIMEOUT.store(false, std::sync::atomic::Ordering::SeqCst);
    let pending = pending_cleanup(ctx);
    if !pending.is_empty() {
        let _keychain = ctx.keychain_lock.lock().await;
        let mut left = Vec::new();
        for (index, id) in pending.iter().enumerate() {
            if forget(ctx.secrets.as_ref(), id).await.is_err() { left.push(id.clone()); }
            // A keychain that stops answering must not stall startup once per pending
            // entry: keep the rest for the next start and load accounts on demand.
            if LAST_TIMEOUT.load(std::sync::atomic::Ordering::SeqCst) {
                left.extend(pending[index + 1..].iter().cloned());
                break;
            }
        }
        write_cleanup(ctx, &left);
    }
    let ids: Vec<(String, bool)> = match ctx.state.lock() {
        Ok(state) => state.accounts.iter().filter(|a| eligible(a)).map(|a| (a.id.clone(), a.secrets_in_keychain)).collect(),
        Err(_) => return notices,
    };
    if LAST_TIMEOUT.load(std::sync::atomic::Ordering::SeqCst) {
        eprintln!("[accounts] keychain: not answering; remaining accounts load on demand");
        return notices;
    }
    for (id, in_keychain) in ids {
        if in_keychain {
            if let Err(reason) = hydrate(ctx, &id).await {
                eprintln!("[accounts] keychain: could not load a saved sign-in ({reason})");
            }
        } else if let Err(problem) = secure(ctx, &id).await {
            notices.push(problem.message);
        }
        if LAST_TIMEOUT.load(std::sync::atomic::Ordering::SeqCst) {
            eprintln!("[accounts] keychain: not answering; remaining accounts load on demand");
            break;
        }
    }
    notices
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

/// Credential Manager stores at most 2560 bytes per credential (UTF-16), so long tokens are
/// written as pieces under a new generation (`key#G.N`) and only then published by rewriting a
/// small head entry (`v2 G COUNT`) under the account's key. Rewriting one credential is atomic, so
/// a reader always sees one complete generation: an interrupted write leaves the old head pointing
/// at the old pieces, which are deleted only after the new head is in place.
#[cfg(any(windows, test))]
trait Credentials {
    fn read(&self, key: &str) -> Result<Option<String>, String>;
    fn write(&self, key: &str, value: &str) -> Result<(), String>;
    fn remove(&self, key: &str) -> Result<(), String>;
}

#[cfg(any(windows, test))]
const PIECE: usize = 1000;
/// Readers reject a head with more pieces than this, so writers never produce one.
#[cfg(any(windows, test))]
const MAX_PIECES: usize = 64;

#[cfg(any(windows, test))]
fn split_pieces(value: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut rest = value;
    while !rest.is_empty() {
        let mut end = rest.len().min(PIECE);
        while !rest.is_char_boundary(end) { end -= 1; }
        pieces.push(&rest[..end]);
        rest = &rest[end..];
    }
    pieces
}

#[cfg(any(windows, test))]
fn piece_key(key: &str, generation: u32, n: usize) -> String {
    format!("{key}#{generation}.{n}")
}

#[cfg(any(windows, test))]
fn parse_head(text: &str) -> Option<(u32, usize)> {
    let mut parts = text.strip_prefix("v2 ")?.split(' ');
    let generation = parts.next()?.parse().ok()?;
    let count = parts.next()?.parse().ok().filter(|n| *n <= MAX_PIECES)?;
    parts.next().is_none().then_some((generation, count))
}

#[cfg(any(windows, test))]
fn read_pieces(store: &impl Credentials, key: &str) -> Result<Option<String>, String> {
    let Some(head) = store.read(key)? else { return Ok(None) };
    let (generation, count) = parse_head(&head).ok_or("The saved sign-in is damaged.")?;
    let mut value = String::new();
    for n in 0..count {
        value.push_str(&store.read(&piece_key(key, generation, n))?.ok_or("The saved sign-in is incomplete.")?);
    }
    Ok(Some(value))
}

#[cfg(any(windows, test))]
fn write_pieces(store: &impl Credentials, key: &str, value: &str) -> Result<(), String> {
    let previous = store.read(key)?.as_deref().and_then(parse_head);
    let generation = previous.map_or(1, |(g, _)| g.wrapping_add(1));
    let pieces = split_pieces(value);
    if pieces.len() > MAX_PIECES {
        return Err("The sign-in is too large for Credential Manager.".into());
    }
    for (n, piece) in pieces.iter().enumerate() {
        store.write(&piece_key(key, generation, n), piece)?;
    }
    store.write(key, &format!("v2 {generation} {}", pieces.len()))?;
    if let Some((old, count)) = previous {
        for n in 0..count { let _ = store.remove(&piece_key(key, old, n)); }
    }
    Ok(())
}

#[cfg(any(windows, test))]
fn delete_pieces(store: &impl Credentials, key: &str) -> Result<(), String> {
    if let Some((generation, count)) = store.read(key)?.as_deref().and_then(parse_head) {
        for n in 0..count { store.remove(&piece_key(key, generation, n))?; }
    }
    store.remove(key)
}

#[cfg(windows)]
struct CredentialManager;

#[cfg(windows)]
impl Credentials for CredentialManager {
    fn read(&self, key: &str) -> Result<Option<String>, String> {
        let entry = keyring::Entry::new(SERVICE, key).map_err(|_| "Credential Manager is unavailable.")?;
        match entry.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(_) => Err("Credential Manager could not be read.".into()),
        }
    }
    fn write(&self, key: &str, value: &str) -> Result<(), String> {
        keyring::Entry::new(SERVICE, key).and_then(|e| e.set_password(value))
            .map_err(|_| "Credential Manager refused the sign-in.".into())
    }
    fn remove(&self, key: &str) -> Result<(), String> {
        match keyring::Entry::new(SERVICE, key).and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(_) => Err("Credential Manager could not remove the sign-in.".into()),
        }
    }
}

/// At most one Credential Manager call runs at a time. A timed-out call cannot be cancelled once
/// its blocking thread has started, so later calls fail fast instead of piling up behind it.
#[cfg(windows)]
static WORKER_BUSY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

#[cfg(windows)]
struct WorkerSlot;

#[cfg(windows)]
impl Drop for WorkerSlot {
    fn drop(&mut self) { WORKER_BUSY.store(false, std::sync::atomic::Ordering::SeqCst); }
}

#[cfg(windows)]
async fn on_worker<T: Send + 'static>(work: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    use std::sync::atomic::Ordering::SeqCst;
    if WORKER_BUSY.compare_exchange(false, true, SeqCst, SeqCst).is_err() {
        return Err("Credential Manager is still busy with an earlier request.".into());
    }
    let slot = WorkerSlot;
    tokio::task::spawn_blocking(move || { let _slot = slot; work() })
        .await.map_err(|_| "Credential Manager stopped unexpectedly.".to_string())?
}

#[cfg(windows)]
impl SecretStore for SystemStore {
    fn get<'a>(&'a self, key: &'a str) -> Pending<'a, Option<String>> {
        let key = key.to_owned();
        Box::pin(on_worker(move || read_pieces(&CredentialManager, &key)))
    }
    fn set<'a>(&'a self, key: &'a str, value: &'a str) -> Pending<'a, ()> {
        let (key, value) = (key.to_owned(), value.to_owned());
        Box::pin(on_worker(move || write_pieces(&CredentialManager, &key, &value)))
    }
    fn delete<'a>(&'a self, key: &'a str) -> Pending<'a, ()> {
        let key = key.to_owned();
        Box::pin(on_worker(move || delete_pieces(&CredentialManager, &key)))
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
    /// Never answer, like a keychain waiting on an unlock prompt nobody sees.
    pub hang: std::sync::atomic::AtomicBool,
    pub calls: std::sync::atomic::AtomicUsize,
}

#[cfg(test)]
impl MemoryStore {
    async fn check(&self) -> Result<(), String> {
        use std::sync::atomic::Ordering::SeqCst;
        self.calls.fetch_add(1, SeqCst);
        if self.hang.load(SeqCst) { std::future::pending::<()>().await; }
        if self.broken.load(SeqCst) { Err("No Secret Service is available.".into()) } else { Ok(()) }
    }
}

#[cfg(test)]
impl SecretStore for std::sync::Arc<MemoryStore> {
    fn get<'a>(&'a self, key: &'a str) -> Pending<'a, Option<String>> {
        Box::pin(async move { self.check().await?; Ok(self.items.lock().unwrap().get(key).cloned()) })
    }
    fn set<'a>(&'a self, key: &'a str, value: &'a str) -> Pending<'a, ()> {
        Box::pin(async move { self.check().await?; self.items.lock().unwrap().insert(key.into(), value.into()); Ok(()) })
    }
    fn delete<'a>(&'a self, key: &'a str) -> Pending<'a, ()> {
        Box::pin(async move { self.check().await?; self.items.lock().unwrap().remove(key); Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Credential Manager stand-in; `writes_left` simulates the process stopping mid-write.
    #[derive(Default)]
    struct FakeManager {
        items: std::cell::RefCell<std::collections::BTreeMap<String, String>>,
        writes_left: std::cell::Cell<Option<usize>>,
    }

    impl Credentials for FakeManager {
        fn read(&self, key: &str) -> Result<Option<String>, String> { Ok(self.items.borrow().get(key).cloned()) }
        fn write(&self, key: &str, value: &str) -> Result<(), String> {
            if let Some(left) = self.writes_left.get() {
                if left == 0 { return Err("stopped".into()); }
                self.writes_left.set(Some(left - 1));
            }
            assert!(value.len() <= PIECE, "a credential stays under Credential Manager's limit");
            self.items.borrow_mut().insert(key.into(), value.into());
            Ok(())
        }
        fn remove(&self, key: &str) -> Result<(), String> { self.items.borrow_mut().remove(key); Ok(()) }
    }

    #[test]
    fn long_tokens_round_trip_through_credential_manager_pieces() {
        let store = FakeManager::default();
        let token = "a".repeat(2500);
        write_pieces(&store, "acct", &token).unwrap();
        assert_eq!(read_pieces(&store, "acct").unwrap().as_deref(), Some(token.as_str()));
        assert_eq!(store.items.borrow().len(), 4, "head plus three pieces");
        let shorter = "b".repeat(10);
        write_pieces(&store, "acct", &shorter).unwrap();
        assert_eq!(read_pieces(&store, "acct").unwrap().as_deref(), Some(shorter.as_str()));
        assert_eq!(store.items.borrow().len(), 2, "the previous generation is removed");
        delete_pieces(&store, "acct").unwrap();
        assert!(store.items.borrow().is_empty());
        assert_eq!(read_pieces(&store, "acct").unwrap(), None);
    }

    #[test]
    fn an_interrupted_write_keeps_the_previous_complete_token() {
        let store = FakeManager::default();
        let old = "o".repeat(1500);
        write_pieces(&store, "acct", &old).unwrap();
        for stop_after in 0..3 {
            store.writes_left.set(Some(stop_after));
            assert!(write_pieces(&store, "acct", &"n".repeat(2500)).is_err());
            store.writes_left.set(None);
            assert_eq!(read_pieces(&store, "acct").unwrap().as_deref(), Some(old.as_str()), "stopped after {stop_after} writes");
        }
        assert!(parse_head("v2 7 3").is_some() && parse_head("3\nold").is_none() && parse_head("v2 1 999").is_none());
        let oversized = "x".repeat(PIECE * MAX_PIECES + 1);
        assert!(write_pieces(&store, "acct", &oversized).is_err());
        assert_eq!(read_pieces(&store, "acct").unwrap().as_deref(), Some(old.as_str()), "nothing was written");
    }
}

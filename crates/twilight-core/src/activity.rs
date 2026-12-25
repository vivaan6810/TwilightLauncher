use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Visit {
    pub profile: String,
    pub kind: String,
    pub name: String,
    pub start: i64,
    pub end: i64,
}

pub struct Session {
    file: PathBuf,
    visits: Vec<Visit>,
}

impl Session {
    pub fn new(root: &Path, profile: &str, now: i64) -> Self {
        Self {
            file: root
                .join("activity")
                .join(format!("{}.json", uuid::Uuid::new_v4())),
            visits: vec![Visit {
                profile: profile.into(),
                kind: "other".into(),
                name: "Menu / unidentified".into(),
                start: now,
                end: now,
            }],
        }
    }

    pub fn observe(&mut self, line: &str, now: i64) {
        // Only client/server log events can change destinations. Chat messages can contain identical text.
        let Some((source, message)) = line.split_once("]: ") else { return; };
        if ![
            "Render thread/INFO",
            "Client thread/INFO",
            "Server thread/INFO",
        ]
        .iter()
        .any(|s| source.contains(s))
            && !(source.contains("Server Connector #") && source.ends_with("/INFO"))
        {
            return;
        }
        // `new` seeds one visit and visits are only ever appended.
        let Some(last) = self.visits.last_mut() else { return };
        let address_value;
        let next = if let Some(name) = message
            .strip_prefix("Connecting to a realm ")
            .or_else(|| message.strip_prefix("Connecting to Realm "))
        {
            ("realm", name)
        } else if message == "Connecting to a realm" {
            ("realm", "Unidentified Realm")
        } else if let Some(address) = message.strip_prefix("Connecting to ") {
            if last.kind == "realm" {
                return;
            }
            address_value = crate::recent::logged_address(address);
            let Some(address) = address_value.as_deref() else { return; };
            ("server", address)
        } else if message.starts_with("Starting integrated minecraft server") {
            ("world", "Unidentified world")
        } else if let Some(name) = message
            .strip_prefix("Preparing level \"")
            .and_then(|s| s.strip_suffix('"'))
        {
            ("world", name)
        } else if let Some(name) = message
            .strip_prefix("Saving chunks for level 'ServerLevel[")
            .and_then(|s| s.split_once("]"))
            .map(|p| p.0)
        {
            if last.kind == "world" && last.name == "Unidentified world" {
                last.name = name.chars().take(256).collect();
            }
            return;
        } else if message == "Stopping server" {
            // World name is commonly printed while saving, after this marker.
            return;
        } else if message.starts_with("Disconnected from")
            || message.starts_with("Lost connection")
            || message.starts_with("Stopping worker threads")
            || message == "All dimensions are saved"
            || message == "ThreadedAnvilChunkStorage: All dimensions are saved"
        {
            ("other", "Menu / unidentified")
        } else {
            return;
        };
        if next.1.is_empty() {
            return;
        }
        if last.kind == "world" && last.name == "Unidentified world" && next.0 == "world" {
            last.name = next.1.chars().take(256).collect();
            return;
        }
        let name: String = next.1.chars().take(256).collect();
        if last.kind == next.0 && last.name == name {
            return;
        }
        let now = now.max(last.start);
        last.end = now;
        let profile = last.profile.clone();
        self.visits.push(Visit {
            profile,
            kind: next.0.into(),
            name,
            start: now,
            end: now,
        });
    }

    /// True while the session holds nothing but the "Menu / unidentified" seed.
    pub fn unidentified(&self) -> bool {
        self.visits.len() == 1 && self.visits[0].kind == "other"
    }

    /// Record a destination the launcher picked itself (`--world`, `--server`).
    ///
    /// `observe` can only read Minecraft: Java Edition's log lines, so a Rust
    /// Edition session — and any Java session whose log never names the world —
    /// used to stay "Menu / unidentified" forever and never reached "Jump back
    /// in" or Statistics. The launcher already knows where it is sending the
    /// player, so say so at the start of the session.
    pub fn entered(&mut self, kind: &str, name: &str, now: i64) {
        let name: String = name.chars().take(256).collect();
        if name.is_empty() || (kind != "world" && kind != "server") { return; }
        // Read before borrowing the last visit: the placeholder is only ever first.
        let sole_visit = self.visits.len() == 1;
        let Some(last) = self.visits.last_mut() else { return; };
        let now = now.max(last.start);
        if sole_visit && last.kind == "other" {
            // The session still holds nothing but the placeholder. Periodic
            // checkpoints may already have advanced its end, so name it instead
            // of appending: the whole session belongs to this destination.
            last.kind = kind.into();
            last.name = name;
            return;
        }
        if last.kind == kind && last.name == name {
            last.end = now;
            return;
        }
        last.end = now;
        let profile = last.profile.clone();
        self.visits.push(Visit {
            profile,
            kind: kind.into(),
            name,
            start: now,
            end: now,
        });
    }

    pub fn checkpoint(&mut self, now: i64) -> Result<()> {
        let Some(last) = self.visits.last_mut() else { return Ok(()) };
        last.end = now.max(last.start);
        let dir = self.file.parent().context("Activity file has no parent directory")?;
        fs::create_dir_all(dir)?;
        let file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(file.as_file(), &self.visits)?;
        file.persist(&self.file)?;
        Ok(())
    }
}

/// One file per launch, and nothing ever deletes them. Reading the newest slice
/// keeps a poll cheap instead of making it grow with the account's lifetime.
const MAX_HISTORY_FILES: usize = 1_200;

pub fn history(root: &Path) -> Result<Vec<Visit>> {
    let entries = match fs::read_dir(root.join("activity")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e.into()),
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = Vec::new();
    for entry in entries {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let at = path
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        files.push((at, path));
    }
    files.sort_by(|a, b| b.0.cmp(&a.0));
    files.truncate(MAX_HISTORY_FILES);
    let mut all = Vec::new();
    for (_, path) in files {
        if let Ok(file) = fs::File::open(path) {
            if let Ok(visits) = serde_json::from_reader::<_, Vec<Visit>>(file) {
                all.extend(visits);
            }
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn records_native_server_connector_without_a_render_thread_prefix() -> Result<()> {
        let root = tempfile::tempdir()?;
        let mut session = Session::new(root.path(), "rust-profile", 5);
        session.observe("[12:00:00] [Server Connector #1/INFO]: Connecting to Example.net, 25570", 6);
        let last = session.visits.last().unwrap();
        assert_eq!((last.kind.as_str(), last.name.as_str()), ("server", "example.net:25570"));
        Ok(())
    }
    #[test]
    fn a_launched_destination_replaces_the_place_holder() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session = Session::new(dir.path(), "rust-profile", 10);
        // A Rust Edition session prints nothing `observe` can read, so the
        // launcher names the destination itself.
        session.entered("world", "Twilight Survival", 10);
        let last = session.visits.last().unwrap();
        assert_eq!((last.kind.as_str(), last.name.as_str()), ("world", "Twilight Survival"));
        assert_eq!(session.visits.len(), 1, "the placeholder is replaced, not kept");
        session.entered("server", "mc.example.com", 12);
        session.entered("server", "mc.example.com", 18);
        assert_eq!(session.visits.len(), 2, "repeating the same destination adds nothing");
        let last = session.visits.last().unwrap();
        assert_eq!((last.kind.as_str(), last.name.as_str()), ("server", "mc.example.com"));
        session.checkpoint(20)?;
        let records = history(dir.path())?;
        assert_eq!(records.iter().map(|v| v.end - v.start).sum::<i64>(), 10);
        Ok(())
    }

    #[test]
    fn quoting_the_save_marker_in_chat_does_not_end_playtime() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut session = Session::new(dir.path(), "Profile", 10);
        session.entered("world", "Home", 10);
        session.observe("[12:00:05] [Render thread/INFO]: [CHAT] <Alex> All dimensions are saved", 15);
        session.observe("[12:00:20] [Server thread/INFO]: ThreadedAnvilChunkStorage: All dimensions are saved", 30);
        session.checkpoint(35)?;
        let visits = history(dir.path())?;
        assert_eq!(visits.len(), 2);
        assert_eq!((visits[0].name.as_str(), visits[0].start, visits[0].end), ("Home", 10, 30));
        assert_eq!((visits[1].kind.as_str(), visits[1].start, visits[1].end), ("other", 30, 35));
        Ok(())
    }

    #[test]
    fn tracks_destinations_and_replaces_checkpoints() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut s = Session::new(dir.path(), "Profile", 1);
        for (time, message) in [
            (3, "Starting integrated minecraft server version X"),
            (8, "Saving chunks for level 'ServerLevel[Home]'/x"),
            (12, "All dimensions are saved"),
            (20, "Connecting to mc.example, 25565"),
            (24, "[CHAT] Connecting to fake"),
            (30, "Disconnected from Server"),
            (34, "Connecting to Realm Friends"),
        ] {
            s.observe(&format!("[12:00:00] [Render thread/INFO]: {message}"), time);
        }
        s.checkpoint(36)?;
        s.checkpoint(40)?;
        let records = history(dir.path())?;
        assert_eq!(records.iter().map(|v| v.end - v.start).sum::<i64>(), 39);
        for (name, secs) in [("Home", 9), ("mc.example", 10), ("Friends", 6)] {
            assert!(records
                .iter()
                .any(|v| v.name == name && v.end - v.start == secs));
        }
        Ok(())
    }
}

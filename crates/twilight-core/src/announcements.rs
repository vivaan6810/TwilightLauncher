//! Launcher announcements: the backend's latest notice, seen-once records,
//! and expiry. Display/scheduling lives in the frontend; everything here is
//! pure so the one-time guarantees are unit-testable without a UI.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// How many seen keys to keep. The endpoint only ever returns the latest
/// announcement, so a short FIFO tail is plenty and keeps state file small.
pub const MAX_SEEN_ANNOUNCEMENTS: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnnouncementLevel {
    Critical,
    Warning,
    /// Unknown (or future) levels degrade to informational instead of
    /// failing the whole announcement.
    #[serde(other)]
    #[default]
    Info,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Announcement {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub level: AnnouncementLevel,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub expires_at: Option<String>,
    #[serde(default)]
    pub url: Option<String>,
}

fn capped(text: &str, max_chars: usize) -> String {
    text.trim().chars().take(max_chars).collect()
}

fn sanitized_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 2048 {
        return None;
    }
    // The launcher only opens HTTPS links (see open_project_link); anything
    // else would render a dead button, so drop it here instead.
    let url = reqwest::Url::parse(trimmed).ok()?;
    if url.scheme() != "https" || !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some(trimmed.to_string())
}

impl Announcement {
    /// Trim/cap backend-controlled text and drop unusable payloads. Returns
    /// None when there is nothing honest to show (no id or no title).
    pub fn sanitized(mut self) -> Option<Self> {
        self.id = capped(&self.id, 200);
        self.title = capped(&self.title, 200);
        self.body = capped(&self.body, 5000);
        self.created_at = capped(&self.created_at, 64);
        self.updated_at = capped(&self.updated_at, 64);
        self.expires_at = self.expires_at.as_deref().map(|v| capped(v, 64)).filter(|v| !v.is_empty());
        self.url = self.url.as_deref().and_then(sanitized_url);
        if self.id.is_empty() || self.title.is_empty() {
            return None;
        }
        Some(self)
    }

    pub fn is_expired_at(&self, now: DateTime<Utc>) -> bool {
        let Some(expires) = self.expires_at.as_deref() else { return false };
        // An unparseable expiry is treated as already expired: showing a
        // notice whose lifetime we cannot reason about is worse than none.
        chrono::DateTime::parse_from_rfc3339(expires)
            .map(|time| time.with_timezone(&Utc) <= now)
            .unwrap_or(true)
    }

    pub fn key(&self) -> String {
        announcement_key(&self.id, &self.updated_at, &self.created_at)
    }
}

/// The seen-once identity of an announcement version. The separator cannot
/// appear in a sane id/timestamp pair collision (unlike ':'), and the
/// frontend computes the identical key to compare against stored values.
pub fn announcement_key(id: &str, updated_at: &str, created_at: &str) -> String {
    let version = updated_at.trim();
    let version = if version.is_empty() { created_at.trim() } else { version };
    format!("{}\u{1f}{}", id.trim(), version)
}

pub fn mark_seen(seen: &mut Vec<String>, announcement: &Announcement) -> bool {
    let key = announcement.key();
    if announcement.id.trim().is_empty() || key.len() > 512 || seen.iter().any(|k| k == &key) {
        return false;
    }
    seen.push(key);
    if seen.len() > MAX_SEEN_ANNOUNCEMENTS {
        let excess = seen.len() - MAX_SEEN_ANNOUNCEMENTS;
        seen.drain(..excess);
    }
    true
}

pub fn is_seen(seen: &[String], announcement: &Announcement) -> bool {
    let key = announcement.key();
    seen.iter().any(|k| k == &key)
}

/// The one displayability rule shared by the fetch command and tests:
/// unexpired, unseen, and actually present.
pub fn displayable(announcement: Option<Announcement>, seen: &[String], now: DateTime<Utc>) -> Option<Announcement> {
    announcement.filter(|a| !a.is_expired_at(now) && !is_seen(seen, a))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::LauncherSettings;

    fn sample() -> Announcement {
        Announcement {
            id: "launch-2026-12".into(),
            title: "Maintenance".into(),
            body: "Servers restart at 18:00 UTC.".into(),
            level: AnnouncementLevel::Warning,
            created_at: "2026-12-28T10:00:00Z".into(),
            updated_at: "2026-12-28T11:00:00Z".into(),
            expires_at: None,
            url: Some("https://example.com/news".into()),
        }
    }

    fn at(text: &str) -> DateTime<Utc> {
        DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc)
    }

    #[test]
    fn announcements_default_to_opted_in_for_old_state() {
        // State written before this setting existed has no field at all.
        let old: LauncherSettings = serde_json::from_str("{}").unwrap();
        assert!(old.announcements_enabled);
        assert!(old.seen_announcements.is_empty());
        assert!(LauncherSettings::default().announcements_enabled);
        // An explicit saved opt-out still round-trips.
        let off: LauncherSettings = serde_json::from_str(r#"{"announcements_enabled":false}"#).unwrap();
        assert!(!off.announcements_enabled);
    }

    #[test]
    fn seen_once_is_keyed_by_id_and_version() {
        let mut seen = Vec::new();
        let first = sample();
        assert!(mark_seen(&mut seen, &first));
        assert!(is_seen(&seen, &first));
        assert!(!mark_seen(&mut seen, &first), "second mark is a no-op");
        let mut updated = sample();
        updated.updated_at = "2026-12-28T12:00:00Z".into();
        assert!(!is_seen(&seen, &updated), "an edited announcement is a new version");
        assert!(mark_seen(&mut seen, &updated));
        let mut blank = sample();
        blank.id = "  ".into();
        assert!(!mark_seen(&mut seen, &blank));
    }

    #[test]
    fn seen_list_is_capped() {
        let mut seen = Vec::new();
        for i in 0..(MAX_SEEN_ANNOUNCEMENTS + 10) {
            let mut a = sample();
            a.id = format!("notice-{i}");
            assert!(mark_seen(&mut seen, &a));
        }
        assert_eq!(seen.len(), MAX_SEEN_ANNOUNCEMENTS);
        assert!(seen[0].starts_with("notice-10\u{1f}"));
    }

    #[test]
    fn expired_and_seen_are_not_displayable() {
        let now = at("2026-12-28T12:00:00Z");
        let mut expired = sample();
        expired.expires_at = Some("2026-12-28T11:59:59Z".into());
        assert!(displayable(Some(expired.clone()), &[], now).is_none());
        expired.expires_at = Some("not-a-date".into());
        assert!(displayable(Some(expired), &[], now).is_none(), "unparseable expiry hides");
        let mut seen = Vec::new();
        mark_seen(&mut seen, &sample());
        assert!(displayable(Some(sample()), &seen, now).is_none());
        assert!(displayable(Some(sample()), &[], now).is_some());
        assert!(displayable(None, &[], now).is_none());
    }

    #[test]
    fn sanitize_trims_caps_and_drops_bad_urls() {
        let mut a = sample();
        a.title = "  Hello  ".into();
        a.url = Some("http://example.com/insecure".into());
        let clean = a.clone().sanitized().unwrap();
        assert_eq!(clean.title, "Hello");
        assert_eq!(clean.url, None);
        let mut blank = sample();
        blank.title = "   ".into();
        assert!(blank.sanitized().is_none());
        let mut creds = sample();
        creds.url = Some("https://user:pw@example.com/x".into());
        assert_eq!(creds.sanitized().unwrap().url, None);
    }

    #[test]
    fn unknown_levels_fall_back_to_info() {
        let value: Announcement = serde_json::from_value(serde_json::json!({
            "id": "x", "title": "T", "body": "B", "level": "emergency",
            "created_at": "2026-12-28T10:00:00Z", "updated_at": "2026-12-28T10:00:00Z",
            "expires_at": null, "url": null
        })).unwrap();
        assert_eq!(value.level, AnnouncementLevel::Info);
    }
}

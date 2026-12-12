//! Errors returned to the UI as `{ code, message }`. The code lets the UI choose an action
//! (reconnect, retry) without matching message text; the message is always safe to show.
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CommandError {
    pub code: &'static str,
    pub message: String,
}

impl CommandError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }

    /// Launcher settings could not be written to disk.
    pub fn storage(error: impl std::fmt::Display) -> Self {
        Self::new("storage", format!("Could not save launcher settings: {error}"))
    }

    pub fn account_removed() -> Self {
        Self::new("account_removed", "This account was removed.")
    }

    /// Keep the code but put `prefix` in front of the message.
    pub fn context(mut self, prefix: &str) -> Self {
        self.message = format!("{prefix} {}", self.message);
        self
    }
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for CommandError {
    fn from(message: String) -> Self { Self::new("other", message) }
}

impl From<&str> for CommandError {
    fn from(message: &str) -> Self { Self::new("other", message) }
}

impl From<CommandError> for String {
    fn from(error: CommandError) -> Self { error.message }
}

impl From<twilight_core::horizon::SessionError> for CommandError {
    fn from(error: twilight_core::horizon::SessionError) -> Self {
        Self::new(error.category(), error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_as_code_and_message() {
        let error = CommandError::new("sign_in_required", "Sign in again.").context("Skin saved locally.");
        assert_eq!(serde_json::to_value(&error).unwrap(),
            serde_json::json!({"code": "sign_in_required", "message": "Skin saved locally. Sign in again."}));
        let plain: CommandError = "Account unavailable.".into();
        assert_eq!(plain.code, "other");
        assert_eq!(String::from(plain), "Account unavailable.");
    }
}

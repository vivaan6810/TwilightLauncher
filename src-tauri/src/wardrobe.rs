//! Wardrobe commands: importing, equipping and removing skins and capes, Mojang skin sync,
//! and official cape selection.
use base64::Engine;
use tauri::State;
use twilight_core::models::{AccountType, LauncherStateSnapshot, SkinVariant, WardrobeAssetKind, WardrobeItem};

use crate::{errors, microsoft, public_snapshot, AppContext};

#[tauri::command]
pub(crate) async fn import_and_equip_wardrobe_png(
    ctx: State<'_, AppContext>,
    account_id: String,
    name: String,
    base64_png: String,
    kind: WardrobeAssetKind,
    variant: SkinVariant,
) -> Result<LauncherStateSnapshot, errors::CommandError> {
    let _serial = ctx.skin_sync_lock.lock().await;
    let clean_b64 = base64_png
        .split(',')
        .last()
        .unwrap_or(&base64_png);
    let png_bytes = base64::engine::general_purpose::STANDARD
        .decode(clean_b64)
        .map_err(|e| format!("Invalid base64 PNG: {e}"))?;

    let sync_seq = {
        let _fs_guard = ctx.wardrobe_fs_lock.lock().await;

        twilight_core::auth::ensure_png_dimensions(&png_bytes, kind).map_err(|e| e.to_string())?;
        let mut item: WardrobeItem = twilight_core::auth::import_png_to_wardrobe(
            &ctx.paths,
            &png_bytes,
            &name,
            kind,
            variant,
        )
        .map_err(|e| e.to_string())?;

        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let mut staged = guard.clone();
        if let Some(existing) = staged
            .wardrobe
            .iter_mut()
            .find(|w| w.sha256 == item.sha256 && w.kind == item.kind)
        {
            if kind == WardrobeAssetKind::Skin {
                existing.variant = variant;
            }
        } else {
            if kind == WardrobeAssetKind::Skin {
                let next = staged.wardrobe.iter().filter(|item| item.kind == WardrobeAssetKind::Skin)
                    .filter_map(|item| item.name.strip_prefix("Skin ")?.parse::<u32>().ok())
                    .max().unwrap_or(0).saturating_add(1);
                item.name = format!("Skin {next}");
            }
            staged.wardrobe.insert(0, item.clone());
        }
        let mut needs_sync = false;
        if let Some(acct) = staged.accounts.iter_mut().find(|a| a.id == account_id) {
            match kind {
                WardrobeAssetKind::Skin => {
                    acct.skin_sha256 = Some(item.sha256.clone());
                    acct.skin_texture_url = None;
                    acct.skin_variant = variant;
                    if acct.account_type == AccountType::Microsoft {
                        acct.pending_skin_upload = true;
                        needs_sync = acct.access_token.is_some() || acct.secrets_in_keychain
                            || acct.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
                    }
                }
                WardrobeAssetKind::Cape => {
                    acct.custom_cape_sha256 = Some(item.sha256.clone());
                }
            }
        }
        twilight_core::save_state(&ctx.paths, &staged).map_err(|e| e.to_string())?;
        *guard = staged;
        if needs_sync {
            let mut seq_map = ctx.skin_sync_seq.lock().map_err(|e| e.to_string())?;
            let entry = seq_map.entry(account_id.clone()).or_insert(0);
            *entry += 1;
            Some(*entry)
        } else {
            None
        }
    };

    if let Some(my_seq) = sync_seq {
        sync_latest_premium_skin(&ctx, &account_id, my_seq).await?;
    }

    let guard = ctx.state.lock().map_err(|e| e.to_string())?;
    Ok(public_snapshot(guard.clone()))
}

pub(crate) async fn sync_latest_premium_skin(
    ctx: &AppContext,
    account_id: &str,
    my_seq: u64,
) -> Result<(), errors::CommandError> {
    let upload_info = {
        let guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let seq_map = ctx.skin_sync_seq.lock().map_err(|e| e.to_string())?;
        let latest_seq = seq_map.get(account_id).copied().unwrap_or(0);
        if latest_seq != my_seq {
            return Ok(());
        }
        guard
            .accounts
            .iter()
            .find(|a| a.id == account_id && a.account_type == AccountType::Microsoft)
            .and_then(|acct| {
                let sha = acct.skin_sha256.clone()?;
                if sha.is_empty() {
                    return None;
                }
                Some((
                    ctx.paths.wardrobe_skins_dir().join(format!("{sha}.png")),
                    acct.skin_variant,
                ))
            })
    };

    if let Some((skin_path, active_variant)) = upload_info {
        let png_bytes = std::fs::read(&skin_path).map_err(|err| {
            format!(
                "Skin selected locally, but reading local PNG for Mojang sync failed (select again to retry): {err}"
            )
        })?;
        microsoft::with_java_session(ctx, account_id, "mojang_skin_upload", "uploading your skin", |token| {
            let http = ctx.http.clone();
            let png = png_bytes.clone();
            async move { twilight_core::auth::upload_skin_to_mojang_premium(&http, &token, png, active_variant).await }
        })
        .await
        .map_err(|err| err.context("Skin saved locally, but it was not applied to Minecraft yet."))?;
        let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
        let mut next = state.clone();
        if let Some(a) = next.accounts.iter_mut().find(|a| a.id == account_id) {
            a.pending_skin_upload = false;
            twilight_core::save_state(&ctx.paths, &next).map_err(|e| e.to_string())?;
            *state = next;
        }
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn equip_existing_wardrobe_item(
    ctx: State<'_, AppContext>,
    account_id: String,
    sha256: String,
    kind: WardrobeAssetKind,
    variant: SkinVariant,
) -> Result<LauncherStateSnapshot, errors::CommandError> {
    let _serial = ctx.skin_sync_lock.lock().await;
    if !sha256.is_empty() && !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(errors::CommandError::new("invalid_input", "Invalid wardrobe asset hash."));
    }
    let sync_seq = {
        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let mut staged = guard.clone();
        let mut needs_sync = false;
        if let Some(acct) = staged.accounts.iter_mut().find(|a| a.id == account_id) {
            match kind {
                WardrobeAssetKind::Skin => {
                    if let Some(skin) = staged
                        .wardrobe
                        .iter_mut()
                        .find(|w| w.kind == WardrobeAssetKind::Skin && w.sha256 == sha256)
                    {
                        skin.variant = variant;
                    }
                    acct.skin_texture_url = None;
                    acct.skin_sha256 = if sha256.is_empty() {
                        acct.pending_skin_upload = false;
                        None
                    } else {
                        if acct.account_type == AccountType::Microsoft {
                            acct.pending_skin_upload = true;
                            needs_sync = acct.access_token.is_some() || acct.secrets_in_keychain
                            || acct.id.starts_with(twilight_core::horizon::LINKED_ACCOUNT_PREFIX);
                        }
                        Some(sha256)
                    };
                    acct.skin_variant = variant;
                }
                WardrobeAssetKind::Cape => {
                    acct.custom_cape_sha256 = if sha256.is_empty() {
                        None
                    } else {
                        Some(sha256)
                    };
                }
            }
        }
        twilight_core::save_state(&ctx.paths, &staged).map_err(|e| e.to_string())?;
        *guard = staged;
        if needs_sync {
            let mut seq_map = ctx.skin_sync_seq.lock().map_err(|e| e.to_string())?;
            let entry = seq_map.entry(account_id.clone()).or_insert(0);
            *entry += 1;
            Some(*entry)
        } else {
            None
        }
    };

    if let Some(my_seq) = sync_seq {
        sync_latest_premium_skin(&ctx, &account_id, my_seq).await?;
    }

    let guard = ctx.state.lock().map_err(|e| e.to_string())?;
    Ok(public_snapshot(guard.clone()))
}

#[tauri::command]
pub(crate) async fn rename_wardrobe_skin(ctx: State<'_, AppContext>, sha256: String, name: String) -> Result<LauncherStateSnapshot, errors::CommandError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
        return Err(errors::CommandError::new("invalid_input", "Enter a skin name of 1 to 64 characters."));
    }
    let _fs = ctx.wardrobe_fs_lock.lock().await;
    let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
    let mut next = state.clone();
    let skin = next.wardrobe.iter_mut().find(|item| item.kind == WardrobeAssetKind::Skin && item.sha256 == sha256)
        .ok_or_else(|| errors::CommandError::new("not_found", "That skin is no longer in your wardrobe."))?;
    skin.name = name.to_owned();
    twilight_core::save_state(&ctx.paths, &next).map_err(errors::CommandError::storage)?;
    *state = next;
    Ok(public_snapshot(state.clone()))
}

#[tauri::command]
pub(crate) async fn remove_wardrobe_item(
    ctx: State<'_, AppContext>,
    sha256: String,
    kind: WardrobeAssetKind,
) -> Result<LauncherStateSnapshot, errors::CommandError> {
    let _serial = ctx.skin_sync_lock.lock().await;
    if sha256.is_empty() || !sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(errors::CommandError::new("invalid_input", "Invalid wardrobe asset hash."));
    }
    let _fs_guard = ctx.wardrobe_fs_lock.lock().await;
    let asset_path = match kind {
        WardrobeAssetKind::Skin => ctx.paths.wardrobe_skins_dir().join(format!("{sha256}.png")),
        WardrobeAssetKind::Cape => ctx.paths.wardrobe_capes_dir().join(format!("{sha256}.png")),
    };

    let committed = {
        let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
        let mut staged = guard.clone();
        staged
            .wardrobe
            .retain(|w| !(w.sha256 == sha256 && w.kind == kind));
        for acct in &mut staged.accounts {
            match kind {
                WardrobeAssetKind::Skin => {
                    if acct.skin_sha256.as_deref() == Some(sha256.as_str()) {
                        acct.skin_sha256 = None;
                        acct.pending_skin_upload = false;
                    }
                }
                WardrobeAssetKind::Cape => {
                    if acct.custom_cape_sha256.as_deref() == Some(sha256.as_str()) {
                        acct.custom_cape_sha256 = None;
                    }
                }
            }
        }
        twilight_core::save_state(&ctx.paths, &staged).map_err(errors::CommandError::storage)?;
        *guard = staged.clone();
        staged
    };

    if asset_path.exists() {
        let _ = std::fs::remove_file(asset_path);
    }
    Ok(public_snapshot(committed))
}

#[tauri::command]
pub(crate) async fn select_official_cape_cmd(
    ctx: State<'_, AppContext>,
    account_id: String,
    cape_id: Option<String>,
) -> Result<LauncherStateSnapshot, errors::CommandError> {
    let _serial = ctx.skin_sync_lock.lock().await;
    let action = if cape_id.is_some() { "changing your cape" } else { "hiding your cape" };
    microsoft::with_java_session(&ctx, &account_id, "mojang_cape", action, |token| {
        let http = ctx.http.clone();
        let cape = cape_id.clone();
        async move { twilight_core::auth::select_official_mojang_cape(&http, &token, cape.as_deref()).await }
    })
    .await?;
    let mut guard = ctx.state.lock().map_err(|e| e.to_string())?;
    let mut next = guard.clone();
    let acct = next.accounts.iter_mut().find(|a| a.id == account_id).ok_or("Account removed.")?;
    for cape in &mut acct.official_capes {
        cape.state = if cape_id.as_deref() == Some(cape.id.as_str()) { "ACTIVE" } else { "INACTIVE" }.into();
    }
    acct.official_cape_id = cape_id;
    // Choosing an official cape takes a custom one off in the same write, so the
    // two can never disagree about what the account is wearing. The Mojang call
    // above has already succeeded by now: a switch that fails leaves the custom
    // cape exactly where it was instead of silently removing it.
    acct.custom_cape_sha256 = None;
    twilight_core::save_state(&ctx.paths, &next).map_err(|e| format!("Cape updated on Minecraft. Could not save the local selection: {e}"))?;
    *guard = next.clone();
    Ok(public_snapshot(next))
}

/// The skin and cape Minecraft publishes for a name, delivered as data URLs.
#[derive(serde::Serialize)]
pub(crate) struct PlayerTextures {
    name: String,
    uuid: String,
    skin: Option<String>,
    cape: Option<String>,
}

fn data_url(bytes: &[u8]) -> String {
    format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

/// Fetch the skin and cape of a Minecraft name.
///
/// The download runs here rather than in the page: a cross-origin texture drawn
/// into the editor's canvas would taint it, and every save would then fail.
#[tauri::command]
pub(crate) async fn fetch_player_textures(
    ctx: State<'_, AppContext>,
    username: String,
) -> Result<PlayerTextures, errors::CommandError> {
    let clean = username.trim();
    if clean.len() < 2 || clean.len() > 16 || !clean.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return Err(errors::CommandError::new(
            "invalid_username",
            "Enter a Minecraft name: 2 to 16 letters, numbers or underscores.",
        ));
    }

    let profile: serde_json::Value = ctx
        .http
        .get(format!("https://api.mojang.com/users/profiles/minecraft/{clean}"))
        .send()
        .await
        .map_err(|e| errors::CommandError::new("lookup_failed", format!("Could not reach Mojang: {e}")))?
        .json()
        .await
        .map_err(|_| {
            errors::CommandError::new(
                "not_found",
                format!("Mojang has no player called {clean}. Check the spelling."),
            )
        })?;

    let uuid = profile
        .get("id")
        .and_then(|value| value.as_str())
        .ok_or_else(|| {
            errors::CommandError::new(
                "not_found",
                format!("Mojang has no player called {clean}. Check the spelling."),
            )
        })?
        .to_string();
    let display = profile
        .get("name")
        .and_then(|value| value.as_str())
        .unwrap_or(clean)
        .to_string();

    let session: serde_json::Value = ctx
        .http
        .get(format!("https://sessionserver.mojang.com/session/minecraft/profile/{uuid}"))
        .send()
        .await
        .map_err(|e| {
            errors::CommandError::new("lookup_failed", format!("Could not reach Mojang: {e}"))
        })?
        .json()
        .await
        .map_err(|_| {
            errors::CommandError::new("lookup_failed", "Mojang returned an unexpected profile.")
        })?;

    let mut skin = None;
    let mut cape = None;
    let properties = session
        .get("properties")
        .and_then(|value| value.as_array())
        .cloned()
        .unwrap_or_default();
    for property in properties {
        let is_textures = property
            .get("name")
            .and_then(|value| value.as_str())
            .map(|name| name == "textures")
            .unwrap_or(false);
        if !is_textures {
            continue;
        }
        let Some(value) = property.get("value").and_then(|value| value.as_str()) else {
            continue;
        };
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(value) else {
            continue;
        };
        let Ok(textures) = serde_json::from_slice::<serde_json::Value>(&decoded) else {
            continue;
        };
        let Some(textures) = textures.get("textures") else {
            continue;
        };
        for (key, slot) in [("SKIN", &mut skin), ("CAPE", &mut cape)] {
            let Some(url) = textures
                .get(key)
                .and_then(|entry| entry.get("url"))
                .and_then(|value| value.as_str())
            else {
                continue;
            };
            if !url.starts_with("https://textures.minecraft.net/") {
                continue;
            }
            let Ok(response) = ctx.http.get(url).send().await else {
                continue;
            };
            let Ok(bytes) = response.bytes().await else {
                continue;
            };
            if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
                *slot = Some(data_url(&bytes));
            }
        }
    }

    Ok(PlayerTextures { name: display, uuid, skin, cape })
}

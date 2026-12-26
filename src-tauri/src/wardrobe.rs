//! Wardrobe commands: importing, equipping and removing skins and capes, Mojang skin sync,
//! and official cape selection.
use base64::Engine;
use tauri::State;
use twilight_core::models::{LauncherStateSnapshot, SkinVariant, WardrobeAssetKind, WardrobeItem};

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
    let png = base64::engine::general_purpose::STANDARD
        .decode(base64_png.rsplit(',').next().unwrap_or_default())
        .map_err(|e| format!("Invalid base64 PNG: {e}"))?;
    let (hash, upload) = {
        let _fs = ctx.wardrobe_fs_lock.lock().await;
        if !ctx.state.lock().map_err(|e| e.to_string())?.accounts.iter().any(|a| a.id == account_id) {
            return Err(errors::CommandError::account_removed());
        }
        twilight_core::auth::ensure_png_dimensions(&png, kind).map_err(|e| e.to_string())?;
        let item = twilight_core::auth::import_png_to_wardrobe(&ctx.paths, &png, &name, kind, variant)
            .map_err(|e| e.to_string())?;
        let hash = item.sha256.clone();
        let upload = equip(&ctx, &account_id, &hash, kind, variant, Some(item))?;
        (hash, upload)
    };
    finish_selection(&ctx, &account_id, &hash, variant, upload).await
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
    let upload = equip(&ctx, &account_id, &sha256, kind, variant, None)?;
    finish_selection(&ctx, &account_id, &sha256, variant, upload).await
}

fn equip(
    ctx: &AppContext, account_id: &str, hash: &str, kind: WardrobeAssetKind,
    variant: SkinVariant, imported: Option<WardrobeItem>,
) -> Result<bool, errors::CommandError> {
    let mut state = ctx.state.lock().map_err(|e| e.to_string())?;
    let mut next = state.clone();
    let account = next.accounts.iter_mut().find(|a| a.id == account_id)
        .ok_or_else(errors::CommandError::account_removed)?;
    if let Some(mut item) = imported.filter(|_| !next.wardrobe.iter().any(|w| w.kind == kind && w.sha256 == hash)) {
        if kind == WardrobeAssetKind::Skin {
            let number = next.wardrobe.iter().filter(|w| w.kind == kind)
                .filter_map(|w| w.name.strip_prefix("Skin ")?.parse::<u32>().ok())
                .max().unwrap_or(0).saturating_add(1);
            item.name = format!("Skin {number}");
        }
        next.wardrobe.insert(0, item);
    }
    let upload = twilight_core::auth::equip_wardrobe_item(account, &mut next.wardrobe, hash, kind, variant)
        .map_err(|e| errors::CommandError::new("not_found", e.to_string()))?;
    twilight_core::save_state(&ctx.paths, &next).map_err(errors::CommandError::storage)?;
    *state = next;
    Ok(upload)
}

// Both commands hold skin_sync_lock through the upload and any session retry.
async fn finish_selection(
    ctx: &AppContext, account_id: &str, hash: &str, active_variant: SkinVariant, upload: bool,
) -> Result<LauncherStateSnapshot, errors::CommandError> {
    if upload {
        let skin_path = ctx.paths.wardrobe_skins_dir().join(format!("{hash}.png"));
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
    let state = ctx.state.lock().map_err(|e| e.to_string())?;
    Ok(public_snapshot(state.clone()))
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
        staged.wardrobe.retain(|item| item.sha256 != sha256 || item.kind != kind);
        for acct in &mut staged.accounts {
            let selected = match kind {
                WardrobeAssetKind::Skin => &mut acct.skin_sha256,
                WardrobeAssetKind::Cape => &mut acct.custom_cape_sha256,
            };
            if selected.as_ref() == Some(&sha256) {
                *selected = None;
                if kind == WardrobeAssetKind::Skin { acct.pending_skin_upload = false; }
            }
        }
        twilight_core::save_state(&ctx.paths, &staged).map_err(errors::CommandError::storage)?;
        *guard = staged.clone();
        staged
    };

    let _ = std::fs::remove_file(asset_path);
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

    let missing = || errors::CommandError::new(
        "not_found", format!("Mojang has no player called {clean}. Check the spelling."),
    );
    let profile: serde_json::Value = ctx.http
        .get(format!("https://api.mojang.com/users/profiles/minecraft/{clean}"))
        .send().await
        .map_err(|e| errors::CommandError::new("lookup_failed", format!("Could not reach Mojang: {e}")))?
        .json().await.map_err(|_| missing())?;
    let uuid = profile["id"].as_str().ok_or_else(missing)?.to_owned();
    let display = profile["name"].as_str().unwrap_or(clean).to_owned();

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
    for property in session["properties"].as_array().into_iter().flatten() {
        if property["name"] != "textures" { continue; }
        let Some(value) = property["value"].as_str() else { continue };
        let Ok(decoded) = base64::engine::general_purpose::STANDARD.decode(value) else {
            continue;
        };
        let Ok(textures) = serde_json::from_slice::<serde_json::Value>(&decoded) else {
            continue;
        };
        for (key, slot) in [("SKIN", &mut skin), ("CAPE", &mut cape)] {
            let Some(url) = textures["textures"][key]["url"].as_str() else { continue };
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

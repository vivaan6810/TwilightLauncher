// Minimal IPC responses for UI tests. Each browser context owns its own fixtures.
(() => {
  const key = "twilight_launcher_web_state_v1";
  const saveKey = "twilight_world_saves_v1";
  const filesKey = "twilight_launcher_web_vfs_v1";
  const read = (name, fallback) => JSON.parse(localStorage.getItem(name)) ?? fallback;
  const write = (name, value) => localStorage.setItem(name, JSON.stringify(value));
  const initial = () => ({
    profiles: [], accounts: [], wardrobe: [],
    settings: {
      theme: "dark", default_memory_mb: 4096, concurrent_downloads: 24,
      window_launch_action: "minimize", restore_on_game_close: true,
      global_jvm_args: [], linux_gaming: {},
    },
  });

  function activate(accounts, id) {
    if (!accounts.some(a => a.id === id)) throw Error("That account was removed.");
    for (const account of accounts) account.active = account.id === id;
  }

  const seenKeyOf = a => `${(a.id || "").trim()}\u001f${(a.updated_at || "").trim() || (a.created_at || "").trim()}`;

  function equip(account, item, kind, variant) {
    if (!account) throw Error("That account was removed.");
    if (kind === "cape") {
      account.custom_cape_sha256 = item?.sha256 ?? null;
      return;
    }
    if (kind !== "skin") throw Error("Unsupported item.");
    if (item) item.variant = variant;
    account.skin_sha256 = item?.sha256 ?? null;
    account.skin_variant = variant;
    account.skin_texture_url = null;
    account.pending_skin_upload = !!item && account.account_type === "microsoft";
  }

  async function invoke(cmd, args = {}) {
    const { profileId, world, accountId, kind, variant, base64Png } = args;
    const state = read(key, null) ?? initial();
    const { accounts, wardrobe } = state;
    const saves = read(saveKey, []);
    const files = read(filesKey, {});
    const folder = files[profileId] ?? {};
    const save = () => {
      const copy = { id: crypto.randomUUID(), world, profile: profileId, created_at: new Date().toISOString() };
      write(saveKey, [copy, ...saves]);
      return copy;
    };
    switch (cmd) {
      case "play_history": window.lastStatistics = profileId; return window.visits ?? [];
      case "scan_launchers":
        return args.browse ? null : [{ launcher: "Prism Launcher", path: "/example/Prism",
          isolated: true, shared_game_dir: null, shared_group: null,
          profile: { id: "test-source", name: "Adventure", mc_version: "1.21", loader: "fabric" } }];
      case "upsert_profile": {
        const i = state.profiles.findIndex(p => p.id === args.profile.id);
        if (i >= 0) state.profiles[i] = args.profile; else state.profiles.push(args.profile);
        write(key, state);
        return state.profiles;
      }
      case "delete_profile": {
        const i = state.profiles.findIndex(p => p.id === profileId);
        if (i < 0) throw Error("Profile not found");
        state.profiles.splice(i, 1);
        for (const p of state.profiles) if (p.settings_source === profileId) p.settings_source = null;
        write(key, state);
        return state.profiles;
      }
      case "copy_launcher_profile": {
        if (args.id !== "test-source") throw Error("Unknown source");
        window.lastImport = args;
        const imported = {
          id: crypto.randomUUID(), name: "Adventure", mc_version: "1.21", loader: "fabric",
          loader_version: "0.16.9", auto_update_loader: false, allocated_ram_mb: 4096, isolated_game_dir: true,
          icon: "cube", banner_screenshot: null, custom_jvm_args: [], fullscreen_override: null,
          created_at: new Date().toISOString(), last_played: null, linked_modpack_id: null,
        };
        state.profiles.push(imported);
        write(key, state);
        return imported;
      }
      case "export_pack":
        window.lastExport = args;
        return "test.mrpack";
      case "refresh_wardrobe":
      case "get_launcher_state": {
        // Older previews appended a new active account without deactivating the previous one.
        const active = accounts.filter(a => a.active);
        if (active.length > 1) activate(accounts, active.at(-1).id);
        break;
      }
      case "update_launcher_settings":
        write(key, { ...state, settings: args.settings });
        return args.settings;
      case "latest_announcement": {
        // Mirror the native contract: opt-out, expiry and seen filtered,
        // failures thrown. Tests drive it through localStorage so the
        // announcement survives reloads: twilight_test_announcement
        // (JSON, or the string "network-failure") and a check counter.
        write("twilight_test_announcement_checks", (read("twilight_test_announcement_checks", 0) ?? 0) + 1);
        if (localStorage.getItem("twilight_test_announcement") === '"network-failure"') {
          throw { code: "transport", message: "Network unreachable" };
        }
        const announcement = read("twilight_test_announcement", null);
        if (!announcement || typeof announcement !== "object") return null;
        if (state.settings.announcements_enabled === false) return null;
        if ((state.settings.seen_announcements ?? []).includes(seenKeyOf(announcement))) return null;
        if (announcement.expires_at) {
          const expiry = Date.parse(announcement.expires_at);
          if (Number.isNaN(expiry) || expiry <= Date.now()) return null;
        }
        return announcement;
      }
      case "mark_announcement_seen": {
        const announcement = args.announcement ?? {};
        const seenKey = seenKeyOf(announcement);
        const seen = state.settings.seen_announcements ?? [];
        if (seenKey.trim() && !seen.includes(seenKey)) {
          state.settings = { ...state.settings, seen_announcements: [...seen, seenKey].slice(-50) };
        }
        window.lastAnnouncementSeen = announcement;
        write(key, state);
        return state.settings;
      }
      case "open_project_link":
        window.lastProjectLink = args.url;
        return;
      case "create_offline_account_cmd": {
        const username = args.username.trim();
        if (!/^[A-Za-z0-9_]{3,16}$/.test(username)) throw Error("Use 3–16 letters, numbers or underscores.");
        if (accounts.some(a => a.account_type === "offline" && a.username.toLowerCase() === username.toLowerCase())) {
          throw Error("This offline account already exists.");
        }
        const id = crypto.randomUUID();
        accounts.push({ id, username, account_type: "offline", official_capes: [], skin_variant: "classic",
          external_yggdrasil_url: args.externalYggdrasilUrl ?? null, skin_sha256: null, custom_cape_sha256: null });
        activate(accounts, id);
        break;
      }
      case "remove_account": {
        const index = accounts.findIndex(a => a.id === accountId);
        if (index < 0) throw Error("That account was removed.");
        accounts.splice(index, 1);
        if (accounts.length && !accounts.some(a => a.active)) accounts[0].active = true;
        break;
      }
      case "set_active_account":
        return navigator.locks.request(key, () => {
          const current = read(key, null) ?? initial();
          activate(current.accounts, accountId);
          write(key, current);
          return current;
        });
      case "import_and_equip_wardrobe_png": {
        let item = wardrobe.find(w => w.kind === kind && w.preview_data_url === base64Png);
        if (!item) {
          let name = args.name;
          if (kind === "skin") {
            const last = wardrobe.reduce((n, w) => w.kind === "skin"
              ? Math.max(n, Number(/^Skin (\d+)$/.exec(w.name)?.[1] ?? 0)) : n, 0);
            name = "Skin " + (last + 1);
          }
          item = { sha256: crypto.randomUUID(), name, kind, variant, preview_data_url: base64Png };
          wardrobe.unshift(item);
        }
        equip(accounts.find(a => a.id === accountId), item, kind, variant);
        break;
      }
      case "equip_existing_wardrobe_item": {
        const item = wardrobe.find(w => w.kind === kind && w.sha256 === args.sha256);
        if (!item && args.sha256 !== "") throw Error("That wardrobe item was removed.");
        equip(accounts.find(a => a.id === accountId), item, kind, variant);
        break;
      }
      case "rename_wardrobe_skin": {
        const item = wardrobe.find(w => w.kind === "skin" && w.sha256 === args.sha256);
        if (!item) throw Error("That wardrobe item was removed.");
        item.name = args.name;
        break;
      }
      case "remove_wardrobe_item": {
        const index = wardrobe.findIndex(w => w.kind === kind && w.sha256 === args.sha256);
        if (index < 0) throw Error("That wardrobe item was removed.");
        wardrobe.splice(index, 1);
        const field = kind === "skin" ? "skin_sha256" : "custom_cape_sha256";
        for (const account of accounts) {
          if (account[field] !== args.sha256) continue;
          account[field] = null;
          if (kind === "skin") account.pending_skin_upload = false;
        }
        break;
      }
      case "profile_worlds":
        return Object.entries(folder).flatMap(([path, file]) => {
          const match = /^saves\/([^/]+)\/level\.dat(?:_old)?$/.exec(path);
          return match && !file.isDir ? [{ name: match[1], modified_at: file.modifiedAt, icon: null }] : [];
        });
      case "save_world": return save();
      case "delete_world":
        if (args.backup) save();
        for (const path of Object.keys(folder)) if (path.startsWith('saves/' + world + '/')) delete folder[path];
        return write(filesKey, files);
      case "list_world_saves": return saves;
      case "delete_world_save": return write(saveKey, saves.filter(s => s.id !== args.id));
      case "restore_world_save": {
        const name = saves.find(s => s.id === args.id).world + " (restored)";
        folder['saves/' + name + '/level.dat'] = { isDir: false };
        write(filesKey, files);
        return name;
      }
      case "search_modrinth_cmd":
        return args.kind === "mod" ? { hits: [{ project_id: "old123", project_type: "mod", title: "Legacy",
          slug: "old-example", categories: ["fabric"], versions: ["1.21.4"], downloads: 1234 }], total_hits: 1 } : { hits: [], total_hits: 0 };
      case "modrinth_inventory": {
        const name = "old-example.jar.disabled";
        return folder['mods/' + name] ? { old123: { name, version: "", update: null } } : {};
      }
      case "check_content_updates": return { rows: [], fingerprint: "test" };
      case "fetch_mc_versions": return { latest: { release: "1.21.4" }, versions: [{ id: "1.21.4", type: "release" }] };
      case "list_available_java_majors_cmd": return [8, 17, 21];
      case "list_portable_javas_cmd": case "recoverable_folders": case "take_launcher_notices":
      case "recent_destinations": case "list_profile_screenshots_cmd": case "explorer_list_dir":
      case "list_profile_worlds_cmd": return [];
      case "launcher_platform": return window.testPlatform ?? "linux";
      case "create_shortcut": window.shortcut = profileId; return;
      case "can_restore_appimage": case "can_uninstall_launcher": return false;
      case "plugin:event|listen": return 1;
      case "plugin:event|unlisten": case "check_update": case "linux_gaming_status":
      case "system_memory_mb": case "take_state_recovery": return null;
      default: throw new Error("Unsupported desktop command: " + cmd);
    }
    write(key, state);
    return state;
  }

  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener() {} };
  window.__TAURI_INTERNALS__ = {
    invoke, transformCallback: () => 1,
    metadata: { currentWindow: { label: "main" } },
  };
})();

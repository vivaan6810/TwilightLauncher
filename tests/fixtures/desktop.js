// Minimal IPC responses for UI tests. Each browser context owns its own fixtures.
(() => {
  const key = "twilight_launcher_web_state_v1";
  const saveKey = "twilight_world_saves_v1";
  const filesKey = "twilight_launcher_web_vfs_v1";
  const read = (name, fallback) => JSON.parse(localStorage.getItem(name)) ?? fallback;
  const write = (name, value) => localStorage.setItem(name, JSON.stringify(value));
  const initial = {
    profiles: [], accounts: [], wardrobe: [],
    settings: {
      theme: "dark", default_memory_mb: 4096, concurrent_downloads: 24,
      window_launch_action: "minimize", restore_on_game_close: true,
      global_jvm_args: [], linux_gaming: {},
    },
  };

  async function invoke(cmd, args = {}) {
    const { profileId, world, accountId, kind, variant, base64Png } = args;
    const state = read(key, initial);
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
          profile: { id: "test-source", name: "Adventure", mc_version: "1.21", loader: "fabric" } }];
      case "copy_launcher_profile": {
        if (args.id !== "test-source") throw Error("Unknown source");
        window.lastImport = args;
        const imported = {
          id: crypto.randomUUID(), name: "Adventure", mc_version: "1.21", loader: "fabric",
          loader_version: "0.16.9", auto_update_loader: false, allocated_ram_mb: 4096,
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
      case "get_launcher_state": break;
      case "update_launcher_settings":
        write(key, { ...state, settings: args.settings });
        return args.settings;
      case "create_offline_account_cmd":
        accounts.push({ id: crypto.randomUUID(), username: args.username, account_type: "offline",
          active: true, official_capes: [], skin_variant: "classic" });
        break;
      case "set_active_account":
        return navigator.locks.request(key, () => {
          accounts.forEach(a => a.active = a.id === accountId);
          write(key, state);
          return state;
        });
      case "import_and_equip_wardrobe_png": {
        const sha256 = crypto.randomUUID();
        const name = kind === "skin" ? "Skin 1" : args.name;
        wardrobe.unshift({ sha256, name, kind, variant, preview_data_url: base64Png });
        const account = accounts.find(a => a.id === accountId);
        account[kind === "skin" ? "skin_sha256" : "custom_cape_sha256"] = sha256;
        if (kind === "skin") account.skin_variant = variant;
        break;
      }
      case "rename_wardrobe_skin":
        wardrobe.find(item => item.sha256 === args.sha256).name = args.name;
        break;
      case "remove_wardrobe_item":
        state.wardrobe = wardrobe.filter(item => item.sha256 !== args.sha256);
        break;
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
      case "list_portable_javas_cmd":
      case "recoverable_folders":
      case "take_launcher_notices":
      case "recent_destinations":
      case "list_profile_screenshots_cmd":
      case "explorer_list_dir": return [];
      case "list_profile_worlds_cmd": return [];
      case "launcher_platform": return window.testPlatform ?? "linux";
      case "create_shortcut": window.shortcut = profileId; return;
      case "can_restore_appimage":
      case "can_uninstall_launcher": return false;
      case "plugin:event|listen": return 1;
      case "plugin:event|unlisten":
      case "check_update":
      case "linux_gaming_status":
      case "system_memory_mb":
      case "take_state_recovery": return null;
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

// IPC simulation for npm run dev:cloud only. No passwords, remote calls or persistent sessions.
(() => {
  const ipc = window.__TAURI_INTERNALS__;
  const original = ipc.invoke;
  const sessions = new Set();
  const accounts = new Map();
  const pending = new Map();
  const key = "twilight_launcher_web_state_v1";
  const read = () => JSON.parse(localStorage.getItem(key));
  const owner = (state, id) => state?.accounts?.find(a => a.active && a.id === id &&
    a.account_type === "offline" && !a.external_yggdrasil_url);
  const commands = new Set(["linked_account", "link_account", "cancel_account_link",
    "unlink_account", "save_cloud_item", "restore_cloud_item", "set_cloud_public",
    "delete_cloud_item", "list_cloud_servers", "prepare_cloud_join"]);

  function approve(accountId, username, requestId) {
    return new Promise((resolve, reject) => {
      if (!requestId || pending.has(requestId)) return reject(Error("Invalid approval request."));
      const tab = window.open("about:blank", "_blank");
      if (!tab) return reject(Error("Allow pop-ups and try again."));
      const deadline = Date.now() + 60000;
      const doc = tab.document;
      doc.title = "Approve launcher · Local preview";
      doc.body.style.cssText = "background:#141514;color:#ebe8e0;font:16px system-ui;max-width:420px;margin:15vh auto;padding:24px";
      const heading = doc.createElement("h2");
      heading.textContent = "Link " + username + " to this launcher?";
      const note = doc.createElement("p");
      note.textContent = "Local simulation only. No username will be claimed.";
      doc.body.append(heading, note);
      const finish = (error, answered = false) => {
        if (!pending.delete(requestId)) return;
        clearTimeout(timeout);
        clearInterval(watch);
        if (!error) {
          // Validate before either window reports success, even if a storage event is still queued.
          try {
            if (owner(read(), accountId)?.username !== username) error = "Account changed. Try again.";
            else sessions.add(accountId);
          } catch {
            error = "Unable to verify the current account. Try again.";
          }
        }
        if (answered) {
          heading.textContent = error || "Approved";
          note.textContent = "Return to the launcher. You can close this tab.";
          doc.body.replaceChildren(heading, note);
        } else tab.close();
        if (error) reject(Error(error));
        else resolve();
      };
      const expired = "Approval expired. Try again.";
      const timeout = setTimeout(() => finish(expired), 60000);
      const watch = setInterval(() => { if (tab.closed) finish("Approval cancelled."); }, 500);
      pending.set(requestId, { accountId, username, cancel: () => finish("Approval cancelled.") });
      for (const label of ["Approve", "Deny"]) {
        const button = doc.createElement("button");
        button.textContent = label;
        button.style.cssText = "background:#252825;color:white;border:1px solid #353835;border-radius:8px;padding:10px 18px;margin-right:8px";
        button.onclick = () => {
          // A background tab may have throttled the expiry timer.
          if (Date.now() >= deadline) return finish(expired, true);
          finish(label === "Deny" ? "Approval denied." : null, true);
        };
        doc.body.append(button);
      }
    });
  }

  function cancelFor(accountId) {
    for (const request of pending.values()) {
      if (request.accountId === accountId) request.cancel();
    }
  }

  function cancelInactive(state) {
    for (const request of pending.values()) {
      if (owner(state, request.accountId)?.username !== request.username) request.cancel();
    }
  }

  window.addEventListener("pagehide", () => cancelInactive(null));
  window.addEventListener("storage", event => {
    if (!pending.size || (event.key !== key && event.key !== null)) return;
    try { cancelInactive(JSON.parse(event.newValue)); }
    catch { cancelInactive(null); }
  });

  ipc.invoke = async (command, args = {}) => {
    const { accountId, requestId, kind, sha256, expectedRevision } = args;
    if (!commands.has(command)) {
      const result = await original(command, args);
      if (command === "remove_account") {
        cancelFor(accountId);
        sessions.delete(accountId);
        accounts.delete(accountId);
      } else if (command === "set_active_account" || command === "create_offline_account_cmd") {
        cancelInactive(result);
      }
      return result;
    }
    if (command === "cancel_account_link") {
      const request = pending.get(requestId);
      if (request?.accountId === accountId) request?.cancel();
      return;
    }
    const state = read();
    const account = owner(state, accountId);
    if (!account) throw Error("Select the original offline account.");
    const username = account.username;
    const slots = accounts.get(accountId) ?? {};
    const summary = () => ({ username, slots: Object.fromEntries(Object.entries(slots)
      .map(([key, {name, revision, is_public_equipped}]) =>
        [key, {name, revision, is_public_equipped: Boolean(is_public_equipped)}])) });
    if (command === "linked_account") return sessions.has(accountId) ? summary() : null;
    if (command === "link_account") {
      if (!/^[A-Za-z0-9_]{3,16}$/.test(username)) throw Error("Use a Minecraft username with 3–16 letters, digits or underscores.");
      await approve(accountId, username, requestId);
      return summary();
    }
    if (command === "unlink_account") {
      cancelFor(accountId);
      return sessions.delete(accountId);
    }
    if (command === "list_cloud_servers") {
      if (!sessions.has(accountId)) throw Error("Link this account first.");
      return [
        {id: "preview-main", name: "Preview Main", platform: "paper", maintenance: false,
         online_mode: false, supported_protocol_versions: [], address: "127.0.0.1:25565", port: null},
        {id: "preview-maintenance", name: "Preview Maintenance", platform: "velocity", maintenance: true,
         online_mode: true, supported_protocol_versions: [], address: null, port: null},
      ];
    }
    if (command === "prepare_cloud_join") {
      if (!sessions.has(accountId)) throw Error("Link this account first.");
      if (!args.serverId) throw Error("Invalid server id.");
      return; // The native client writes the ticket file; nothing crosses IPC.
    }
    if (!sessions.has(accountId)) throw Error("Link this account first.");
    if (kind !== "skin" && kind !== "cape") throw Error("Unsupported item.");
    const previous = slots[kind];
    if ((previous?.revision ?? null) !== expectedRevision) throw Error("Cloud copy changed. Reopen to review it.");
    if (command === "delete_cloud_item") {
      if (!previous) throw Error("Cloud copy unavailable.");
      delete slots[kind];
      accounts.set(accountId, slots);
      return true;
    }
    if (command === "save_cloud_item") {
      const item = state.wardrobe.find(w => w.sha256 === sha256 && w.kind === kind && !w.cape_url);
      const url = item?.preview_data_url;
      if (!url?.startsWith("data:image/png;base64,")) throw Error("Choose a local PNG.");
      if (url.length > 1398126 || atob(url.slice(22)).length > 1048576) throw Error("Choose a PNG up to 1 MiB.");
      // A shared wardrobe item may have been equipped with different arms by another account.
      const variant = kind === "skin" && account.skin_sha256 === sha256
        ? account.skin_variant ?? item.variant : item.variant;
      slots[kind] = {...item, variant, revision: crypto.randomUUID()};
      accounts.set(accountId, slots);
      return summary();
    }
    if (command === "set_cloud_public") {
      if (!previous) throw Error("Cloud copy unavailable.");
      previous.is_public_equipped = Boolean(args.isPublicEquipped);
      // The backend issues a fresh revision on every write, PATCH included.
      previous.revision = crypto.randomUUID();
      accounts.set(accountId, slots);
      return summary();
    }
    if (!previous) throw Error("Cloud copy unavailable.");
    const {revision, ...asset} = previous;
    // A deleted and reimported PNG can have a new fixture ID. Keep its local name and ID.
    const local = state.wardrobe.find(w => w.kind === kind && !w.cape_url &&
      (w.sha256 === asset.sha256 || w.preview_data_url === asset.preview_data_url));
    if (!local) state.wardrobe.unshift(asset);
    const item = local ?? asset;
    if (kind === "skin") {
      item.variant = asset.variant;
      account.skin_sha256 = item.sha256;
      account.skin_variant = asset.variant;
      account.skin_texture_url = null;
      account.pending_skin_upload = false;
    } else account.custom_cape_sha256 = item.sha256;
    localStorage.setItem(key, JSON.stringify(state));
    return state;
  };
})();

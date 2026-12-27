// IPC simulation for npm run dev:cloud only. No passwords, remote calls or persistent sessions.
(() => {
  const ipc = window.__TAURI_INTERNALS__;
  const original = ipc.invoke;
  const sessions = new Set();
  const accounts = new Map();
  const pending = new Map();
  const key = "twilight_launcher_web_state_v1";
  const read = () => JSON.parse(localStorage.getItem(key));
  const commands = new Set(["linked_account", "link_account", "cancel_account_link",
    "unlink_account", "save_cloud_item", "restore_cloud_item"]);

  function approve(username, requestId) {
    return new Promise((resolve, reject) => {
      const tab = window.open("about:blank", "_blank");
      if (!tab) return reject(Error("Allow pop-ups and try again."));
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
        if (answered) {
          heading.textContent = error || "Approved";
          note.textContent = "Return to the launcher. You can close this tab.";
          doc.body.replaceChildren(heading, note);
        } else tab.close();
        if (error) reject(Error(error));
        else resolve();
      };
      const timeout = setTimeout(() => finish("Approval expired. Try again."), 60000);
      const watch = setInterval(() => { if (tab.closed) finish("Approval cancelled."); }, 500);
      pending.set(requestId, () => finish("Approval cancelled."));
      for (const label of ["Approve", "Deny"]) {
        const button = doc.createElement("button");
        button.textContent = label;
        button.style.cssText = "background:#252825;color:white;border:1px solid #353835;border-radius:8px;padding:10px 18px;margin-right:8px";
        button.onclick = () => finish(label === "Deny" ? "Approval denied." : null, true);
        doc.body.append(button);
      }
    });
  }

  ipc.invoke = async (command, args = {}) => {
    if (!commands.has(command)) return original(command, args);
    const { accountId, requestId, kind, sha256, expectedRevision } = args;
    if (command === "cancel_account_link") return pending.get(requestId)?.();
    const state = read();
    const owner = current => current.accounts.find(a => a.active && a.id === accountId &&
      a.account_type === "offline" && !a.external_yggdrasil_url);
    const account = owner(state);
    if (!account) throw Error("Select the original offline account.");
    const username = account.username;
    const slots = accounts.get(accountId) ?? {};
    const summary = () => ({ username, slots: Object.fromEntries(Object.entries(slots)
      .map(([key, {name, revision}]) => [key, {name, revision}])) });
    if (command === "linked_account") return sessions.has(accountId) ? summary() : null;
    if (command === "link_account") {
      if (!/^[A-Za-z0-9_]{3,16}$/.test(username)) throw Error("Use a Minecraft username with 3–16 letters, digits or underscores.");
      await approve(username, requestId);
      if (owner(read())?.username !== username) throw Error("Account changed. Try again.");
      sessions.add(accountId);
      return summary();
    }
    if (command === "unlink_account") return sessions.delete(accountId);
    if (!sessions.has(accountId)) throw Error("Link this account first.");
    if (kind !== "skin" && kind !== "cape") throw Error("Unsupported item.");
    const previous = slots[kind];
    if ((previous?.revision ?? null) !== expectedRevision) throw Error("Cloud copy changed. Reopen to review it.");
    if (command === "save_cloud_item") {
      const item = state.wardrobe.find(w => w.sha256 === sha256 && w.kind === kind && !w.cape_url);
      const url = item?.preview_data_url;
      if (!url?.startsWith("data:image/png;base64,")) throw Error("Choose a local PNG.");
      if (url.length > 1398126 || atob(url.slice(22)).length > 1048576) throw Error("Choose a PNG up to 1 MiB.");
      slots[kind] = {...item, revision: crypto.randomUUID()};
      accounts.set(accountId, slots);
      return summary();
    }
    if (!previous) throw Error("Cloud copy unavailable.");
    const {revision, ...asset} = previous;
    if (!state.wardrobe.some(w => w.kind === kind && w.sha256 === asset.sha256)) state.wardrobe.unshift(asset);
    account[kind === "skin" ? "skin_sha256" : "custom_cape_sha256"] = asset.sha256;
    if (kind === "skin") account.skin_variant = asset.variant;
    localStorage.setItem(key, JSON.stringify(state));
    return state;
  };
})();

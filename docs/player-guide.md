# TwilightLauncher player guide

TwilightLauncher is published by TwilightLaunchr. It is not an official Minecraft product and is not approved by or associated with Mojang or Microsoft. Minecraft is a trademark of Mojang AB. See the [Minecraft Usage Guidelines](https://www.minecraft.net/usage-guidelines).


[Download the latest release](https://github.com/vivaan6810/TwilightLauncher/releases/latest) · [Back to the README](../README.md)

## Linux AppImage

The AppImage needs WebKitGTK 4.1 and GTK 3. If a library is missing, Twilight shows the installation command for your distribution. On Ubuntu, Debian or Fedora, the DEB or RPM package handles these dependencies for you.

In your download folder, make the AppImage executable and run it.

```bash
chmod +x TwilightLauncher-x86_64-Slim.AppImage
./TwilightLauncher-x86_64-Slim.AppImage
```

## Windows updates

If Twilight offers **Restart to update**, close Minecraft first. Restart now or close Twilight normally to install without reopening it.

- **Setup installation** — If automatic installation is unavailable, download the latest `*-setup.exe` and run it.
- **Portable** — Close Twilight, place [TwilightUpdater.exe](https://github.com/vivaan6810/TwilightLauncher/releases/latest/download/TwilightUpdater.exe) beside the launcher and run the updater.
- **MSI** — Use the latest `.msi` with Windows Installer.

## Mods and modpacks

For a fresh modpack, use **Profiles → Modrinth**. To add mods to an existing profile, open Modrinth inside that profile. Twilight filters results by game version and loader. The sidebar opens the full catalogue.

Java profiles support vanilla, Fabric, Quilt, NeoForge and Forge. Vanilla profiles show resource packs and data packs in **Content**. Modded profiles also show mods and shaders.

### Export a Java profile

Open **Profiles → Export .mrpack**, choose a Java profile and select the folders to include. Worlds are off by default. Choose **Save pack** to see the output path.

Twilight sends project file hashes to Modrinth. Recognized files become download entries. Other selected files, including unmatched mods, travel inside the archive. Check redistribution permissions and remove private configuration before sharing. If verification fails, check your connection and retry.

### Copy an instance from another launcher

Close Minecraft, then choose **Profiles → Import from launcher**. Twilight scans common locations for OneClient, Modrinth, Prism Launcher, CurseForge, GDLauncher and the vanilla Minecraft launcher. For a custom installation, use **Choose folder** and select the launcher directory or a supported instance. For vanilla, select the Minecraft directory containing the launcher profiles file.

Check the source path, Minecraft version and loader before choosing **Copy into Twilight**. Only copy trusted instances. The new profile gets its own game files, including saves, mods, settings and scripts. Sign in separately in Twilight. Later changes in either launcher stay separate. Linked game files are refused.

## Worlds

### World maps

In **Profiles → Worlds**, right-click a Java or Horizon Rust Edition world and choose **Open map**. Keyboard users can focus the world and press **Shift+F10**. Close the game first. Maps read generated Anvil terrain locally and support dimension switching, coordinates and PNG export.

### Importing worlds

Close the world in Minecraft first. In **Saves**, choose **Import world** to keep a backup even before creating a profile. In **Profiles → Worlds**, the same button adds a playable copy to that profile. Duplicate names get a number such as `Island (2)`.

Choose the folder containing `level.dat` or a ZIP containing one world, up to 8 GiB unpacked and 100,000 entries. Imports leave the original in place and do not convert between game versions.

## Horizon Rust Edition

Choose **Sign in with Microsoft** in Twilight's account picker or Accounts settings. The official Horizon helper verifies ownership and supplies the account session for Java and Rust Edition. Sign in through Twilight again if you previously used an individual Rust profile sign-in.

From **Profiles → New Profile → Rust Edition**, open the profile gear to select and prepare a release. **Content** shows installed content and **Add content** opens the catalogue. Native mods require explicit permission. Game output appears under Live Logs.

See the [Horizon requirements](https://github.com/horizon-rust/horizon/tree/main/launcher).

## Profile folders

Twilight names instance folders after their profiles. On first launch after upgrading, it moves existing ID-based folders in place. Duplicate names get suffixes such as `Survival (2)`. Renaming a profile in Twilight moves its folder too. Update any external shortcuts or backup scripts that use the old path. Close Minecraft before upgrading or renaming profiles.

### Recover an unlisted profile

Close older launchers and Minecraft before upgrading. Back up the entire Twilight data folder first. Starting with 1.8.3, Twilight moves a readable `state.json` to `state-v2.json` once. Older builds cannot see this index and still share the game folders. Avoid switching back and forth.

If the original folders still exist, open **Profiles → Unlisted profile folders → Reconnect**. Choose the original game version and loader for each trusted folder. Check loader settings before playing. This creates a new profile entry without moving game files. You may need to sign in again and restore custom settings or modpack links separately.

If Twilight reports an unreadable index, close the launcher and keep a copy of the whole data directory. Restore a known-good index from your private backup before restarting. Index files can contain account credentials. Do not share them.

Choose **Dismiss** beside an unlisted folder to hide it without changing its contents. To bring it back, expand **Dismissed folders** and choose **Show again**.

## Profile tools

Close the source launcher before importing. Choose its data directory containing `app.db` (Modrinth) or `user_data.db` (OneClient). Select a detected profile and choose **Copy into Twilight**. Shared folders outside the instance are excluded. The **Statistics** tab adds imported totals to Twilight playtime. Daily and destination charts use recorded Twilight sessions.

Open a modded profile and choose **Profile settings → Repair → Mod Diagnostics → Start the process**. Launch a trial and answer whether the issue occurred. Twilight restores the temporarily disabled mods after each trial.

On Windows, **Profile settings → Desktop shortcut** starts the saved profile without showing the launcher first. Close Twilight before using the shortcut. Use the title bar's window button to leave fullscreen.

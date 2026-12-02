# <img src="data/palmvi.png" width="48" height="48" align="absmiddle" alt=""> PalmVI Launcher

PalmVI is a Windows launcher for VIctory builds, prebuilt ZIPs and standalone Rust projects. Keep builds side by side, start them from the same save, and compare how they run on your PC.

**[Download PalmVI.exe for Windows x64](https://github.com/TheGameOnAddict/PalmVI_Launcher/releases/latest/download/PalmVI.exe)** · [Release notes](https://github.com/TheGameOnAddict/PalmVI_Launcher/releases)

Already using Mandyhub? Select **Check for update** and then **Update and restart**. PalmVI uses your existing library, settings and saves. The v0.3.0 release also includes the identical executable under the previous filename for older updaters.

## Universal mouse and keyboard

Select **Global settings → Controller → Universal mouse and keyboard**. Existing source builds need one **Reinstall**. New installs and updates detect compatible input code automatically. Supported players read raw mouse movement in the game window and sample it in their GameInput loop. Click the game or press **F9** to capture the mouse and press **Esc** to release it. The wheel steps the D-pad.

Universal input starts with calibrated mouse tuning and a sensitivity of **3.0**. Existing saved sensitivity and response choices carry forward. **Prefer native mouse motion** lets compatible players send relative motion through the game's mouse device. For games that read the right stick, **Full stick speed** and sensitivity determine how quickly a swipe reaches the maximum turn rate.

**Slow mouse assist** lifts gentle movements on the right stick. It defaults to 20% and fades out by 55% stick travel. Set it to zero for the linear response.

**Show my keys in game prompts** uses one icon when both schemes share a binding. Different bindings share a split keycap with Walking above Driving, so cached prompts stay useful after switching schemes. Turn off **Show both bindings when they differ** to use single-scheme artwork. Compatible players select the active scheme when the game requests the icons again. Players without resource replacement can use a temporary folder on the game drive with a private copy of `data.rpf` and hard links to the other game files.

New installs use **Boulevard** keycaps with a raised peach face, plum Walking labels and teal Driving labels. They measure 45 × 40 reference HUD pixels and use bold italic Josefin at 95%.

In **Global settings → Controls → Keycaps**, choose a keycap shape, font, weight, italic style and optional raised edge. Set the width and height independently from 1 to 64 reference HUD pixels by dragging the sliders or clicking a number and typing. **Standard** is 27 × 27 and **Expanded** is 36 × 45. The font-size control adjusts the legend within the face. The 1:1 preview renders the same vector placement used by the game and accounts for Windows display scaling. The game can scale its entire HUD with resolution or interface settings. You can customize the Walking, Driving and background colors independently. Changes apply on the next launch.

In **Controls → Mouse & keyboard → Bindings**, enable **On foot and driving** to use Walking and Driving schemes. By default, **[** and **]** cycle between them. The selector shows the active bindings for three seconds, then returns to the badge. Reinstall an existing compatible NVIDIA source build once to draw the indicator directly into the game frame. Other windowed and borderless players use the Windows overlay.

PalmVI maps keyboard and mouse input inside compatible players. Reinstall a compatible source project with **Automatic** input selected to build the adapter. On supported builds, mouse motion controls the gameplay camera directly and vehicle-seat detection switches between Walking and Driving. Click the game to capture the mouse, press **Esc** to release it, and hold the **middle mouse button** during hotwiring. The **[** and **]** shortcuts also work with automatic switching enabled. The prebuilt Neptune 1.0.2 player can use its fixed Walking layout with default bindings and vertical inversion off. For a build without a compatible mapper, choose **Controller** or use **Project native** if the project provides keyboard controls.

**Native camera update** uses Darner’s camera-update and vehicle-state methods on compatible source builds and the verified game revision. PalmVI still supplies your bindings, sensitivity, and capture controls. Switch off **Native camera update** in Controls to use PalmVI’s previous camera path.

## Your library

Use the top bar to open Library, Saves, Discover, or Activity. Install or update projects directly from the Library. Pin frequently used builds and drag them into your preferred sidebar order, or right-click a pin and choose **Move up** or **Move down**. Browse recent projects in the sidebar or open Discover to find BuildWatch projects. **Import Repo / ZIP** adds a Git repository or prebuilt Windows build.

![PalmVI Library showing example projects in sharing mode](docs/screenshots/library.png)

Each profile brings together its launch controls, graphics, saves, notes, live logs and installation details. The frosted header shows average FPS and total playtime. For screenshots, turn on **Sharing mode** to replace project names and hide private details.

![PalmVI project profile with frosted controls and attached navigation](docs/screenshots/project-profile.png)

## Compare performance

- **Playtime** accumulates while the launched process runs. Shader warm-up takes place before the timer starts.
- **Automatic FPS** averages base FPS across sessions when draws per frame exceed the cutoff. The default is **180** (181 and up). Change it in **Global settings → Graphics** or override it under **Project settings → Graphics**. Changing the cutoff recalculates the average and Library sorting from saved readings that include draw counts. A busy menu can still qualify, and a simple gameplay scene can fall below the cutoff. A dash means there are no eligible readings.
- PalmVI reads supported captions from the launched process and its children. Live stats show base FPS, draws/frame, and displayed FPS when the runner reports frame generation. The automatic average uses renderer logs with draw counts when available and changed window-title readings otherwise. Gameplay at exactly 60 FPS counts like any other reading above the chosen draw threshold. **All renderer readings** and **Timed gameplay samples** also include 60 FPS.
- **Reset FPS average** in a profile starts a fresh comparison for that project and preserves its playtime.
- **Timed gameplay samples** measures a section you choose. While playing, open the project's FPS card and choose **Sample 30s of gameplay**. Return to the game within eight seconds and play for thirty seconds. This mode compares base renderer log readings from those periods across sessions.
- **Activity** holds previous session logs. Open **Live logs** on a profile to follow the current run, copy its output or export the launch report.

## Appearance and Discord

Choose a wallpaper, import a background image, adjust the workspace colors and change the frosted glass in Settings. The CPU and GPU bars at the top open the system comparison.

Discord Rich Presence is on by default for **Newer Retail Game**. During a supported launch, Discord displays the registered game activity and elapsed playtime. You can turn this off in Settings. Idle presence requires a separately configured launcher application ID.

## Graphics settings

**Frame generation at startup** is available in **Global settings → Graphics** and under **Project settings → Graphics** in compatible NVIDIA projects. **Build default** follows the player's own behavior. **Prepare at startup** lets supported players enable frame generation later from F1, with a possible performance and GPU memory cost while off. **On demand** initializes it when starting with a multiplier enabled. If F1 asks for a restart, save the multiplier and restart once. Explicit frame-generation launch arguments take priority.

**Global settings → Graphics → In-game F1 menu** lets you choose PalmVI’s compact plum-glass card or the project's original appearance. PalmVI detects compatible NVIDIA menu source during install, update and reinstall. The frosted tint and soft reflections are painted into the card. The project supplies the rows, current values, help text and actions. Existing source installations need one rebuild to gain the option. Prebuilt executables need renderer support from their publisher.

**Project settings → Launch settings → In-game settings** shows the F1 choices supplied by a compatible player built with PalmVI. Search by setting name or switch, or browse Display, Rendering, Performance and Controls. PalmVI starts each project's file with the existing native F1 choices. Changes made here and in F1 use that same project file. Select **Use launch default** to clear one saved choice. Explicit native `--set` arguments take priority.

In **Project settings → Controls**, select **Controller** or **Mouse & keyboard**. PalmVI loads the project’s saved game preferences for that method. Save changes in the game and close it to remember them for next time. **Make global default** saves tuning values for the selected method. Projects with their own saved settings keep them. On a fresh mouse and keyboard profile, PalmVI applies its built-in tuning to the player’s locally generated settings. If the game creates its first settings file during play, tuning starts on the next launch.

Set your defaults in **Settings → Graphics**. Open a VIctory project’s **Project settings → Graphics** section to override the global defaults.

| Preset | Console profile | Render scale |
| --- | --- | --- |
| **Fast** | Series S | 50% |
| **Balanced** | Series S | 75% |
| **Best quality** | Series X | 100% |

Open **Other graphics settings** to choose a **Series X** or **Series S** profile, enable the **8 GB graphics card fix** or **Brighter shadows**, or switch to **Borderless fullscreen**. Supported builds also let you set the output resolution to **720p**, **936p**, **1080p**, **1440p**, or **2160p (4K)**. Select **Game default** to let the build choose the output resolution.

The project shows **Using global** or **Overrides global** so you can see which settings are active. Select **Use global settings** to clear a project's graphics override.

## NVIDIA RT source builds

PalmVI disables the NVIDIA player's timed restart on the first launch of a new build. The timer was introduced for low first-run FPS on some NVIDIA systems. If that happens on your PC, save and restart when convenient. Shader preloading and the F1 **Save and restart** action are available independently.

Import the NVIDIA RT Git repository and choose **Install**. PalmVI builds its release profile and passes the configured game path to the fork’s native launcher. The initial project graphics use Series X, 1440p and borderless fullscreen. Choose **Installation → Install NVIDIA DLSS files** to download optional Streamline components from NVIDIA. On Windows 10, installation also provisions the Microsoft D3D12 Agility runtime beside the build.

After install or update, PalmVI detects the project’s launch settings and opens a setup dialog. Choose a console profile and either **Recommended optimizations** or **Baseline**. Tuning works with either console. You can also choose resolution, DLSS, frame generation, frame limit and display options. **Save choices** applies them to the project. **Decide later** keeps the existing choices.

Reopen the same controls in **Launch settings**. **Save profile as preset** makes a named copy of your configuration, including graphics, tuning, arguments and switches, for later use or export. Advanced arguments remain available. Use **F1** for the fork’s saved settings and **F3** for its performance panel. Saved F1 choices can override the starting console, resolution, DLSS and frame rate. PalmVI keeps using the selected save and the project’s shader cache.

## Save picker

For VIctory builds, **Play** opens the save picker. Continue a save, start fresh, copy an earlier
save or a save from another build, or launch from a favorite checkpoint. To
keep a reusable checkpoint, select a save, click **Add to favorites**, and name
it. Each checkpoint launch uses a copy.

Use **Import save ZIP** in the picker to add a downloaded save to Favorites.
Select an existing save or checkpoint and choose **Export selected save** to
make a shareable ZIP. Imports copy the save data into a new checkpoint.
Choose **Delete selected save** to move a save out of the picker. PalmVI
keeps the files under `deleted-saves` in its install folder for recovery.

![PalmVI save picker on an example project](docs/screenshots/save-picker.png)

## Launcher features

- **Your system** opens from the sidebar or the hardware bars. CPU and GPU meters compare theoretical compute performance with the corresponding PS5 component. The white mark on each bar indicates 1×. The comparison works offline and uses the bundled model ratings in [hardware-comparison.json](data/hardware-comparison.json).
- **Projects from BuildWatch:** browse ranked public Git repositories with GPU labels, reported FPS, and verified or estimated results.
- **Custom Git links:** add a Rust project with a Git clone URL from GitHub, GitLab, Codeberg, Gitea, or a self-hosted server. Install and Update fetch the project's Git submodules, including nested submodules.
- **Rust workspaces:** PalmVI builds the workspace and starts its program from **Play**. Library-only workspaces show **Built**.
- **ZIP builds:** choose **Import Repo/Zip → Import build ZIP…** to import a prebuilt Windows executable and its bundled files. PalmVI uses its normal game launch flow for `victory.exe`.
- **Activity log:** use **Export log…** to share the launch report and full captured output. The report includes the executable, arguments, console settings, effective `VICTORY_*` switches, and shader and pipeline warm-up results.
- **Scarlett launch presets** follow the installed script's defaults while preserving profile edits. Warm-up and Play use the same working directory, switches, cache and save folder. With warm-up enabled, Activity shows whether the shader pass ran, reused the cache, or encountered a problem. Pipeline warm-up has its own result in the exported log.
- **NVIDIA F1 settings** persist through the upstream `victory play` command on supported builds. Choose **Save for next start** in the overlay and relaunch from PalmVI to apply your changes. The native player keeps these settings in `%LOCALAPPDATA%\victory\victory-settings.txt`.
- **Scarlet-FPS and 3070 launch scripts** use the release build and default to Series S. The detected script supplies texture, memory and lighting defaults. Enabling both warm-up options runs the shader pass on the game folder, then warms pipelines before Play. For an older installation, rebuild the project and select the recommended script in Launch settings.
- **Launch settings** lists scripts detected in the selected project. Choose **Use script settings** to apply one, or **Save a copy** to add it to your personal presets. **Rescan** refreshes the list.
- **Project updates** pulse yellow on the project's **Check for updates** button. Selecting a project with an available update or finding one through a manual check opens **Overview**, where you can choose **Update now**.
- **Parallel installs and updates** let you start another project's install, update, or ZIP import while one is running. The bottom bar counts active installs and updates. Select a project to see its progress and copy or export its Activity log.
- **Install once, play many times:** a project is downloaded and built on your PC once and stays installed.
- **Updates:** installed projects are checked for new versions at start and every 15 minutes; an update can be installed now or later.
- **Install folder:** choose where projects are downloaded and built (a big drive is best); installed projects can be moved there.
- **Uninstall:** removes a project's download, build and shader cache (saves stay).
- **Game files check:** choose your game files folder to enable Play on VIctory builds.
- **Project profiles** keep launch arguments, environment switches, and private notes for each build.
- **My presets** sits beside the detected settings in each project’s **Launch settings**. Click a compatible preset card to review its settings, then choose **Use for this project**, or enter a name and choose **Save profile as preset** to keep a copy of your current settings. The **Presets** tab under **Activity** lets you create, edit, rename, import, export and delete presets, even before you install a project.
- **Project scripts** supply launch defaults independently of your personal preset library. PalmVI reads supported literal settings from PowerShell scripts and recognizes supported Play CMD wrappers. Applying script settings exposes recognized Ray tracing, Probe rays and Hooks controls. You can save those choices as a personal preset.
- PalmVI also applies the normal automatic hardware settings from supported Vice-Tay scripts and the supported build and launch settings from HotScarlett. PalmVI supplies the selected save and shader cache paths. Explicit project overrides take priority, and the launch report identifies the matched script settings.
- **Build tracking:** see when you last ran a build and spot installs and updates you have yet to try.
- **Sharing mode** replaces repo names and links with examples and hides private details such as paths, notes, and logs.
- **Compatibility:** build forks with a nested Cargo workspace and use shader warm-up on Scarlett builds that provide the `shaders` command.
- **Recommended for your GPU** in Launch settings compares the selected adapter's project-authored tuning with profile switches. Recognized sources include vendor-named Play scripts, literal PowerShell tuning in a vendor section of the installed README, and the supported NVIDIA Fast wrapper. Apply differences to the current profile.
- In **Controller**, click two physical buttons on the diagram to swap their actions. Compatible source players gain support when rebuilt. **Mouse & keyboard → Bindings** lets you assign a key or mouse button to a control. Camera response, walking and driving layouts, and keycaps belong to this method. Under **Input compatibility**, choose **Automatic** for PalmVI mappings or **Project native** for the project's own controls.
- **Installation** lets you select a shader cache folder or clear the managed cache. **Storage breakdown** also offers a broader cleanup that includes pipeline recordings. The project overview shows the number of cached shaders and the last warm-up result. **Completed with skips** means the pass finished and some shaders could not translate. Uninstall removes the project’s managed build and cache. Saves and checkpoints stay available.
- **Saves** lets you scan a build for existing saves and manage local checkpoints. Copies from **Other builds** include the source project’s saved in-game preferences for both input modes when available. The destination project keeps its PalmVI keybinds.

No game files are included or downloaded. You need your own copy of the game.

## Requirements

- Windows 10 or 11, 64-bit
- On supported Windows 10 builds, **Install**, **Update**, and **Reinstall** automatically configure the Agility SDK for compatible x64 VIctory source projects. PalmVI checks the SDK version and folder exported by the player, enables the project's Agility feature when available, and supplies missing declarations during linking. The install log shows the runtime version and location. For an existing installation, choose **Reinstall** once after updating PalmVI.
- PalmVI honors stable Microsoft.Direct3D.D3D12 package versions declared literally in supported `get-d3d12.ps1` or `get-agility.ps1` scripts at the project root or in `scripts/`. It reads the settings directly, verifies the named package and DLL checksums separately, and checks the DLL against the executable’s exported SDK version. It reuses matching local files or fetches the exact package from Microsoft’s NuGet feed and places the package license beside the DLL. Projects without a recognized pin keep the existing SDK selection, including the verified 1.620.2 fallback. Prebuilt executables require their publisher to include Agility support.
- To build projects: Git, Rust and the C++ build tools. PalmVI finds them where their installers put them, and **Install missing tools for me** installs what is missing with winget (Windows asks for permission).

## Build

```powershell
cargo build --release
```

The launcher is `target\release\PalmVI.exe`.

### Verify a release build

For releases built by GitHub Actions, the release notes include **Build and upload log** and **Verify this build**. The first link shows the workflow that compiled and uploaded the executables. The second opens the signed build record. To check your downloaded file with the GitHub CLI, replace `vX.Y.Z` with the release tag:

```powershell
gh attestation verify .\PalmVI.exe --repo TheGameOnAddict/PalmVI_Launcher --signer-workflow TheGameOnAddict/PalmVI_Launcher/.github/workflows/release.yml --source-ref refs/tags/vX.Y.Z --deny-self-hosted-runners
```

### Prepare a release

Push a stable version tag matching `Cargo.toml` to run the Windows tests, build the executable and generate its attestation. The workflow uploads the same executable as `PalmVI.exe` and `Mandyhub.exe` to a draft release. Download the draft executable for the Defender scan below, review the release notes, then publish the draft. The **Run workflow** button in Actions tests the build and attestation without creating a release.

```powershell
.\scripts\Test-ReleaseBinary.ps1 -Path .\PalmVI.exe
```

The check prints the Defender definition version and the SHA-256 to match against the uploaded GitHub asset. If Defender flags a build, hold that release and submit the exact file for [Microsoft developer review](https://www.microsoft.com/en-us/wdsi/filesubmission).

## Fonts

The display type is Josefin Sans and Big Shoulders Display, built into the exe from `fonts/` under the SIL Open Font License (license texts in `fonts/`). Reading text and icons use Windows' own Segoe UI and Segoe Fluent Icons.

## License

Original PalmVI source code and modifications authored for PalmVI are licensed under the GNU General Public License, version 3 or any later version (`GPL-3.0-or-later`). See [LICENSE](LICENSE) for the full text.

Code inherited from Mandyhub and third-party material retain their applicable copyright and license terms. See [project and third-party notices](NOTICE) for attribution, runtime licenses, and information about running community projects. These notices and the bundled font licenses are also available in **Settings → Updates & credits**.

## Credits

- Git submodule and build-tool setup improvements adapted from [VILauncher #13 by dazacode](https://github.com/dazacode/vilauncher/pull/13).
- Project-specific Agility checksum handling was informed by [Louisreed’s fix in VILauncher #11](https://github.com/dazacode/vilauncher/pull/11).
- The native camera update and vehicle state reader were adapted from [Darner by TrustNo1-Coder and contributors](https://codeberg.org/TrustNo1-Coder/Darner).

PalmVI builds on the original Mandyhub launcher by **Zettrox**. Discover project data comes from [BuildWatch](https://buildwatch.online/). The projects are their authors' work, built on VIctory by Marvisak and its contributors.

- [ellion369](https://github.com/ellion369) designed and implemented the launcher redesign.
- [TheGameOnAddict](https://github.com/TheGameOnAddict) maintains PalmVI and contributed its workspace, save tools, per-project settings, playtime and FPS tracking, compatibility fixes and updater.

Looking for another community launcher? Check out [PentatonicPiarucu’s launcher](https://www.viportlive.com/).

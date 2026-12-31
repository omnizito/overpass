# Overpass guide

## App guide

- **Play** says whether the game is ready and starts it. **Next launch** changes the
  most used settings; the rest are in **Graphics**. **Last session** shows its frame
  rate and the last save. If the game cannot start, the page says why and links to the
  page that fixes it.
- **Graphics** saves changes separately for the Balanced and Lean presets. Pink
  marks what differs from the preset, and the arrow beside it restores that option.
  Search with **Ctrl+F**, or turn on **Changed only**. Unavailable options say what
  they need. **Profiles** keeps named copies of all these settings and shows what
  would change before you use one. Changes made here win over the preset file at
  launch. The in-game menu writes to the preset file.
- **Sessions** lists recorded runs, how they ended and any NVIDIA Xid errors. Charts
  show frame rate, temperature and clock speed. Base FPS leaves out generated frames,
  menus and loading. Shown FPS includes generated frames. Short runs often have no
  samples. **Compare with** subtracts the other session from the selected one.
- **Saves** chooses between the private copy and the saves shared with PengVIn, and
  makes ZIP backups in `.local/backups`. **Verify** reads an archive back in full. It
  cannot tell whether the game will load it.
- **Setup** updates PengVIn or goes back to an earlier version, checks the build, prepares
  shaders, switches the GPU driver, and holds the preferences, game folder and live
  readings. **Used in play** prepares only recorded shaders. The driver switch asks for
  confirmation in a terminal. **CPU priority** adds Overpass to the service that the
  separate PengVIn installs. The service puts the game before other programs and keeps
  its memory out of swap. Turn it off in PengVIn.

**Ctrl+1** to **Ctrl+5** change page, **F5** refreshes and **Ctrl+L** opens the logs.
Press **Esc** to leave the logs and other panels.
Closing the window during play or a task minimizes it instead. Preferences live in
`.local/config/launcher.json`. Direct CLI runs use the CLI options.

## Terminal commands

| Command from this folder | Purpose |
| --- | --- |
| `./vi` | Native using the current rtx8 profile, initially 1080p and DLSS Balanced |
| `./vi --preset lean` | Native, 900p, DLSS Performance, lower draw distance and half texture detail |
| `./vi check` | Verify NVK, resolve the launch plan and bind the local game and DLLs |
| `./vi shaders --first-uses` | Prepare shaders from recorded first uses without starting the game |
| `./vi shaders` | Populate the native shader cache without launching gameplay |
| `./vi benchmark` | Drive PengVIn's fixed route for 150 s and save a report in `.local/logs/benchmarks` |
| `./overpass report` | Summarize recent logs after a run |
| `./overpass telemetry [CSV]` | Per-minute temperatures, clocks, throttling and memory of the last session |
| `./test.sh` | Run controller and app tests and verify both native profiles |
| `./test.sh --full` | Also exercise Vulkan memory counters and the native texture tests |
| `./update` | Check for a new PengVIn release without installing it |
| `./update install` | Build, test and install the newest release |
| `./update revert [COMMIT]` | Go back to the version used before, or change to another kept one |
| `./update component mesa` | Install or update the patched NVK. `nouveau` does the same for the Nouveau module |
| `./build.sh` | Rebuild PengVIn from `native/` by hand. A different version in use is kept first |
| `./build.sh app` | Rebuild Overpass itself |

The native game loads the newest copied save. Hold a key at startup for the menu.
**Controls** in the app, or `native/KEYBINDS.txt`, lists the keyboard and mouse keys. F3 cycles performance
readouts. Close the game normally to preserve progress. The templates start with frame generation
off. Minimal or disabled ray tracing can cause incorrect indoor lighting. The lean presets trade detail for memory.

## Updates

While Overpass is open it looks for signed PengVIn releases at startup and every four
hours. The version in use and its state are always shown on **Play**. A new release is
built beside the version in use, with this project's changes applied, then tested and
checked with your game files. Only then does it replace the old one. If any step fails,
the old version stays or is restored. Turn **Update automatically** off in Setup to
only be told about new versions.

A build runs at idle priority. It stops when you play in either app, start a
task or close the window, and continues later. Changing versions takes a moment and is never cut short.

**Setup → Graphics components** shows the patched NVK driver and the Nouveau module, as PengVIn does.
A new PengVIn, Linux kernel or system library can make them outdated. With automatic
updates on, Overpass then updates its own copies. It does not install a component that was
never there. The Nouveau module only matters after switching the GPU driver to Nouveau.

The two versions used before are kept whole: program, graphics driver and preset files.
**Go back** restores one of them. Saves are backed up before each change and never
replaced. A version you left is not installed again by itself, but the next release is.
There is nothing to go back to until the first update.

The separately installed PengVIn follows Overpass: once a release works here, its own
updater installs the same one there. A release that fails here never reaches it. Before
that, its program, graphics driver and settings are kept whole in
`.local/updates/original`, so **Go back** in Setup needs no building. Close PengVIn
before going back. Overpass and the separate PengVIn go back independently.
`./update original` and `./update original-revert` do the same from a terminal.
After an update, reopen PengVIn if its window was open.

Updates live in `.local/updates`. Automatic updates do not change `native/`, which stays
the source of this project's changes. The log is `.local/logs/update.log`.

## 8 GB behavior

This project's code samples Vulkan budget and usage on PengVIn's existing memory
maintenance thread about four times a second. It combines this with available
kernel counters, outstanding geometry and host memory pressure. On a recognized
7–9 GiB NVIDIA device, prolonged low memory temporarily reduces detail on new
world texture requests. Critical pressure can reduce it by two levels. The
existing request groups protect player and other essential textures. Loading
does not count. The controller waits for 6 or 15 seconds of normal memory before restoring
one level, and up to 4 minutes if full detail keeps failing to fit. It never raises texture quality above the menu setting. Existing textures may
remain resident until streamed again. Other GPU allocations can still fill VRAM.

Use `./vi --fixed` to compare with the menu setting alone. Search native logs
for `RTX8 texture streaming` and `RTX8 texture limit changed`. On AC power,
`vi` asks the Linux power profiles service for performance while playing
and releases the request on exit. Set `VI_POWER=off` to leave it alone.

**Measuring a setting.** `./vi benchmark --option KEY=VALUE` changes one setting for one run.
Run it once with and once without, and repeat, because two equal runs also differ a little.
It takes over the screen for about four minutes and starts the real game, so it can freeze
the PC in the same way. It never writes to your saves: the first run copies the newest one to
`.local/benchmark-saves`, and later runs start from that copy. Delete that folder to use a
newer save. Sometimes the character misses the car and the run ends early. Start it again.

Each session also records CPU, memory and GPU sensors every 2 s in `.local/logs/telemetry/`
(last 30 sessions). `./overpass telemetry` also shows how long programs waited for a free
CPU or for memory, which tells a busy PC from a slow game. Set `VI_TELEMETRY=off` to disable it.

On systems with up to 20 GiB of RAM, `./vi shaders` uses at most six cores to
avoid restarting large compilation jobs under memory pressure. This limit only
applies to the offline command. The first run can take a long time. Let it finish
before playing. Future game runs use PengVIn's Smart mode, which can still
compile newly encountered shaders. A driver or cache format change can require
more preparation.

## Files and recovery

- `bin/vi-rtx8` is the Linux x86-64 executable built for this CPU. The native CLI
  includes the in-game menu.
- `bin/overpass` is the app and every command above, in one program. Its code is in `src/` and
  `ui/`. `overpass`, `vi` and `update` in this folder only start it.
- `native/` is PengVIn's source at the commit in `pengvin.commit`, with `native-changes.patch`
  already applied. `./setup.sh` makes it. It keeps PengVIn's GPL license and third-party
  notices. The program is built for this PC's CPU, so rebuild it on another one.
- `profiles/` contains templates. Active native settings are in
  `.local/config/rtx8.toml` and `.local/config/lean.toml`.
- **Saves → Shared with PengVIn** uses
  `~/.local/share/PengVIn/saves/7952987A` for saves and game storage. Progress
  written here or in the installed PengVIn is visible in both. Close one before
  using the other. **Private copy** selects the older independent
  folder at `.local/share/PengVIn/saves/7952987A`. Switching does not merge or
  overwrite files. Both presets and the CLI follow this selection.
  CLI flags `--saves private` or `--saves pengvin` override it for one run.
  Copy private saves and backups elsewhere before removing the project.
- Native logs are in `.local/state/PengVIn/runs`. Other logs are in `.local/logs`.
  Cache and prefix directories are separate from the original installations.
  The fork disables Discord status and starts with PengVIn network reports blocked.
- The native build uses its own graphics driver and upscalers in `.local/deps`, so
  the installed PengVIn keeps its driver. `./update` and `./build.sh` prepare it when the
  version changes. `./vi setup` does so by hand.
- Set `VI_GAME` for another game directory and `VI_DEPS` for another driver folder.
  Use `VI_GPU=10de:28e0` to select this NVIDIA device on a system with multiple cards.
- `Overpass.desktop` uses the current path, and the application menu links to it. If this
  folder moves, run `./setup.sh` again or use `./overpass`.

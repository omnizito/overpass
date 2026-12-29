<p align="center">
  <img src="ui/icon.svg" width="96" alt="">
</p>

<h1 align="center">Overpass</h1>

<p align="center">
  A Linux launcher and an 8 GB NVIDIA tuning of <a href="https://radicle.network/nodes/oak.radicle.garden/rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b">PengVIn</a>,<br>
  for playing your own copy of Grand Theft Auto VI.
</p>

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/omnizito/overpass?color=ff86b3&label=release" alt="Latest release"></a>
  <img src="https://img.shields.io/badge/platform-Linux%20x86--64-444" alt="Linux x86-64">
  <img src="https://img.shields.io/badge/license-GPL--3.0-444" alt="GPL-3.0">
</p>

![The Play page: the game is ready, with the settings of the next launch and the frame rate of the last session](docs/images/play.png)

> [!WARNING]
> **PengVIn's NVIDIA support is experimental. It can freeze or restart the whole PC.**
> Save your other work before you play.

> [!IMPORTANT]
> **No game files are included, and none are linked.** You need your own copy of the game.

## What it does

[PengVIn](https://radicle.network/nodes/oak.radicle.garden/rad:z2K8fticzSEZb5PF9YDFk2GHY3V3b) is the compatibility
layer that runs the game. Overpass builds it with a few changes for NVIDIA cards with 8 GB, and
puts a desktop app around it.

**In the game**

- **Textures that adapt to 8 GB.** When video memory stays short, new world textures load with
  less detail, and full detail returns when there is room again.
- **A guard against a frame generation crash.** It turns on a PengVIn option for NVIDIA's own
  driver that keeps DLSS frame generation from overlapping other graphics work.

**In the app**

- **Light while you play.** The app is one Rust program. It draws its window without the graphics
  card, so it takes no video memory from the game.
- **Play** shows whether the game is ready, and says what to fix if it is not.
- **Graphics** has search, two presets, your own profiles, and a way to undo each change.
- **Setup** can add the game to PengVIn's CPU priority service, which also keeps it out of swap.
- **Sessions** records frame rate, temperatures, clock speeds and GPU errors, and compares two sessions.
- **Saves** makes and verifies backups.
- **Updates** install themselves only after they build and pass their tests here, and you can go back.

<table>
  <tr>
    <td width="50%"><img src="docs/images/sessions.png" alt="Sessions: frame rate chart of a 25 minute session"></td>
    <td width="50%"><img src="docs/images/graphics.png" alt="Graphics: display settings with search and presets"></td>
  </tr>
  <tr>
    <td align="center">Sessions</td>
    <td align="center">Graphics</td>
  </tr>
</table>

## How well it runs

Measured on **one laptop**: RTX 4060 8 GB, Core i5-13500H and 16 GB of RAM, at 1080p with DLSS
Quality, 2× frame generation and ray tracing off.

| Session | Frame generation | Real FPS, median | Shown FPS, median |
| --- | --- | --- | --- |
| 68 minutes | DLSS Lite | 33.5 | 65.0 |
| 26 minutes | DLSS Full | 34.8 | 60.5 |

*Real* leaves out the generated frames. The sessions covered different places, so they do not
compare Lite with Full. The built-in benchmark, which drives the same route every time, does:

| Settings | Real FPS, median | Shown FPS, median |
| --- | --- | --- |
| DLSS Quality, Full | 30 | 59 |
| DLSS Quality, Lite | 32 | 63 |
| DLSS Balanced, Lite | 34 | 68 |

Known problems:

- The crash guard has held for two sessions. That is **not enough to call the crash fixed**.
- The newest texture limits held in the benchmark, but not yet in a long session.
- The test laptop sometimes holds its graphics card at 30 W, which costs about a quarter of the FPS.
- Shaders that are not prepared cause pauses of up to a second. Prepare **all** of them once.
- Frame rate fell to 10-16 FPS at the end of the long session. The cause is still unknown.

[Tests and measurements](docs/TESTING.md) has the details.

## Requirements

| | |
| --- | --- |
| **System** | 64-bit Linux and a CPU with AVX2 |
| **Graphics card** | NVIDIA. Tested only on an RTX 4060 Laptop; the adaptive textures need a card with 7 to 9 GB |
| **Driver** | NVIDIA's **open** kernel module 620 or 621, or Nouveau |
| **Disk** | About 15 GB for the build, plus the game |
| **Game** | Your own copy, the folder with `game_scarlett_master.exe` |

On Arch and CachyOS:

```sh
sudo pacman -S --needed base-devel git rustup glslang vulkan-tools
```

On other systems, install the same tools: Git, a C compiler, [Rustup](https://rustup.rs), glslang
and vulkan-tools. The graphics driver is also built from source; if it needs something else, the
setup says what.

Automatic updates also need [Radicle](https://radicle.dev), where PengVIn publishes its signed releases.

## Install

```sh
git clone https://github.com/omnizito/overpass.git
cd overpass
./setup.sh "/path/to/your/game/folder"
```

This builds the app, downloads PengVIn's source, applies the changes, builds it for your CPU, prepares a graphics
driver used only by Overpass, and adds **Overpass** to the application menu. The first build takes
a while. If something is missing, install it and run the same command again.

Then open **Overpass**, go to **Setup → Prepare shaders**, choose **All shaders** to avoid stutter, and
press **Play**. Preparing all of them can take hours.

There is no ready-made program to download, because each build is made for the CPU of its own PC.

## Good to know

- Overpass has its own driver and settings, so an installed PengVIn keeps working. It can share
  saves with it if you choose that in **Saves**.
- If you have PengVIn installed too, automatic updates also update it. Turn off
  **Setup → Update automatically** if you do not want that.
- Everything Overpass creates stays in its folder, in `.local`, `bin` and `native`. **Private saves
  are there too**, so back them up before you delete it.

## More

- [Guide](docs/GUIDE.md): every page, the terminal commands, updates and where files are
- [Tests and measurements](docs/TESTING.md)
- [`native-changes.patch`](native-changes.patch): exactly what changes in PengVIn

## Credits and license

The hard part, running the game on Linux, is the work of **PengVIn** and its contributors. Overpass
is an independent project and not part of it. The interface is made with
[Slint](https://slint.dev), under the GPL 3.0, and uses
[Instrument Sans](https://github.com/Instrument/instrument-sans), under the
[SIL Open Font License](ui/fonts/OFL.txt).

Overpass is released under the [GNU GPL 3.0](LICENSE), the license of PengVIn.

Not affiliated with or endorsed by Rockstar Games, Take-Two Interactive, NVIDIA or PengVIn. Grand
Theft Auto is a trademark of Take-Two Interactive.

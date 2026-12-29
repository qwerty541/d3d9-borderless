# d3d9-borderless <!-- omit in toc -->

[![Release][release-badge]][release-url]
[![Downloads][downloads-badge]][release-url]
[![License][license-badge]][license-url]
[![Workflow Status][workflow-badge]][workflow-url]
[![Lines count][sloc-badge]][scc-repo-url]
[![Cocomo][cocomo-badge]][scc-repo-url]

[release-badge]: https://img.shields.io/github/v/release/qwerty541/d3d9-borderless
[downloads-badge]: https://img.shields.io/github/downloads/qwerty541/d3d9-borderless/total
[release-url]: https://github.com/qwerty541/d3d9-borderless/releases/latest
[license-badge]: https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue
[license-url]: #license
[workflow-badge]: https://github.com/qwerty541/d3d9-borderless/actions/workflows/check.yml/badge.svg
[workflow-url]: https://github.com/qwerty541/d3d9-borderless/actions/workflows/check.yml
[sloc-badge]: https://sloc.xyz/github/qwerty541/d3d9-borderless/?badge-bg-color=2081C2
[cocomo-badge]: https://sloc.xyz/github/qwerty541/d3d9-borderless/?badge-bg-color=2081C2&category=cocomo
[scc-repo-url]: https://github.com/boyter/scc

<details>
<summary>Table of contents</summary>

- [Description](#description)
- [Installation](#installation)
  - [Options](#options)
- [Tested games](#tested-games)
- [Troubleshooting](#troubleshooting)
- [How it works](#how-it-works)
- [Building and testing](#building-and-testing)
- [License](#license)
- [Contribution](#contribution)
</details>

## Description

A `d3d9.dll` for old 32-bit Direct3D 9 games that insist on changing the display mode. The game runs in a borderless
window that covers the whole monitor instead:

- the display mode never changes;
- the picture is as large as possible and keeps its aspect ratio, with black bars around;
- clicks land where they should, and the cursor does not get lost in the black bars;
- overlays such as that of Steam have the resolution of the monitor, and not that of the game;
- Alt+Tab works as with any other window.

Unlike wrappers that only replace Direct3D, it also handles games that switch the display mode by themselves.

## Installation

1. Download `d3d9.dll` from the [latest release](https://github.com/qwerty541/d3d9-borderless/releases/latest).
2. Put it into the folder of the program that draws the game. It is not always the one that you start: a launcher may
   start another `.exe` from a subfolder.
3. If the monitor still switches when the game starts, download `winmm.dll` from the same page and put it next to the
   first file. Some games change the display mode before they load Direct3D. This is the same DLL under another name,
   which gets it into the game earlier.
4. Look into the [list of tested games](docs/tested-games.md) to see what else a game needs.

To uninstall, delete the files.

Windows 10 or later is required. Only one `d3d9.dll` fits into a folder, so it cannot be combined with other wrappers
that use the same name, such as dgVoodoo2, DXVK or ReShade. Nobody has tried yet whether they get along with `winmm.dll`
alone.

### Options

Most games need none. The options go to the command line of the game, that is, to its launch options.

| Option | What it does |
| --- | --- |
| `-d3d9-borderless` | A game that runs in a regular window stays in it. With this option, that window covers the monitor too. This way you can also use a windowed mode instead of a fullscreen one that causes trouble |
| `-d3d9-hide-cursor` | Hides the cursor of Windows over the picture. It is for games that draw a cursor of their own and leave the other one there too, as some do in a window. The overlay of Steam still has its cursor |

## Tested games

The [list of tested games](docs/tested-games.md) has the folder, the launch options and everything else worth knowing
about each of them. If you have tried another game, please [tell about it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=tested_game.yml),
whether it works or not.

## Troubleshooting

The DLL writes `d3d9_borderless.log` next to the program. Every launch begins a new one. If you may not write to that
folder, the file is in `%TEMP%`, or in the same folder under `%LOCALAPPDATA%\VirtualStore`, where Windows puts the files
of some old programs.

| What you see | What it means |
| --- | --- |
| No log file | The DLL was not loaded: it is in the wrong folder, or the game does not use Direct3D 9 |
| `1024x768 requested …, ignored` | The game tried to change the display mode |
| `loaded into … as winmm.dll` | The file with this name was loaded first and does the work. The other one, if it is there, does nothing |
| `the monitor is already in 1024x768` | The mode was changed before the DLL was loaded. The desktop mode is restored, but the icons on the desktop may have moved. `winmm.dll` may help, see [Installation](#installation), or a windowed mode of the game, with the [option](#options) `-d3d9-borderless` |
| `winmm.dll of this folder: nobody has needed it yet` | The file is there, but too late to help. If the game is from Steam, turn its overlay on: the overlay needs `winmm.dll` from the beginning |
| `winmm.dll of this folder: too late, …` | Usually Windows has a compatibility fix for the game, and the line before names `AcGenral.DLL`. Look at the "Compatibility" tab in the properties of the `.exe`: "Disable fullscreen optimizations" and the modes for Windows 95 and 98 are such fixes |
| `ok, the device is windowed` | Direct3D has accepted the borderless window. The size of the back buffer is on the same line: it is that of the monitor, whatever the resolution of the game is |
| `no back buffer of the size of the monitor` | Direct3D has refused that. The game works, but overlays are stretched together with the picture |
| `a regular window, left alone` | The game runs in a window. The [option](#options) `-d3d9-borderless` lets that window cover the monitor |
| `some functions cannot be replaced` | Something in the game, such as a copy protection, does not let the DLL do its work. The game may go on as if the DLL were not there |
| `the game waits longer: it has asked for …` | The monitor is faster than the display mode that the game wants. Many old games go by the monitor, so they would be too fast. The game gets as many pictures per second as it has asked for |
| `the device is lost for now` | Direct3D cannot draw at the moment, for example because another program changes the display mode. The game is going to try it again |
| `windowed mode failed` | The game runs in regular fullscreen. The error code is on the same line |
| `click: monitor (…) -> game (…)` | One of the first ten clicks, to check the coordinates of the mouse, and whether the cursor of Windows is visible |
| `also in the process: …` | Modules that belong neither to the game nor to Windows, such as `GameOverlayRenderer.dll`, the overlay of Steam. They should not disturb. If something is wrong, try the game without them |
| `CreateDevice goes to … first`, `Present, Reset, Release go to … first` | One of these modules is between the game and Direct3D, as an overlay has to be |
| `the device is gone` | The game is done with its Direct3D device. It ends now, or creates another one in the next lines |
| `game.exe has ended` | The last line, with the name of the program. If it is missing, the game has crashed, or somebody has ended it by force. Some games do that themselves |

If videos are small and in the upper left corner, the game draws them without Direct3D. This is not supported yet, see
the [limitations](docs/technical-overview.md#limitations).

If there are two cursors, that of the game and the arrow of Windows, try the [option](#options) `-d3d9-hide-cursor`.

If something else is wrong, please [report a bug](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml)
with the log file.

## How it works

The [technical overview](docs/technical-overview.md) describes everything in detail. In short:

| File | Purpose |
| --- | --- |
| [`src/lib.rs`](src/lib.rs) | The entry point and the exported functions |
| [`src/hooks.rs`](src/hooks.rs) | The list of Windows functions that the game gets from the DLL |
| [`src/screen.rs`](src/screen.rs), [`src/mouse.rs`](src/mouse.rs) | These functions as the game sees them: display mode, window size, mouse |
| [`src/factory.rs`](src/factory.rs) | The Direct3D object that the game gets instead of the real one |
| [`src/device.rs`](src/device.rs) | Direct3D methods that turn fullscreen into a window |
| [`src/owner.rs`](src/owner.rs), [`src/release.rs`](src/release.rs) | Which device has the screen, and what happens when it ends |
| [`src/back_buffer.rs`](src/back_buffer.rs) | What the game draws into, and how it gets to the monitor |
| [`src/clock.rs`](src/clock.rs) | The monitor, which the game waits for after a frame |
| [`src/window.rs`](src/window.rs), [`src/subclass.rs`](src/subclass.rs), [`src/view.rs`](src/view.rs) | The borderless window, its messages, and the mapping of coordinates |
| [`src/messages.rs`](src/messages.rs) | What a game finds when it looks at a message before its window gets it |
| [`src/iat.rs`](src/iat.rs), [`src/com.rs`](src/com.rs) | How functions and methods get replaced |
| [`src/d3d9.rs`](src/d3d9.rs) | The structures and methods of Direct3D 9 |
| [`src/steam.rs`](src/steam.rs) | The overlay of Steam, if it has got lost on the way |
| [`src/winmm.rs`](src/winmm.rs) | The second name of the DLL, which gets it into the game earlier |
| [`src/cursor.rs`](src/cursor.rs) | The cursor of Windows, which has to stay as the game has left it |
| [`src/log.rs`](src/log.rs), [`src/pc.rs`](src/pc.rs) | The log file, and what it tells about the PC |

## Building and testing

The DLL is written in Rust. The [guide for contributors](CONTRIBUTING.md#development-setup) explains how to build it and
how to run the tests, on Windows and on Linux.

## License

Licensed under either of

- Apache License, Version 2.0, ([LICENSE-APACHE](LICENSE-APACHE) or https://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or https://opensource.org/licenses/MIT)

at your option.

## Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as
defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

# d3d9-borderless

[![check](https://github.com/qwerty541/d3d9-borderless/actions/workflows/check.yml/badge.svg)](https://github.com/qwerty541/d3d9-borderless/actions/workflows/check.yml)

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
3. Look into the [list of tested games](docs/tested-games.md): some of them need launch options.

To uninstall, delete the file.

A game that runs in a regular window stays in it. If you want that window to cover the monitor too, add
`-d3d9-borderless` to the launch options of the game. This way you can also use a windowed mode instead of a fullscreen
one that causes trouble.

Windows 10 or later is required. Only one `d3d9.dll` fits into a folder, so it cannot be combined with other wrappers
that use the same name, such as dgVoodoo2, DXVK or ReShade.

## Tested games

The [list of tested games](docs/tested-games.md) has the folder, the launch options and everything else worth knowing
about each of them. If you have tried another game, please [tell about it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=tested_game.yml),
whether it works or not.

## Troubleshooting

The DLL writes `d3d9_borderless.log` next to the program and overwrites it on every launch.

| What you see | What it means |
| --- | --- |
| No log file | The DLL was not loaded: it is in the wrong folder, or the game does not use Direct3D 9 |
| `1024x768 requested …, ignored` | The game tried to change the display mode |
| `the monitor is already in 1024x768` | The mode was changed before the DLL was loaded. The desktop mode is restored, but the icons on the desktop may have moved. A windowed mode of the game may help, with `-d3d9-borderless` |
| `ok, the device is windowed` | Direct3D has accepted the borderless window. The size of the back buffer is on the same line: it is that of the monitor, whatever the resolution of the game is |
| `no back buffer of the size of the monitor` | Direct3D has refused that. The game works, but overlays are stretched together with the picture |
| `a regular window, left alone` | The game runs in a window. Add `-d3d9-borderless` to its launch options to let that window cover the monitor |
| `windowed mode failed` | The game runs in regular fullscreen. The error code is on the same line |
| `click: monitor (…) -> game (…)` | One of the first ten clicks, to check the coordinates of the mouse, and whether the cursor of Windows is visible |
| `also in the process: …` | Modules that belong neither to the game nor to Windows, such as `GameOverlayRenderer.dll`, the overlay of Steam. They should not disturb. If something is wrong, try the game without them |
| `CreateDevice goes to … first` | One of these modules is between the game and Direct3D, as an overlay has to be |

If videos are small and in the upper left corner, the game draws them without Direct3D. This is not supported yet, see
the [limitations](docs/technical-overview.md#limitations).

If something else is wrong, please [report a bug](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml)
with the log file.

## How it works

The [technical overview](docs/technical-overview.md) describes everything in detail. In short:

| File | Purpose |
| --- | --- |
| [`src/lib.rs`](src/lib.rs) | The entry point and the exported functions |
| [`src/screen.rs`](src/screen.rs) | Windows functions as the game sees them: display mode, window size, mouse |
| [`src/factory.rs`](src/factory.rs) | The Direct3D object that the game gets instead of the real one |
| [`src/device.rs`](src/device.rs) | Direct3D methods that turn fullscreen into a window |
| [`src/back_buffer.rs`](src/back_buffer.rs) | What the game draws into, and how it gets to the monitor |
| [`src/window.rs`](src/window.rs) | The borderless window and the mapping of coordinates |
| [`src/iat.rs`](src/iat.rs), [`src/com.rs`](src/com.rs) | How functions and methods get replaced |
| [`src/d3d9.rs`](src/d3d9.rs) | The structures and methods of Direct3D 9 |
| [`src/steam.rs`](src/steam.rs) | The overlay of Steam, if it has got lost on the way |
| [`src/cursor.rs`](src/cursor.rs) | The cursor of Windows, which has to stay as the game has left it |
| [`src/log.rs`](src/log.rs) | The log file |

## Building and testing

The DLL has to be 32-bit, like the games.

On Ubuntu, with Wine for the tests:

```sh
sudo dpkg --add-architecture i386 && sudo apt update
sudo apt install gcc-mingw-w64-i686 wine wine32:i386 xvfb
rustup target add i686-pc-windows-gnu

cargo build --release                 # target/i686-pc-windows-gnu/release/d3d9.dll
xvfb-run cargo test                   # unit tests
python3 scripts/integration_test.py   # the DLL inside a mock game
```

On Windows, with the Visual Studio Build Tools:

```sh
rustup target add i686-pc-windows-msvc

cargo build --release --target i686-pc-windows-msvc
cargo test --target i686-pc-windows-msvc
python scripts/integration_test.py
```

The tests open windows and move the cursor. On Linux `xvfb-run` hides that, and the integration test takes care of it by
itself.

## License

Licensed under either of

- Apache License, Version 2.0, ([LICENSE-APACHE](LICENSE-APACHE) or https://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or https://opensource.org/licenses/MIT)

at your option.

## Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as
defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

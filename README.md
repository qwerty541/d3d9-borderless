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
- [Will it work with my game?](#will-it-work-with-my-game)
- [Installation](#installation)
  - [When do I need `winmm.dll`?](#when-do-i-need-winmmdll)
  - [Run the game in a window that fills the monitor](#run-the-game-in-a-window-that-fills-the-monitor)
  - [Launch options](#launch-options)
  - [Update and uninstall](#update-and-uninstall)
- [Troubleshooting](#troubleshooting)
  - [The browser or a virus scanner stops the DLL](#the-browser-or-a-virus-scanner-stops-the-dll)
  - [The monitor still switches](#the-monitor-still-switches)
  - [The game does not start, or the screen stays black](#the-game-does-not-start-or-the-screen-stays-black)
  - [Windows 11 blocks the DLL or the game](#windows-11-blocks-the-dll-or-the-game)
  - [There are two cursors](#there-are-two-cursors)
  - [The game is in a small window](#the-game-is-in-a-small-window)
  - [Videos are small and in the upper left corner](#videos-are-small-and-in-the-upper-left-corner)
  - [The game is too fast](#the-game-is-too-fast)
  - [The picture is too sharp, or the game is slower](#the-picture-is-too-sharp-or-the-game-is-slower)
  - [Something else is wrong](#something-else-is-wrong)
- [Questions](#questions)
- [How it works](#how-it-works)
- [Building and testing](#building-and-testing)
- [License](#license)
- [Contribution](#contribution)
</details>

## Description

**Borderless fullscreen for old DirectX 9 games that switch your monitor to a low resolution.**

Does an old game switch the whole monitor to something like 1024x768? Then the screen goes black for a moment, the
picture is stretched, Alt+Tab takes ages, and your desktop icons may end up in the wrong places. Put one file into the
folder of the game, and it runs in a borderless window that fills the monitor instead.

![Two wide monitors with the same game. Without the DLL the picture is at 1024x768 and stretched. With d3d9-borderless the monitor stays at 1920x1080, and the picture has the right shape, with black bars at the sides.](docs/images/before-and-after.svg)

- **Nothing switches.** The monitor keeps its resolution, and the desktop icons stay where they are.
- **The picture has the right shape.** It is as large as possible, with black bars at the sides if the game is 4:3.
- **The picture is sharp.** It is enlarged with [FSR 1](https://gpuopen.com/fidelityfx-superresolution/) by AMD, which
  keeps lines and letters clear instead of blurring them. Your graphics card does not have to be one of AMD.
- **Alt+Tab is instant**, as with any other window.
- **The mouse works as it should.** Clicks land in the right place, and the cursor does not get lost in the black bars.
- **The Steam overlay gets the resolution of your monitor**, and so do other overlays, such as an FPS counter. They are
  sharp, and no longer stretched together with the game.
- **No installer, no settings.** You copy a file, and those of the game stay as they are.

The next picture shows what FSR 1 does. It is a small part of the menu of *Art of Murder: Hunt for the Puppeteer* on a
monitor with 2560x1600, and the game itself draws only 1024x768. On the left, DirectX enlarges it, as in all versions up
to 0.3.0. On the right, FSR 1 does:

![A part of an old map, twice. On the left the lines are blurred, and on the right they are clear.](docs/images/fsr.png)

## Will it work with my game?

The DLL is made for any game that

- uses **DirectX 9**, as most games from about 2003 to 2012 do,
- is a **32-bit** program, as nearly all of these games are,
- and runs on **Windows 10 or 11**.

So far we know about one game: **Art of Murder: Hunt for the Puppeteer** works, and has a [guide of its
own](docs/tested-games.md#art-of-murder-hunt-for-the-puppeteer). Yours may work just as well, so **just try it**. It
takes two minutes, and if it does not help, you delete the file again. The [list of tested games](docs/tested-games.md)
grows when players tell us about others.

Do you want to know it beforehand? "DirectX 9.0c" in the system requirements is a good sign.
[PCGamingWiki](https://www.pcgamingwiki.com) knows more about nearly every game: look there for "Direct3D", which is a
part of DirectX, and for "32-bit". If it is a game for DirectX 8 or older,
[dgVoodoo2](https://github.com/dege-diosg/dgVoodoo2) may help.

> [!WARNING]
> Do not use the DLL in online games with an anti-cheat program. This program could think that the DLL is a cheat, and
> ban you.

## Installation

*Art of Murder: Hunt for the Puppeteer* has [its own guide](docs/tested-games.md#art-of-murder-hunt-for-the-puppeteer).
For all other games:

1. **Download [`d3d9.dll`](https://github.com/qwerty541/d3d9-borderless/releases/latest/download/d3d9.dll).** If your
   browser or virus scanner stops it, [this is why](#the-browser-or-a-virus-scanner-stops-the-dll).
2. **Find the `.exe` of the game itself.** It is not always the one that you start, because some games have a launcher.
   Start the game, go back to the desktop with Alt+Tab, and open the Task Manager with Ctrl+Shift+Esc. Right-click the
   game there and choose "Open file location": Windows shows you the file. If it is called "launcher" or something like
   that, try another entry in the Task Manager. Then close the game. (If your game does not get along with Alt+Tab, look
   for other `.exe` files in its subfolders instead.)
3. **Put `d3d9.dll` next to this `.exe`**, and never into a folder of Windows. Is there a `d3d9.dll` already? Only one
   can be there. It belongs to another mod, such as ReShade, dgVoodoo2 or DXVK, or to the game itself. Move it to
   another place, and do not lose it.
4. **Start the game as always.** What do you see?

| What you see | What you can do |
| --- | --- |
| The monitor does not switch any more | **It works.** Have fun! |
| The monitor still switches, even if only for a moment, and there is a new file `d3d9_borderless.log` next to the DLL | Open this file with Notepad. It names the `.exe` that has loaded the DLL. Is that only a launcher, and not the game? Then go back to step 2. If it is the game, it switches the monitor before it loads the DLL: [add `winmm.dll`](#when-do-i-need-winmmdll) |
| The monitor still switches, and there is no such file | Is `d3d9.dll` still there, and is this its name? Is there another `.exe` in a subfolder that you can try? If the game is in `C:\Program Files` or `C:\Program Files (x86)`, the log may also be [in another folder](docs/log-file.md#where-it-is). Still no log? Then the game does not use DirectX 9, or it is a 64-bit program, and this DLL cannot help. (The Task Manager writes "(32 bit)" behind the names of all others) |
| The game is in a small window | Choose fullscreen in its settings. If there is no such setting, [let the window fill the monitor](#run-the-game-in-a-window-that-fills-the-monitor) |
| The game does not start, or the screen stays black | [Go through these steps](#the-game-does-not-start-or-the-screen-stays-black) |

**Does it work?** Please [tell us](https://github.com/qwerty541/d3d9-borderless/issues/new?template=tested_game.yml),
and your game gets on the list. You need a GitHub account for that, which is free, and the file `d3d9_borderless.log`.

### When do I need `winmm.dll`?

If the monitor still switches although there is a `d3d9_borderless.log`. Some games switch the monitor before they load
DirectX, and `d3d9.dll` comes too late for them. `winmm.dll` is the same DLL under another name, which Windows loads
earlier.

1. **Download [`winmm.dll`](https://github.com/qwerty541/d3d9-borderless/releases/latest/download/winmm.dll) and put it
   next to `d3d9.dll`.** Keep both files: the one that Windows loads first does the work. If there is a `winmm.dll`
   already, it belongs to another mod. Do not overwrite it, but move it to another place.
2. **Is the game from Steam? Then turn the Steam overlay on:** right-click the game → Properties → General → "Enable the
   Steam Overlay while in-game". The overlay makes Windows load `winmm.dll` before the game begins. If the game is not
   from Steam, skip this step: many games load `winmm.dll` early by themselves.
3. **Right-click the `.exe` of the game → Properties → Compatibility, and uncheck everything there**, especially
   "Disable fullscreen optimizations". Look behind "Change settings for all users", too. With such a setting Windows
   takes its own `winmm.dll`. Remember what was checked, in case the game needs it.
4. **Start the game.** If the monitor still switches, [run the game in a
   window](#run-the-game-in-a-window-that-fills-the-monitor).

*Can I put both files there from the start?* Yes, if you know that the game uses DirectX 9. Another game may load
`winmm.dll`, too, and end up in a small window. With `d3d9.dll` alone nothing happens to such a game.

### Run the game in a window that fills the monitor

The DLL can make a normal window as large as the monitor. This helps if nothing else keeps the game from switching the
monitor, and if the game runs in a window anyway.

1. **Let the game run in a window.** Look for that in its settings. If there is no such setting, try `-window` or
   `-windowed` as a [launch option](#launch-options), because many old games know one of them.
   [PCGamingWiki](https://www.pcgamingwiki.com) may know another way. Is the game in a window already? Then go on with
   step 2.
2. **Add the launch option `-d3d9-borderless`.** Without it, the DLL does not change a game that runs in a window.
3. **Do you see two cursors now**, that of the game and the arrow of Windows? Add `-d3d9-hide-cursor`, too.

If the monitor still switches, look into the [log](#the-monitor-still-switches).

### Launch options

The DLL works without any options. These are for special cases:

| Option | What it does |
| --- | --- |
| `-d3d9-borderless` | A game that runs in a window fills the monitor |
| `-d3d9-hide-cursor` | The arrow of Windows is hidden over the game |
| `-d3d9-no-fsr` | The picture is enlarged without FSR 1. It is less sharp, and the graphics card has a bit less to do |
| `-d3d9-fsr` | FSR 1 is used even if the graphics card is too slow for it. Without this option, the DLL checks that at the start |

This is where they go, with a space between them:

- **Steam:** right-click the game → Properties → General → Launch options.
- **GOG Galaxy:** on the page of the game, click the button with the sliders next to "Play" → Manage installation →
  Configure → Features. Switch on "Custom executables / arguments", click "Duplicate" and write the options into
  "Arguments". Then make the new entry the default one.
- **Any other game:** right-click its shortcut → Properties → Target. Write the options at the end, after a space, as in
  `"C:\Games\Old Game\game.exe" -d3d9-hide-cursor`.

**Has an option arrived?** Then `d3d9_borderless.log` has a line that begins with it. If not, the launcher of the game
has kept it for itself. Make a shortcut to the `.exe` of the game itself, and start the game with that. In Steam there
is [another way](docs/tested-games.md#games-with-a-launcher).

### Update and uninstall

**To update**, download the files again and replace the old ones, both if you use both. The browser may call the new
file `d3d9 (1)`. Then rename it to `d3d9`, or to `d3d9.dll` if Windows shows you the endings of files. The [release
page](https://github.com/qwerty541/d3d9-borderless/releases/latest) shows what is new. Which version do you have?
Right-click `d3d9.dll` → Properties → Details, or look at the first line of `d3d9_borderless.log`.

**To uninstall**, delete `d3d9.dll`, `winmm.dll` and `d3d9_borderless.log` in the folder of the game, and nowhere else:
the files with the same names in `C:\Windows` belong to Windows. If you have moved another `d3d9.dll` away, added launch
options or changed the "Compatibility" tab, undo that, too.

## Troubleshooting

### The browser or a virus scanner stops the DLL

It is a false alarm. The scanner has not found a virus. It does not know this DLL, so it has to guess, and the DLL does
look suspicious: it is new, it has no signature, it has the name of a file of Windows, and it changes what another
program gets from Windows. Many viruses look like that, too. The name often shows that it is only a guess. Microsoft
Defender may say `Trojan:Win32/Wacatac.B!ml`, for example, and `ml` stands for machine learning.

This is true for the files from the [release page](https://github.com/qwerty541/d3d9-borderless/releases/latest). If you
have got the DLL from somewhere else, delete it. And you do not have to believe us, because the notes of the release
have two links:

- **What about 70 virus scanners say about the file.** A few of them may guess wrong. A known virus would be found by
  most of them.
- **A certificate of GitHub.** It shows that the file has been made from the source code that everybody can read here,
  and that nobody has changed it since. The long number that begins with `sha256:` is the same there and next to the
  file on the release page.

What you can do:

- **Browser:** choose "Keep" in the list of downloads.
- **Microsoft Defender:** open Windows Security → Virus & threat protection → Protection history, click the entry, and
  choose "Allow on device" under Actions. If there is only "Restore", choose that first.
- **Another scanner:** make an exception for this one file.

Do not switch the scanner off. And if you still have doubts, do not use the DLL.

### The monitor still switches

First go through these three, one after the other: the [table in the installation](#installation), then
[`winmm.dll`](#when-do-i-need-winmmdll), and then [the game in a
window](#run-the-game-in-a-window-that-fills-the-monitor). If that does not help:

1. Open `d3d9_borderless.log` with Notepad and compare it with [this
   table](docs/log-file.md#lines-that-you-can-do-something-about). It tells what you can do about some of the lines.
2. Nothing helps? Then please [report
   it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml), together with this file.

### The game does not start, or the screen stays black

1. Move `d3d9.dll` and `winmm.dll` out of the folder. If there was another `d3d9.dll` before, put it back. Is it still
   the same? Then this DLL is not the reason.
2. If you use both files, try it with `d3d9.dll` alone.
3. For a test, turn off everything else that draws over the game: overlays, FPS counters, recorders.
4. Open `d3d9_borderless.log` with Notepad and compare it with [this
   table](docs/log-file.md#lines-that-you-can-do-something-about).
5. Nothing helps? Then please [report
   it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml), together with the log of such a
   start.

### Windows 11 blocks the DLL or the game

If Windows says that a part of the app has been blocked, or if there is an error `0xc0e90002`, this is Smart App
Control. It stops files that it does not know and that have no signature. This DLL has none, and the same is true for
many old games. So it may also be a file of the game that is missing, and the game does strange things: *Art of Murder:
Hunt for the Puppeteer* asks for a CD key and closes, with the DLL or without it.

You find Smart App Control in Windows Security → App & browser control. There are no exceptions for single files. You
can only turn it off completely, which makes your PC less safe, and only an up-to-date Windows lets you turn it on
again. So think twice.

### There are two cursors

Add the [launch option](#launch-options) `-d3d9-hide-cursor`. It hides the arrow of Windows.

### The game is in a small window

Choose fullscreen in the settings of the game. If there is no such setting, [let the window fill the
monitor](#run-the-game-in-a-window-that-fills-the-monitor).

### Videos are small and in the upper left corner

The game does not use DirectX for its videos, and the DLL cannot enlarge them
[yet](docs/technical-overview.md#limitations). Everything else in the game works as usual.

### The game is too fast

Some old games are as fast as the monitor. They were made for 60 Hz, and at 144 Hz they run too fast. The DLL slows a
game down if it asks for 60 Hz, but not every game does. Then set the monitor to 60 Hz in the display settings of
Windows while you play.

### The picture is too sharp, or the game is slower

Add the [launch option](#launch-options) `-d3d9-no-fsr`. The DLL enlarges the picture in a simpler way then. Is it
better now? If the game was slower because of FSR 1, please [tell
us](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml), because the DLL should have
noticed that by itself.

### Something else is wrong

Please [report it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml), together with the
file `d3d9_borderless.log`. You need a GitHub account for that, which is free.

## Questions

**Is it safe?**

Yes. The source code is public, GitHub builds the files of every release from it, and the DLL does not go online. It has
the name of a file of Windows, because this is how the game finds it. But nothing in Windows is replaced: the DLL only
works in the folder where you put it.

Some virus scanners see that differently. [This is why, and how you can check it
yourself](#the-browser-or-a-virus-scanner-stops-the-dll).

**Does it change the game or Windows?**

No. It only does something while the game is running, and the only thing that it writes is `d3d9_borderless.log`. Saved
games and settings stay as they are.

**Does it work on Windows 11?**

Yes. *Art of Murder: Hunt for the Puppeteer* has been played on Windows 10 and 11, and every change is tested with a
small test game on the server versions of both. Windows 11 may [block the DLL or the
game](#windows-11-blocks-the-dll-or-the-game), though.

**Can I get rid of the black bars?**

If the game offers a wide resolution such as 1920x1080 or 1280x720, choose it. Otherwise its picture is 4:3 and your
monitor is wider, so there is nothing to show at the sides.

**Why is the picture a bit blurry?**

The game draws a small picture, and the DLL enlarges it to the size of the monitor. FSR 1 keeps lines and letters clear,
but it cannot show what the game has not drawn. So choose the highest resolution that the game offers. Is there a line
in `d3d9_borderless.log` that begins with `no FSR 1`? [This
page](docs/log-file.md#lines-that-you-can-do-something-about) explains it.

**Does it cost FPS?**

Hardly any. The only extra work is to enlarge the finished picture once per frame. A GeForce GTX 750 Ti from 2014 needs
2 to 3 ms for that on a monitor with 1920x1080, and the built-in graphics of an Intel processor 2 to 4 ms with
2560x1600. At 60 FPS, there are 17 ms for each frame. At the start, the DLL measures how long your graphics card needs,
and does without FSR 1 if it is too slow.

**What about my second monitor?**

The game fills the monitor that it starts on, and the other one stays as it is. The cursor does not leave the picture
while you play. Alt+Tab sets it free.

**Does it work together with ReShade, dgVoodoo2 or DXVK?**

They are called `d3d9.dll`, too, and only one file with this name fits into the folder. If you want to keep theirs, you
can try to add only our `winmm.dll`. Nobody has told us yet whether that works.

## How it works

This part is for the curious. You do not need it to play.

1. The game loads this `d3d9.dll` instead of the one of Windows, because it looks into its own folder first.
2. When the game wants to switch the monitor, the DLL answers that this has worked, and does nothing.
3. When the game asks DirectX for fullscreen, it gets a borderless window as large as the monitor.
4. The game draws a picture of the size that it has asked for. The DLL enlarges it with FSR 1 and puts it between the
   black bars.
5. Whenever the game asks about the screen or the mouse, the DLL answers as if the monitor had really switched.

The [technical overview](docs/technical-overview.md) has all the details: how the DLL gets into the game, why some games
need it under a second name, how it gets along with overlays, and what does not work yet.

## Building and testing

The DLL is written in Rust. The [guide for contributors](CONTRIBUTING.md#development-setup) explains how to build it and
how to run the tests, on Windows and on Linux.

## License

Licensed under either of

- Apache License, Version 2.0, ([LICENSE-APACHE](LICENSE-APACHE) or https://www.apache.org/licenses/LICENSE-2.0)
- MIT license ([LICENSE-MIT](LICENSE-MIT) or https://opensource.org/licenses/MIT)

at your option.

The DLL also contains [FidelityFX Super Resolution 1](https://github.com/GPUOpen-Effects/FidelityFX-FSR), rewritten for
DirectX 9. It is Copyright (c) 2021 Advanced Micro Devices, Inc., under [the MIT license](src/shaders/LICENSE-FSR).

The [picture of a map](docs/images/fsr.png) is from *Art of Murder: Hunt for the Puppeteer*. It belongs to the makers of
the game and is not covered by these licenses.

## Contribution

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you, as
defined in the Apache-2.0 license, shall be dual licensed as above, without any additional terms or conditions.

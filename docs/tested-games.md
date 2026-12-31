# Tested games

Games that somebody has tried, with the files that they need and the folder where these go. If you are new here, the
[README](../README.md) tells what this DLL does.

| Game | Platform | Engine | Folder | Files | Launch options | Result | Comment |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Art of Murder: Hunt for the Puppeteer | Steam | Virtools | `player` | `d3d9.dll` and `winmm.dll` | None | Works on Windows 10 and 11 | The Steam overlay has to be on. [Step by step](#art-of-murder-hunt-for-the-puppeteer) |

- **Folder** is where the files go. It is inside the main folder of the game, which Steam opens if you right-click the
  game → Manage → Browse local files.
- The same game from another platform may be a different version, so it gets a row of its own.

**Your game is not here?** Then nobody has told us about it yet. The DLL is made for any 32-bit game with DirectX 9, so
[just try it](../README.md#installation). Tell us afterwards, and others do not have to find out by themselves: [it
works](https://github.com/qwerty541/d3d9-borderless/issues/new?template=tested_game.yml), or [it does
not](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml). You need a GitHub account for
that, which is free.

## Art of Murder: Hunt for the Puppeteer

1. Have you just installed the game? Then start it once without the DLL, and close it again. If it asks for a CD key,
   Windows 11 has most likely [blocked a part of the game](../README.md#windows-11-blocks-the-dll-or-the-game).
2. Download [`d3d9.dll`](https://github.com/qwerty541/d3d9-borderless/releases/latest/download/d3d9.dll) and
   [`winmm.dll`](https://github.com/qwerty541/d3d9-borderless/releases/latest/download/winmm.dll). This game needs both.
   If your browser or virus scanner stops them, [this is
   why](../README.md#the-browser-or-a-virus-scanner-stops-the-dll).
3. In Steam, right-click the game → Manage → Browse local files, and open the folder `player`.
4. Put both files there, next to `Player.exe`.
5. Turn the Steam overlay on: right-click the game → Properties → General → "Enable the Steam Overlay while in-game".
6. Start the game as always. It needs no launch options.

For about a second at the start there is a black window in the corner. That is normal. So is a black picture for a
moment when you switch "Save the aspect ratio" in the settings of the game. With the DLL the picture has the right shape
either way, and without this setting it is a bit sharper.

**The monitor still switches?**

1. Is the overlay really on? This game switches the monitor very early, and only the overlay makes Windows load
   `winmm.dll` before that.
2. Right-click `Player.exe` → Properties → Compatibility, and uncheck everything there. With most of these settings
   Windows takes its own `winmm.dll`. Only the mode for Windows Vista does no harm.
3. Nothing helps? Then please [report
   it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml), together with the file
   `d3d9_borderless.log` from the folder `player`.

**The voices stop in the middle of a sentence?** This is an old bug of the game, and it is there without the DLL as
well. The faster your monitor is, the more often it happens. The game only plays its voices in the right way if it
believes that it runs on Windows Vista:

1. Close the game.
2. Right-click `Player.exe` → Properties → Compatibility.
3. Check "Run this program in compatibility mode for", and choose "Windows Vista (Service Pack 2)". Nothing else on this
   tab should be checked.
4. Start the game as always.

This needs version 0.3.0 of the DLL or a newer one. With 0.2.0 the game crashes in this mode. You may also read about
the mode for Windows 98: do not take that one, because the monitor would switch again.

**You do not want the overlay?** Then let the game run in a window, and the DLL makes this window as large as the
monitor. These are the [launch options](../README.md#launch-options) for that, in one line:

```bat
cmd /c start "" /d player player.exe -cmo ..\Game.cmo -window -d3d9-borderless -d3d9-hide-cursor & rem %command%
```

The setting "Save the aspect ratio" does nothing then. The picture has the right shape in any case.

**Have you ever used version 0.1.0 or 0.1.1 of this DLL?** The game crashed with them at every exit, and Windows may
have added a compatibility setting that you do not see anywhere. If the monitor still switches, this line in PowerShell
removes it. Change the path if your game is somewhere else. An error message means that there was nothing to remove, or
that the path is wrong.

```powershell
Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers' 'C:\Program Files (x86)\Steam\steamapps\common\Art of Murder - Hunt for the Puppeteer\player\Player.exe'
```

## Games with a launcher

Some launchers keep your [launch options](../README.md#launch-options) for themselves, and the game never gets them. If
the game is not from Steam, make a shortcut to the `.exe` of the game itself, and write the options into its target. In
Steam, launch options like these start the game without its launcher:

```bat
cmd /c start "" /d "bin" "game.exe" -window -d3d9-borderless & rem %command%
```

- `bin` stands for the folder with the `.exe` of the game, inside the main folder of the game. The game has to start
  there, or it does not find its files. If the `.exe` is in the main folder, you do not need `/d "bin"`.
- `game.exe` stands for the `.exe` of the game.
- After it come the launch options, those of the game and those of the DLL.
- `& rem %command%` stays as it is. Without it, Steam hands the whole line over to the launcher.

The Steam overlay works then, too: Steam does not bring it to such a game, so the DLL does.

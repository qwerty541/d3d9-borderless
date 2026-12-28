# Tested games

Where to put the files, what to add to the launch options and what to expect. How to install the DLL and what to do if
something goes wrong is in the [README](../README.md).

| Game | Platform | Engine | Folder | Files | Launch options | Result | Comment |
| --- | --- | --- | --- | --- | --- | --- | --- |
| Art of Murder: Hunt for the Puppeteer | Steam | Virtools | `player` | `d3d9.dll`, `winmm.dll` | None | Works on Windows 10 | The overlay of Steam has to be on, see [below](#art-of-murder-hunt-for-the-puppeteer) |

The folder is given relative to that of the game. The same game from another platform may be a different version, so it
gets a row of its own.

If you have tried another game, please [tell about it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=tested_game.yml),
whether it works or not.

## Art of Murder: Hunt for the Puppeteer

The game changes the display mode before it loads Direct3D, so `d3d9.dll` alone comes too late: the monitor goes black
for a moment, and the icons on the desktop may move. `winmm.dll` is there in time, because the overlay of Steam needs it
from the very beginning.

With both files nothing switches, and the game has its own cursor and no other. For about a second at the start there is
a black window of 1024x768 in the corner. The setting "Save the aspect ratio" works, and the picture is black for a
moment when it changes.

If the monitor still switches, `d3d9_borderless.log` tells why. There are two reasons that we know:

- The overlay is off. Turn it on, or start the game in a window with these launch options:

  ```bat
  cmd /c start "" /d player player.exe -cmo ..\Game.cmo -window -d3d9-borderless -d3d9-hide-cursor & rem %command%
  ```

  The setting "Save the aspect ratio" does nothing then. The picture keeps its proportions in any case.
- Windows has a compatibility fix for the game. Versions 0.1.0 and 0.1.1 of this DLL crashed at every exit of this game,
  and Windows may have noticed that. This line in PowerShell removes the fix, with your own path to the game:

  ```powershell
  Remove-ItemProperty 'HKCU:\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers' 'C:\Program Files (x86)\Steam\steamapps\common\Art of Murder - Hunt for the Puppeteer\player\Player.exe'
  ```

## Launch options

In Steam they go to Properties → General → Launch options. For games from elsewhere, put them at the end of the target
of a shortcut.

A game with a launcher may not pass them on to the program that draws the picture. Then Steam has to start that program
itself, which takes a longer line:

```bat
cmd /c start "" /d <folder> <program> <options> & rem %command%
```

- `start "" /d <folder>` starts the program in its own folder, where it looks for its files.
- `<options>` are those of the game, plus [those of the DLL](../README.md#options).
- Steam puts its own command in the place of `%command%`, and `rem` makes `cmd` ignore it. Without `%command%` Steam
  would take the whole line for options of its own command.

Steam loses track of the game at `cmd` and does not bring its overlay there, so the DLL loads the overlay by itself.

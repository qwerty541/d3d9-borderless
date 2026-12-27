# Tested games

Where to put `d3d9.dll`, what to add to the launch options and what to expect. How to install the DLL and what to do if
something goes wrong is in the [README](../README.md).

| Game | Platform | Engine | Folder for `d3d9.dll` | Launch options | Result | Comment |
| --- | --- | --- | --- | --- | --- | --- |
| Art of Murder: Hunt for the Puppeteer | Steam | Virtools | `player` | `cmd /c start "" /d player player.exe -cmo ..\Game.cmo -window -d3d9-borderless -d3d9-hide-cursor & rem %command%` | Works on Windows 10, with the overlay of Steam | Without the launch options the game changes the display mode before the DLL is loaded, and the icons on the desktop may move. "Save the aspect ratio" switches to another mode then, and the cursor jumps for a moment, with and without the DLL. With the launch options this setting does nothing, and the game leaves the arrow of Windows over its own cursor, which is why there is `-d3d9-hide-cursor`. The picture keeps its proportions in any case |

The folder is given relative to that of the game. The same game from another platform may be a different version, so it
gets a row of its own.

If you have tried another game, please [tell about it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=tested_game.yml),
whether it works or not.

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

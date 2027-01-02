# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added

- The picture is much sharper. It is enlarged with FSR 1 by AMD now, which keeps lines and letters clear instead of blurring them. The README shows the difference. Your graphics card does not have to be one of AMD, but it has to be fast enough: the DLL measures that at the start, and enlarges the picture as before if it is not. You do not like it? The launch option `-d3d9-no-fsr` switches it off.

## v0.3.0 (01.01.2027)

This version makes more games work, also those in a compatibility mode, which crashed with version 0.2.0. In Art of Murder: Hunt for the Puppeteer, the cursor no longer jumps when you switch "Save the aspect ratio" on, and on some laptops the game no longer keeps running after you have left it. If all is well with your game, you do not have to hurry.

### Added

- The log has a last line for the end of the game, such as `game.exe has ended`. If it is missing, the game has crashed or was ended by force.
- The log tells the version of Windows and the graphics card, so a bug report does not have to ask for them.
- Windows shows what the file is, which version it has, and where it comes from: right-click it → Properties → Details.

### Changed

- The README is for players now. It tells step by step where to put the files, when `winmm.dll` is needed, and what to do if something is wrong. There is a page about the log, too: `docs/log-file.md`.
- Do the voices in Art of Murder: Hunt for the Puppeteer stop in the middle of a sentence? That is an old bug of the game, and `docs/tested-games.md` tells what to do about it.
- The notes of a release have a link to what about 70 virus scanners say about the DLL, and a certificate of GitHub: the files come from the source code in this repository, and nobody has changed them since. The README tells why a few of the scanners are wrong about them.

### Fixed

- Games no longer crash in a compatibility mode, such as "Windows XP (Service Pack 3)". With version 0.2.0 all of them did.
- Art of Murder: Hunt for the Puppeteer ends when you leave it, also with newer Intel graphics. On a laptop with Windows 11 its window was gone, but the game itself was not, and Steam showed it as running until it was stopped by hand.
- The cursor stays where it is when a game changes its resolution. In Art of Murder: Hunt for the Puppeteer it jumped to the left whenever "Save the aspect ratio" was switched on.
- Clicks land in the right place in more games: in those that read the mouse in an unusual way, and in those with mods that change the window.
- The picture comes back after a video. In some games it stayed black from then on, or did not move any more.
- Games that ask for 60 Hz have the right speed on a faster monitor. With 144 Hz they could be more than twice as fast as they should.
- There is no extra delay between the mouse and the picture any more if the PC was very busy while a game started. It stayed until the next start.
- Some games showed only half of their frames.
- Some games could put their menu or the cursor in the wrong place, because a few functions of Windows still told them the resolution of the monitor, and not the one that they had chosen.
- You can switch to another game that changes the resolution of the monitor. The DLL used to change it back, and took the screen away from that game.
- Some games crashed or hung at the start because of the DLL, for example those with certain copy protections.
- A game that covers several monitors at once no longer crashes. It runs in normal fullscreen, as without the DLL.
- The DLL works for games in the root of a drive, too, such as `E:\game.exe`.
- If the launcher of a game comes back when the game ends, the log still has the lines of the game.

## v0.2.0 (29.12.2026)

### Added

- The DLL also works under the name `winmm.dll`, and a release has the file under both names. If the monitor still switches when a game starts, put the second file next to the first one: with this name the DLL gets into many games earlier, before they can change the display mode. Art of Murder: Hunt for the Puppeteer needs it and no launch options any more, as long as the overlay of Steam is on.
- The option `-d3d9-borderless` in the command line of a game lets its regular window cover the monitor too. In Art of Murder: Hunt for the Puppeteer it keeps the desktop icons in place, because in a window the game does not touch the display mode.
- The option `-d3d9-hide-cursor` hides the cursor of Windows over the picture. It is for games that draw a cursor of their own and leave the other one there too, as Art of Murder: Hunt for the Puppeteer does in a window.
- The overlay of Steam works even if the launch options start the game by way of `cmd`. Steam does not bring it there, so the DLL loads it.
- The log names the modules in the process that belong neither to the game nor to Windows, such as overlays, and tells which of them are between the game and Direct3D. It also names the compatibility fixes that Windows has for the game.

### Changed

- Overlays such as that of Steam are in the resolution of the monitor now. Before, they were in that of the game, stretched together with its picture. The real back buffer is as large as the monitor, and the game draws into a render target of the size that it has asked for.
- Games react to the mouse sooner. A frame goes to the monitor as soon as it is ready, and the game waits after that. Direct3D does it the other way around in a window, and the frame arrives one picture later.
- While the overlay of Steam is open, the cursor can go to the black bars too.
- Whatever a game asks about the screen, the answer is the resolution that it has chosen. Some functions of Windows and Direct3D still told it the resolution of the monitor, and a game could have put its menu or the mouse in the wrong place.
- The project is dual-licensed now, under the Apache License 2.0 or the MIT license, at your option. Before, it was the MIT license alone.

### Fixed

- Art of Murder: Hunt for the Puppeteer no longer crashes on every exit. Its engine unloads the DLL a moment before the window is gone. The crash was invisible, but Windows may have noticed it and added a compatibility fix for the game.
- A game no longer hangs at the start if somebody else in the process replaces the same method of Direct3D, as overlays do. The two could end up calling each other forever.
- Overlays appear in the compatibility modes of Windows, too, and when Windows starts a game for the first time. The compatibility layer of Windows gave them another `Direct3DCreate9` than the one that the game used.
- The cursor gets to the right place if a game moves it with made-up mouse input. Art of Murder: Hunt for the Puppeteer does that when the cursor is beside its picture, so the cursor could fly into a corner in the first moments after the start or after a change of the resolution.
- A game that goes from fullscreen to a window gets its window back, with the frame. Before, the window stayed without one and covered the monitor.
- There is no thin edge around the picture any more if a game gives its window another frame after it has gone fullscreen.
- Games can take a picture of their screen again, for a saved game for example.
- A game no longer hears that its window has another size when it changes the resolution in fullscreen, because Direct3D does not tell it either. Some games would have started all over again in the middle of the change.
- The monitor does not switch if Direct3D loses the device for a moment or if Windows finds the monitor anew. The DLL took this for a refusal and fell back to regular fullscreen.
- Games that show each of their frames for two or more pictures of the monitor are no longer too fast.
- The DLL recognizes the modules of a game that is started by a path with short names, such as `C:\PROGRA~1`.
- A game could crash if two of its threads loaded a library at the same time.
- If the player may not write into the folder of the game, the log file is in the folder for temporary files now. It has a limit, too, so it cannot fill the disk.
- A game that records state blocks no longer gets rid of the DLL by accident. Direct3D of Windows brings its own methods back into the device whenever that happens. After a change of the resolution such a game was in regular fullscreen, with a changed display mode.

### Documentation

- The tested games have moved from the README to `docs/tested-games.md`, with the platform, the launch options and a comment for each of them.
- The issue forms ask for the platform and the launch options of the game.
- Added a guide for contributors, a guide for AI agents, a security policy and a code of conduct.

## v0.1.1 (26.12.2026)

### Fixed

- The cursor no longer gets into the black bars that a game draws by itself at the sides of a 4:3 picture. In Art of Murder: Hunt for the Puppeteer with the option "Save the aspect ratio" it disappeared there or flew into a corner of the screen.

### Documentation

- Added issue forms for bug reports and for games that have been tested. They ask for the log file and everything else that is needed.

## v0.1.0 (26.12.2026)

Initial release

### Added

- `d3d9.dll` that runs old 32-bit Direct3D 9 games in a borderless window. The display mode never changes, whether the game changes it by itself with `ChangeDisplaySettings`, asks Direct3D for exclusive fullscreen, or gets a mode that a launcher has already changed.
- The picture is as large as possible and keeps its aspect ratio, with black bars around.
- Clicks land where they should, and the cursor stays inside the picture until the player switches to another window.
- `d3d9_borderless.log` next to the program shows what the DLL has done.

### Tested games

- Art of Murder: Hunt for the Puppeteer (Steam). The file goes into the `player` folder.

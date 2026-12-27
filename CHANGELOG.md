# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Changed

- The project is dual-licensed now, under the Apache License 2.0 or the MIT license, at your option. Before, it was the MIT license alone.

### Documentation

- Added a security policy and a code of conduct.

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

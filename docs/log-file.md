# The log file

The DLL writes down what it does in `d3d9_borderless.log`. You do not need this file to play. It helps to find out what
is wrong, and a [bug report](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml) needs it.

## Where it is

Next to the `.exe` of the game, that is, next to the DLL. If the game is in `C:\Program Files` or `C:\Program Files
(x86)`, Windows may not let it write there. Then look into these two folders. You can copy the names into the address
bar of the Explorer:

- `%LOCALAPPDATA%\VirtualStore`. In there, go on to the same folder as that of the game, such as `Program Files
  (x86)\Old Game`;
- `%TEMP%`.

It is in none of them? Then Windows has not loaded the DLL. The [table in the installation](../README.md#installation)
tells what you can check.

Every start of the game begins a new file. So if something goes wrong, copy the file before you start the game again. It
contains the path to the game, and your Windows user name may be a part of that.

## How to read it

Open it with Notepad. The number in front of each line is the time in seconds since the start. The first line shows the
version of the DLL and the `.exe` that has loaded it:

```text
[   0.000] d3d9-borderless 0.3.0 loaded into C:\Games\Old Game\game.exe
```

If there is only a launcher and not the game itself, the DLL is in the wrong folder.

To look for one of the lines below, press Ctrl+F and type a few words of it. The numbers and what stands for `…` are
different each time.

## Lines that you can do something about

| Line | What it means | What you can do |
| --- | --- | --- |
| `the monitor is already in 1024x768, …` | The game has switched the monitor before the DLL was there. The DLL switches it back | [Add `winmm.dll`](../README.md#when-do-i-need-winmmdll) |
| `winmm.dll of this folder: nobody has needed it yet` | The file is there, but the game does not load it early enough | If the game is from Steam, turn the Steam overlay on. If that does not help, [run the game in a window](../README.md#run-the-game-in-a-window-that-fills-the-monitor) |
| `winmm.dll of this folder: too late, …` | Windows has loaded its own `winmm.dll` before ours, nearly always because of a compatibility setting. Then the line above has `AcGenral.DLL` in it | Uncheck everything on the ["Compatibility" tab](../README.md#when-do-i-need-winmmdll) of the `.exe`. If nothing is checked there, [run the game in a window](../README.md#run-the-game-in-a-window-that-fills-the-monitor) |
| `a regular window, left alone …` | The game runs in a window, and the DLL does nothing | If the window should fill the monitor, add the [launch option](../README.md#launch-options) `-d3d9-borderless` |
| `no back buffer of the size of the monitor` | DirectX has refused a part of what the DLL wants. The game works, but overlays are not sharp | Please [report it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml) |
| `windowed mode failed …`, `falling back to real fullscreen` | DirectX has refused the borderless window, so the monitor does switch | Please [report it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml) |
| `some functions cannot be replaced: …` | Something in the game, such as a copy protection, does not let the DLL do its work | Please [report it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml) |
| `no FSR 1: it takes 46 ms for each frame, …` | Your graphics card is too slow for FSR 1, so the DLL enlarges the picture in a simpler way. It is less sharp | Nothing has to be done. If a laptop has two graphics cards, let the game use the faster one: display settings of Windows → Graphics. You can also add the [launch option](../README.md#launch-options) `-d3d9-fsr` and see whether the game is still fast enough |
| `no FSR 1: 0x…`, `a frame without FSR 1: …` | DirectX has refused something that FSR 1 needs. The picture is less sharp, and everything else works | Please [report it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml) |
| `a frame could not be copied: …` | The DLL could not put the picture on the screen, which may stay black | Please [report it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml) |
| `window … does not respond`, `Reset: a device that should be gone` | The game does something that the DLL does not expect | If something is wrong with the game, please [report it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml) |
| `d3d9.dll does not load, error …` | You have our `winmm.dll` and the `d3d9.dll` of another mod, and Windows cannot load the latter | Check the installation of that mod, or take our `d3d9.dll` |
| You have added a launch option of the DLL, and no line begins with it | The option has not arrived | See [Launch options](../README.md#launch-options) |
| There is no `game.exe has ended` in the end | You have copied the file while the game was still running. If not, the game has crashed, or it runs on without a window: look for it in the Task Manager. It may also be that somebody has ended it by force. Some games do that themselves | If it has crashed or runs on without a window, please [report it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml) |

## Lines that are normal

You can skip these, unless you are curious.

| Line | What it means |
| --- | --- |
| `loaded into …`, `loaded into … as winmm.dll` | The DLL is in the game. In the second case Windows has loaded `winmm.dll` first, so this file does the work, and `d3d9.dll` only passes everything on |
| `Windows 10, build 19045` | Your version of Windows. In a compatibility mode it may be the one of that mode, such as `Windows 5.1` for Windows XP |
| `graphics card: …` | The graphics card that the game uses, and the version of its driver. If a laptop has two of them, Windows usually takes the one that saves power. You can change that in the display settings of Windows, under "Graphics" |
| `-d3d9-borderless: …`, `-d3d9-hide-cursor: …`, `-d3d9-no-fsr: …`, `-d3d9-fsr: …` | This [launch option](../README.md#launch-options) has arrived |
| `Direct3D is in …` | Where the game gets DirectX 9 from |
| `Windows has fixes for this game: …` | There are compatibility settings for this game, made by you or by Windows itself. They only matter if the monitor still switches |
| `patched …: …`, `GetProcAddress: …` | From now on, the game gets these functions from the DLL and not from Windows |
| `1024x768 requested …, ignored` | The game wanted to switch the monitor, and nothing has happened |
| `original mode requested, nothing to restore` | The game wanted to switch the monitor back |
| `the monitor shows 60 pictures per second, …` | The refresh rate of your monitor |
| `the game waits longer: it has asked for 60 pictures per second` | The monitor is faster than the game wants. Many old games would be too fast then, so the DLL slows them down |
| `the monitor has lost …`, `the monitor does not keep time: …` | The DLL cannot rely on the refresh rate of the monitor and uses a clock. This happens on virtual machines |
| `also in the process: …` | Other programs that are in the game, too. `GameOverlayRenderer.dll` is the Steam overlay. If something is wrong, try the game without them |
| `CreateDevice goes to … first`, `Present, Reset, Release go to … first` | One of these programs is between the game and DirectX. An overlay has to be there |
| `Steam has not brought its overlay along, loaded …` | The game was started past Steam, and the DLL has loaded the Steam overlay by itself |
| `Steam has not brought its overlay along, and its folder is unknown`, `cannot load …` | The game was started past Steam, and there is no Steam overlay |
| `CreateDevice: 1024x768, …`, `Reset: 1280x720, …` | The game asks DirectX for a picture of this size. It does that again when you change the resolution |
| `windows: …, picture 1440x1080 at (240, 0)` | Size and place of the picture on the monitor |
| `FSR 1 enlarges 1024x768 to 1440x1080, 1.6 ms for each frame` | The picture is enlarged with FSR 1, and the graphics card needs so much time for it. At 60 FPS, a frame lasts 17 ms. If this line is missing, and there is none with `no FSR 1` either, there is nothing to enlarge, or you have switched FSR 1 off |
| `ok, the device is windowed, with a back buffer of 1920x1080` | DirectX has accepted the borderless window. The size is that of your monitor, whatever the resolution of the game is |
| `CreateDevice: for more than one monitor, left alone` | The game covers several monitors at once. It runs in normal fullscreen, as without the DLL |
| `the device is lost for now` | DirectX cannot draw at the moment, for example because another program switches the monitor. The game is going to try it again |
| `not the main device, left alone` | The game uses DirectX for something else as well, such as a look at the graphics card |
| `the device is gone` | The game is done with DirectX. It ends now, or begins anew in the next lines |
| `the device is gone, but it stays in memory, …` | The same, but at a moment when some graphics cards would let the game hang. The DLL leaves the rest to the end of the game |
| `the window of a device that is already there gets the whole screen` | The game has started in a window and wants the whole screen now |
| `window … is 1280x720 now, as far as the game knows` | The resolution of the game has changed |
| `the cursor stays in 960x720 at (160, 0) of the game screen` | The game draws black bars by itself, and the cursor keeps out of them |
| `the cursor stays where it is: …` | The game has changed its resolution and wanted to put the cursor in the wrong place |
| `click: monitor (…) -> game (…), …` | One of the first ten clicks: where it was on the monitor, and where it is for the game |
| `ShowCursor(…)`, `SetCursor(…)`, `SetClassLong: …` | What the game does to the arrow of Windows in the beginning |
| `the overlay has left …` | The Steam overlay was closed, and the DLL tidies up the cursor |
| `too many lines: …` | The DLL stops writing, because nobody reads so many lines |
| `game.exe has ended` | The last line, with the name of the program |

The technical overview goes through a [real log, line by line](technical-overview.md#a-real-session-line-by-line).

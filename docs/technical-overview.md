# Technical overview <!-- omit in toc -->

This document explains how the DLL works and why it works that way. The [README](../README.md) is enough to use it.

<details>
<summary>Table of contents</summary>

- [The problem](#the-problem)
- [Getting into the process](#getting-into-the-process)
  - [The second name](#the-second-name)
- [Replacing Windows functions](#replacing-windows-functions)
- [Replacing Direct3D methods](#replacing-direct3d-methods)
  - [Overlays](#overlays)
  - [The overlay of Steam](#the-overlay-of-steam)
  - [Which device is meant for the whole screen](#which-device-is-meant-for-the-whole-screen)
  - [Regular windows](#regular-windows)
  - [What changes in the parameters](#what-changes-in-the-parameters)
  - [More than one device](#more-than-one-device)
- [The back buffer](#the-back-buffer)
- [A sharp picture](#a-sharp-picture)
- [In step with the monitor](#in-step-with-the-monitor)
- [Windows on the monitor](#windows-on-the-monitor)
- [Coordinates and the cursor](#coordinates-and-the-cursor)
- [What the game believes](#what-the-game-believes)
- [Threads and locks](#threads-and-locks)
- [A real session, line by line](#a-real-session-line-by-line)
- [Tests](#tests)
- [Limitations](#limitations)
</details>

## The problem

An old game runs at 1024x768 because it switches the monitor to that mode. There are three ways to do it:

| | Who changes the mode | How it is handled |
| --- | --- | --- |
| 1 | The game calls `ChangeDisplaySettings`. It often creates a *windowed* Direct3D device of the same size after that | The call is swallowed: it reports success and does nothing |
| 2 | Direct3D does it, because the game asks for an exclusive fullscreen device (`Windowed = FALSE`) | The game gets a windowed device instead |
| 3 | A launcher, or the game itself, before Direct3D is loaded | If this DLL is there already, thanks to its [second name](#the-second-name), the same as 1. Otherwise it is too late, and the desktop mode is restored. A [regular window](#regular-windows) avoids the change as well |

A wrapper that only replaces Direct3D sees nothing but the second way. That is why such wrappers do not help with some
games: the monitor is switched by a function that has nothing to do with Direct3D.

With the mode left alone, the picture is smaller than the monitor. The other half of the job is to stretch it over a
borderless window and to keep the game from noticing: it still has to find its window, its screen and the mouse where
they would be on a real 1024x768 screen.

## Getting into the process

A program that needs `d3d9.dll` looks for it in the folder of its `.exe` first and in the system folder later. The
file name is not on the list of [known DLLs](https://learn.microsoft.com/en-us/windows/win32/dlls/dynamic-link-library-search-order),
which are always taken from the system. A file next to the `.exe` therefore gets loaded instead of the system one, even
when the module that asks for it is a plug-in in a subfolder.

The DLL has to look like the real one, so it exports the same functions. `Direct3DCreate9` is wrapped. All others go
straight to the system library, which is loaded by its full path (see `real()` in `lib.rs`).

Some functions of the real library have a number and no name (see `ordinals.rs`). By way of them the compatibility layer
of Windows tells Direct3D what it should do in another way for a game. In the compatibility modes it calls number 17,
and asks for a window instead of exclusive fullscreen. It takes the first `d3d9.dll` of the process for the real one, so
it calls this DLL. That is why these numbers belong to functions that do nothing. The linker does not know about them:
in version 0.2.0 it had given number 17 to a function of `winmm.dll`, and every game in a compatibility mode crashed.

`DllMain` does as little as possible, because Windows holds the loader lock while it runs. It opens the log file, turns
off DPI virtualisation (otherwise sizes and coordinates would be scaled when Windows display scaling is above 100%),
looks for its options in the command line and patches the import tables. Windows and Direct3D are not touched
until the game creates a device.

It also makes sure that the DLL stays in the process until the very end (`GET_MODULE_HANDLE_EX_FLAG_PIN`). An engine
with plug-ins unloads them before it ends, and the DLL would go together with the one that uses Direct3D. *Art of
Murder: Hunt for the Puppeteer* does this while its window is being destroyed, so the window procedure of this DLL was
gone before it could return. Nobody sees such a crash, but Windows notices, and starts the game with a compatibility fix
from then on: `IgnoreFreeLibrary<d3d9.dll>`.

```mermaid
sequenceDiagram
    participant G as Game
    participant P as This DLL
    participant S as System d3d9.dll
    participant W as Windows
    G->>P: loads d3d9.dll
    P->>G: patches the import tables of its modules
    G->>P: ChangeDisplaySettings(1024x768)
    P-->>G: success, nothing has happened
    G->>P: Direct3DCreate9
    P->>S: Direct3DCreate9
    P-->>G: a wrapper with another CreateDevice
    G->>P: CreateDevice(1024x768)
    P->>W: rearranges the windows
    P->>S: CreateDevice(1920x1080, windowed)
    P->>S: CreateRenderTarget(1024x768)
    P-->>G: a device, "fullscreen" as requested
    loop every frame
        G->>P: Present
        P->>S: draws the frame into the real back buffer
        P->>S: Present
    end
```

### The second name

*`winmm.rs`*

An engine may load its renderer as a plug-in, and this DLL together with it. *Art of Murder: Hunt for the Puppeteer*
switches the monitor before that. The desktop mode can be restored, but by then Windows has rearranged the icons on the
desktop, and the monitor has gone black twice. It does not help to be quick: on a real monitor a single change takes a
third of a second.

So the same file also works under the name of `winmm.dll`, which is not on the list of known DLLs either. Windows loads
this library before the first instruction of the game in two cases:

- the `.exe` needs it by itself, as many old games do;
- the overlay of Steam needs it. Steam puts the overlay into a new program before this one runs, and Windows looks for
  the libraries of the overlay in the folder of the program first.

Otherwise it comes later, for example together with the sound, and has no advantage over the first name.

Three things are different under this name:

- **Everybody in the process gets this `winmm.dll`**, so it has all the functions of the real one. Each of them is a
  single jump to the real function. A jump leaves the arguments on the stack as they are, so the DLL does not have to
  know them.
- **The `d3d9.dll` of the game is another file**, usually that of Windows. This DLL loads it right away and gives its
  `Direct3DCreate9` another address, that of our own function. From there on everything is as under the first name,
  [overlays](#overlays) included.
- **There may be two copies of this DLL.** The player should put both files into the folder, because the second name may
  come too late. If Windows has a compatibility fix for the game, a part of it (`AcGenral.DLL`) needs `winmm.dll` even
  earlier, and always gets that of Windows. The copy that is loaded first does the work, and the other one passes all
  calls on. They find each other by a variable that the DLL exports, `D3D9_BORDERLESS_IS_ACTIVE`.

The log tells what has happened: its first line ends with `as winmm.dll`, or one of the next lines tells why not, and
which fixes are there.

## Replacing Windows functions

*`iat.rs` and `hooks.rs`. The replacements are in `screen.rs`, `mouse.rs`, `messages.rs` and `cursor.rs`*

A call of a Windows function goes through the import address table (IAT) of the module that makes it: the loader fills
the table with the addresses of the functions, and the code calls whatever is there. Writing another address into the
table redirects the calls of this one module and of nobody else.

That precision is the reason to do it this way. **Only modules from the folder of the `.exe` and its subfolders are
patched.** The game has to live in a world with a 1024x768 screen, but Direct3D, the video driver and overlays have to
see the real one. If `GetClientRect` lied to Direct3D too, `Present` would stretch the picture to the wrong size. For
the same reason a `d3d9.dll` or `winmm.dll` in this folder is left alone: it stands for that of Windows.

Modules come and go, so the tables are patched

- when the DLL is loaded, for everything that is already there;
- after every `LoadLibrary*` of the game, because engines load renderers and plug-ins at run time;
- in `CreateDevice`, in case something was loaded in another way.

The folder is compared by its long name, because an old shortcut may start the game from `C:\PROGRA~1\GAME~1`, and
without the prefix `\\?\` that a launcher may use.

An import is recognized by its name. If the module keeps no names or imports by number, the address in the table is
compared with that of the real function. `Direct3DCreate9` has two of them: a module that Windows has connected with
`d3d9.dll` before the DLL [changed the export table](#overlays) still has the other one. `GetProcAddress` is replaced as
well, so a game that looks functions up by name gets the replacements too.

Not every table is as tidy as those of a modern linker. The old linkers of Borland and the tools that pack or protect a
program may leave anything in the place of the names. The loader of Windows ignores what leads out of the module, and
the DLL has to do the same, or it would crash the game before the first instruction. It also leaves a module alone
whose headers have been wiped, and an entry that cannot be written.

| Function | What the game gets |
| --- | --- |
| `ChangeDisplaySettings`, `…Ex` (A and W) | Success. The size is remembered as the mode of the game. `CDS_TEST` is not remembered, and `NULL` clears it |
| `EnumDisplaySettings`, `…Ex` (A and W), `GetMonitorInfo` (A and W), `EnumDisplayMonitors`, `SystemParametersInfo` (A and W), `GetDeviceCaps` | The [mode of the game](#what-the-game-believes) in the place of the current one, the truth for everything else |
| `GetSystemMetrics` | The mode of the game for `SM_CXSCREEN`, `SM_CYSCREEN` and all other values that end at the edge of the screen, the truth for everything else |
| `GetCursorPos`, `GetCursorInfo`, `GetMessagePos` | The position on the game screen |
| `SetCursorPos` | Moves the cursor to the matching point of the monitor |
| `mouse_event`, `SendInput` | The same if the input has absolute coordinates, the real thing for everything else |
| `WindowFromPoint` | The window at the matching point of the monitor |
| `ClipCursor` | Nothing while the window is borderless: the DLL confines the cursor by itself |
| `GetClipCursor` | The whole screen of the game while the window is borderless |
| `ShowCursor`, `SetCursor`, `SetClassLong` (A and W) | The real thing. The DLL remembers what the game has done to the cursor, see [The overlay of Steam](#the-overlay-of-steam). With `-d3d9-hide-cursor`, `SetCursor` does [nothing](#coordinates-and-the-cursor) |
| `ScreenToClient`, `ClientToScreen`, `MapWindowPoints` | The same point for the game window and for that of the desktop, which fill the game screen. A conversion through the picture for other windows |
| `GetClientRect`, `GetWindowRect`, `GetWindowPlacement` | (0, 0) and the resolution of the game for the game window and for that of the desktop, the truth for other windows. A regular window has its frame around that |
| `GetWindowLong`, `SetWindowLong` (A and W) | The styles that the game has given to its regular window, and its own window procedure, although that of the DLL is [in front of it](#windows-on-the-monitor). The truth for everything else |
| `PeekMessage`, `GetMessage` (A and W) | The message, with the coordinates of the mouse on the game screen |
| `DispatchMessage`, `IsDialogMessage`, `SendMessage`, `PostMessage` (A and W) | The real thing, but with real coordinates of the mouse again: the message goes on to the window, and changes for the game there |
| `LoadLibrary`, `…Ex` (A and W) | The module, with its imports already patched |
| `GetProcAddress` | A replacement, if there is one |
| `Direct3DCreate9` of `d3d9.dll` | A wrapper, see [Overlays](#overlays) |

## Replacing Direct3D methods

*`factory.rs`, `com.rs`, `device.rs` and `release.rs`*

A Direct3D object starts with a pointer to a table of its methods, the vtable. Two kinds of objects matter here:

- **`IDirect3D9`**, which creates the devices. On Windows all such objects share one vtable, so a change in there would
  concern everybody in the process. The game gets a wrapper instead, an object with a vtable of its own: `CreateDevice`
  is ours, and most of the others go on to the real object.
- **`IDirect3DDevice9`**, the device. It remains the same object, because Direct3D hands it out in other ways, too, but
  it gets a vtable from us. A replacement in the original one would not last: on Windows every device carries its vtable
  inside, and Direct3D fills it anew whenever a game records a state block. In Wine all devices share one. So the new
  table has our replacements, and for every other method a tiny function that goes on to whatever the original table has
  at that moment.

The methods are found by their indices from `d3d9.h`:

| Method | Index | Why |
| --- | --- | --- |
| `IDirect3D9::CreateDevice` | 16 | To turn fullscreen into a window |
| `IDirect3D9::GetAdapterDisplayMode`, `IDirect3DDevice9::GetDisplayMode` | 8, 8 | To return the [display mode](#what-the-game-believes) that the game knows |
| `IDirect3DDevice9::GetDirect3D` | 6 | To return the wrapper, the object that the game knows |
| `IDirect3DDevice9::Reset` | 16 | The same as for `CreateDevice`, when the resolution changes |
| `IDirect3DDevice9::Present` | 17 | To put the frame into its place, see [The back buffer](#the-back-buffer) |
| `IDirect3DDevice9::GetBackBuffer` | 18 | To return the back buffer that the game knows |
| `IDirect3DDevice9::GetFrontBufferData` | 33 | To take the picture of the screen that the game expects |
| `IDirect3DDevice9::SetCursorPosition` | 11 | In a window its coordinates go straight to `SetCursorPos` |
| `IDirect3DDevice9::SetViewport` | 47 | To see whether the game draws black bars by itself |
| `IDirect3DDevice9::Release` | 2 | To notice when a device is about to end, see [references](#the-back-buffer) |
| `IDirect3D9::Release` | 2 | To end nothing while Windows is busy with a library, see [Threads and locks](#threads-and-locks) |
| `IDirect3DSwapChain9::Present`, `GetFrontBufferData`, `GetBackBuffer`, `GetDisplayMode`, `GetPresentParameters` | 3, 4, 5, 7, 9 | The same for games that use the swap chain of the device. `D3DPRESENT_DONOTWAIT` is ignored: the game waits after the frame anyway, and would do so twice if Direct3D refused the frame |

### Overlays

This DLL is not always alone. Steam and other programs put an overlay into the game to draw over its picture, and
Windows itself may step in for the sake of compatibility. They need the same functions as this DLL. An overlay puts a
jump to its own code at the beginning of `Direct3DCreate9`, looks into the vtable of the object that comes out, and does
the same with the `CreateDevice` that it finds there, then with `Reset`, `Present` and `Release` of the device. For each
of them it remembers one original.

The first versions of this DLL put their own `CreateDevice` into the vtable that all the objects share. Somebody like
that found the real method there for the first object and ours for the next one, took both for originals and remembered
the last one. From then on a call never got anywhere:

```text
game → this DLL → Direct3D, which begins with a jump to the other → its original, this DLL → Direct3D → …
```

The game hung, and the log was full of `CreateDevice`, each time for the canvas from the time before.

An overlay must therefore never find a function of this DLL. The real `IDirect3D9` stays as Direct3D has made it, and
the wrapper appears at the last moment. The overlay may be in the `Direct3DCreate9` of Windows or in the one that this
DLL exports. The game calls neither of them directly: the import tables of its modules lead to one more function, which
calls the exported one and wraps the result. What comes before that shows the overlay nothing but real objects. A device
is treated in the same way: the overlay is done with it by the time the real `CreateDevice` returns.

So the calls go through everybody once, and the overlay works as in any windowed game:

```text
game → this DLL → overlay → Direct3D
```

It also finds [a back buffer as large as the monitor](#the-back-buffer) and has all of it to itself.

The compatibility layer of Windows (`apphelp.dll`) is there if the player has chosen a compatibility mode for the game,
and whenever Windows starts a program for the first time. It has a function of its own for `Direct3DCreate9`, and
`GetProcAddress` returns that one. So an overlay would put its jump there, and the calls of the game, which do not need
the layer, would go past both of them. The layer recognizes the function by its address. As soon as this DLL is loaded,
it writes another address into the export table of the `d3d9.dll` that the game gets, and the layer keeps out of it. For
the same reason the DLL does not use `GetProcAddress` to find the real functions. It reads the export table by itself.

The import tables of the game have been filled before that, so the function of the layer is still in there. This does
not matter as long as the table has names. In one of [an old linker](#replacing-windows-functions) it has none, and the
address says nothing. But the layer only replaces two functions of `d3d9.dll`, and old games do not know the second one,
`Direct3DCreate9Ex`. So a single function of the layer in such a table is `Direct3DCreate9`.

The log has a line `also in the process: …` with the names of such modules, and lines like `CreateDevice goes to
GameOverlayRenderer.dll first` or `Present, Reset, Release go to …` if one of them is in front of Direct3D.

### The overlay of Steam

*`steam.rs` and `cursor.rs`*

Steam loads its overlay into the program that it starts, and the overlay follows to the programs that this one starts.
It does not follow console programs, so launch options that begin with `cmd` leave the game without the overlay.

If the environment says that Steam has started the game (`SteamOverlayGameId` or `SteamGameId`), and
`GameOverlayRenderer.dll` is not in the process, this DLL loads it from the folder of Steam. The library that games use
to talk to Steam does the same. The overlay waits for Direct3D to appear, so it has to be there first: it is loaded when
the game loads its next module or calls `Direct3DCreate9`, whichever comes first.

The library has a function that tells whether the player has opened the overlay, `SteamOverlayIsUsingMouse`. As long as
it says so, the cursor may leave the picture, because the overlay covers the bars as well, and mouse messages carry
their real coordinates.

It also shows the arrow of Windows, which many games hide to draw a cursor of their own. A game has three ways to do
that, and may combine them: it calls `ShowCursor` until the count is negative, it calls `SetCursor` with nothing, or its
window class has no cursor, so that Windows does not bring one back when the mouse moves. The overlay remembers all
three when it opens and puts them back when it closes, as far as we have seen. If it ever forgot one of them, there
would be two cursors from then on. So the DLL remembers what the game has done, too. When the mouse moves for the first
time after the overlay has been closed, the window class gets back what the game has given to it, and a cursor that the
game has hidden is hidden again.

### Which device is meant for the whole screen

1. A fullscreen device always is.
2. A windowed one is, if its back buffer is exactly as large as the display mode that the game believes in. A zero size
   means "as large as the window".

Any other device belongs to a regular window and is created as requested, unless the player wants something else.

Some games create a windowed device first and change the display mode later. `Present` notices that within 31 frames and
makes the window borderless then.

### Regular windows

With `-d3d9-borderless` in the command line of the game, a regular window gets the whole screen too. The DLL does not do
it on its own, because it cannot know what a window is for: launchers, editors and video players draw into windows with
Direct3D as well, and some players want a real window.

The option also helps against the third way to change the display mode, if the [second name](#the-second-name) does not:
with the option `-window`, *Art of Murder: Hunt for the Puppeteer* leaves the monitor alone, and this DLL makes up for
the small window. But a game may treat a window differently. This one hides the arrow of Windows only in fullscreen,
although it always draws a cursor of its own, so it needs [another option](#coordinates-and-the-cursor), too.

There are two conditions, which keep the devices away that games and libraries create for their own needs:

- the back buffer is at least 320x200;
- the screen does not belong to another window at the moment.

In the eyes of the game the window remains a regular one: it has a frame, its client area begins at (0, 0), and the
screen is as large as the monitor. The game may give it another size at any time. It has to add the frame to the size
that it wants, so the DLL subtracts the same frame, changes the size of the picture and sends `WM_SIZE`. That is why
`GetWindowRect` and `GetWindowLong` show a frame that the real window does not have.

### What changes in the parameters

| `D3DPRESENT_PARAMETERS` | Direct3D gets |
| --- | --- |
| `Windowed` | `TRUE` |
| `hDeviceWindow` | The window of the game, even if the game has only told the focus window |
| `FullScreen_RefreshRateInHz` | 0, as a window requires |
| `PresentationInterval` | `IMMEDIATE`, and the DLL [waits for the monitor](#in-step-with-the-monitor) itself. If it cannot, `ONE`, unless the game has asked for one that works in a window |
| `BackBufferWidth`, `BackBufferHeight` | The size of the monitor |
| `BackBufferFormat` | `UNKNOWN`, that is, the format of the desktop |
| `MultiSampleType`, `EnableAutoDepthStencil`, `SwapEffect`, two of the `Flags` | None of them: the game gets all this with [its own back buffer](#the-back-buffer) |

After the call the game finds its own values in the structure, except for what Direct3D fills in: the number of back
buffers, and the format if the game has left it open. That matters because games keep the structure and hand it to the
next `Reset`.

Direct3D may refuse. Then there are more attempts, each worse than the one before. A device that is lost for the moment
(`D3DERR_DEVICELOST`) is not a refusal: the game gets to know it and tries again later.

1. The game gets the real back buffer, as large as it wants, and Direct3D itself stretches the frames over a window of
   the size of the picture, the [canvas](#windows-on-the-monitor). Overlays draw into the same back buffer, so they get
   stretched too.
2. The same in the format of the desktop.
3. Real fullscreen: an ugly mode change is better than a game that does not start.

### More than one device

*`owner.rs`*

A process can have several devices: a tiny one that the game or a library creates for its own needs, or a second one
that plays a video. Exactly one device, the *owner*, draws into the borderless window. The rules are:

- the last device created or reset for the whole screen becomes the owner;
- other devices are left alone and cannot affect the window;
- a device that has lost the screen to another one gets it back with its next frame as soon as the other one is gone,
  its window is gone or hidden, or the window of the first one lies over it again. Until then its frames go to its own
  window, and it waits for the monitor all the same: the game may not know that nobody can see it;
- only the owner can turn the window back into a regular one, by a `Reset` to a windowed size;
- the display mode is that of the last device with a visible window. The others are not going to show anything;
- after the last of them is released, the next `CreateDevice` decides what becomes of the window. It is not restored
  right away, because games often change the resolution by creating the device anew;
- a window of another program never gets the screen. Some libraries create a device for the window of the desktop, which
  belongs to Windows.

## The back buffer

*`back_buffer.rs`*

The simplest way to stretch the picture is to leave it to Direct3D: `Present` fills any window with the back buffer,
however small that is. The first versions of this DLL did so. But an overlay draws into the back buffer right before
that. In a 1024x768 game the overlay of Steam was a 1024x768 one, stretched and blurred together with the picture.

So there are two of them now:

```text
what the game draws into                    the real back buffer
┌──────────────────────┐                    ┌────────┬────────────────────┬────────┐
│                      │                    │        │                    │ 60 FPS │  the overlay
│       1024x768       │  ─── enlarged ──→  │ black  │      1440x1080     │ black  │  draws here,
│                      │                    │        │                    │        │  in 1920x1080
└──────────────────────┘                    └────────┴────────────────────┴────────┘
```

The left one is a render target with everything that the game has asked for: size, format, multisampling, a depth buffer
if it should come along, and access to the memory. It takes the place of the real one as soon as the device is there.
The game gets it from `GetBackBuffer`, and its size from the swap chain.

`Present` puts the real back buffer into the place of the render target, paints the bars black and draws the frame
between them, see [A sharp picture](#a-sharp-picture). Then comes the real `Present`, and with it the overlays: whether
they ask for the back buffer or take what they find, they get the right one. After that everything is as it was: the
render targets, the depth buffer, the viewport and the scissor rectangle. Most games do not set them again for the next
frame.

A game in the resolution of the monitor has nothing to stretch and keeps the real back buffer.

Some games take a picture of the screen, for a saved game for example. `GetFrontBufferData` wants a surface as large as
the display mode, and in a window that would be the whole monitor. So the game gets a copy of its own last frame.

**References.** Everything that belongs to a device holds a reference to it, and the device ends with the last one. The
game does not know about our surfaces and shaders, and expects its last `Release` to return zero. Overlays do not know
about them either. They have objects of their own and give them back as soon as nobody else holds the device. So nobody
may count our references: the DLL gives them back while these objects are still there, and from then on the count is
what it would be without this DLL.

In return, the surfaces have to go before the device does. The DLL sees every `Release` of the device, because Direct3D
calls it by way of the vtable, too, whenever an object of the device goes. If it is the last one, the surfaces go first.
An overlay may also give back its objects in the middle of the last `Release` of the game, and the device would end
right after that. When the DLL sees the first of them, it holds the device until the call has come back, and looks
again. Should a device ever end without a warning, because two threads have given back the last two references at the
same moment, its surfaces are left alone. They take up some memory until the game ends, and nothing else happens.

The DLL never asks whose a reference is, because others may count in ways that nobody expects. It once kept an account
of the references that came and went while an overlay was at work, and version 0.2.0 was almost released like that. The
overlay of Steam seems to look at the count whenever somebody gives a reference back: it takes one more by way of the
vtable, and gives it back in another way, so the account got one too many each time. And Direct3D of Windows holds the
device for a moment whenever a program gives back one of its objects, even if the object stays. The game had only looked
at its back buffer twice, and the DLL believed that it was done with the device and took everything away from it. The
picture was in the upper left corner of the monitor from then on, as small as the game had drawn it.

A `Reset` works only if every such surface is gone, so they are released before and created again after it.

## A sharp picture

*`fsr.rs`, `state.rs` and `shaders/fsr.hlsl`*

`StretchRect` enlarges a picture with a linear filter: each pixel of the monitor is a mixture of the four pixels of the
game around it, no matter what they show. Edges get blurred, and letters most of all. All versions up to 0.3.0 did it
like that.

Now it is the work of [FidelityFX Super Resolution 1](https://github.com/GPUOpen-Effects/FidelityFX-FSR) by AMD, or
FSR 1 for short. Later versions of FSR need to know from the game how everything moves. This one looks at the finished
picture and nothing else, so it works with any game and any graphics card. The [README](../README.md#description) shows
the difference. There are two steps:

```text
  render target           texture                texture                    real back buffer
┌──────────────┐      ┌──────────────┐      ┌─────────────────┐      ┌───────┬─────────────────┬───────┐
│   1024x768   │  →   │   1024x768   │  →   │    1440x1080    │  →   │ black │    1440x1080    │ black │
└──────────────┘      └──────────────┘      └─────────────────┘      └───────┴─────────────────┴───────┘
            StretchRect               EASU                      RCAS
```

1. **EASU** (edge adaptive spatial upsampling) looks at twelve pixels of the game for each one of the monitor. It finds
   out where the edge runs, if there is one, and mixes the pixels along it.
2. **RCAS** (robust contrast adaptive sharpening) makes every pixel stand out from its neighbors, as far as that is
   possible without getting darker than black or brighter than white.

The copy before that is necessary because a shader can only read a texture. Multisampling goes away on the way, too.

**The shaders** are written anew for pixel shader 3.0, the last one of Direct3D 9, with the formulas and the numbers of
AMD. The original reads four pixels at once, with an instruction that does not exist there. For most divisions it takes
a rough but fast way, which needs integers, and here they are exact. Nobody is going to see that: in the menu of *Art of
Murder: Hunt for the Puppeteer*, a color differs by 0.6 of 255 steps on average.

The compiled shaders are next to their source, because the compiler (`fxc.exe`) comes with the Windows SDK, and not
everybody who builds the DLL has that. `scripts/compile_shaders.py` makes them, and CI checks that they fit their
source. The license of AMD is a part of the DLL.

**The state of the device.** The DLL draws two rectangles with a shader, right after the game has drawn its frame.
Anything that the game has told the device could get in the way: a depth test, blending, a clip plane, a scissor
rectangle. So `state.rs` asks for all settings that matter, changes them, and puts them back afterwards, together with
the shaders, the texture, the vertex buffer and the constant that it has replaced. A game would not set them again,
because it does not know that somebody else has been there. According to the documentation, a *pure* device does not
tell what state it is in, and the one of *Art of Murder: Hunt for the Puppeteer* is such a device. That of Windows 10
and later does. Should a device ever refuse, nothing is changed, and the frame goes the old way.

**Time.** When a device is created or reset, the DLL draws a few frames and waits until the graphics card is done with
them. If one of them takes more than 12 ms, a game could hardly show 60 per second any more, and the picture is enlarged
with `StretchRect` from then on. Graphics cards save power when there is nothing to do, so a slow one gets half a second
to wake up. In the logs of a player, a GeForce GTX 750 Ti from 2014 took 1.6 to 2.9 ms for a picture of 1440x1080, and
the built-in graphics of an Intel processor 2.1 to 4.1 ms for one of 2133x1600. It is far too slow if there is no
graphics card at all and the processor does its work, as in most virtual machines. The [launch
options](../README.md#launch-options) `-d3d9-fsr` and `-d3d9-no-fsr` are for everybody who knows better.

FSR is not in use if

- the picture of the game is as large as the monitor, or larger. Then there is nothing to enlarge, and every pixel stays
  as it is;
- Direct3D refuses something that it needs. An old graphics card may not know pixel shader 3.0;
- the picture has got another size, because the game has changed the display mode but not reset its device yet;
- Direct3D itself has to stretch the frames over a [canvas](#windows-on-the-monitor).

## In step with the monitor

*`clock.rs`*

Most games draw one frame for each picture of the monitor. They leave the waiting to `Present`, which is fine in real
fullscreen: when the monitor is done with a picture, Direct3D gives it the next one.

A window does not go to the monitor directly. Windows puts the desktop together from all the windows, once for each
picture, and begins with that as soon as the monitor is done with the last one. Direct3D waits for the same moment, and
only then does it hand over the frame, so the frame is a little too late and gets on the monitor one picture later. The
mouse has moved on in the meantime: a cursor that the game draws by itself trails behind the hand.

So this DLL does the waiting, after the frame:

| | Picture 1 | Picture 2 | Picture 3 | Picture 4 |
| --- | --- | --- | --- | --- |
| Direct3D waits | The game reads the mouse, draws and waits | The frame is handed over, but Windows has already begun | Windows puts it on the desktop | The player sees it |
| The DLL waits | The game reads the mouse, draws, hands the frame over and waits | Windows puts it on the desktop | The player sees it | |

There are as many frames as before, and nothing tears, because Windows only takes complete frames from a window. On
Windows Server 2022 the way from the mouse to the desktop took 27 ms instead of 54, with a game that needs no time for
its frames. In *Art of Murder: Hunt for the Puppeteer*, on a PC with Windows 10, a frame is on its way 2 ms after the
game has asked for the mouse, instead of 16.

`D3DKMTWaitForVerticalBlankEvent` of `gdi32.dll` waits for the monitor. It is meant for graphics drivers, and Wine does
not have it, so the DLL looks for it and tries it when it meets a monitor for the first time. If it is not there, or
does not tick as a monitor would, Direct3D has to wait as before.

Two things may go wrong later. If the function fails, for example because the monitor has been switched off, the game
waits for the time of one picture: many old games rely on the monitor for their speed, so they must never run as fast as
they can. And some virtual monitors lose pictures. With that of Windows Server 2025, a game was down to 50 frames per
second from 60. If more than 5 of 100 pictures are lost, the game goes by the time alone from then on.

A game that asks for `IMMEDIATE` by itself does not want to wait, and nobody does. Others want each of their frames to
stay for up to four pictures, and may be too fast without that. Direct3D cannot do it in a window, but the DLL waits for
as many as the game wants, or for the time that they take.

A display mode has a refresh rate as well. If a game asks for 1024x768 at 60 Hz, the monitor would show 60 pictures per
second without this DLL, and many old games go by that. On a monitor with 144 Hz they would be more than twice as fast.
So if the monitor is faster than the mode that the game has asked for, the game waits longer: for every second picture,
for example, if that comes out even, or else by the time. Rates below 50 Hz do not count. They are for films, and a game
only gets to them by taking the first mode from the list that has the right size.


## Windows on the monitor

*`window.rs`, `subclass.rs` and `view.rs`*

```text
┌─ root ───────────────────────────────────────────┐  root: the top-level window of the game,
│        ╷                                ╷        │  covers the monitor, has no frame
│        │                                │        │
│ black  │   the picture, stretched       │ black  │  target: the window that the game draws
│        │   from 1024x768 to 1440x1080   │        │  into, root itself or its child, as large
│        │                                │        │  as root
│        ╵                                ╵        │
└──────────────────────────────────────────────────┘
```

Direct3D fills the whole client area of `target` with the real back buffer. The background of the window is black, and
is not painted any more once there is a picture: it would be gone until the next frame.

Sometimes the back buffer cannot be as large as the monitor: Direct3D has refused, or the device has been there before
the game has changed the display mode, and nobody but the game can reset it. Then Direct3D has to stretch the frames
after all. The bars need a window that is larger than the picture, and the picture needs a window of its own, the
*canvas*. It is a child of `target`, exactly the size of the picture, and it is disabled (`WS_DISABLED`), so mouse
messages pass through it to the game window behind. The game window has `WS_CLIPCHILDREN`, so its black background never
covers the canvas.

Direct3D draws with a delay, so a frame from before the change can land on the window after it has been painted black.
If there is a canvas, `Present` therefore cleans the bars twice more, half a second apart.

A window should only be rearranged by the thread that created it, and `CreateDevice` may be called by another one. The
window procedure of the game is replaced (*subclassed*), and a private message makes it do the work on the right thread.
If that thread is too busy to answer within three seconds, the device is created the way the game wants it.

The game does not hear of any of that. Direct3D also rearranges the window of a fullscreen device without a message, and
for a good reason: many games answer `WM_SIZE` with `Reset`, and would call it once more in the middle of the first one.
A windowed device does nothing to its window, so a hidden one stays hidden until the game shows it. A fullscreen device
shows it at once.

When the game leaves fullscreen by a `Reset` to a regular window, Direct3D gives the window its frame back and leaves it
as large as the last display mode. This DLL does the same, unless the game has moved or resized the window in the
meantime: then it gets what the game wanted.

From then on the window procedure also looks after the messages:

| Message | What happens |
| --- | --- |
| Mouse messages | Their coordinates are converted to the game screen |
| `WM_SETCURSOR` | If the overlay of Steam has just been closed, the cursor becomes what the game has made of it. With `-d3d9-hide-cursor` there is none |
| `WM_SIZE`, `WM_MOVE` | Carry the resolution of the game and (0, 0) |
| `WM_DISPLAYCHANGE` | Gets lost if it is about the monitor and not about the mode that the game believes in |
| `WM_WINDOWPOSCHANGING` | The window stays where it is, whatever the game or Windows wants. If the game was resizing it, the game gets the `WM_SIZE` that it expects. In a regular window the picture gets the new size |
| `WM_WINDOWPOSCHANGED` | The window does not stay topmost |
| `WM_STYLECHANGING` | The frame does not come back. What the game wanted is remembered |
| `WM_ERASEBKGND` | Black |
| `WM_ACTIVATEAPP` | The cursor is released when the player switches to another program |
| `WM_NCDESTROY` | The window is forgotten, because Windows will use the handle again |

A game does not have to wait for its window procedure. Many have a loop that takes the messages out of the queue, and
some of them look at the mouse right there. So a message of the mouse changes as soon as the game gets it, and changes
back when the game passes it on to the window (*`messages.rs`*). The game may also send such a message by itself, and
does so with the coordinates that it knows.

Some libraries put a window procedure of their own in front of that of the game when there is a device already. In
Windows they would come before this DLL then, and find the real monitor in the messages. If a game brought an old
procedure back, that of the DLL would be gone. So `SetWindowLong` puts the new procedure into the place that the game
knows, and the one of the DLL stays in front of it.

ANSI and Unicode windows need different functions for subclassing, or their text gets garbled. The window is never
topmost, even if the game wants it to be: Alt+Tab should work as with any other window.

## Coordinates and the cursor

The picture is the largest rectangle with the aspect ratio of the game that fits the monitor, and it is centered. With
`left` and `width` of the picture on the monitor and the horizontal resolution `size` of the game:

```text
monitor to game:   x_game = (x_monitor − left) · size / width,  rounded down, limited to 0 … size − 1
game to monitor:   the middle of all the monitor pixels that the first formula maps to x_game
```

For example, x = 450 on a 1920x1080 monitor is (450 − 240) · 1024 / 1440 = 149 for a 1024x768 game.

Converting there and back gives exactly the same point as long as the picture is not smaller than the game screen. This
is more than neatness: games with mouse look put the cursor in the middle on every frame and measure how far it has
moved since. An error of one pixel would make the view drift all the time.

For the same reason `SetCursorPos` does nothing if the cursor is already on the requested game pixel. A game pixel
covers more than one pixel of the monitor, and a slow movement would never get out of it otherwise.

A game can also move the mouse with input that it makes up, by `mouse_event` or `SendInput`. The absolute coordinates of
such an input go from 0 to 65535 across the screen, however large it is. The game calculates them with the size that it
knows, and Windows takes them for the real one. So the DLL finds out which pixel the game means, and sends the input to
the matching point of the monitor.

A change of the resolution does not move the cursor on the monitor, so its place on the screen of the game is another
one from then on. A game that has looked at the cursor before the change does not know that yet. *Art of Murder: Hunt
for the Puppeteer* looks once per frame. When the player switches "Save the aspect ratio" on, it goes from 1024x768 to
1280x720 in the middle of a frame, finds the cursor at (86, 423), beside its new picture, and puts it at the edge of
this picture, to (160, 423). On a monitor of 1920x1080 this was a jump of 120 pixels to the left. So the DLL remembers
where the game has seen the cursor last, and how large its screen was at that moment. If the screen has another size
now, and the game asks for a place that has a coordinate in common with the old one, the cursor stays where it is. This
works a few times only. A game that never looks at the cursor again has to be able to move it, too.

The cursor is confined to the picture while the game window is in the foreground and the overlay of Steam is closed.
Windows lifts this limit whenever the foreground window changes, so `Present` renews it every 31 frames.

Some games ask for a wide mode and draw a 4:3 picture in the middle of it, with black bars of their own. To the game
these bars are a part of the screen, but the cursor has nothing to do there: in *Art of Murder: Hunt for the Puppeteer*
it vanishes, and the game pushes it back with `mouse_event` on every frame. So the cursor is confined to the part
between the bars, and the positions that the game gets are limited in the same way.

`SetViewport` tells where that part is. A viewport as high as the screen, in the middle of it and at least 5:4 wide
means a picture between two bars. The game also uses the whole screen in the same frame, to clear the bars and to draw
sprites, so one such viewport within 31 frames is enough.

Many games draw a cursor of their own. In fullscreen they hide that of Windows, but in a window some of them do not: the
player would have a hard time getting out of it. Nobody has to get out of a window that covers the whole monitor, so
there are two cursors now, and the DLL cannot know which of them the player needs. With `-d3d9-hide-cursor` in the
command line it answers `WM_SETCURSOR` by itself, with no cursor at all, as long as the window is borderless and the
overlay of Steam is closed. If the game calls `SetCursor`, it gets the usual answer and nothing else happens.

## What the game believes

The game has to get the same answer to every question, or it will put something in the wrong place: the mouse, the menu,
or a window. The step `look` of the mock game asks them all, and the [integration test](#tests) compares the answers
with those that the same game gets without the DLL.

| | On the monitor | In the eyes of the game | …if it runs in a regular window |
| --- | --- | --- | --- |
| Display mode | 1920x1080 | 1024x768 | 1920x1080 |
| Main window | (0, 0) – (1920, 1080), no frame | (0, 0) – (1024, 768) | (−8, −31) – (1032, 776), with a frame |
| Client area | 1920x1080 | 1024x768 | 1024x768 |
| Upper left corner of the picture | (240, 0) | (0, 0) | (0, 0) |
| Back buffer | 1920x1080 | 1024x768 | 1024x768 |
| Device | Windowed | As requested | As requested |

The display mode is the one that a fullscreen device has brought along, for as long as this device is there, or else the
one that the game has set with `ChangeDisplaySettings`. If the game has asked for a refresh rate, that belongs to it,
but nobody makes a monitor faster than it is.

The messages come as on a real screen, too, although nothing has changed there: `WM_DISPLAYCHANGE` before
`ChangeDisplaySettings`, `CreateDevice` or `Reset` returns, and before the last `Release` does, because the mode ends
together with the device. `WM_SIZE` comes only if the game resizes its window by itself.

A mode that a launcher has set before counts as if the game had asked for it. The game may never mention it again, but
its next `Reset` still relies on it.

The desktop mode is restored once, for the first device. Whoever changes the mode later is another program, such as
another game that the player has switched to, or the player, and the DLL has to leave that alone. Direct3D of Windows
takes the device away from every program then, even in a window (`D3DERR_DEVICENOTRESET`). The game answers with a
`Reset`, and the borderless window gets as large as the monitor is now. The same happens once more when the other
program is done.

## Threads and locks

The state is kept in statics: a process has one game, and the functions have to look like those of Windows, with no
place for a context. A game may call them from any thread.

**No lock is held during a call that can send a message.** Such a call can run the window procedure of the game, which
calls the replacements again and would wait for the same lock forever. That is why `window::current()` returns a copy.

The import tables may be patched by several threads at the same time, because each of them may load a library. Only one
of them writes at a time: the memory is read-only, and they would take the permission away from each other. Another
thread may also unload a module at any time, so the DLL holds it while it reads the tables.

**Nothing of Direct3D ends in a `DllMain`.** A library may give its device back while Windows unloads it. [Microsoft
advises against
that](https://learn.microsoft.com/en-us/windows/win32/direct3ddxgi/d3d10-graphics-programming-guide-dxgi#dxgi-responses-from-dllmain),
but the plug-in of Art of Murder: Hunt for the Puppeteer that loads textures does so when the game ends. Windows holds
the loader lock at this moment, so no other thread can begin or end, and at the end of the process all the others are
gone already. A driver that waits for one of its own threads waits forever. On a laptop with Windows 11 and newer
graphics of Intel, the game never came to its end: the window was gone, the log stopped after the main device, and for
Steam the game was still running. The mock game can do the same. At the end of the process it hangs under Wine, and on
Windows Server it vanishes before the log has its last line.

That is why the DLL looks who has the loader lock (*`loader.rs`*). If it is the thread that gives back the last
reference, the reference stays, and the game gets to know that the device is gone. In fact it goes together with the
process. The same is true for `IDirect3D9`. No function of Windows tells who has the lock, so the DLL looks it up in the
block of data that Windows keeps for every process.

The release build aborts on a panic, because unwinding through the stack frames of the game is not allowed.

## A real session, line by line

This is `d3d9_borderless.log` of *Art of Murder: Hunt for the Puppeteer*, shortened. Steam has started the game, and the
DLL is in its folder under both names. The numbers in brackets are seconds since the DLL was loaded.

```text
[   0.000] d3d9-borderless 0.2.0 loaded into …\player\player.exe as winmm.dll
[   0.054] Direct3D is in …\player\d3d9.dll
[   0.054] patched player.exe: ShowCursor, GetSystemMetrics, ChangeDisplaySettingsA, EnumDisplaySettingsA
[   0.069] ChangeDisplaySettingsA: 1024x768 requested (flags 0x4), ignored
```

The overlay of Steam needs `winmm.dll` and has got this one, so the DLL is there before the first instruction of the
game. It loads its second copy at once, in the place of Direct3D. Then `player.exe` begins, and switches the monitor
before it does anything else.

```text
[   0.294] patched DDSReader9.dll: Direct3DCreate9
[   0.305] patched CKDX9Rasterizer.dll: LoadLibraryA, GetProcAddress, GetClientRect, GetWindowLongA
[   0.315] patched Dx5InputManager.dll: ScreenToClient, GetCursorPos, SystemParametersInfoA
[   0.332] patched Adventure.dll: LoadLibraryA, GetProcAddress, ChangeDisplaySettingsA, mouse_event, …
```

The player is a Virtools program. The renderer, the input manager and the game logic are plug-ins, and each is patched
as soon as it is loaded. The first of them is the one that needs `d3d9.dll`. Without the second name, the DLL would only
be loaded now.

```text
[   0.842] also in the process: gameoverlayrenderer.dll
[   0.842] CreateDevice goes to gameoverlayrenderer.dll first
[   0.842] CreateDevice: 1024x768, windowed, format 22, multisampling 0, window 0xf0ee2, focus 0xf0ee2
[   0.844] windows: root=0xf0ee2 target=0xf0ee2 (same window), picture 1440x1080 at (240, 0)
[   0.899] the monitor shows 60 pictures per second, the game waits for them
[   0.932] Present, Reset, Release go to gameoverlayrenderer.dll first
[   0.933] CreateDevice: ok, the device is windowed, with a back buffer of 1920x1080
```

The game asks for a *windowed* device of 1024x768. This is the display mode as far as the game knows, so the device is
meant for the whole screen. The window has been as large as this mode until now, and gets the whole monitor. The overlay
of Steam is between this DLL and Direct3D, where it belongs.

```text
[   0.934] Reset: 1024x768, windowed, format 22, multisampling 0, window 0xf0ee2, focus 0xf0ee2
[   1.009] the device is gone
[   1.011] CreateDevice: 1024x768, windowed, format 22, multisampling 4, window 0xf0ee2, focus 0xf0ee2
```

One more reset, then a new device with multisampling takes the place of the first one.

```text
[   1.438] ChangeDisplaySettingsA: 1280x720 requested (flags 0x4), ignored
[   1.439] window 0xf0ee2 is 1280x720 now, as far as the game knows
[   1.439] Reset: 1280x720, windowed, format 22, multisampling 4, window 0xf0ee2, focus 0xf0ee2
[   1.440] windows: root=0xf0ee2 target=0xf0ee2 (same window), picture 1920x1080 at (0, 0)
[   2.217] the cursor stays in 960x720 at (160, 0) of the game screen
```

The option "Save the aspect ratio" is on, so the game switches to 1280x720. It changes the mode, resizes its window and
resets the device. Then it draws black bars at the sides of its 4:3 picture, and the cursor has to keep out of them.

```text
[  50.167] click: monitor (538, 234) -> game (358, 156), the cursor of Windows is hidden
[  50.697] CreateDevice: 8x8, windowed, format 22, multisampling 0, window 0x0, focus 0x10010
[  50.697] not the main device, left alone
```

"New game" is clicked. The game creates a device of 8x8 pixels with the desktop as the focus window, while the main one
goes on drawing.

Later versions write a few more lines. The second one is the version of Windows, such as `Windows 10, build 19045`, and
the first device brings the name of the graphics card and the version of its driver (*`pc.rs`*). Before the `ok` of a
device there is a line about [FSR 1](#a-sharp-picture), such as `FSR 1 enlarges 1024x768 to 1440x1080, 1.6 ms for each
frame`.

When the player leaves the game, the main device goes first. The tiny one belongs to a plug-in, which does not give it
back before Windows unloads it. So its line is `the device is gone, but it stays in memory, …`, see [Threads and
locks](#threads-and-locks).

The last line is `player.exe has ended` there. Windows tells the DLL about that, but not if the game has crashed, hangs,
or was ended by force. Then the line is missing. The name is there because a launcher in the same folder may have loaded
the DLL, too, and write to the same file. The lines of both stay if the second one starts within ten seconds after the
last line of the first one: some launchers come back as soon as the game ends, and the log would only be about them
otherwise.

## Tests

- **Unit tests** (`src/tests/`) call the functions one by one. They create real windows, and `fake_d3d.rs` plays the
  part of Direct3D: it writes down how it is called, and insists on the rules that are easy to break.
- **A game that does whatever comes to its mind** is one of the unit tests (`any_game.rs`). It creates, resets and
  releases devices, changes the display mode, resizes and hides its window, loads something on another thread and so on,
  in a random order, with an overlay or without, and Direct3D may refuse. After each step it has to find the screen, the
  window and the device that it has asked for.
- **Mutation tests** change the code of the DLL in small ways, to see whether the unit tests notice.
- **The integration test** (`scripts/integration_test.py`) starts a mock game (`tests/mock_game/`) that goes fullscreen
  in every way described above, with real devices. Another program looks at the desktop from outside: display mode,
  colors of pixels, results of clicks. The game itself checks on every frame that the back buffer is what it has asked
  for and that `Present` has not changed anything. Before that it leaves the device in a state in which nobody else
  could draw. In some cases it shows a pattern that is difficult to enlarge, and the other program calculates what FSR
  has to make of it, pixel by pixel. The same game is also run without the DLL, to prove that the test can see a mode
  change, and with an overlay of its own (`overlay.rs`). This one replaces the methods in every way described above,
  counts references as that of Steam seems to do, and leaves an arrow behind, which that of Steam might do. In the end
  the script compares the log with what the game has done to its devices.

Both run on Windows, and under Wine on Linux. The [guide for contributors](../CONTRIBUTING.md#testing) has the commands.

A log of a real game is easy to turn into a test case, because the arguments of `player.exe` read like the log. This is
the session above:

```text
player.exe mode=1024x768 window=1024x768 renderer device=windowed:1024x768 reset=windowed:1024x768
    device=windowed:1024x768:4 mode=1280x720 resize=1280x720 reset=windowed:1280x720 bars tiny-device
```

## Limitations

- **Anything drawn past Direct3D is not stretched.** Some games play videos with GDI or DirectDraw right into their
  window. Such a video keeps its size and is in the upper left corner of the monitor.
- The brightness that a game sets with `SetGammaRamp` has no effect, as in any other window.
- A function pointer that a game got before the DLL was loaded leads to the real function.
- The modules of a game are those in the folder of its `.exe` and below. A game that keeps some of them elsewhere, such
  as in a folder next to that one, finds the real monitor in there.
- A game that leaves the refresh rate to Windows gets that of the monitor. Without the DLL it would most likely be 60
  Hz, so a game that relies on that is too fast on a faster monitor.
- The rectangles that a game passes to `Present` are ignored, and additional swap chains are not handled.
- A device for several monitors at once (`D3DCREATE_ADAPTERGROUP_DEVICE`) is left alone and runs in regular fullscreen.
- `Direct3DCreate9Ex` is passed through, so games that use Direct3D 9Ex are not affected at all.
- Of the black bars that a game draws by itself, only those at the sides are kept free of the cursor. Above and below
  the picture there may be a text to click on. The bars are not noticed if the game sets its viewports with state
  blocks.
- A regular window with a menu keeps it, and the picture is too low by the height of the menu.
- If a game changes the display mode after it has created a windowed device, overlays get stretched together with the
  picture until the next `Reset`, and FSR has to wait for that as well.
- A screenshot of the back buffer, as overlays make it, shows the whole monitor and not only the picture.
- FSR only makes up for what is lost when the picture is enlarged. A game in the resolution of the monitor may have
  blurred pictures of its own, and they stay as they are.
- There is no choice of the sharpness. It is the one that AMD recommends.
- Windows 10 or later: the Rust standard library does not support older versions.

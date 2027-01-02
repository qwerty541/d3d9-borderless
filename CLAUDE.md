# CLAUDE.md

Guidance for Claude Code (and any AI agent) working in this repository. Read this first, keep it accurate, and follow
the [Definition of Done](#definition-of-done) before considering any change complete.

## What this project is

A `d3d9.dll` that players put next to an old 32-bit Direct3D 9 game. The game believes that it has switched the monitor
to, say, 1024x768. In fact it runs in a borderless window that covers the whole monitor, and the display mode never
changes.

- **Users** are players, not programmers. They put one file into a folder, or two: `d3d9.dll`, and for some games the
  same file under the name `winmm.dll`. When something goes wrong, all that comes back is `d3d9_borderless.log`.
- **The DLL is for any game.** It was written for *Art of Murder: Hunt for the Puppeteer*, a Virtools game, but no code
  may depend on a certain game. What a player has to know about a game goes to
  [docs/tested-games.md](docs/tested-games.md).
- **The DLL is about the screen:** the display mode, the window, the picture and the mouse. It does not repair anything
  else in a game, such as its sound, even if we know what is wrong there. A remedy that needs no code is welcome in the
  guide of the game.
- **Crates:** the root package `d3d9-borderless` is a `cdylib` whose file is called `d3d9.dll`. The other member of the
  workspace, `tests/mock_game`, is the game of the integration test and is never released.
- **Rust 2024, stable. 32-bit Windows only**, version 10 or later: `i686-pc-windows-msvc` for releases,
  `i686-pc-windows-gnu` on Linux. Anything else is a `compile_error!`.
- **Dependencies:** `windows-sys` for the DLL, `windows` for the mock game. The finished file needs nothing but Windows,
  not even the Visual C++ runtime.
- **FSR 1**, which enlarges the picture, is by AMD. The shaders are our version of it, and [its
  license](src/shaders/LICENSE-FSR) has to come along with them, so it is inside the DLL.

## Where to read what

| Document | For |
| --- | --- |
| [docs/technical-overview.md](docs/technical-overview.md) | How everything works and why, and [what does not work yet](docs/technical-overview.md#limitations). **Read the matching section before you change a module**: most of the odd-looking code has its reason there |
| [README.md](README.md) | Players: what the DLL is good for, installation, options, and what to do if something is wrong |
| [docs/tested-games.md](docs/tested-games.md) | Players: folder, launch options and comments for each game |
| [docs/log-file.md](docs/log-file.md) | Players: where the log is, and what its lines mean |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Contributors: setup, commands, etiquette |
| [RELEASE.md](RELEASE.md) | The maintainer: the release checklist |

## How it works, in short

1. The game loads this `d3d9.dll` instead of the one of Windows, or this `winmm.dll`, which it may need earlier.
   `DllMain` patches the import tables of the modules of the game, so that their calls of certain Windows functions come
   here.
2. `ChangeDisplaySettings` reports success and does nothing. The size is remembered as the mode of the game.
3. `Direct3DCreate9` returns a wrapper. Its `CreateDevice` makes the window of the game borderless and asks the real
   Direct3D for a windowed device with a back buffer as large as the monitor.
4. The game draws into a render target of the size that it has asked for. `Present` enlarges the frame with FSR 1, a
   shader, and puts it between the black bars.
5. Mouse messages and functions such as `GetCursorPos`, `GetClientRect` and `GetDisplayMode` give the values that the
   game would see on a real 1024x768 screen.

## Module map

| File | Responsibility |
| --- | --- |
| [src/lib.rs](src/lib.rs) | `DllMain`, the exports, and two functions for `Direct3DCreate9`: `create9` for everybody, `direct3d_create9` for the modules of the game |
| [src/iat.rs](src/iat.rs) | The import tables of the modules of the game, the export table of this DLL, and who else is in the process |
| [src/hooks.rs](src/hooks.rs) | The list of all functions of Windows that the game gets from us, and those that load more modules |
| [src/screen.rs](src/screen.rs) | The display mode, the size of the screen and the window in the eyes of the game |
| [src/mouse.rs](src/mouse.rs) | The place of the cursor, made-up mouse input, and which point of a window is which point of the screen |
| [src/factory.rs](src/factory.rs) | The wrapper around `IDirect3D9` that only the game gets |
| [src/com.rs](src/com.rs) | A vtable of our own for a single COM object |
| [src/d3d9.rs](src/d3d9.rs) | Structures of Direct3D 9, and its methods, called past our replacements |
| [src/device.rs](src/device.rs) | `CreateDevice`, `Reset`, `Present` and more: what Direct3D is asked for, and what the game gets |
| [src/owner.rs](src/owner.rs) | What is known about each device, and which of them has the screen |
| [src/release.rs](src/release.rs) | The last reference to a device, which overlays hold as well |
| [src/loader.rs](src/loader.rs) | Whether we have been called by a `DllMain`, where nothing of Direct3D may end |
| [src/back_buffer.rs](src/back_buffer.rs) | The render target that the game takes for its back buffer, and its way to the monitor |
| [src/fsr.rs](src/fsr.rs) | FSR 1, which enlarges the frame: whether it is fast enough here, and how it draws |
| [src/shaders/](src/shaders/fsr.hlsl) | The programs for the graphics card, as source and [compiled](scripts/compile_shaders.py) |
| [src/state.rs](src/state.rs) | What the game has told the device, for everybody who draws something in between |
| [src/clock.rs](src/clock.rs) | The monitor as a clock: the game waits for it after a frame, and not Direct3D before it |
| [src/window.rs](src/window.rs) | The borderless window: where everything is, and how it gets there |
| [src/subclass.rs](src/subclass.rs) | Our window procedure in front of that of the game, and what is known about its windows |
| [src/view.rs](src/view.rs) | The mapping of coordinates between the monitor and the screen of the game (`View`) |
| [src/messages.rs](src/messages.rs) | The messages of the mouse in the loop of the game, before its window gets them |
| [src/cursor.rs](src/cursor.rs) | The cursor of Windows, which has to stay as the game has left it |
| [src/steam.rs](src/steam.rs) | Loads the overlay of Steam if it is missing, and knows whether it is open |
| [src/winmm.rs](src/winmm.rs) | The functions of `winmm.dll`, the second name of the DLL, which gets it into the game earlier |
| [src/ordinals.rs](src/ordinals.rs) | The functions that have a number instead of a name. The compatibility layer of Windows calls them |
| [src/log.rs](src/log.rs) | `d3d9_borderless.log` and the `log!` macro |
| [src/pc.rs](src/pc.rs) | The version of Windows and the graphics card, for the log |
| [build.rs](build.rs) | The version information of the DLL, which Windows shows in the properties of the file |
| [src/tests/](src/tests/mod.rs) | The unit tests: those of a module are in the file of the same name, and those of `lib.rs` in `exports.rs`. `any_game.rs` is a game that does whatever comes to its mind. `helpers.rs`, `fake_d3d.rs` and `time.rs` are for all of them |
| [tests/mock_game/](tests/mock_game/src) | `player`, its plug-in `renderer` with an `overlay` inside, `launcher`, and `observer`, the eyes and hands of the test |
| [scripts/integration_test.py](scripts/integration_test.py) | Starts the mock game with the compiled DLL and looks at the desktop from outside |

## Rules that are easy to break

- **Only the game lives in the made-up world.** The modules in the folder of the `.exe` and its subfolders are patched,
  and nobody else. Direct3D, the driver and overlays must see the real window and the real monitor.
- **Nobody else may find a function of ours.** Overlays and Windows itself replace the same functions, remember one
  original for each, and would end up in a circle with us. So the real `IDirect3D9` stays as it is and the game gets a
  wrapper, the device gets a vtable of its own, and the address of `Direct3DCreate9` in the export table of the
  `d3d9.dll` of the game is changed before anybody asks.
- **Call Direct3D by way of `d3d9.rs`**, as in `device::present(object, …)`. A call through the vtable of the object
  would come back to our replacement.
- **Whatever is not done by the game runs in `behind_the_scenes`**, such as our own calls of Direct3D and the real
  `Present`, where overlays are at work. It decides which back buffer is found. Nothing that can send a message to the
  game belongs in there.
- **Nobody must count our references, and we must not count those of others.** A surface of ours gives back its
  reference to the device at once and takes it again before it goes, so the count is always that of the game and the
  overlays. Do not try to find out whose a reference is: others take one in one way and give it back in another. The
  only question is whether it is the last one.
- **No lock is held during a call that can send a message.** The window procedure would wait for the same lock forever.
- **A window is rearranged by its own thread only**, with the private message in `window.rs`.
- **`DllMain` runs under the loader lock:** no threads, no waiting, no Direct3D. A library of the game may break this
  rule and call us from its own `DllMain`: a device does not end there, see `release.rs`.
- **Never take the game down.** A panic ends the process. If something can fail on the machine of a player, write a line
  to the log and go on in the next best way. The last resort is what the game would have done without the DLL.
- **The game must not notice.** It finds its own values in the structures that it has passed, the last `Release` returns
  zero, `Present` leaves the state of the device as it was (see `state.rs`), and every function that tells something
  about the screen gives the same answer. The case `a curious game` compares what it gets with and without the DLL: if
  you replace a function or teach the DLL something new, add the question to the step `look`.
- **The log is all that you will ever see.** Every decision that matters has a line. What happens again and again, such
  as clicks and frames, has a limit.
- **A regular window belongs to the player.** Without `-d3d9-borderless` it stays as it is.

## What we know about Windows, Direct3D and overlays

You will not find this in the documentation of Microsoft or Valve. It has been measured on Windows and under Wine, or
it comes from logs of players. If you need to know more, do not rely on your memory, [measure it](#experiments).

- **A fullscreen device and its window:** `CreateDevice` and `Reset` make the window as large as the display mode, take
  its frame away and show it if it is hidden. The game gets `WM_DISPLAYCHANGE` and `WM_WINDOWPOSCHANGED`, but never
  `WM_SIZE` or `WM_MOVE`. A `Reset` to a window brings the frame back and leaves the window at (0, 0) and as large as it
  is. Direct3D fills in the format, the size and the number of back buffers in the parameters if the game has left them
  open, but not the window and the refresh rate: these are in the parameters of the swap chain. A windowed device leaves
  its window alone.
- Windows does not look at a size in `DEVMODE` that is not mentioned in `dmFields`, and reports success.
- A 64-bit program takes no notice of a 32-bit DLL in its folder. Windows goes on to the next folder and takes that of
  the system, without an error. So there is no log either.
- Direct3D of Windows keeps the vtable of a device **inside the device** and fills it anew whenever a state block is
  recorded. A replacement in there does not last, but the pointer to a table of ours does.
- Every object of Direct3D counts its reference to the device **by way of the vtable of the device**, on the thread that
  creates or releases the object. That is so on Windows and in Wine. Windows also calls `AddRef` and `Release` of the
  device around every `Release` of an object, even if the object stays.
- While Windows destroys a device, it does not call `AddRef` and `Release` any more. It does no harm if there are still
  surfaces of the device, as long as nobody touches them.
- A pure device does answer `GetViewport` and `GetScissorRect`, which should not work according to the documentation.
- In Wine all devices share one vtable, and `GetBackBuffer` of the device goes through the vtable of the swap chain.
- **The end of a device in a `DllMain`** is fatal at the end of the process: under Wine the game hangs, and on Windows
  Server it vanishes right there, without an error and before our own `DllMain` is called. If a library is unloaded in
  the middle of the process, both get away with it, at least with a software renderer. The log of a laptop with newer
  graphics of Intel ended at the same place, and the game went on without a window. Such graphics, those of the 12th
  generation and later, have no driver for Direct3D 9, so Windows takes D3D9On12 for them.
- **Who has the loader lock** is in the process environment block: `fs:[0x30]`, a pointer to a critical section at the
  offset `0xa0`, and in there `OwningThread`. It is the current thread while a library is loaded or unloaded, and also
  when the process ends. That is so on Windows Server 2022 and 2025 and in Wine.
- **Virus scanners guess** if they do not know a file. On VirusTotal two of 69 called the draft of 0.3.0 a trojan, among
  them Microsoft with `Trojan:Win32/Wacatac.B!ml`, and none of 66 a build with MinGW from the day before. A DLL with the
  name of a file of Windows that patches import tables cannot look harmless. So give players and scanners reasons to
  trust it, such as the version information, the certificate of GitHub, and one day a signature.
- A change of the display mode may move the icons on the desktop, with `CDS_FULLSCREEN` as well. Explorer does that some
  50 ms after the change. On the virtual monitor of a GitHub runner one can be faster than that, but on a real one a
  single change takes about 330 ms. Windows 11 puts the icons back by itself afterwards.
- When a program changes the display mode, Direct3D of Windows takes the devices away from all the others, even from
  those in a window. They have to be reset (`D3DERR_DEVICENOTRESET`). A device in Wine does not mind.
- The desktop mode is restored in `CreateDevice` and not earlier. A game that gets `WM_DISPLAYCHANGE` while it is still
  loading may not be ready for that: the window of Art of Murder: Hunt for the Puppeteer shrinks to nothing.
- **`winmm.dll` in the folder of a game** is loaded together with the overlay of Steam, before the first instruction of
  the game. It is not if the game has a compatibility fix that needs `AcGenral.DLL`, such as "Disable fullscreen
  optimizations", `DISABLETHEMES`, `256COLOR`, `WIN98` or `IgnoreFreeLibrary`. This library needs `winmm.dll` too, comes
  even earlier, and always gets that of Windows. The modes for Windows XP to 8 only need `AcLayers.DLL` and do no harm.
  The variable `__COMPAT_LAYER` in the environment of a program has the same effect as the registry.
- **The state of a device:** a pure device does not have to tell it, according to the documentation. On Windows Server
  2022 and 2025 and in Wine it does, for everything that `state.rs` needs, and the values are right. A device keeps what
  it draws with, such as a texture, even if the program has given back its last reference. Whoever asks for it then gets
  a reference, and may give it back. `SetVertexDeclaration` takes null. `DrawPrimitiveUP` leaves the first stream empty.
  `Present` in the middle of a scene fails on Windows, but not in Wine.
- **FSR without a graphics card** takes 40 to 80 ms for a frame of 1440x1080, on a runner of GitHub and in Wine. The DLL
  does without it there, unless the option `-d3d9-fsr` is given. The software renderer of Windows looks only every 15.6
  ms whether something is done, so several frames have to be measured at once. In the logs of a player, a GeForce GTX
  750 Ti took 1.6 to 2.9 ms for 1440x1080, and built-in graphics of Intel with D3D9On12 2.1 to 4.1 ms for 2133x1600.
- D3D9On12 can be tried on any Windows 10 and later: `Direct3DCreate9On12` takes an argument `Enable9On12`. The picture
  with FSR is the same there.
- What a game draws with GDI over the picture is visible, but it is not stretched.
- **An engine may unload its plug-ins, and this DLL with them,** while its window is being destroyed. That is why the
  DLL pins itself. A crash in a window procedure can stay invisible: Windows and Wine swallow it and go on. Windows then
  adds a fix by itself, a value such as `$ IgnoreFreeLibrary<d3d9.dll>` in the registry key `AppCompatFlags\Layers` (see
  [Tests](#tests)), and `AcGenral.DLL` is in the process from then on.
- **`Present` with the interval `ONE` hands the frame over after it has waited**, in a window. The frame then misses the
  picture of the desktop that Windows puts together at this moment, and gets on the monitor one picture later. With
  `IMMEDIATE` and `D3DKMTWaitForVerticalBlankEvent` after it, the way from the mouse to the desktop took 27 ms instead
  of 54 on Windows Server 2022. Wine does not have this function, and on the virtual monitor of Windows Server 2025 it
  misses every tenth picture or more. `DwmFlush` is no substitute: the game was down to 17 frames per second.
  `DCompositionWaitForCompositorClock`, which only newer versions have, came back at once on that monitor.
- In the compatibility modes for Windows XP to 8, `RtlGetVersion` gives the version of the mode, such as 5.1.2600, and
  in those for Windows 95 and 98 the real one. `GetVersionEx` is of no use: without a manifest a program gets 6.2.9200
  on every newer Windows.
- **The compatibility layer** (`apphelp.dll`) puts itself in front of `Direct3DCreate9` in the compatibility modes, and
  also when a program is started for the first time from its folder. In the import tables there is
  `DWM8AND16BitHook_Direct3DCreate9` then. `GetProcAddress` returns it for the library of Windows, to us as well, which
  is why `iat::exported` reads the export table, but not for this DLL. So in an import table without names it is a
  function that nobody knows, see `place_of_the_layer`. Once a call has gone through the layer, it replaces some methods
  of `IDirect3D9` and of the device as well, and finds the originals by the address of the vtable. That does not work
  with a vtable of ours, so the calls of the game must not go through it.
- **The compatibility layer calls functions by their numbers.** In the modes for Windows XP to 8, `AcLayers.DLL` calls
  number 17 of the first `d3d9.dll` in the process, with two arguments and before the `DllMain` of this library:
  `Direct3D9SetMaximizedWindowedModeShim`. Other fixes use 16, 18, 19, 22 and 23. The linker gives the numbers to our
  functions in alphabetical order, so without `ordinals.rs` any new export could be the next number 17. In `winmm.dll`,
  number 2 is `PlaySound`.
- **Voices that stop half-way** in *Art of Murder: Hunt for the Puppeteer* are a bug of its engine, Virtools. Once in
  every frame, `CKWaveSound::WriteDataFromReader` asks DirectSound how far a streamed sound has got. If the answer is a
  little smaller than the last one, the engine believes that the buffer of two seconds has come around, and adds all of
  it to what has been played. As soon as the sum is larger than the sound, it stops. So it happens more often with more
  frames per second. The flag `DSBCAPS_TRUEPLAYPOSITION` helps against that, but the engine only uses it if
  `GetVersionEx` says 6.0, which is Windows Vista. All of this has been read in the code of the engine and not been
  measured, but the remedy works: in the compatibility mode for Windows Vista, the voices were complete on Windows 11
  with a monitor of 240 Hz. The DLL stays out of it, because [it is about the screen](#what-this-project-is).
- **The overlay of Steam** follows from a program to those that this one starts, but not past a console program such as
  `cmd`. It puts jumps at the beginning of `CreateDevice`, `Present`, `Reset` and `Release`, but not of `EndScene`, and
  draws into the back buffer from `Present`. `SteamOverlayIsUsingMouse` tells whether it is open. According to its log,
  `GameOverlayRenderer.log`, it remembers the count of `ShowCursor`, the shape of the cursor and the cursor of the
  window class when it opens. In the logs of a player the class had no cursor while the overlay was open, and got its
  arrow back afterwards. What becomes of a class that had none before, nobody has seen yet. Under Proton there is
  another library of the same name, which may not have the function.
- **The overlay of Steam and references:** whenever somebody releases the device, it seems to take one more reference by
  way of the vtable and to give it back past the vtable, to see how many there are. This is a conclusion: a version of
  ours lost the device of a player between `CreateDevice` and `Reset`, and the overlay of the mock game does the same to
  that version if it counts like this, on Windows and under Wine.

## Commands

On Linux, where [.cargo/config.toml](.cargo/config.toml) sets the target and runs the tests with Wine:

```sh
cargo build --release                                   # target/i686-pc-windows-gnu/release/d3d9.dll
xvfb-run cargo test                                     # unit tests
python3 scripts/integration_test.py                     # the DLL inside the mock game
python3 scripts/integration_test.py "overlay of steam"  # only the cases with these words in the name
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo +nightly fmt --all --check                        # stable skips the rule for imports
git diff origin/master > /tmp/changes.diff && xvfb-run cargo mutants --in-diff /tmp/changes.diff    # see Tests
```

On Windows, and only there, after a change of `src/shaders/fsr.hlsl`:

```sh
python scripts/compile_shaders.py   # needs fxc.exe of the Windows SDK. Without Windows, see its description
```

On Windows add `--target i686-pc-windows-msvc` to all `cargo` commands but `fmt`, and use `python` instead of `python3`.
The monitor has to be larger than 1280x768. [CONTRIBUTING.md](CONTRIBUTING.md#prerequisites) tells what to install.

**In a sandbox** that cannot reach `static.rust-lang.org`, the target cannot be installed. Build the standard library
instead: link `$(rustc --print sysroot)/lib/rustlib/src/rust` to a clone of `rust-lang/rust` at the tag of the toolchain
(`library` with its submodule `library/backtrace` is enough), set `RUSTC_BOOTSTRAP=1`, and add
`-Z build-std=std,panic_abort,panic_unwind,test` to the `cargo` commands. `cargo mutants` takes it as
`--cargo-arg=-Zbuild-std=…`. The integration test accepts finished files: name their folder in `D3D9_BORDERLESS_BIN`.

## Tests

**Unit tests** call the functions of a module one by one and create real windows. A test that touches the state of the
DLL holds the guard from `exclusive()`, because that state is in statics. `fake_d3d.rs` stands in for Direct3D: it
writes down every call, and ends the run if a rule of Direct3D is broken. If you learn about another habit of the real
one, teach it to the fake.

**Random inputs.** `for_any` in `helpers.rs` runs a test with inputs that nobody has thought of, by way of
[proptest](https://docs.rs/proptest), and shrinks one that fails. Use it for a rule that has to hold for every input:
that a point gets to the monitor and back, for example. `any_game.rs` does the same with everything that a game can do,
in any order, and a model in it knows what the game has to find afterwards. If the DLL or `fake_d3d.rs` learns something
new, add a step. What this test finds also gets a small test of its own next to the others. `PROPTEST_CASES=20000` looks
longer.

**Mutants.** [cargo-mutants](https://mutants.rs) changes the code in small ways and runs the unit tests each time. A
mutant that survives shows a line that no test looks at. Add a test, unless the mutant makes no difference or only a
line of the log is concerned: do not write tests for the sake of the number. The unit tests cannot load the DLL into a
program, change the mode of the monitor or bring Steam along. So some mutants are up to the integration test, for
example those in `DllMain`, `patch_game_modules`, `switched_mode` and `load_overlay`.
[mutants.toml](.cargo/mutants.toml) has those that are never of any use. Install it with [this
script](scripts/install_cargo_mutants.sh), because the original leaves `unsafe` functions alone, and this DLL consists
of them.

**The integration test** runs the compiled DLL in the mock game, with real devices. The arguments of `player.exe` are
steps, such as `window=1024x768 renderer device=fullscreen:1024x768`. They are described at the top of
[player.rs](tests/mock_game/src/player.rs) and read like the log, so **the log of a real game is easily turned into a
case**: add one to a list in the script, such as `CASES`. What cannot be said with a step needs a new step, or a new
habit of the renderer or of the overlay.

Both have to pass on Windows and under Wine. Each of the two is stricter than the other in some points.

- A new test has to fail without the change. Take the change out and look.
- Name a test after the behavior that it checks, without a `test_` prefix.
- **A failure that is gone in the next run is a bug as well.** A runner of GitHub can be busy with something else for a
  second at any moment, so nothing may depend on how long something takes:
  - the integration test waits for an answer to everything that it does, such as a line of the game (`Game.answer`), the
    color of a pixel or a message of Windows. The observer holds the keys of the overlay until the overlay has seen
    them. A fixed pause is right only if nothing goes wrong when it is too short;
  - the unit tests have a time of their own ([time.rs](src/tests/time.rs)). It goes on when somebody sleeps, and never
    by itself;
  - they do not depend on their order, because `start_over` forgets what the last one has left behind. Nightly runs them
    in a random one: `cargo +nightly test -- -Z unstable-options --shuffle`. If that fails, the output has the number
    for `--shuffle-seed`;
  - if a test still fails now and then, keep all processors of a runner busy, freeze the programs of the test for up to
    a second at random moments, and repeat it like that. It fails much sooner then.
- `SetCursorPos` reports success at once, but now and then the cursor gets there up to 40 ms later. After a change of
  the display mode Windows Server 2022 also puts it into the middle of the screen, sometimes a few milliseconds late.
  Then `GetCursorPos` and `GetCursorInfo` may not agree for half a second and longer, whatever the game does.
- The unit tests cannot run a shader. Whether the picture is right is up to the cases `sharp picture`: the mock game
  shows a pattern, and the observer calculates what FSR makes of it. The mock game leaves a mess in the device before
  every `Present`. If you draw something and forget a setting, nothing of it is to be seen.
- A crash in the end of a game does not show in the exit code if it happens in a window procedure. The case `engine that
  unloads its plug-ins` therefore waits for the last message of the window.
- Wine 10 may return zero for a program that has failed, if one of its threads is just ending at the same moment. The
  unit tests run one at a time for this reason (`RUST_TEST_THREADS` in [.cargo/config.toml](.cargo/config.toml)):
  `give_up` in `fake_d3d.rs` ends the whole run, and that must not look like a success.
- On a machine without a mouse, such as a runner of GitHub, Windows shows no cursor before the first `SendInput`.
- In a new folder the mock game is started for the first time, so the compatibility layer is there. Two cases rely on
  that, `first launch` and `overlay of Steam`. The first case of a run is a first launch, too, so a case may fail only
  if it is started alone. For a compatibility mode the script sets the variable `__COMPAT_LAYER`, see `MODES`. Windows
  itself keeps the mode as a string value in
  `HKCU\Software\Microsoft\Windows NT\CurrentVersion\AppCompatFlags\Layers`, with the path of the `.exe` as its name and
  `~ WINXPSP3`, for example, as its data.
- On ARM Wine needs an emulator, and the mock game may hang in a drawing call. That is not our bug: set `csmt` to 0
  (`REG_DWORD`) in `HKCU\Software\Wine\Direct3D`.

### Experiments

If you have to know what Windows really does, let the mock game print it on a Windows runner of GitHub, from a branch of
your own. `check.yml` has a manual trigger, and the branch may have another version of it:
`gh workflow run check.yml --ref <branch>`. Start the program twice: during its first launch the compatibility layer is
there and may give strange answers. Such code does not belong in a pull request. What you have learned does.

The runners also have a debugger, and Microsoft gives away the names of the functions of Windows. Together they tell who
has called whom before a crash:

```sh
"/c/Program Files (x86)/Windows Kits/10/Debuggers/x86/cdb.exe" \
    -y 'srv*C:\sym*https://msdl.microsoft.com/download/symbols' -c 'g; r; kn 40; lm; q' player.exe …
```

### Real games

No test replaces a real game, and only a player can tell whether a change of the behavior works there. Give them a DLL,
say exactly what to look at, and ask for `d3d9_borderless.log` in any case, not only if something is wrong. If the log
leaves a question open, improve the log.

This is true for the overlay of Steam above all: ours is only a guess at it. Version 0.2.0 had passed every test, and
lost the picture of the game as soon as Steam was there. So nothing is ready for a release before a player has started a
game by way of Steam with it, no matter how small the change of `device.rs`, `owner.rs`, `release.rs`, `back_buffer.rs`,
`com.rs` or `factory.rs` has been.

## Continuous integration

[check.yml](.github/workflows/check.yml) runs for every pull request, after every push to `master`, and by hand:

- **clippy** and **fmt** on stable, beta and nightly. Only nightly enforces the rule for [imports](#conventions);
- **build_and_test**, the unit tests, on Ubuntu with Wine and on Windows Server 2022 and 2025, with all three
  toolchains, but only stable on the older Windows;
- **shaders** on Windows: whether the compiled ones fit their source. If not, it prints the right ones;
- **integration** in the same three places, with stable. The two versions of Windows are relatives of Windows 10 and 11
  and do differ, for example in how well one can wait for their virtual monitor.

[mutants.yml](.github/workflows/mutants.yml) tries [mutants](#tests) of the lines that a pull request changes. Survivors
do not make it fail, so **read its summary**: they are listed there, and shown as warnings next to the code. Every push
cancels the run of the commit before. That one does not have to be started again, the last commit counts. Started by
hand, the workflow takes all of the code and an hour of eight runners.

Actions are pinned to a commit, with the version in a comment if there is one. The [action that installs
Wine](.github/actions/wine/action.yml) is our own and caches the packages, because the mirror of Ubuntu is very slow at
times. [Dependabot](.github/dependabot.yml) looks after the crates and the actions once a week.

[labeler.yml](.github/workflows/labeler.yml) labels a pull request by [the files that it changes](.github/labeler.yml).
A new label has to be created in the repository first. The workflow runs on `pull_request_target`, with rights that a
pull request from a fork must not get at, so **it never checks out or runs anything of the pull request**. GitHub blocks
this event in public repositories. The maintainer allows it for this one file with a policy, in the settings of the
repository under Actions, Policies. Without that the run fails before it has begun, which does no harm. Do not add
another workflow with this event: [somebody has found
out](https://dev.to/fullstackschool/allowing-one-pullrequesttarget-workflow-unblocks-all-of-them-4m40) that such a
policy lets the other files through as well.

[release.yml](.github/workflows/release.yml) builds the DLL that players get, lets GitHub certify where it comes from,
and drafts a release. It works on the branch `v<version>` only, so this is where a fix for a version that is about to be
released has to go. **Only the maintainer runs the workflow and publishes the draft.** Do not start it without being
asked to, and do not create tags or releases.

## Conventions

- **Language:** code, comments, documents, commits and pull requests are in English. Many readers are not native
  speakers, so use short sentences and plain words.
- **What players read:** the README, the list of tested games, the page about the log, the issue forms, and the
  changelog, which becomes the notes of a release. Begin with what a player sees ("the monitor still switches"), and go
  on with what to do, one step after the other. Say DirectX and Steam overlay there, and leave the back buffer and the
  vtable to the technical overview. A step that needs a file, a button or a setting has the link or the way to it.
- **Comments** say why, not what. The reason for an odd line is usually a game, an overlay or a habit of Direct3D: name
  it.
- **Imports:** one `use` for each item. `rustfmt.toml` asks for that, but only a nightly rustfmt does it. Stable prints
  a warning and passes.
- **`unsafe`:** almost everything in the DLL is called by the game or calls Windows, so `unsafe_op_in_unsafe_fn` is
  allowed there. The mock game has `unsafe` blocks.
- **Versions** in `Cargo.toml` are complete: `major.minor.patch`.
- **Dependencies:** think twice before you add one. The DLL runs inside the programs of other people.
- **YAML and JSON** are formatted with Prettier: `npx prettier --check "**/*.yml" "**/*.json"`. Not so Markdown, because
  Prettier would make every table as wide as its widest cell.
- **Markdown** is wrapped at 120 characters, except for tables, the changelog, and the guides for contributors and
  releases.
- **Personal data** stays out: no names of players, and no logs or paths with the name of a Windows user.
- **Git:** one topic for each branch and pull request, and [Conventional Commits](https://www.conventionalcommits.org)
  such as `feat:`, `fix:`, `docs:`, `test:`, `ci:` or `build:`. `master` only changes by way of pull requests with green
  checks, merged with a merge commit.

## Definition of Done

A change is **not complete** until all of the following hold. Use judgement about which items apply, but do not skip one
silently: say so.

1. **Tests.** New behavior and every fixed bug are covered by a unit test, a case of the integration test, or both. The
   test fails without the change.
2. **Documents.** Update all of those that the change concerns:
   - [docs/technical-overview.md](docs/technical-overview.md): how something works, a replaced function, method or
     message, a limitation;
   - [README.md](README.md): installation, options, what can go wrong and what to do about it;
   - [docs/tested-games.md](docs/tested-games.md): what a player of a certain game has to do or gets to see;
   - [docs/log-file.md](docs/log-file.md): a new line of the log, or another text of an old one;
   - [CONTRIBUTING.md](CONTRIBUTING.md): setup, commands, the structure of the project;
   - this file: rules, commands, CI, and what you have learned about Windows, Direct3D, Wine or an overlay.

   No document obviously belongs to some changes, so also go through these:
   - a new module → the list at the top of [src/lib.rs](src/lib.rs) and the [module map](#module-map);
   - another shader → the compiled files, see [Commands](#commands), and the calculation in
     [tests/mock_game/src/fsr.rs](tests/mock_game/src/fsr.rs);
   - another text of a line in the log → [docs/log-file.md](docs/log-file.md), the technical overview, and the script of
     the integration test, which looks for some of them;
   - a workflow, an action, `rustfmt.toml`, or a command → [Commands](#commands), [Continuous
     integration](#continuous-integration) and the checks below, and the same commands in
     [CONTRIBUTING.md](CONTRIBUTING.md);
   - something else to ask players about → the [issue forms](.github/ISSUE_TEMPLATE).
3. **Changelog.** Whatever a player notices has a line under `## Unreleased` in [CHANGELOG.md](CHANGELOG.md), in words
   that a player understands. Tests, CI and refactoring do not need one.
4. **Checks.** These pass locally, on Linux or on Windows (see [Commands](#commands) for the differences):
   ```sh
   cargo +nightly fmt --all --check
   cargo clippy --workspace --all-targets --all-features -- -D warnings
   cargo test
   python3 scripts/integration_test.py
   ```
5. **The other platform.** The checks of the pull request are green, on Windows and under Wine, and there is a test or a
   reason for every mutant that has survived. Look at them before you call the work done, and before anything is merged.
6. **A real game.** If the behavior has changed, there is a DLL to try, and a list of what to look at.

Report the outcome honestly. If a check fails, a step was skipped, or a cause is only a guess, say so.

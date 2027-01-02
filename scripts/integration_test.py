#!/usr/bin/env python3
"""Black-box integration test for ``d3d9.dll``.

The unit tests in ``src/tests/`` call the functions of the DLL one by one. This script checks the
*compiled DLL* inside a running program. The program is a mock game (``tests/mock_game``) that goes
fullscreen in every way old games are known to do it, with real Direct3D devices. Another program,
the observer, looks at the desktop from outside and uses the mouse.

For each way the script checks that

  * the monitor keeps its display mode,
  * the picture is as large as it can be, in the middle of the monitor and black around,
  * a click on what the player sees hits what the game has drawn there,
  * the cursor cannot leave the picture, unless the player switches to another window.

It uses only the Python standard library. On Windows the programs run as they are, so expect windows
and a moving cursor for a minute or two. On Linux they run under Wine, in a temporary prefix with a
virtual desktop, on an invisible display if Xvfb is installed.

Usage:

    python3 scripts/integration_test.py [--show] [WORD ...]

With words, only the cases that have one of them in the name are run. ``--show`` uses the current
display on Linux instead of an invisible one.

By default the DLL and the mock game are built with ``cargo build --release`` first. To test what is
already built, point the script at the folder:

    D3D9_BORDERLESS_BIN=target/i686-pc-windows-gnu/release python3 scripts/integration_test.py

Exits 0 if every case passes, non-zero otherwise.
"""

import contextlib
import itertools
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WINDOWS = os.name == "nt"
TARGET = "i686-pc-windows-msvc" if WINDOWS else "i686-pc-windows-gnu"

VIRTUAL_DESKTOP = "1920x1080"  # the monitor under Wine
TIMEOUT = 60.0                 # seconds for anything to happen, on a machine that is very busy

RED, GREEN, BLUE, BLACK = "e04040", "40c040", "14285a", "000000"  # see renderer.rs
WHITE = "ffffff"                                                  # see overlay.rs


def fail(message, output=None):
    """Print the failure and exit non-zero, with whatever helps to understand it before the
    message, so that the `FAIL:` line stays last."""
    if output:
        print(f"---- output for {message} ----\n{output.strip()}\n----------------------")
    print("FAIL: " + message)
    sys.exit(1)


def wait_until(condition, timeout=TIMEOUT):
    """Poll `condition` until it returns something true. Returns the last result."""
    deadline = time.monotonic() + timeout
    while True:
        result = condition()
        if result or time.monotonic() >= deadline:
            return result
        time.sleep(0.05)


def binaries():
    """The folder with the DLL and the programs of the mock game, built if necessary."""
    folder = os.environ.get("D3D9_BORDERLESS_BIN")
    if not folder:
        print("building with `cargo build --release` ...")
        command = ["cargo", "build", "--release", "--workspace", "--target", TARGET]
        subprocess.run(command, cwd=ROOT, check=True)
        folder = os.path.join(ROOT, "target", TARGET, "release")
    for name in ("d3d9.dll", "launcher.exe", "player.exe", "renderer.dll", "observer.exe"):
        if not os.path.isfile(os.path.join(folder, name)):
            fail(f"no {name} in {folder}")
    return folder


def imports(data):
    """The import table of a DLL: its name for each other DLL that it cannot be loaded without, and the
    place of the entry in the file."""
    def number(at, size=4):
        return int.from_bytes(data[at:at + size], "little")

    header = number(0x3C)
    optional_header = header + 24
    first_section = optional_header + number(header + 20, 2)
    sections = [first_section + 40 * i for i in range(number(header + 6, 2))]

    def offset(address):
        """Where the byte with this address in memory is in the file."""
        for section in sections:
            start, size, in_file = (number(section + field) for field in (12, 16, 20))
            if start <= address < start + size:
                return address - start + in_file

    entry = offset(number(optional_header + 104))
    while number(entry + 12):
        name = offset(number(entry + 12))
        yield data[name:data.index(b"\0", name)].decode(), entry
        entry += 20


def take_the_names_away(dll):
    """Old linkers write the names of the imported functions into one table instead of two. Windows
    replaces them with addresses there, so nobody finds them once the DLL is loaded. In the place of
    the other table there is nothing, or something without a meaning, which Wine does not like."""
    with open(dll, "rb") as file:
        data = bytearray(file.read())
    for number, (_, entry) in enumerate(list(imports(data))):
        address = 0x7FFF0000 if WINDOWS and number % 2 else 0
        data[entry:entry + 4] = address.to_bytes(4, "little")
    with open(dll, "wb") as file:
        file.write(data)


# --- Running Windows programs ---------------------------------------------------------------------


@contextlib.contextmanager
def windows(folder, show):
    """Everything needed to run Windows programs. Yields a function that starts one, with `extra`
    environment variables."""
    if WINDOWS:
        yield lambda command, extra=(), **kwargs: popen(command, env=dict(os.environ, **dict(extra)),
                                                        **kwargs)
        return

    if not shutil.which("wine"):
        fail("Wine is needed to run the DLL on this system")
    env = dict(os.environ)
    env.update(
        WINEPREFIX=os.path.join(folder, "wine"),
        WINEDEBUG="-all",
        # Look for these libraries in the folder of the game first, as Windows does. Do without
        # .NET, a browser engine and entries in the desktop menu.
        WINEDLLOVERRIDES="d3d9,winmm=n,b;mscoree=;mshtml=;winemenubuilder.exe=d",
    )
    display = None
    if shutil.which("Xvfb") and not show:
        command = ["Xvfb", "-displayfd", "1", "-screen", "0", VIRTUAL_DESKTOP + "x24"]
        display = popen(command, stderr=subprocess.DEVNULL)
        env["DISPLAY"] = ":" + display.stdout.readline().strip()
    elif not env.get("DISPLAY"):
        fail("there is no display, and no Xvfb to make one")

    def wine(*command, check=True):
        return subprocess.run(command, env=env, check=check, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)

    try:
        print("preparing Wine ...")
        wine("wineboot", "--init")
        # In a virtual desktop Wine changes the display mode for its programs only
        key = r"HKCU\Software\Wine\Explorer"
        wine("wine", "reg", "add", key, "/v", "Desktop", "/d", "test", "/f")
        wine("wine", "reg", "add", key + r"\Desktops", "/v", "test", "/d", VIRTUAL_DESKTOP, "/f")
        # While a program confines the cursor, the X server lets nobody else move it. Wine can do
        # without the help of the server.
        key = r"HKCU\Software\Wine\X11 Driver"
        wine("wine", "reg", "add", key, "/v", "GrabPointer", "/d", "N", "/f")
        # The desktop is created once and stays, so start over
        wine("wineboot", "--kill")
        yield lambda command, extra=(), **kwargs: popen(["wine"] + command,
                                                        env=dict(env, **dict(extra)), **kwargs)
    finally:
        wine("wineboot", "--kill", check=False)
        if display:
            display.terminate()
            display.wait()


def popen(command, stderr=None, **kwargs):
    return subprocess.Popen(command, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=stderr,
                            text=True, encoding="utf-8", errors="replace", bufsize=1, **kwargs)


class Desktop:
    """What the player sees and does, by way of the observer (see observer.rs)."""

    def __init__(self, start, folder):
        self.observer = start([os.path.join(folder, "observer.exe")], stderr=subprocess.DEVNULL)
        self.look_at_mode()

    def look_at_mode(self):
        self.mode = self.ask("mode")
        self.width, self.height = (int(n) for n in self.mode.split("x"))

    def ask(self, *command):
        command = " ".join(str(word) for word in command)
        self.observer.stdin.write(command + "\n")
        answer = self.observer.stdout.readline().strip()
        if not answer or answer.startswith("error"):
            fail(f"the observer cannot do `{command}`: {answer}")
        return answer

    def picture(self, width, height):
        """Where a picture of this size should be: (left, top, right, bottom)."""
        if self.width * height > self.height * width:
            w, h = self.height * width // height, self.height
        else:
            w, h = self.width, self.width * height // width
        left, top = (self.width - w) // 2, (self.height - h) // 2
        return left, top, left + w, top + h

    def close(self):
        self.observer.stdin.close()
        self.observer.wait(TIMEOUT)


class Game:
    """One launch of the mock game, in a new folder. `steps` are the arguments of the player (see
    player.rs). With `launcher`, the game is started by a program that sets this mode first. With
    `steam`, it is started as if by Steam, which has not brought its overlay along. `layer` is a
    compatibility mode or a compatibility fix that Windows has for it. With `old_linker`, its import
    tables have no names. `names` are those of the DLL in the folder of the game."""

    def __init__(self, start, binaries, folder, steps, launcher=None, steam=False, layer=None,
                 old_linker=False, names=("d3d9.dll",)):
        shutil.rmtree(folder, ignore_errors=True)
        player = os.path.join(folder, "player")
        os.makedirs(os.path.join(player, "plugins"))
        os.makedirs(os.path.join(folder, "steam"))
        files = {
            "launcher.exe": "launcher.exe",
            "overlay.dll": "renderer.dll",
            "steam/GameOverlayRenderer.dll": "renderer.dll",
            "player/player.exe": "player.exe",
            "player/plugins/renderer.dll": "renderer.dll",
            "player/plugins/logic.dll": "renderer.dll",  # the same code, but another module
        }
        files.update({"player/" + name: "d3d9.dll" for name in names})
        for destination, name in files.items():
            shutil.copy(os.path.join(binaries, name), os.path.join(folder, destination))
        if old_linker:
            take_the_names_away(os.path.join(player, "player.exe"))
            take_the_names_away(os.path.join(player, "plugins", "renderer.dll"))

        self.names, self.layer = names, layer
        self.log_path = os.path.join(player, "d3d9_borderless.log")
        command = [os.path.join(player, "player.exe")] + steps.split()
        if launcher:
            command = [os.path.join(folder, "launcher.exe"), launcher] + command
            if not WINDOWS:
                command[2] = "Z:" + command[2].replace("/", "\\")
        extra = {}
        if steam:
            path = os.path.join(folder, "steam").replace("\\", "/")
            extra = {"SteamGameId": "480", "SteamPath": path if WINDOWS else "Z:" + path}
        if layer:
            # Wine has no fixes, but it can do the same as this one: load its own winmm.dll first
            extra = ({"__COMPAT_LAYER": layer} if WINDOWS
                     else {"WINEDLLOVERRIDES": "d3d9=n,b;winmm=b"})
        self.process = start(command, extra=extra, cwd=folder, stderr=subprocess.DEVNULL)
        self.lines = []
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self):
        for line in self.process.stdout:
            self.lines.append(line.rstrip())

    def find(self, pattern):
        """All matches of `pattern` at the start of a line, in order."""
        return [found for found in (re.match(pattern, line) for line in self.lines[:]) if found]

    @contextlib.contextmanager
    def answer(self, case, pattern, question):
        """The game has to notice what the caller does here, and to write a line about it that matches
        `pattern`. A busy machine may take long for that, so nothing else happens in the meantime."""
        before = len(self.find(pattern))
        yield
        if not wait_until(lambda: len(self.find(pattern)) > before):
            fail(f"[{case}] the game has not noticed {question}", self.output())

    def log(self):
        if not os.path.exists(self.log_path):
            return ""
        with open(self.log_path, encoding="utf-8", errors="replace") as file:
            return file.read()

    def output(self):
        return "\n".join(["-- the game"] + self.lines + ["-- d3d9_borderless.log", self.log()])

    def wait_until_ready(self, case):
        wait_until(lambda: self.find("ready") or self.process.poll() is not None)
        if not self.find("ready"):
            code = self.process.poll()
            what = "hangs" if code is None else f"ended with code {code}"
            fail(f"[{case}] the game did not start, it {what}", self.output())
        for found in self.find(r"step (.+): (.+)"):
            step, result = found.groups()
            if result not in ("ok", "0", "0x00000000"):
                fail(f"[{case}] step `{step}` ended with {result}", self.output())

    def close(self, case, desktop):
        desktop.ask("close")
        try:
            self.process.wait(TIMEOUT)
        except subprocess.TimeoutExpired:
            fail(f"[{case}] the game did not close", self.output())
        if not wait_until(lambda: self.find(r"drew \d+ frames, the last result is 0x00000000")):
            fail(f"[{case}] the game could not draw to the end", self.output())
        if self.find("the overlay was in 0 frames"):
            fail(f"[{case}] the overlay has not seen the picture", self.output())
        if not wait_until(lambda: self.find("the device has 0 references left")):
            fail(f"[{case}] somebody still holds the device", self.output())
        self.check_log(case)
        if self.process.returncode:
            fail(f"[{case}] the game has crashed in the end: {self.process.returncode:#x}",
                 self.output())


    def check_log(self, case):
        """The DLL has noticed whatever the game has done to its devices, and nothing else. It has also
        noticed that the game has ended without a crash."""
        if not self.names:
            return
        log = self.log()
        if not log.endswith("] player.exe has ended\n"):
            fail(f"[{case}] the log ends too early", self.output())
        steps = [found[1] for found in self.find(r"step ([\w-]+)")]
        devices = sum(steps.count(name) for name in ("device", "video"))
        tiny_devices = steps.count("tiny-device")
        resets = steps.count("reset") + len(self.find("the device is back"))
        for line, expected in ((MODES.get(self.layer, r"Windows 1\d, build \d+$"), 1),
                               (r"graphics card: .+, driver \d+\.\d+\.\d+\.\d+$", min(devices, 1)),
                               (r"CreateDevice: \d+x\d+, ", devices + tiny_devices),
                               (r"Reset: \d+x\d+, ", resets),
                               (r"the device is gone$", devices),
                               (r"the device is gone, but it stays in memory, ", tiny_devices)):
            count = len(re.findall(r"\] " + line, log, re.MULTILINE))
            if count != expected:
                fail(f"[{case}] the log has {count} lines like `{line}`, not {expected}",
                     self.output())


# --- Checks ---------------------------------------------------------------------------------------


def expect_pixel(case, game, desktop, what, x, y, color):
    def is_right():
        # A game in 16-bit colors cannot hit every shade
        seen, expected = (bytes.fromhex(c) for c in (desktop.ask("pixel", x, y), color))
        return all(abs(a - b) <= 8 for a, b in zip(seen, expected))

    if not wait_until(is_right):
        seen, window = desktop.ask("pixel", x, y), desktop.ask("window", x, y)
        fail(f"[{case}] {what} at {x},{y} is {seen}, not {color}. The window there is {window}",
             game.output())


def click(case, game, desktop, x, y):
    """Click at a point of the monitor. Returns where the game believes it to be, in every way that it
    has to find that out: by the message in its loop, by the same one in its window procedure, and by
    the position of the cursor."""
    pattern = "click on (.+), screen"
    with game.answer(case, pattern, f"the click at {x},{y}"):
        cursor = desktop.ask("click", x, y)
        if cursor != f"{x} {y}":
            fail(f"[{case}] the cursor is moved from {x} {y} to {cursor}", game.output())
    places = re.findall(r"(-?\d+),(-?\d+) (\w+)", game.find(pattern)[-1][1])
    if len(places) < 3:
        fail(f"[{case}] the game has not found the click in every way", game.output())
    return places


def expect_click(case, game, desktop, square, x, y, expected):
    """Click at a point of the monitor and compare it with where the game believes it to be."""
    for got_x, got_y, hit in click(case, game, desktop, x, y):
        near = abs(int(got_x) - expected[0]) <= 1 and abs(int(got_y) - expected[1]) <= 1
        if hit != square or not near:
            fail(f"[{case}] the click on the {square} square came to {got_x},{got_y} ({hit}), "
                 f"not to {expected[0]},{expected[1]}", game.output())


def check_picture(case, game, desktop, size, bar=0, check_clip=True):
    """The picture and the mouse, while the game is running. `size` is how large the screen is for
    the game, `bar` is how much of it the game leaves black at each side by itself."""
    width, height = size
    screen = desktop.picture(width, height)

    def on_monitor(x, y):
        """Where a point of the game screen is on the monitor, rounded up."""
        left, top, right, bottom = screen
        return left - -x * (right - left) // width, top - -y * (bottom - top) // height

    squares = [("red", bar + 150, 150, RED), ("green", width - bar - 150, height - 150, GREEN)]
    for square, x, y, color in squares:
        expect_pixel(case, game, desktop, f"the {square} square", *on_monitor(x, y), color)
    left, top = on_monitor(bar, 0)
    right, bottom = on_monitor(width - bar, height)
    for x in (left + 2, right - 3):
        for y in (top + 2, bottom - 3):
            expect_pixel(case, game, desktop, "a corner of the picture", x, y, BLUE)
    if left > 0:
        for x in (0, left - 2, right + 2, desktop.width - 1):
            expect_pixel(case, game, desktop, "the bar", x, desktop.height // 2, BLACK)

    expected = f"0 0 {desktop.width} {desktop.height} normal"
    if not wait_until(lambda: desktop.ask("game") == expected):
        window = desktop.ask("game")
        fail(f"[{case}] the window is {window}, not {expected}", game.output())
    expected = f"{left} {top} {right} {bottom}"
    if check_clip and not wait_until(lambda: desktop.ask("clip") == expected):
        clip = desktop.ask("clip")
        fail(f"[{case}] the cursor can move in {clip}, not in {expected}", game.output())

    for square, x, y, _ in squares:
        expect_click(case, game, desktop, square, *on_monitor(x, y), (x, y))


ANY_MODE = object()


def check_modes(case, game, desktop, expected):
    if expected is ANY_MODE:
        return
    # The system takes back what a program has done to the mode shortly after the program is gone
    wait_until(lambda: desktop.ask("mode") == expected[-1])
    modes = desktop.ask("modes").split()
    if modes != expected:
        fail(f"[{case}] the monitor went through {' -> '.join(modes)}, "
             f"not {' -> '.join(expected)}", game.output())


def mode_was_changed_too_early(desktop, mode):
    """Nobody could stop the change, but the DLL takes it back."""
    return [desktop.mode, mode, desktop.mode]


CHANGE_RESOLUTION = ("window=1024x768 renderer mode=1024x768 device=windowed:1024x768 frames=5"
                     " mode=1280x720 resize=1280x720 reset=windowed:1280x720")

# What the game does (see player.rs), and how large its picture is in the end
CASES = [
    ("fullscreen device", (1024, 768),
     "window=1024x768 renderer mode=1024x768 device=fullscreen:1024x768"),
    ("fullscreen device alone", (1024, 768),
     "window=1024x768 renderer device=fullscreen:1024x768"),
    ("fullscreen device in 16:9", (1280, 720),
     "window=1280x720 renderer mode=1280x720 device=fullscreen:1280x720"),
    ("fullscreen device with multisampling and a reset", (1024, 768),
     "window=1024x768 renderer device=fullscreen:1024x768:4 frames=5 reset=fullscreen:1024x768"),
    ("fullscreen device in a child window", (1024, 768),
     "window=1024x768 child renderer mode=1024x768 device=fullscreen:1024x768"),
    ("windowed device after a mode change", (1024, 768),
     "window=1024x768 renderer mode=1024x768 device=windowed:1024x768"),
    ("windowed device before a mode change", (1024, 768),
     "window=1024x768 renderer device=windowed:1024x768 frames=5 mode=1024x768 frames=35"),
    ("windowed device without a size", (1024, 768),
     "window=1024x768 child renderer mode=1024x768 device=windowed:0x0"),
    ("mode change by a function pointer", (1024, 768),
     "window=1024x768 renderer dynamic-mode=1024x768 device=windowed:1024x768"),
    ("mode change by a plug-in", (1024, 768),
     "window=1024x768 renderer plugin-mode=1024x768 device=windowed:1024x768"),
    ("another resolution later", (1280, 720), CHANGE_RESOLUTION),
    ("new window procedure", (1024, 768),
     "window=1024x768 renderer device=fullscreen:1024x768 procedure=new"),
    ("old window procedure again", (1280, 720), "window=1024x768 procedure=new renderer"
     " device=fullscreen:1024x768 procedure=old reset=fullscreen:1280x720"),
    ("first resolution again", (1024, 768), CHANGE_RESOLUTION
     + " frames=5 mode=1024x768 resize=1024x768 reset=windowed:1024x768"),
    ("tiny device next to the main one", (1024, 768),
     "window=1024x768 renderer mode=1024x768 device=windowed:1024x768 frames=5 tiny-device"),
    ("video with a device of its own", (1024, 768),
     "window=1024x768 renderer mode=1024x768 device=windowed:1024x768 frames=5"
     " video=windowed:1024x768 frames=5 video=windowed:1024x768"),
    ("video with a fullscreen device", (1024, 768),
     "window=1024x768 renderer device=fullscreen:1024x768 frames=5 video=fullscreen:800x600"),
    ("16-bit colors", (800, 600), "window=800x600 renderer high-color device=fullscreen:800x600"),
    ("pure device", (1024, 768),
     "window=1024x768 renderer pure-device device=fullscreen:1024x768:4"),
    ("writing into the back buffer", (1024, 768),
     "window=1024x768 renderer lock device=fullscreen:1024x768 frames=5 reset=fullscreen:1024x768"),
    ("swap chain", (1280, 720), "window=1024x768 renderer swap-chain device=fullscreen:1024x768"
     " frames=5 reset=fullscreen:1280x720"),
    ("Direct3D by a function pointer", (1024, 768),
     "window=1024x768 renderer direct3d-by-name device=fullscreen:1024x768"),
    ("textures loaded by another thread", (1024, 768),
     "window=1024x768 renderer loading device=fullscreen:1024x768 frames=100"),
]

# What the logs of Art of Murder: Hunt for the Puppeteer show, see docs/technical-overview.md
ART_OF_MURDER = ("window=1024x768 renderer device=windowed:1024x768 reset=windowed:1024x768"
                 " device=windowed:1024x768:4 ")
ART_OF_MURDER_IN_16_9 = (ART_OF_MURDER + "mode=1280x720 resize=1280x720 reset=windowed:1280x720"
                         " frames=5 mode=1280x720 tiny-device bars")

# Regular windows, which get the whole screen because the player wants that
OPTION = "-d3d9-borderless "
ART_OF_MURDER_IN_A_WINDOW = ("framed=1024x768 renderer device=windowed:1024x768"
                             " reset=windowed:1024x768 device=windowed:1024x768:4 ")
CASES_WITH_OPTION = [
    ("window with the option", (800, 600), "framed=800x600 renderer device=windowed:800x600"),
    ("window with a child", (1024, 768),
     "framed=1024x768 child renderer device=windowed:1024x768"),
    ("window that gets another size", (1280, 720),
     "framed=1024x768 renderer device=windowed:0x0 frames=5 client=1280x720 reset=windowed:0x0"),
    ("Art of Murder 2 in a window", (1024, 768), ART_OF_MURDER_IN_A_WINDOW + "tiny-device"),
]

# FSR 1 is a program for the graphics card, and the processor does that work on a machine without one. That
# is too slow, so the DLL would go on without FSR. With the option it does not.
WITH_FSR = "-d3d9-fsr "
CASES_WITH_FSR = [(case + " with FSR", size, WITH_FSR + steps) for case, size, steps in CASES if case in (
    "fullscreen device",
    "fullscreen device with multisampling and a reset",
    "another resolution later",
    "video with a device of its own",
    "16-bit colors",
    "pure device",
    "writing into the back buffer",
    "swap chain",
)]

# The same with an overlay that replaces the same methods of Direct3D (see overlay.rs)
CASES_WITH_OVERLAY = [
    (f"overlay with {way} in {library}", (1024, 768),
     ART_OF_MURDER_IN_A_WINDOW.replace(" renderer ", f" renderer overlay={way}:{library} adapters ")
     + "tiny-device")
    for way in ("jumps", "slots") for library in ("game", "windows", "both")
]

# The same after a launcher that has already changed the mode
CASES_WITH_LAUNCHER = [
    ("mode set by a launcher", (1024, 768),
     "window=1024x768 renderer device=windowed:1024x768"),
    ("Art of Murder 2 in 4:3", (1024, 768), ART_OF_MURDER + "tiny-device"),
]

# The files that the player may put into the folder if the first name alone comes too late
SECOND_NAME = [("winmm.dll",), ("d3d9.dll", "winmm.dll")]

# The compatibility modes that Windows offers for an `.exe`, and the version that a game sees there
MODES = {
    "WINXPSP3": "Windows 5.1, build 2600$",
    "VISTASP2": "Windows 6.0, build 6002$",
    "WIN7RTM": "Windows 6.1, build 7600$",
    "WIN8RTM": "Windows 6.2, build 9200$",
}


class Test:
    def __init__(self, start, binaries, folder, desktop, words):
        self.start, self.binaries, self.desktop, self.folder = start, binaries, desktop, folder
        self.words = words
        self.passed = 0

    def wanted(self, case):
        return not self.words or any(word.lower() in case.lower() for word in self.words)

    @contextlib.contextmanager
    def game(self, case, steps, modes=None, folder="game", **kwargs):
        """Start the game, let the caller look at it, close it and check what has become of the
        display mode meanwhile."""
        self.desktop.ask("modes")
        folder = os.path.join(self.folder, folder)
        game = Game(self.start, self.binaries, folder, steps, **kwargs)
        game.wait_until_ready(case)
        yield game
        game.close(case, self.desktop)
        check_modes(case, game, self.desktop, modes or [self.desktop.mode])
        print("OK   " + case)
        self.passed += 1

    def test_dependencies(self):
        """The player has Windows and nothing else. If the DLL needed the runtime of the compiler,
        the other cases would not notice: it is installed wherever the DLL is built."""
        case = "no dependencies"
        if not self.wanted(case):
            return
        with open(os.path.join(self.binaries, "d3d9.dll"), "rb") as file:
            data = file.read()
        needed = [name for name, _ in imports(data)]
        extra = [name for name in needed if re.match("vcruntime|msvcp|lib", name, re.IGNORECASE)]
        if extra or "kernel32.dll" not in map(str.lower, needed):
            fail(f"[{case}] the DLL needs {', '.join(needed)}")
        # FSR is by AMD, and its license says that it has to come along with every copy
        if b"Advanced Micro Devices, Inc." not in data:
            fail(f"[{case}] the license of FSR is not in the DLL")
        print("OK   " + case)
        self.passed += 1

    def test_properties(self):
        """What the DLL is, for a player who looks at its properties, and for a virus scanner."""
        case = "properties of the file"
        if not self.wanted(case):
            return
        with open(os.path.join(ROOT, "Cargo.toml"), encoding="utf-8") as file:
            version = re.search(r'^version = "(.+)"', file.read(), re.MULTILINE)[1]
        dll = os.path.join(self.binaries, "d3d9.dll")
        about = self.desktop.ask("about", dll if WINDOWS else "Z:" + dll)
        if about != f"d3d9-borderless {version}":
            fail(f"[{case}] Windows says that this file is {about}")
        print("OK   " + case)
        self.passed += 1

    def test_borderless(self):
        for case, size, steps in filter(lambda c: self.wanted(c[0]), CASES + CASES_WITH_FSR):
            with self.game(case, steps) as game:
                check_picture(case, game, self.desktop, size)
                if steps.startswith(WITH_FSR) and "] FSR 1 enlarges" not in game.log():
                    fail(f"[{case}] the DLL does not use FSR", game.output())
        for case, size, steps in filter(lambda c: self.wanted(c[0]), CASES_WITH_OPTION):
            with self.game(case, OPTION + steps) as game:
                check_picture(case, game, self.desktop, size)
        for case, size, steps in filter(lambda c: self.wanted(c[0]), CASES_WITH_OVERLAY):
            with self.game(case, OPTION + steps) as game:
                check_picture(case, game, self.desktop, size)
                self.check_overlay(case, game, "overlay.dll")
        early = mode_was_changed_too_early(self.desktop, "1024x768")
        for case, size, steps in filter(lambda c: self.wanted(c[0]), CASES_WITH_LAUNCHER):
            with self.game(case, steps, modes=early, launcher="1024x768") as game:
                check_picture(case, game, self.desktop, size)

    def test_old_linker(self):
        """The DLL has to find the functions by their addresses. Direct3D is the difficult one: by the
        time when the DLL looks, others already get another address than the game has got. At the
        first launch from a new folder it is even one of the compatibility layer."""
        for names in ("d3d9.dll",), *SECOND_NAME:
            files = " and ".join(names)
            for case, folder in ((f"game from an old linker with {files}", "game"),
                                 (f"first launch with {files}", f"old game with {files}")):
                if self.wanted(case):
                    self.check_old_linker(case, folder=folder, names=names)

    def test_compatibility_modes(self):
        """The compatibility layer tells Direct3D what it should do in another way. For that it calls
        functions of `d3d9.dll` that only have a number, and it takes this DLL for the real one. Wine
        does not have these modes."""
        for mode, names in itertools.product(MODES, (("d3d9.dll",), SECOND_NAME[-1])):
            case = f"compatibility mode {mode} with " + " and ".join(names)
            if WINDOWS and self.wanted(case):
                self.check_old_linker(case, names=names, layer=mode)

    def check_old_linker(self, case, **kwargs):
        # The renderer brings `d3d9.dll` along, and that is the last moment for the overlay
        steps = "window=1024x768 renderer overlay=jumps:both device=fullscreen:1024x768"
        with self.game(case, steps, old_linker=True, **kwargs) as game:
            if not re.search(r"patched renderer.dll: .*Direct3DCreate9", game.log()):
                fail(f"[{case}] the DLL has not found Direct3DCreate9", game.output())
            check_picture(case, game, self.desktop, (1024, 768))
            self.check_overlay(case, game, "overlay.dll")

    def check_overlay(self, case, game, name):
        """The log has to tell who is in the process and between the game and Direct3D. Whatever the
        overlay draws has to be as large and as far from the edge as on the monitor."""
        for line in (f"also in the process: {name}", f"CreateDevice goes to {name} first",
                     f"Present, Reset, Release go to {name} first"):
            if line not in game.log():
                fail(f"[{case}] there is no line `{line}` in the log", game.output())
        left, top, right, bottom = self.desktop.width - 60, 20, self.desktop.width - 20, 40
        for x, y, color in ((left, top, WHITE), (right - 1, bottom - 1, WHITE),
                            (left - 1, top, BLACK), (left, top - 1, BLACK),
                            (right, bottom - 1, BLACK), (right - 1, bottom, BLACK)):
            expect_pixel(case, game, self.desktop, "the counter of the overlay", x, y, color)

    def toggle_overlay(self, case, game, is_open):
        """Press the keys of the overlay and wait until it is there, or gone. The overlay looks at the
        keys once per frame, so they stay down until it has seen them."""
        for keys, line in (("down", "the overlay is " + ("open" if is_open else "closed")),
                           ("up", "the overlay may be opened or closed again")):
            with game.answer(case, line, f"that the keys of the overlay are {keys}"):
                self.desktop.ask("keys", keys)
        expect_pixel(case, game, self.desktop, "the edge of the overlay", 5, self.desktop.height // 2,
                     WHITE if is_open else BLACK)

    def test_overlay_of_steam(self):
        """Steam has started the game, but its overlay has got lost on the way. The DLL loads it in
        time for the first frame. While the overlay is open, the cursor can go wherever it draws.

        This is the first launch from a new folder. Windows adds a compatibility layer then, and it
        must not come between us and the overlay, or between the overlay and Direct3D."""
        desktop = self.desktop
        for names in ("d3d9.dll",), *SECOND_NAME:
            files = " and ".join(names)
            case = "overlay of Steam with " + files
            if not self.wanted(case):
                continue
            with self.game(case, OPTION + ART_OF_MURDER_IN_A_WINDOW, folder="new game with " + files,
                           steam=True, names=names) as game:
                check_picture(case, game, desktop, (1024, 768))
                self.check_overlay(case, game, "GameOverlayRenderer.dll")
                for is_open, clip in ((True, f"0 0 {desktop.width} {desktop.height}"),
                                      (False, desktop.ask("clip"))):
                    self.toggle_overlay(case, game, is_open)
                    if not wait_until(lambda: desktop.ask("clip") == clip):
                        seen = desktop.ask("clip")
                        fail(f"[{case}] the cursor can move in {seen}, not in {clip}",
                             game.output())
                check_picture(case, game, desktop, (1024, 768))

    def test_cursor_after_the_overlay_of_steam(self):
        """The overlay shows the cursor of Windows while it is open. A game that has hidden this cursor
        to draw its own must not have two of them afterwards. If it has not hidden it, the player can
        do that."""
        nothing = "hide-cursor=class hide-cursor=shape"
        for name, before, after in (("a visible cursor", "", ""),
                                    ("a hidden cursor", "hide-cursor=count", ""),
                                    ("no cursor", nothing, ""),
                                    ("no cursor any more", "", nothing),
                                    ("the option -d3d9-hide-cursor", "-d3d9-hide-cursor", "")):
            case = "overlay of Steam and " + name
            if not self.wanted(case):
                continue
            steps = f"framed=1024x768 {before} renderer device=windowed:1024x768 {after}"
            with self.game(case, OPTION + steps, steam=True) as game:
                own = "no" if before or after else "yes"
                self.check_cursor(case, game, own)
                for is_open in (True, False, True, False):
                    self.toggle_overlay(case, game, is_open)
                    self.check_cursor(case, game, "yes" if is_open else own)

    def check_cursor(self, case, game, expected):
        """Whether the cursor of Windows is visible over the picture. It changes when the mouse
        moves."""
        x, y = self.desktop.width // 2, self.desktop.height // 2
        for place in x, x + 50:
            click(case, game, self.desktop, place, y)
        if not wait_until(lambda: self.desktop.ask("visible") == expected):
            what = "hidden" if expected == "yes" else "visible"
            fail(f"[{case}] the cursor of Windows is {what}", game.output())

    def test_sharpness(self):
        """The game shows a pattern that is difficult to enlarge. The observer knows what FSR makes of it,
        pixel by pixel. Two graphics cards do not calculate exactly the same, but nobody would see that."""
        size = (320, 240)
        picture = self.desktop.picture(*size)
        device = "device=fullscreen:320x240"
        for case, steps, is_sharp in (
            ("sharp picture", f"-d3d9-fsr window=320x240 renderer pattern {device}", True),
            ("sharp picture of a pure device with multisampling",
             f"-d3d9-fsr window=320x240 renderer pattern pure-device {device}:4", True),
            ("sharp picture after a reset", "-d3d9-fsr window=320x240 renderer pattern"
             f" {device} frames=3 reset=fullscreen:320x240", True),
            ("picture without FSR",
             f"-d3d9-fsr -d3d9-no-fsr window=320x240 renderer pattern {device}", False),
        ):
            if not self.wanted(case):
                continue
            with self.game(case, steps) as game:
                def compare():
                    answer = self.desktop.ask("sharp", "320x240", *picture)
                    return [int(number) for number in answer.split()]

                if is_sharp:
                    if not wait_until(lambda: compare()[1] < 100):
                        largest, wrong = compare()
                        fail(f"[{case}] {wrong} of a million colors are wrong, by up to {largest}",
                             game.output())
                elif compare()[1] < 100000:
                    fail(f"[{case}] FSR is at work", game.output())

    def test_resolution_of_the_monitor(self):
        """There is nothing to stretch, so there is no need for a second back buffer. What the game
        does next is another matter."""
        case = "resolution of the monitor"
        if not self.wanted(case):
            return
        mode, size = self.desktop.mode, (self.desktop.width, self.desktop.height)
        steps = f"window={mode} renderer device=fullscreen:{mode}"
        with self.game(case, steps) as game:
            check_picture(case, game, self.desktop, size)
        case += " and another one"
        with self.game(case, steps + " frames=5 reset=fullscreen:1024x768") as game:
            check_picture(case, game, self.desktop, (1024, 768))

    def test_bars_drawn_by_the_game(self):
        early = mode_was_changed_too_early(self.desktop, "1024x768")
        self.check_bars("Art of Murder 2 in 16:9", ART_OF_MURDER_IN_16_9,
                        modes=early, launcher="1024x768")
        # With the second name, the DLL is there before the game switches for the first time
        self.check_bars("Art of Murder 2 as Steam starts it",
                        "mode=1024x768 " + ART_OF_MURDER_IN_16_9, names=SECOND_NAME[-1])
        in_a_wide_window = "client=1280x720 reset=windowed:1280x720 tiny-device bars"
        self.check_bars("Art of Murder 2 in a wide window",
                        OPTION + ART_OF_MURDER_IN_A_WINDOW + in_a_wide_window)
        # It does not do that, but others could
        self.check_bars("Art of Murder 2 in a window that changes the mode",
                        OPTION + ART_OF_MURDER_IN_A_WINDOW + "mode=1280x720 " + in_a_wide_window)

    def check_bars(self, case, steps, **kwargs):
        """The game draws a 4:3 picture in the middle of a wide screen, and black bars at its
        sides. The cursor has nothing to do there, and the game does not expect it."""
        if not self.wanted(case):
            return
        desktop = self.desktop
        with self.game(case, steps, **kwargs) as game:
            check_picture(case, game, desktop, (1280, 720), bar=160)
            left, _, right, _ = (int(edge) for edge in desktop.ask("clip").split())
            y = desktop.height // 2
            for x, edge in ((left // 2, left), (right + left // 2, right - 1)):
                cursor = desktop.ask("move", x, y)
                if cursor != f"{edge} {y}":
                    fail(f"[{case}] the cursor gets to {cursor} in the bar", game.output())

    def test_mode_changed_before_the_dll_is_loaded(self):
        case = "mode set before the DLL is loaded"
        steps = "window=1024x768 mode=1024x768 renderer device=windowed:1024x768"
        early = mode_was_changed_too_early(self.desktop, "1024x768")
        if self.wanted(case):
            with self.game(case, steps, modes=early) as game:
                check_picture(case, game, self.desktop, (1024, 768))

    def test_second_name(self):
        """The game changes the display mode before it loads the renderer. As `winmm.dll`, which the
        game needs from the beginning, the DLL is there in time. It may be there twice, and only one
        of the two does the work."""
        for names in SECOND_NAME:
            for step in "", "direct3d-by-name", "overlay=jumps:both", "overlay=slots:both":
                case = " and ".join(names) + (f" with {step}" if step else "")
                if not self.wanted(case):
                    continue
                steps = f"window=1024x768 mode=1024x768 renderer {step} device=windowed:1024x768"
                with self.game(case, steps, names=names) as game:
                    check_picture(case, game, self.desktop, (1024, 768))
                    if step.startswith("overlay"):
                        self.check_overlay(case, game, "overlay.dll")
                    if " as winmm.dll" not in game.log().splitlines()[0]:
                        fail(f"[{case}] the DLL has come too late", game.output())

    def test_second_name_and_a_fix(self):
        """A compatibility fix needs the `winmm.dll` of Windows before ours can come. The first name
        still does its part, and the log tells why the second one has not helped."""
        names = SECOND_NAME[-1]
        case = " and ".join(names) + " with a compatibility fix"
        if not self.wanted(case):
            return
        steps = "window=1024x768 mode=1024x768 renderer device=windowed:1024x768"
        early = mode_was_changed_too_early(self.desktop, "1024x768")
        with self.game(case, steps, modes=early, names=names, layer="IgnoreFreeLibrary") as game:
            check_picture(case, game, self.desktop, (1024, 768))
            for line in ("Windows has fixes for this game: AcGenral.DLL",
                         "winmm.dll of this folder: too late"):
                if WINDOWS and line not in game.log():
                    fail(f"[{case}] there is no line `{line}` in the log", game.output())

    def test_what_the_game_believes(self):
        """The game asks Windows about its screen and its window, and gets the answers that it would
        get on a real 1280x720 screen. The messages come in the same order as there, too. And in both
        libraries there are all the functions that somebody could look for."""
        case = "screen in the eyes of the game"
        if not self.wanted(case):
            return
        with self.game(case, CHANGE_RESOLUTION + " exports", names=SECOND_NAME[-1]) as game:
            seen = game.find(r"screen .*")[0].group()
            expected = "screen 1280x720 client 1280x720 window 0,0,1280,720"
            if seen != expected:
                fail(f"[{case}] it is `{seen}`, not `{expected}`", game.output())
            messages = [found.group() for found in game.find(r"message .*")]
            if messages[-2:] != ["message display 1280x720", "message size 1280x720"]:
                fail(f"[{case}] the messages are {messages}", game.output())

    def test_what_a_window_believes(self):
        """In its own eyes the game has the regular window that it wanted: it has a frame and does
        not cover the screen."""
        case = "window in the eyes of the game"
        if not self.wanted(case):
            return
        steps = OPTION + "framed=1024x768 renderer device=windowed:1024x768 client=1280x720"
        with self.game(case, steps) as game:
            seen = game.find(r"screen .*")[0].group()
            expected = rf"screen {self.desktop.mode} client 1280x720 window (\S+)"
            found = re.fullmatch(expected, seen)
            left, top, right, bottom = map(int, found[1].split(",")) if found else (0, 0, 0, 0)
            if not (left < 0 and top < left and right == 1280 - left and bottom > 720):
                fail(f"[{case}] it is `{seen}`", game.output())
            if game.find(r"message size .*")[-1].group() != "message size 1280x720":
                fail(f"[{case}] the game does not know its new size", game.output())

    def test_what_is_different(self):
        """The game asks Windows and Direct3D everything that it can, once without the DLL and once with
        it. It must not notice the difference."""
        for case, steps in (
            ("a curious game", "framed=700x500 renderer"
             " device=fullscreen:1024x768 frames=3 look reset=fullscreen:800x600 frames=3 look"
             " reset=windowed:640x480 frames=3 look reset=fullscreen:1024x768 frames=3 look"),
            ("a curious game that changes the mode", "popup=1024x768 renderer mode=1024x768"
             " device=windowed:0x0 frames=3 look mode=800x600 resize=800x600"
             " reset=windowed:800x600 frames=3 look"),
        ):
            if not self.wanted(case):
                continue
            # Windows chooses another refresh rate for each mode, unless the game asks for one
            answers = r"(step|message|sees(?! a pixel| the cursor| \d+ Hz)) .*"
            if not WINDOWS:
                # Wine asks for the work area only once and goes on telling the first one
                answers = answers.replace("(?!", "(?! work area|")
            with self.game(case + " without the DLL", steps, modes=ANY_MODE, names=()) as game:
                real = [found.group() for found in game.find(answers)]
            with self.game(case, steps) as game:
                ours = [found.group() for found in game.find(answers)]
                for one, other in itertools.zip_longest(real, ours, fillvalue="nothing"):
                    if one != other:
                        fail(f"[{case}] it is `{other}`, but without the DLL `{one}`",
                             game.output())
                # When the display mode really changes, Windows 10 puts the cursor into the middle of
                # the screen as well, and may take its time. So there is nothing to compare with
                places = [found[1] for found in game.find(r"sees the cursor at (.+)")]
                looks = steps.split().count("look")
                if places != ["100,200 and 100,200", "300,400 and 300,400"] * looks:
                    fail(f"[{case}] the cursor is at {places}", game.output())
                # Direct3D of Wine does not always find the picture on the screen, but the DLL does
                for found in game.find(r"sees a pixel of the screen (\w+)"):
                    if found[1] != BLUE:
                        fail(f"[{case}] the picture of the screen is {found[1]}", game.output())

    def test_unloading(self):
        """An engine unloads its plug-ins while its window is being destroyed, and `d3d9.dll` would go
        together with the renderer. But the window still has our window procedure. Windows may hide
        a crash in there, so the game has to tell that it has got the last message. The renderer still
        has a device of its own at this moment, which must not end there."""
        case = "engine that unloads its plug-ins"
        if not self.wanted(case):
            return
        steps = "window=1024x768 renderer device=fullscreen:1024x768 tiny-device unload"
        with self.game(case, steps) as game:
            check_picture(case, game, self.desktop, (1024, 768))
        if not wait_until(lambda: game.find("the window is gone")):
            fail(f"[{case}] the window procedure has crashed", game.output())

    def test_speed(self):
        """`Present` keeps the game in step with the monitor, whoever waits for it. Under Wine there is
        no monitor to wait for. If the game has asked for a mode with a lower refresh rate, it must not
        be faster than that."""
        for case, steps, fastest in (
            ("in step with the monitor", "device=fullscreen:1024x768", 10 if WINDOWS else 0),
            ("in step with a slow mode", "device=fullscreen:1024x768@50 look", 19),
            ("window in step with a slow mode", "mode=1024x768@50 device=windowed:1024x768 look", 19),
        ):
            if not self.wanted(case):
                continue
            pattern = r"a frame takes (\S+) ms, and a quick one (\S+) ms"
            with self.game(case, "popup=1024x768 renderer hurry " + steps) as game:
                if not wait_until(lambda: game.find(pattern)):
                    fail(f"[{case}] the game draws too few frames", game.output())
            usual, quick = (float(ms) for ms in game.find(pattern)[0].groups())
            # A busy machine makes the frames slower, and never faster
            if usual < fastest or quick > 50:
                fail(f"[{case}] a frame takes {usual} ms, and a quick one {quick} ms",
                     game.output())
            # Some virtual monitors are even slower
            rates = {int(found[1]) for found in game.find(r"sees (\d+) Hz")}
            if max(rates, default=0) > 50:
                fail(f"[{case}] the game sees {rates}", game.output())

    def test_state_blocks(self):
        """Whenever a game records a state block, Direct3D of Windows brings its own methods back into
        the device. If ours were gone, the next reset would change the display mode. Whether the DLL
        notices the bars that are drawn like this is another matter."""
        case = "state blocks"
        if not self.wanted(case):
            return
        steps = ("window=1280x720 renderer state-blocks device=fullscreen:1280x720 frames=5"
                 " reset=fullscreen:1280x720 bars")
        with self.game(case, steps) as game:
            check_picture(case, game, self.desktop, (1280, 720), bar=160, check_clip=False)

    def test_hardware_cursor(self):
        """The game tells Direct3D on every frame where the cursor is, and Direct3D puts it there.
        If the two do not mean the same place, the cursor runs away."""
        case = "hardware cursor"
        if not self.wanted(case):
            return
        middle = f"{self.desktop.width // 2} {self.desktop.height // 2}"
        self.desktop.ask("move", middle)
        steps = "window=1024x768 renderer device=fullscreen:1024x768 hardware-cursor"
        with self.game(case, steps) as game:
            cursor = self.desktop.ask("cursor")
            if cursor != middle:
                fail(f"[{case}] the cursor has run from {middle} to {cursor}", game.output())
            check_picture(case, game, self.desktop, (1024, 768))

    def test_switching_to_another_window(self):
        """The game wants its window to be topmost, but must not get in the way."""
        case = "switching to another window"
        if not self.wanted(case):
            return
        desktop, size = self.desktop, (1024, 768)
        steps = "window=1024x768 topmost renderer device=fullscreen:1024x768 topmost"
        with self.game(case, steps) as game:
            check_picture(case, game, desktop, size)
            everywhere = f"0 0 {desktop.width} {desktop.height}"
            desktop.ask("leave")
            if not wait_until(lambda: desktop.ask("clip") == everywhere):
                fail(f"[{case}] the cursor cannot leave the game", game.output())
            desktop.ask("return")
            check_picture(case, game, desktop, size)

    def test_another_game(self):
        """Another game changes the display mode, and later it ends. Direct3D takes the device away
        both times, so the game resets it. The DLL must not bring the old mode back, but has to get
        along with what there is. In Wine a device in a window does not mind."""
        case = "another game changes the mode"
        if not WINDOWS or not self.wanted(case):
            return
        desktop, size = self.desktop, (1024, 768)
        modes = [desktop.mode, "1280x1024", desktop.mode]
        with self.game(case, "window=1024x768 renderer device=fullscreen:1024x768",
                       modes=modes) as game:
            check_picture(case, game, desktop, size)
            for mode in ("1280x1024", "back"):
                with game.answer(case, "the device is back", f"the mode {mode}"):
                    desktop.ask("switch", mode)
                desktop.look_at_mode()
                check_picture(case, game, desktop, size)

    def test_regular_window(self):
        """Without the option, a game that wants a window gets a window, as if the DLL were not
        there."""
        case = "regular window"
        if not self.wanted(case):
            return
        with self.game(case, "window=800x600 renderer device=windowed:800x600") as game:
            window = self.desktop.ask("game")
            if window != "0 0 800 600 normal":
                fail(f"[{case}] it is {window} now", game.output())
            if "windows:" in game.log() or "a regular window, left alone" not in game.log():
                fail(f"[{case}] the DLL has touched it", game.output())

    def test_without_the_dll(self):
        """The same game without the DLL changes the display mode. If it did not, the other cases
        would prove nothing."""
        case = "the game without the DLL"
        steps = "window=1024x768 renderer mode=1024x768 device=windowed:1024x768"
        changed = [self.desktop.mode, "1024x768", self.desktop.mode]
        if self.wanted(case):
            with self.game(case, steps, modes=changed, names=()):
                pass


def main():
    # Show the progress even if the output goes to a pipe, as in CI
    sys.stdout.reconfigure(line_buffering=True)
    words = [word for word in sys.argv[1:] if word != "--show"]
    folder = binaries()
    print("testing " + os.path.join(folder, "d3d9.dll"))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as temporary:
        with windows(temporary, show="--show" in sys.argv) as start:
            desktop = Desktop(start, folder)
            print("the monitor is " + desktop.mode)
            if desktop.width <= 1280 or desktop.height <= 768:
                fail("the monitor has to be larger than the screen of the game")
            test = Test(start, folder, temporary, desktop, words)
            test.test_dependencies()
            test.test_properties()
            test.test_without_the_dll()
            test.test_borderless()
            test.test_old_linker()
            test.test_compatibility_modes()
            test.test_sharpness()
            test.test_resolution_of_the_monitor()
            test.test_overlay_of_steam()
            test.test_cursor_after_the_overlay_of_steam()
            test.test_bars_drawn_by_the_game()
            test.test_mode_changed_before_the_dll_is_loaded()
            test.test_second_name()
            test.test_second_name_and_a_fix()
            test.test_what_the_game_believes()
            test.test_what_a_window_believes()
            test.test_what_is_different()
            test.test_unloading()
            test.test_speed()
            test.test_state_blocks()
            test.test_hardware_cursor()
            test.test_switching_to_another_window()
            test.test_another_game()
            test.test_regular_window()
            desktop.close()
    if not test.passed:
        fail("no case has any of these words in its name: " + " ".join(words))
    print(f"integration test passed: {test.passed} cases")


if __name__ == "__main__":
    main()

# Contributing to d3d9-borderless <!-- omit in toc -->

<details>
<summary>Table of contents</summary>

- [Description](#description)
- [Code of Conduct](#code-of-conduct)
- [Ways to Contribute](#ways-to-contribute)
- [Development Setup](#development-setup)
  - [Prerequisites](#prerequisites)
  - [Building](#building)
  - [Trying it in a game](#trying-it-in-a-game)
  - [Testing](#testing)
  - [Linting \& Formatting](#linting--formatting)
  - [Editor](#editor)
- [Project Structure](#project-structure)
- [Feature Guidelines](#feature-guidelines)
- [Documentation](#documentation)
- [Commit \& PR Etiquette](#commit--pr-etiquette)
- [Release Process](#release-process)
- [Security](#security)
- [License](#license)
</details>

## Description

Thanks for your interest in contributing! This document outlines how to propose changes, report issues, and develop locally.

## Code of Conduct

This project adheres to a Code of Conduct. By participating, you agree to uphold it.

- See [CODE_OF_CONDUCT.md](./CODE_OF_CONDUCT.md)

## Ways to Contribute

- **Try the DLL with a game** and [tell about it](https://github.com/qwerty541/d3d9-borderless/issues/new?template=tested_game.yml), whether it works or not. No programming is needed, and this is what helps most
- [Report a bug](https://github.com/qwerty541/d3d9-borderless/issues/new?template=bug_report.yml), with the file `d3d9_borderless.log`
- Implement features (check open issues or propose new ones)
- Improve the documentation

## Development Setup

### Prerequisites

- Rust toolchain (stable) installed via [rustup](https://rustup.rs/)
- Python 3 for the integration test. The standard library is enough
- A nightly rustfmt, for formatting only: `rustup toolchain install nightly --profile minimal --component rustfmt`

The DLL has to be 32-bit, like the games.

On Ubuntu, with a cross-compiler, and Wine for the tests:

```bash
sudo dpkg --add-architecture i386 && sudo apt update
sudo apt install gcc-mingw-w64-i686 wine wine32:i386 xvfb
rustup target add i686-pc-windows-gnu
```

On Windows, with the Visual Studio Build Tools:

```bash
rustup target add i686-pc-windows-msvc
```

### Building

On Linux:

```bash
cargo build --release   # target/i686-pc-windows-gnu/release/d3d9.dll
```

On Windows:

```bash
cargo build --release --target i686-pc-windows-msvc
```

The programs for the graphics card are in `src/shaders/fsr.hlsl`, and their compiled files next to it, so you do not need their compiler to build the DLL. Only if you change them, run this on Windows, with the Windows SDK installed:

```bash
python scripts/compile_shaders.py
```

No Windows? Then open a pull request without the compiled files. The check `Shaders` prints them.

### Trying it in a game

Put `d3d9.dll` into the folder of the program that draws the game, see the [README](./README.md#installation). After every launch `d3d9_borderless.log` in the same folder shows what the DLL has done, and [this page](./docs/log-file.md) explains its lines.

Things worth a look:

- the menu, a video and the game itself;
- clicks in all corners of the picture;
- Alt+Tab, there and back;
- the options for the resolution, if there are any;
- the Steam overlay: open it, close it, move the mouse.

### Testing

The tests open windows and move the cursor. On Linux `xvfb-run` hides that, and the integration test takes care of it by itself.

The unit tests:

```bash
xvfb-run cargo test                         # Linux
cargo test --target i686-pc-windows-msvc    # Windows
```

Some of them try random inputs, with [proptest](https://docs.rs/proptest). If one fails, the simplest input that still fails is in the message. `PROPTEST_CASES=20000 cargo test any_game` looks for longer than usual.

The integration test starts a mock game with the compiled DLL, looks at the desktop and uses the mouse. On Windows the program is called `python`, and the monitor has to be larger than 1280x768:

```bash
python3 scripts/integration_test.py                       # all cases
python3 scripts/integration_test.py "overlay of steam"    # those with these words in the name
python3 scripts/integration_test.py --show                # on Linux: let me see it
```

Both run automatically in CI for every pull request, on two versions of Windows and on Ubuntu with Wine.

Are the tests good enough? [cargo-mutants](https://mutants.rs) changes the code in small ways and runs the unit tests each time. A mutant that survives is a line that no test looks at, or one that makes no difference. CI does this with the lines that a pull request changes and lists the survivors in the summary of the check `mutants`. On your own machine:

```bash
scripts/install_cargo_mutants.sh    # the original leaves unsafe functions alone, and here they are the most interesting ones
git diff origin/master > changes.diff
xvfb-run cargo mutants --in-diff changes.diff
```

On Windows this works in Git Bash, without `xvfb-run` and with `export CARGO_BUILD_TARGET=i686-pc-windows-msvc`.

What the mock game does is written in its arguments, and these read like the log of a real game. So the log is easily turned into a test case, see [Tests](./docs/technical-overview.md#tests) in the technical overview.

### Linting & Formatting

- Formatting: `cargo +nightly fmt --all`. `rustfmt.toml` asks for one `use` per line, and only a nightly rustfmt does that. Stable prints a warning and passes
- Linting: `cargo clippy --workspace --all-targets --all-features -- -D warnings` (on Windows also `--target i686-pc-windows-msvc`)

### Editor

The repository has settings for [VS Code](https://code.visualstudio.com/) and suggests a few extensions. Files are formatted when you save them: Rust with a nightly rustfmt, YAML and JSON with [Prettier](https://prettier.io/) (see `.prettierrc`). Markdown is left alone, because the extensions would make every table as wide as its widest cell.

The editor checks the code for the target in `.cargo/config.toml`. So on Windows it needs one more: `rustup target add i686-pc-windows-gnu`.

## Project Structure

- `src/` — the DLL. The list at the top of [`src/lib.rs`](./src/lib.rs) says what each file is for
- `build.rs` — the version information of the DLL, which Windows shows in the properties of the file
- `src/shaders/` — programs for the graphics card: [FSR 1](https://github.com/GPUOpen-Effects/FidelityFX-FSR) by AMD, rewritten for Direct3D 9, with its own license
- `src/tests/` — unit tests. Those of a module are in the file of the same name, `any_game.rs` is a game that does whatever comes to its mind, and `fake_d3d.rs` stands in for Direct3D
- `tests/mock_game/` — the game of the integration test, with a launcher, a plug-in, an overlay, and an observer that looks at the desktop from outside
- `scripts/integration_test.py` — the integration test
- `scripts/compile_shaders.py` — compiles the [shaders](#building)
- `scripts/install_cargo_mutants.sh` — installs cargo-mutants for [this kind of code](#testing)
- `docs/technical-overview.md` — how everything works and why
- `docs/tested-games.md` — games that somebody has tried
- `docs/log-file.md` — what the lines of the log mean
- `docs/images/` — the pictures of the documents
- `.github/` — CI, the release workflow, Dependabot, the labels of pull requests, the issue forms, and who gets to review a pull request
- `.vscode/` and `.prettierrc` — settings for the [editor](#editor)
- `CLAUDE.md` — guidance for AI agents. The rules in there hold for people, too
- `CHANGELOG.md` — release notes
- `RELEASE.md` — the release checklist

## Feature Guidelines

- The DLL is for any game. If a game needs something special, find out what it does differently from others, and handle that
- Without an option the DLL changes only what it has to. A game in a regular window stays in it
- If something fails, the game has to go on. The last resort is what it would have done without the DLL
- The log should answer the questions that a bug report leaves open
- Think twice before adding a dependency: the DLL runs inside the programs of other people
- Read the matching section of the [technical overview](./docs/technical-overview.md) first. Odd-looking code usually has its reason there

## Documentation

- Keep the [technical overview](./docs/technical-overview.md) in line with the code
- Update the [README](./README.md) when players have to know something new, [tested games](./docs/tested-games.md) when it is about one game, and [the log file](./docs/log-file.md) when there is another line in the log
- Players are not programmers. What they read should begin with what they see, and go on with what they can do about it
- Add an entry under `## Unreleased` in [CHANGELOG.md](./CHANGELOG.md) for everything that players notice
- Keep this guide and [CLAUDE.md](./CLAUDE.md) current when a change touches what they describe

## Commit & PR Etiquette

- Use conventional, descriptive commit messages (e.g., `feat:`, `fix:`, `docs:`)
- Reference issues (e.g., `resolves #123`) when applicable
- Keep PRs focused, and tell in the description which game or which log has led to the change
- Add a test that fails without the change
- Before submitting, ensure locally (see [Testing](#testing) and [Linting \& Formatting](#linting--formatting) for the differences on Windows):
  - `cargo +nightly fmt --all --check`
  - `cargo clippy --workspace --all-targets --all-features -- -D warnings`
  - `cargo test`
  - `python3 scripts/integration_test.py`

## Release Process

To prepare and publish a new release, see:

- [RELEASE.md](./RELEASE.md)

## Security

Please report vulnerabilities via the documented security protocol.

- See [SECURITY.md](./SECURITY.md)

## License

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in the work by you will be dual licensed, without additional terms, under the same terms as the project:

- Apache License, Version 2.0 (see [LICENSE-APACHE](./LICENSE-APACHE))
- MIT License (see [LICENSE-MIT](./LICENSE-MIT))

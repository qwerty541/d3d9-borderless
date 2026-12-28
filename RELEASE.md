## Release checklist

This document is a checklist for the release process of the `d3d9-borderless` project.

- Ensure that the [CHANGELOG.md](./CHANGELOG.md) contains all unreleased changes and adheres to the [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format.
- Ensure that the [README.md](./README.md) contains all the necessary information about the new version, and that the list of [tested games](./docs/tested-games.md) is up to date.
- Define a new version according to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) and update it in the following files:
  - Update the `version` property in [Cargo.toml](./Cargo.toml) to the new version.
  - Rename the `Unreleased` section in [CHANGELOG.md](./CHANGELOG.md) to the new version and current date.
- Rebuild [Cargo.lock](./Cargo.lock) by running `cargo build`.
- Commit changes with message `v<version>` and merge them into `master` after GitHub Actions checks have passed.
- Run the [release](https://github.com/qwerty541/d3d9-borderless/actions/workflows/release.yml) workflow. It builds `d3d9.dll`, runs the integration test on that very file and attaches it to a draft release with the notes from the changelog, together with a copy named `winmm.dll`. If something is wrong with the draft, the workflow can be run again: it replaces the draft.
- Download both files from the draft in the repository's "Releases" section on GitHub and try them in a real game, started by Steam and with its overlay on. The tests know neither of the two. If something is wrong, fix it and run the workflow again, on the branch with the fix.
- Publish the draft.

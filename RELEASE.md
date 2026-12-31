## Release checklist

This document is a checklist for the release process of the `d3d9-borderless` project.

- Ensure that the [CHANGELOG.md](./CHANGELOG.md) contains all unreleased changes and adheres to the [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) format.
- Ensure that the [README.md](./README.md) contains all the necessary information about the new version, and that the list of [tested games](./docs/tested-games.md) is up to date.
- Define a new version according to [Semantic Versioning](https://semver.org/spec/v2.0.0.html) and update it in the following files:
  - Update the `version` property in [Cargo.toml](./Cargo.toml) to the new version.
  - Rename the `Unreleased` section in [CHANGELOG.md](./CHANGELOG.md) to the new version and current date.
- Rebuild [Cargo.lock](./Cargo.lock) by running `cargo build`.
- Commit these changes with message `v<version>` to a new branch `v<version>`, made from `master`, and open a pull request for it.
- When the GitHub Actions checks have passed, run the [release](https://github.com/qwerty541/d3d9-borderless/actions/workflows/release.yml) workflow and choose the branch `v<version>` there: it refuses to work on any other one. It builds `d3d9.dll`, runs the integration test on that very file and attaches it to a draft release with the notes from the changelog, together with a copy named `winmm.dll`. It also makes the [certificate](https://github.com/qwerty541/d3d9-borderless/attestations) that shows where both files come from.
- Download both files from the draft in the repository's "Releases" section on GitHub and try them in a real game, started by Steam and with its overlay on. The tests know neither of the two.
- Upload `d3d9.dll` from the draft to [VirusTotal](https://www.virustotal.com/gui/home/upload). The notes of the draft have a link to the result, which works from then on, and the README promises it to the players. `winmm.dll` is the same file.
  - A few scanners may call it a trojan without knowing it. Such a guess has a name with `ml`, `AI` or `generic` in it, or only a score. If there are more than five, or if several of them agree on a name, do not publish the draft before you know why.
  - If Microsoft is one of them, [send the file there](https://www.microsoft.com/en-us/wdsi/filesubmission) as a software developer, and choose "Incorrectly detected as malware/malicious". Nearly every player has this scanner. VirusTotal has the [contacts of the others](https://docs.virustotal.com/docs/false-positive-contacts).
- If something is wrong, fix it in a pull request to the branch `v<version>`, and run the workflow there again: it replaces the draft. The fix gets to `master` together with the branch.
- Publish the draft. This puts the tag `v<version>` on the commit that the files have been built from.
- Merge the pull request into `master`, and keep the branch.

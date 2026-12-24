# Code signing policy

This policy applies to the Windows programs of EasyRemote (`easyremote.exe`, `easyremoted.exe`, `EasyRemote-Setup.exe`) **once signing has been approved and enabled**; until then the Windows builds are unsigned.

Free code signing provided by [SignPath.io](https://signpath.io), certificate by [SignPath Foundation](https://signpath.org).

* **What is signed:** only binaries built by this project's GitHub Actions workflow (`.github/workflows/build.yml`) from the source code in this repository. Nothing else is signed.
* **Roles:** committers and reviewers: the maintainer of this repository (BuTema); approver of each release signing request: the same person, with two-factor authentication on GitHub and SignPath.
* **Release criteria:** a signing request is approved only for builds of a version tag whose CI run (tests and installer smoke test) passed.
* **Privacy:** EasyRemote does not collect or send any data to its developer or to third parties; see [PRIVACY.md](PRIVACY.md).

# Windows: one installer, and code signing

## What is shipped
`EasyRemote-Setup.exe` is the only Windows file. It is built in CI with [Inno Setup](https://jrsoftware.org/isinfo.php) from `packaging/windows/installer.iss`, installs for the current user (no administrator rights), and:

* puts `easyremote.exe` and `easyremoted.exe` in `%LOCALAPPDATA%\Programs\EasyRemote`, adds an uninstaller (Settings → Apps);
* optionally starts EasyRemote at sign-in (`easyremote autostart on`);
* optionally runs `easyremote network-setup`, which asks Windows for administrator permission **once** (UAC) to open the firewall for the agent on private/domain networks and to enable "wake on magic packet" on the network adapter;
* on the last page shows the pairing window (`easyremoted.exe --pair`);
* removes the programs of the old zip + `install.ps1` install.

CI installs it silently on the Windows runner, runs the programs and uninstalls it (smoke test), so a broken installer fails the build. `easyremote update --apply` downloads the new `EasyRemote-Setup.exe` and runs it with `/VERYSILENT` (the administrator step is skipped on updates).

## Why signing matters
Windows 11 judges every program by its digital signature:

* **SmartScreen** ("Windows protected your PC") warns about unsigned or little-known programs; *More info → Run anyway* gets past it.
* **Smart App Control** (new Windows 11 installs, "Evaluation" or "On" in *Windows Security → App & browser control*) blocks unsigned programs **completely**, with no "run anyway" button. That is the "Windows 11 does not install it" problem. It can only be fixed by signing with a certificate from a trusted authority (a self-signed certificate does not count), or by turning Smart App Control off (it cannot be turned back on without reinstalling Windows). Smart App Control checks each program when it starts, so `easyremote.exe` and `easyremoted.exe` are signed too, not only the installer.

## Getting a certificate (your part)
Since 2023 the private key of a normal code-signing certificate must live on a hardware token or in a cloud HSM, so a plain `.pfx` file in GitHub is no longer something you can buy. Realistic options for a private open-source developer:

1. **SignPath Foundation (free for open source) — recommended.** The certificate belongs to SignPath Foundation; the signing runs on SignPath's servers and CI only asks for it. Requirements: OSI-approved licence (MIT is fine), public repository, the project is maintained and already released, a published code-signing policy, 2-factor authentication for the team, a manual approval for each release. Acceptance is at their discretion. Apply at <https://signpath.org/> ("Apply for free code signing"). The CI is already prepared (below).
2. **Azure Artifact Signing (Trusted Signing), about $10 a month.** Microsoft's service, accepted by SmartScreen and Smart App Control. At the time of writing only organisations in the USA and Canada could register, so it is not available from Ukraine.
3. **A commercial certificate on a token / cloud signing** (for example Certum's open-source certificate, SSL.com, DigiCert). It works, but signing from GitHub Actions needs the provider's cloud-signing tool or a manual signing step on your own machine after each release.

Even with a valid signature, SmartScreen needs some time to build a reputation for a new publisher; Smart App Control accepts a valid signature from the start.

## Turning signing on in CI (SignPath)
1. In SignPath: create an organisation and a project (slug `EasyRemote`), add the trusted build system **GitHub.com** and link it to the project (see <https://docs.signpath.io/trusted-build-systems/github>), and create two **artifact configurations**:

   slug `programs`
   ```xml
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="easyremote.exe"><authenticode-sign/></pe-file>
       <pe-file path="easyremoted.exe"><authenticode-sign/></pe-file>
     </zip-file>
   </artifact-configuration>
   ```
   slug `installer`
   ```xml
   <artifact-configuration xmlns="http://signpath.io/artifact-configuration/v1">
     <zip-file>
       <pe-file path="EasyRemote-Setup.exe"><authenticode-sign/></pe-file>
     </zip-file>
   </artifact-configuration>
   ```
2. Create an API token for a user who may submit to the signing policy (`release-signing`).
3. In the GitHub repository → Settings → Secrets and variables → Actions:
   * secret `SIGNPATH_API_TOKEN`;
   * variables `SIGNPATH_ORGANIZATION_ID`, and optionally `SIGNPATH_PROJECT` (default `EasyRemote`) and `SIGNPATH_POLICY` (default `release-signing`).
4. Push a version tag (`git tag v0.2.0 && git push origin v0.2.0`). The Windows job uploads the unsigned programs, SignPath signs them (you approve the request in the SignPath web page), then the installer is built from the signed programs and signed as well. The release then contains a signed `EasyRemote-Setup.exe`.

SignPath Foundation wants a person to approve every release signing request, so **only tags are signed by default**; ordinary pushes to `main` still publish an unsigned *Latest build*. Setting the repository variable `SIGNPATH_SIGN_ALL=true` signs every build (every push then waits for your approval in SignPath).

Without these settings the workflow simply builds the unsigned installer.

## Code signing policy (needed for the SignPath application)
See `CODE_SIGNING_POLICY.md`; link it from the project's home page once the application is submitted.

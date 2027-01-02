# EasyRemote

Control your PC from your phone: touchpad, arrow keys, volume, mute, play/pause, Esc and the phone's normal keyboard. No cloud, no account, no extra server — the phone talks straight to a tiny agent on the PC over your Wi-Fi.

```
EasyRemote/
├── agent/       PC agent, Rust (Windows + Linux). Two binaries: easyremoted (background) and easyremote (CLI)
├── android/     Phone app, Kotlin + Jetpack Compose
├── packaging/   Packaging (Windows installer script, Linux .deb / Flatpak / install script)
├── PROTOCOL.md  Wire protocol (read this before changing either side)
└── .github/workflows/build.yml   CI: tests + builds for Linux, Windows and Android
```

## How it works

* The agent runs in the background (about 4 MB RAM, no CPU while idle) and advertises itself on the LAN with mDNS.
* The phone finds it automatically and connects over TLS (WebSocket, port 47821).
* **Pair once** with a QR code. The phone then remembers the PC; later connections need nothing from you.
* Trust is a pinned certificate fingerprint plus a per-phone token. Nothing leaves your network, and nobody else on the Wi-Fi can control the PC.
* The phone only holds a connection while the app is on screen. In the background it sends nothing, so it costs no battery.

## Install

**1. Get the builds.** Everything is built by GitHub Actions. Open the repository's **Releases** page → *Latest build*, which has `EasyRemote.apk` (phone), `easyremote.flatpak` (Linux, recommended), `easyremote_<version>_amd64.deb` (Mint / Ubuntu / Debian) `easyremote-linux-x86_64.tar.gz` (other distros) and `EasyRemote-Setup.exe` (Windows).

**2. Linux (Linux Mint and any other distro): Flatpak.** Mint has Flatpak built in. Download `easyremote.flatpak` from the release, then in a terminal:

```
flatpak install --user easyremote.flatpak                       # also fetches the runtime from Flathub
flatpak run io.github.butema.EasyRemote host-setup | sudo sh    # once: lets your user create the virtual mouse/keyboard, opens the firewall if it is on
# log out and in once, then:
flatpak run io.github.butema.EasyRemote autostart on            # starts now and at every login
flatpak run io.github.butema.EasyRemote pair                    # shows the QR code (also in the menu as "EasyRemote – pair phone")
```

Tip: `alias easyremote='flatpak run io.github.butema.EasyRemote'` makes the commands below shorter. To stop the agent: `flatpak kill io.github.butema.EasyRemote`.

*Why the permissions:* the Flatpak asks for network (phone connection), `/dev/uinput` (the virtual input device), permission to write the login-autostart entry, and to run a few fixed host commands (`pactl` for volume; `xclip`/`xsel`/`wl-copy` for the Wayland typing fallback), and the X11 socket for typing through `flatpak-spawn --host`. A Flatpak cannot install the udev rule that gives your user access to `/dev/uinput`, which is what the one-time `host-setup` step does.

*Alternative for Mint / Ubuntu / Debian without Flatpak:* `sudo apt install ./easyremote_0.1.0_amd64.deb`, then `easyremote autostart on` and `easyremote pair` (the package does the host setup itself). The binary is built against glibc 2.35, so it runs on Mint 21.x and 22.x. Other distributions: use the `.tar.gz` and `./install.sh`.

**3. Windows.** Run `EasyRemote-Setup.exe` (one file; no administrator rights needed to install). Next → Install. It installs for your user only (`%LOCALAPPDATA%\Programs\EasyRemote`), starts EasyRemote at sign-in, and on the last page shows the pairing window with the QR code. Keep *"Let phones connect and wake this PC"* ticked: Windows then asks **once** for administrator permission to open the firewall for your home network and to switch on the network card's wake-up feature (see "Waking a sleeping PC" below). Uninstall from *Settings → Apps*; your pairings are kept. If Windows says "protected your PC" (SmartScreen): *More info → Run anyway*; see `docs/WINDOWS_SIGNING.md` for why and for the signing set-up. A PC that had the old zip + `install.ps1` is cleaned up by the installer.

**4. Phone.** Install the APK, tap **+**, **Scan QR code**. Done. (No camera? Choose the manual fields and type the address and the code shown below the QR.)

## Using it

* **Touchpad** (bottom, or right side in landscape): one finger moves, tap = left click, tap-and-hold-and-move = drag, two fingers scroll, two-finger tap = right click. Left / Right buttons below it. **Straight-line assist** (Settings, on by default) smooths out the small sideways wobble of a finger moving in a straight line; turns, curves and slow movement are left alone.
* **Control panel** (directly above the touchpad, the whole group sits at the bottom of the screen for one-handed use): on the left, top row **Esc** (exit-fullscreen icon) and **F** (fullscreen; a tap sends the letter F, which most video players use; **hold it** and F11 is sent too, for browsers and other apps), bottom row **mute** and **Play/Pause**; on the right, top row **volume −** and **volume +** (one step = 5 %), bottom row **rewind** and **fast-forward** (the Left and Right arrow keys, hold to repeat). Mute turns red while the PC is muted, and either volume button unmutes. The current volume is a bar above the volume buttons, and the connection status sits above the left group, level with it; changes made on the PC itself show up on the phone within a couple of seconds. The small **keyboard** button (opens your phone's normal keyboard in any language) sits between the Left and Right click buttons under the touchpad; the click buttons show a mouse with the left or right button filled in. **Settings** also show the version, and the GitHub build can check for updates (manually or automatically); the Google Play build is updated by Play.
* The phone's own volume buttons also control the PC volume while connected (can be turned off in Settings).

## Waking a sleeping PC

When the PC sleeps, nothing on it runs, so the phone cannot connect. The app can wake it with a **Wake-on-LAN** "magic packet": on the PC card (or on the *Can't reach* screen) tap **Wake**; the app sends the packet, then keeps trying to connect for about a minute while the PC starts. Things to know:

* The PC has to tell the phone its network cards' addresses once: update the agent, then connect to the PC once from the phone (on the home Wi-Fi). After that **Wake** appears whenever the PC is not reachable.
* It works **on the home network only**; a magic packet does not travel over Tailscale or the internet.
* **Windows:** the installer's *"Let phones connect and wake this PC"* step (or `easyremote network-setup` any time; it asks for administrator permission) switches on *wake on magic packet* for the network card and prints what each card supports. Also check the BIOS/UEFI: *Wake on LAN* / *Power on by PCI-E* must be enabled, and "ErP / EuP" must be off. A **cable** connection is by far the most reliable; most Wi-Fi cards cannot wake a sleeping PC.
* **Linux:** `sudo ethtool -s <interface> wol g` (find the interface name with `ip link`), plus the BIOS option. To make it permanent use NetworkManager: `nmcli connection modify "<connection>" 802-3-ethernet.wake-on-lan magic`.
* After waking, Windows may show the **sign-in screen**. By default the remote cannot reach it (see "Lock screen and sign-in screen" below).
* If the PC wakes and goes back to sleep or never wakes: in Windows the card's *Power Management* tab should have "Allow this device to wake the computer" and "Only allow a magic packet to wake the computer" ticked; with *Fast Startup* on, wake from a full shutdown (not sleep) often fails.

## Lock screen and sign-in screen (Windows, optional)

Windows draws the lock screen, the sign-in screen (after the PC wakes up) and UAC prompts on a separate, protected desktop that ordinary programs, including EasyRemote, cannot type into. That is why the touchpad and keys do nothing there by default.

For the lock and sign-in screens there is an **optional helper**, off unless you ask for it:

* Tick *"Also control the Windows sign-in / lock screen from the phone"* in the installer, or run `easyremote secure-setup on` (asks for administrator permission). Turn it off with `easyremote secure-setup off`; `easyremote status` shows whether it runs.
* It installs a small copy of the program to `C:\ProgramData\EasyRemote\secure` (only administrators and the system can change that folder) and a Windows scheduled task, `EasyRemoteSecure`, that runs it as SYSTEM from boot. While the PC shows the lock or sign-in screen, the agent hands your touchpad, key and **text** input to it, so you can move the pointer, press keys and type the password.
* What it will **not** do: it ignores input on your normal desktop (the agent does that with your own rights), and it ignores input while a **UAC** prompt ("Do you want to allow this app to make changes?") is open, so a program on the PC cannot use it to approve its own elevation. Only a program that knows the secret in your profile folder (`%APPDATA%\EasyRemote\secure.token`) and runs on this PC (it listens on 127.0.0.1 only) can talk to it. Updates by the app keep your choice; run `easyremote secure-setup on` again to refresh the helper's copy after an update.
* Honest limits: typing the password over a phone remote is a convenience with a risk (anyone who has a paired phone can sign in as you); Windows Hello PIN / password boxes work, but a few secure credential screens may still refuse injected input. Only Windows is supported.

## Remote access (from any network)

At home everything works over Wi-Fi with nothing extra. To control the PC from **another network** (mobile data, a trip) use [Tailscale](https://tailscale.com), a separate free VPN app with its own account (not part of EasyRemote; the free personal plan is enough):

1. Install Tailscale on the PC and on the phone and sign in to **the same account** on both.
2. On the PC run `easyremote status`: it shows a `Tailscale:` address (100.x.x.x). `easyremote pair` also prints a Tailscale link for the browser remote.
3. Open the PC once from the phone **on the home Wi-Fi**. The PC tells the phone all its addresses, and from then on the app tries the home address first and the Tailscale one when you are away. PCs paired earlier need no re-pairing.

Details: the phone keeps several addresses per PC and tries the last working one first, home-network addresses before others, with a short timeout, so nothing slows down at home. Security is unchanged: the certificate is checked on every connection, whatever the address. Windows may ask to allow the agent on the Tailscale network the first time.

**Google Play build:** addresses outside the local network (Tailscale `100.x`, `*.ts.net`, any public address) need the monthly **Remote access** subscription (Settings shows the price). The first PC and everything on the home network stay free. **GitHub/APK build:** everything is free, no subscription.

**Names:** rename a PC in the phone app (⋮ on the PC card → Rename) or on the PC (`easyremote rename <name>`, or the tray menu on Windows); the other side picks the new name up the next time the phone connects. The phone's own name (what the PC lists under *Paired phones*) is changed in the app's Settings → *This phone's name*, or on the PC with `easyremote rename-phone` / the tray menu.

**Windows tray icon:** `easyremoted.exe` shows a small icon next to the clock (blue = running, green = a phone is connected). When a new phone is paired the tray shows a message with its name, so an unexpected pairing does not go unnoticed. Click it for the menu: status, **Pair a phone…** (a window with the QR code), **Paired phones** (revoke one or all), **Start with Windows**, **Check for updates…**, **Check for updates automatically**, open the log / settings folder, **Quit**. *Check for updates…* always answers; if a newer build exists a window asks whether to install it, shows a progress bar while the installer downloads, then installs it silently and restarts the agent. The agent also looks once a day by itself (a minute after it starts, then every 24 hours; untick *Check for updates automatically* to stop that) and only speaks up when there is something new. Upgrades by hand: run the new `EasyRemote-Setup.exe` (or `easyremote update --apply`).

**Updating the agent:** run `easyremote update` to see whether a newer build exists, then `easyremote update --apply` to install it (Flatpak: `flatpak run io.github.butema.EasyRemote update --apply`). It looks at the *Latest build* release on GitHub, downloads the file that matches how you installed (Flatpak bundle, `.deb` via `dpkg` which asks for your password, the portable tar.gz, whose two programs are replaced in place, or on Windows the new `EasyRemote-Setup.exe`, run silently in the background), checks the download against the checksum GitHub publishes, and restarts the agent. It needs `curl` (present on Linux Mint and Windows 10+). By hand it is: install the new package or Flatpak over the old one, then run `easyremote autostart on` (an agent that finds itself replaced on disk also restarts itself the next time a phone connects). `easyremote status` shows the build you have.

## Agent commands

```
easyremote pair                 show a pairing QR code (valid 5 min, one phone)
easyremote devices              list paired phones
easyremote rename <name>        give this PC a new name
easyremote rename-phone <id|name> <new name>   rename a paired phone
easyremote revoke <id|name|all> remove a phone
easyremote status               name, address, certificate fingerprint
easyremote autostart on|off     start at login
easyremote update [--apply]     check for a newer build; --apply installs it and restarts the agent
easyremote audio-debug          (Linux) what the audio system reports, for volume / mute problems
easyremote host-setup           (Linux) print the one-time setup script: easyremote host-setup | sudo sh
easyremoted --mock              run without touching the PC (prints events; for testing)
```

State lives in `%APPDATA%\EasyRemote` or `~/.config/EasyRemote` (certificate, paired devices as token hashes, `agent.log`).

## Build it yourself

```
cd agent   && cargo test && cargo build --release
cd android && ./gradlew testDirectDebugUnitTest assembleDirectDebug    # JDK 17, Android SDK 36
```

## Status and known limits

* The agent's protocol, pairing and security logic is covered by automated tests (unit + end-to-end over real TLS/WebSocket, run on Linux).
* **Not yet run on real hardware:** Windows input injection and volume (Core Audio), Linux `/dev/uinput` injection (including on Mint), the Flatpak itself, and the whole Android app. They were written against the platform APIs and are compiled by CI, but the first real-device run may need small fixes. The shared protocol/pairing vectors are asserted on both the Rust and the Kotlin side.
* Linux typing on X11 (Mint/Cinnamon, most desktops) sends real Unicode characters through the XTEST extension, so any language works and the layout active on the PC does not matter. On a pure Wayland session this is not available; the agent then falls back to US-layout key presses for ASCII and clipboard paste (Ctrl+V; needs `wl-clipboard`) for the rest, and the PC's layout matters. Windows types every character directly.
* The QR scanner uses Google Play services' code scanner; without Play services use the manual entry.
* The release APK is signed with your own key when the `EASYREMOTE_KEYSTORE_B64`, `EASYREMOTE_KEYSTORE_PASSWORD`, `EASYREMOTE_KEY_ALIAS` and `EASYREMOTE_KEY_PASSWORD` repository secrets exist (see README "Signing"); otherwise with the debug key.
* Only IPv4 addresses are used. Guest Wi-Fi or "client isolation" networks block phone-to-PC traffic by design.

## Signing the APK with your own key

Android only requires that an APK is signed, and updates only install over an app signed with the *same* key. Make the key once and keep it safe (if you lose it, users must uninstall and reinstall):

```
keytool -genkeypair -v -keystore easyremote.jks -alias easyremote -keyalg RSA -keysize 4096 -validity 36500
base64 -w0 easyremote.jks      # copy the output
```

Then in the GitHub repo: Settings → Secrets and variables → Actions → New repository secret:
`EASYREMOTE_KEYSTORE_B64` (the base64 text), `EASYREMOTE_KEYSTORE_PASSWORD`, `EASYREMOTE_KEY_ALIAS` (`easyremote`), `EASYREMOTE_KEY_PASSWORD`. The next build signs `EasyRemote.apk` with it. Never commit the `.jks` file. `EasyRemote-debug.apk` always uses the debug key.

* **Player card.** While connected, the app behaves like a music player for the system: a media session with a cover, previous/play-pause/next (Left arrow, play/pause, Right arrow) and custom buttons (volume −/+ and mute, or mute and disconnect when the phone's volume keys control the PC). It appears in the notification shade, on the lock screen and in the quick-settings media area. To be recognised as a real player, it plays an inaudible looping sound (no audio focus, so your music is never interrupted); that is why the foreground service also declares the media-playback type.

* **Keyboard troubleshooting (Linux).** `easyremote type-test` types a test line into the window that has focus after 4 seconds, on the PC itself, without the phone. The agent log (`~/.config/EasyRemote/agent.log`, or the terminal when run with `easyremote run`) says whether typing goes through X11 ("typing through X11: N spare keycodes") or fell back to key presses and the clipboard ("X11 typer unavailable ...").

* **Browser remote (iPhone, or any phone without the app).** The agent also answers a normal HTTPS request on its port with a small web remote, so no app is needed. `easyremote pair` prints a link such as `https://192.168.1.5:47821/#ABCD-EFGH-IJKL-MNOP`: open it in Safari on the same Wi-Fi, accept the certificate warning once (the certificate is the PC's own; *Show Details* → *visit this website*), and the phone is paired; the code in the link is never sent over the network and is removed from the address bar. After that, opening `https://<PC>:47821/` reconnects by itself, and *Share → Add to Home Screen* gives a full-screen icon. It has the touchpad (tap = click, two-finger tap = right click, two-finger drag = scroll, tap-and-hold = drag), Left/Right, volume bar, volume, mute, play/pause, rewind/forward, Esc, F and the phone keyboard (any language). Limits: a browser cannot find the PC by itself (use the link, or `https://<hostname>.local:47821/` if the address changes), the connection pauses when the screen locks or you switch apps, there is no notification player and no hardware volume keys, and the pairing lives in the browser's storage under the address you used (a different address means pairing again). The pairing code is checked against the certificate fingerprint embedded in the page, which protects against casual eavesdroppers on the Wi-Fi but, unlike the app's QR pairing, not against an attacker who is already in the middle of your traffic.

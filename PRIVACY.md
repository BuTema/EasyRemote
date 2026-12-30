# EasyRemote privacy policy

_Last updated: 2026-12-30_

EasyRemote lets you control your own computer from your phone over your local network.

**We collect nothing.** The app has no account, no analytics, no advertising and no crash-reporting service, and it sends no data to the developer or to any third party. There is no EasyRemote server.

**What the app stores, on your phone only:** the paired computers (name, address, certificate fingerprint and a pairing token) and your settings. You can remove a computer in the app, and uninstalling the app deletes everything.

**What the app sends:** touchpad movements, key presses, volume and media commands, directly from your phone to the EasyRemote agent on your own computer, over an encrypted (TLS) connection on your Wi-Fi. The connection only works with a computer you paired with.

**Remote access (optional):** if you install Tailscale (a separate app with its own account and privacy policy) you can also reach your computer from other networks. EasyRemote still only talks directly to your computer, over the same encrypted connection; the data does not pass through any EasyRemote server. The app stores the extra addresses of your computer (home network and Tailscale) on your phone. In the Google Play version, extra computers and the remote-access subscription are bought through Google Play; Google handles payments and the developer receives no payment details from you.

**Update checks (GitHub build only):** the Windows agent can ask GitHub (api.github.com) once a day whether a newer build exists and, only if you agree, download it from GitHub. Nothing about you or your computer is sent beyond what any web request contains (your IP address); untick *Check for updates automatically* in the tray menu to turn the daily check off. The Android app of the GitHub build does the same when you use its update check; the Google Play build never does.

**Permissions:** Internet and network state (to reach your computer on the local network), and wake lock (to keep Wi-Fi in low-latency mode while the remote screen is open, so the pointer moves smoothly; it is released when you leave the screen). The QR scanner is provided by Google Play services and the app itself does not access the camera or any photos.

**Contact:** open an issue at https://github.com/BuTema/EasyRemote/issues

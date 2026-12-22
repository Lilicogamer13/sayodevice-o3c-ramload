# O3C v2 RAM loader: web and Android

Port of the payload upload in Lilicogamer13/sayodevice-o3c-ramload (MIT, see LICENSE).
Needs the patched firmware from that repo, flashed once. `--firmware` diff mode and flashing are not ported.

**Web:** open `index.html` or `https://lilicogamer13.github.io/sayodevice-o3c-ramload/` in desktop Chrome or Edge. If Connect fails from a local file, run `python3 -m http.server` and open http://localhost:8000.
On Linux, add the udev rule from the original repo's tools/README.md.

**Android:** push this folder to a GitHub repo; Actions builds it; download the `apk` artifact.
Or open `android/` in Android Studio. Connect the pad with a USB OTG cable.

The Android page is `android/app/src/main/assets/index.html`, the same file as `index.html`.

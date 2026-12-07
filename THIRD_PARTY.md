# Third-party software

Screen Copy itself is licensed under the MIT license (see `LICENSE`). It does not
implement screen mirroring itself; it starts the following programs as separate
processes. They are downloaded at build time from their official release,
verified against the SHA-256 values in `src-tauri/binaries.lock.json` and shipped
unmodified inside the installer.

| Component                                                       | Version              | License            | Source                                                      |
| --------------------------------------------------------------- | -------------------- | ------------------ | ----------------------------------------------------------- |
| scrcpy (incl. `scrcpy-server`)                                  | 5.0.1                | Apache License 2.0 | https://github.com/Genymobile/scrcpy                        |
| adb (Android SDK Platform-Tools, bundled in the scrcpy release) | 37.0.1               | Apache License 2.0 | https://developer.android.com/tools/releases/platform-tools |
| FFmpeg libraries (Windows release of scrcpy)                    | as bundled by scrcpy | LGPL 2.1+          | https://ffmpeg.org                                          |
| SDL3 (Windows release of scrcpy)                                | as bundled by scrcpy | zlib               | https://libsdl.org                                          |
| libusb (Windows release of scrcpy)                              | as bundled by scrcpy | LGPL 2.1+          | https://libusb.info                                         |

The scrcpy license text is shipped next to the binaries (`LICENSE` / `LICENSE.txt`
from the release archive).

Rust and npm dependencies are listed with their licenses in the CycloneDX SBOMs
(`sbom-rust.json`, `sbom-npm.json`) attached to every release build. Allowed
licenses are enforced by `cargo deny` (`src-tauri/deny.toml`).

"Android" is a trademark of Google LLC. This project is not affiliated with
Genymobile, Google or Nothing Technology.

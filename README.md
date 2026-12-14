# Screen Copy

Sichere Desktop-App (Windows + Linux) zum Spiegeln und Steuern eines Android-Handys.
Sie ist eine komfortable Oberfläche um [scrcpy](https://github.com/Genymobile/scrcpy)
und adb, gebaut mit Tauri 2 (Rust) und React/TypeScript. Keine Cloud, keine Telemetrie,
keine automatischen Updates.

> Status: funktionsvollständig (MVP), in Erprobung. Sicherheitsmodell: [SECURITY.md](SECURITY.md).

## Installation (Release-Build)

1. Lade das Artefakt aus der CI (GitHub Actions → „Release build“) herunter.
2. Prüfe die Prüfsumme gegen `SHA256SUMS.txt`:
   - Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`
   - Windows (PowerShell): `Get-FileHash .\Screen*.msi -Algorithm SHA256`
3. Installiere `.deb` / `.AppImage` (Linux) bzw. `.msi` / `-setup.exe` (Windows).

scrcpy und adb sind im Installer enthalten und werden bei jedem Start per SHA-256 geprüft.
Fehlen sie (z. B. ein eigener Build ohne `binaries:fetch`), bietet die App an, adb (ab 31) und
scrcpy (ab 2.4) aus dem Systempfad zu verwenden – erst nach ausdrücklicher Bestätigung von Pfad
und Prüfsumme.

Gespeicherte Daten:

- Einstellungen und Profile: `settings.json` im Konfigurationsordner
  (`~/.config/dev.screencopy.app/` bzw. `%APPDATA%\dev.screencopy.app\`), ohne sensible Daten.
- Protokoll (`audit.log`, ohne IPs und Seriennummern, rotiert bei 1 MB): Log-Ordner der App
  (Linux `~/.local/share/dev.screencopy.app/logs/`, Windows `%LOCALAPPDATA%\\dev.screencopy.app\\logs\\`).
- Zuletzt verwendete WLAN-Geräte: nur im Schlüsselbund des Betriebssystems (Linux: Secret
  Service, z. B. GNOME Keyring/KWallet/KeePassXC; Windows: Anmeldeinformationsverwaltung).
  Ohne Schlüsselbund wird nichts davon gespeichert.

## Erste Schritte

Die Seite „Handy einrichten“ in der App erklärt Schritt für Schritt: Entwickleroptionen, USB-Debugging,
Kabelloses Debugging mit Kopplung, USB-Zugriff (Linux: udev-Regeln, Windows: Treiber) und
Alternativen ohne gemeinsames WLAN (USB-Kabel oder Hotspot des Computers; Bluetooth ist mit adb
nicht möglich). „Diagnose“ prüft, ob alles bereit ist, und nennt bei Problemen den nächsten Schritt.

## Bedienung wie aus einem Guss

- Startseite „Spiegeln“: Handy anstecken, ein Klick auf „Spiegeln starten“. Weitere Optionen sind eingeklappt.
- Im Tray (Linux: oberster Menüpunkt „Verbinden und spiegeln“, Windows: auch Linksklick aufs Symbol) oder per Tastenkürzel.
- Optional: im Tray starten und beim Start automatisch spiegeln (nur bereits verbundene Handys, nie per WLAN).
- Die Zwischenablage wird **nicht** automatisch abgeglichen (einschaltbar). Text einfügen: Alt+Shift+V.
- Handy-Tasten im Fenster: Alt+B Zurück, Alt+H Home, Alt+S Übersicht (Übersicht in der App).

## Entwicklung

Voraussetzungen:

- Node.js 22, Rust (stable, ≥ 1.92)
- Linux: `libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libdbus-1-dev`
- Windows: Microsoft C++ Build Tools und WebView2 (in Windows 11 enthalten)

```bash
npm ci
npm run binaries:fetch   # lädt scrcpy/adb und prüft SHA-256 gegen src-tauri/binaries.lock.json
npm run tauri dev
```

### Prüfungen (wie in der CI)

```bash
npm run format:check && npm run lint && npm run typecheck && npm test
cd src-tauri && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
npm audit && cargo audit && cargo deny check   # cargo-audit / cargo-deny vorher installieren
```

### Release-Build

```bash
npm run binaries:fetch
npm run tauri build
```

Ergebnis unter `src-tauri/target/release/bundle/`.

### scrcpy-Version aktualisieren

1. Neue Version und Archiv-SHA-256 aus der offiziellen Doku des Tags übernehmen
   (`doc/windows.md`, `doc/linux.md`) und in `src-tauri/binaries.lock.json` eintragen,
   `files` leeren.
2. `node scripts/fetch-binaries.mjs --update-lock` und
   `node scripts/fetch-binaries.mjs --platform windows-x86_64 --update-lock`
   (unter Linux wird dafür `bsdtar` benötigt).
3. Diff prüfen und committen.

## Projektstruktur

```
src/                 React-UI (keine Prozess- oder Dateizugriffe)
src-tauri/src/       Rust-Backend
  domain/            reine Logik: Parser, Validierung, Argument-Builder, State Machine
  exec/              Prozessausführung hinter einem Trait (echt + Fake für Tests)
  platform/          OS-spezifisches (Pfade, .exe, udev-Hinweise)
  infra/             Konfiguration, Keystore, Audit-Log, Binary-Prüfung
  app/               Tauri-Commands, Tray, Hotkey, Timer
scripts/             Build-Hilfen (fetch-binaries)
docs/TESTING.md      manueller Testplan mit echtem Gerät
```

## Lizenz

MIT, siehe [LICENSE](LICENSE). Drittsoftware: [THIRD_PARTY.md](THIRD_PARTY.md).

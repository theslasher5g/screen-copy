# Sicherheit und Bedrohungsmodell

Leitprinzip: **Zero Trust**. Das Netzwerk, Eingaben, Konfigurationsdateien und die
heruntergeladenen Binaries gelten als nicht vertrauenswürdig, bis sie geprüft sind.

Dieses Dokument wird mit jedem Umsetzungsschritt ergänzt. Abschnitte mit „(geplant)“
sind noch nicht umgesetzt.

## Schwachstellen melden

Bitte keine öffentlichen Issues für Sicherheitslücken. Nutze GitHub „Private
vulnerability reporting“ in diesem Repository.

## 1. Schutzgüter

- Vollzugriff auf das Handy: adb hat Shell-Rechte, scrcpy sieht und steuert den Bildschirm.
- Gespeicherte Gerätedaten (Name, IP, Port).
- Der adb-Schlüssel des Laptops (`~/.android/adbkey`), mit dem das Handy dem Laptop vertraut.
- Integrität der ausgeführten Programme (scrcpy, adb).

## 2. Annahmen

- Der Benutzer-Account auf dem Laptop und das Betriebssystem sind vertrauenswürdig.
- Das Handy gehört dem Benutzer und wird von ihm entsperrt und bedient.
- Das (W)LAN ist **nicht** vertrauenswürdig.
- GitHub (Hosting der scrcpy-Releases) kann kompromittiert sein; deshalb gilt das Hash-Pinning.

## 3. Angreifer

| Angreifer                                  | Fähigkeiten                                                                                  |
| ------------------------------------------ | -------------------------------------------------------------------------------------------- |
| A1: Gerät im selben WLAN                   | mithören, Ports scannen, sich als Handy ausgeben, Verbindungen zu offenen adb-Ports aufbauen |
| A2: manipulierte Lieferkette               | veränderte scrcpy-/adb-Downloads, bösartige npm-/crates-Pakete                               |
| A3: bösartige Eingaben                     | präparierte Seriennummern/Gerätenamen aus `adb devices`, manipulierte Konfigurationsdatei    |
| A4: lokale Schadsoftware ohne Admin-Rechte | liest Dateien des Benutzers (Logs, Config)                                                   |
| A5: Inhalte im Webview                     | Versuch, über eingeschleuste Inhalte Prozesse zu starten                                     |

## 4. Schutzmaßnahmen und Begründung

### Netzwerk (A1)

- **Nur USB oder Wireless Debugging mit Pairing.** Wireless Debugging (Android 11+) nutzt
  TLS mit gegenseitiger Authentisierung nach dem Pairing-Code. `adb tcpip` öffnet dagegen
  einen unverschlüsselten, unauthentifizierten Port am Handy. Die App bietet dafür keine
  Funktion an und der Argument-Builder kann das Kommando nicht erzeugen.
- **adb-Server nur auf localhost.** Die App startet den Server nie mit `-a` und setzt
  `ADB_SERVER_SOCKET=tcp:localhost:5037`, damit er nicht im LAN lauscht (geprüft: der Server
  lauscht auf `127.0.0.1:5037`).
- **Nur lokale Netze.** Für WLAN-Kopplung und -Verbindung akzeptiert die App nur private
  Adressen (RFC 1918, Link-Local, CGNAT 100.64/10, IPv6 ULA/fe80) und Ports ≥ 1024. Damit
  kann ein untergeschobener Wert (z. B. aus der Zwischenablage) adb nicht dazu bringen, eine
  Verbindung ins Internet aufzubauen.
- **Pairing-Code nie in der Kommandozeile.** `adb pair` bekommt den Code über stdin, nicht als
  Argument. Kommandozeilen sind für andere lokale Prozesse sichtbar (`ps`, Task-Manager).
  Der Code liegt im Speicher in `Zeroizing`-Puffern, wird nach Gebrauch überschrieben, nie
  gespeichert und im Formular sofort geleert.
- **mDNS-Ankündigungen sind nicht vertrauenswürdig.** Jedes Gerät im WLAN kann einen
  Wireless-Debugging-Dienst ankündigen. Das ist unkritisch, weil adb beim Verbinden per TLS
  prüft, dass die Gegenstelle der gekoppelte Schlüssel ist; ein Fremdgerät kann sich also
  nicht als gekoppeltes Handy ausgeben. Koppeln mit einem Fremdgerät setzt den Code voraus,
  den nur das Handy anzeigt. Die UI zeigt gefundene Dienste nur mit maskierter Adresse und
  opaker ID an; die echte Adresse bleibt im Backend.
- **Wiederverbindung begrenzt:** höchstens 5 Versuche mit Backoff (1, 2, 4, 8, 16 s), nur zu
  Zielen, mit denen sich der Benutzer in dieser Sitzung selbst verbunden hat.
- **WLAN-Verbindungen werden beim Beenden getrennt** (`adb disconnect`), damit keine
  adb-Verbindung zum Handy über das Ende der App hinaus offen bleibt.
- Die Liste der zuletzt verwendeten Geräte liegt im OS-Keystore (siehe „Daten im
  Ruhezustand“).
- Die App selbst öffnet keine Ports und macht keine Netzwerkzugriffe (keine Updates, keine
  Telemetrie). Netzwerkverkehr entsteht nur durch adb zum Handy.

### Prozessausführung (A3, A5)

- **Kein `tauri-plugin-shell`.** Das Frontend kann keine Programme starten. Nur Rust-Code
  startet adb/scrcpy über `std::process::Command` mit einem **Argument-Array**, nie über
  eine Shell. Damit sind Shell-Injection und Argument-Verkettung ausgeschlossen.
- Die „festen Argument-Muster“ sind als Rust-Typen umgesetzt (Newtypes für Seriennummer,
  IP, Port, Pairing-Code; Enums für Optionen). Ungültige Werte lassen sich gar nicht erst
  konstruieren. Das ist strenger und testbarer als Regex-Scopes in Capability-Dateien.
- Alle Eingaben werden im Backend erneut validiert, auch wenn die UI schon prüft.
- Werte aus adb-Ausgaben (Gerätename, Seriennummer) werden vor der Weiterverwendung geprüft:
  Seriennummern nur `[A-Za-z0-9._:[]-]`, max. 128 Zeichen, nie mit `-` am Anfang (kann nicht
  als Option missverstanden werden). Unbekannte Zeilen werden verworfen.
- **Opake Geräte-IDs.** Die UI bekommt keine Seriennummern, sondern eine ID
  (HMAC-SHA-256 der Seriennummer mit einem zufälligen Schlüssel pro App-Start) und eine
  maskierte Kennung (`•••D4E5`, `•••(ip)`). Befehle aus der UI nennen nur diese ID; das
  Backend löst sie gegen die selbst geparste Geräteliste auf. Beliebige Strings aus dem
  Webview erreichen adb so nie.
- **Bereinigte Umgebung für Kindprozesse.** adb/scrcpy laufen mit `env_clear()` und einer
  festen Positivliste (z. B. `HOME`, `DISPLAY`, `XDG_RUNTIME_DIR`). `PATH` wird auf den
  Binaries-Ordner und Systemordner gesetzt, `ADB` zeigt auf das geprüfte adb. Variablen wie
  `ADB_VENDOR_KEYS`, `ANDROID_ADB_SERVER_ADDRESS` oder `LD_PRELOAD` werden nicht vererbt.
  Jeder Aufruf hat ein hartes Timeout; danach wird der Prozess beendet und eingesammelt
  (kein Zombie). Die Ausgabe wird auf 1 MB begrenzt.
- **scrcpy-Argumente** entstehen ausschließlich im Argument-Builder
  (`domain/scrcpy_args.rs`) aus einem streng typisierten Optionsobjekt: unbekannte
  JSON-Felder werden abgelehnt (`deny_unknown_fields`), Zahlen haben feste Bereiche
  (Auflösung 240–4096, Bitrate 500–100 000 kbit/s, FPS 5–144), Eingabemodi sind ein Enum
  (`sdk`/`uhid`, kein `aoa`). Ein Test stellt sicher, dass `--tcpip`, `--otg`, `--record` &
  Co. nie erzeugt werden. Der Fenstertitel enthält nur einen bereinigten Modellnamen.

### Prozess-Lebenszyklus

- Jede scrcpy-Sitzung wird explizit gestartet und vom Supervisor (alle 250 ms) überwacht.
  Beim Stoppen bekommt scrcpy zuerst SIGTERM (Linux) und 3 s Zeit, um sauber zu beenden
  (stellt den Bildschirmzustand am Handy wieder her), danach `kill`. Der Prozess wird
  immer eingesammelt (kein Zombie); auch das Verwerfen eines Handles beendet ihn.
- **Absturz der App:** Unter Linux setzt jeder Kindprozess `PR_SET_PDEATHSIG=SIGTERM`; alle
  Kindprozesse werden von einem langlebigen Thread gestartet, weil das Signal an den
  startenden _Thread_ gebunden ist. Unter Windows hängen alle Kindprozesse in einem Job
  Object mit `KILL_ON_JOB_CLOSE`. So läuft scrcpy nie verwaist weiter. Getestet: Stirbt der
  startende Thread, endet der Kindprozess.
- **Einzige `unsafe`-Stelle:** `pre_exec` in `src-tauri/src/platform/linux.rs`. Die Closure
  ruft nur async-signal-sichere Syscalls (`prctl`, `getppid`) über `rustix` auf. Der Rest des
  Crates ist `unsafe`-frei (`unsafe_code = "deny"`, lokal begründet erlaubt).
- Beim Beenden der App werden alle Sitzungen gestoppt.
- Fehlertexte von adb und scrcpy werden vor der Anzeige bereinigt: IPv4/IPv6-Adressen (auch mit Port
  oder `tcp:`-Präfix), mDNS-Namen und 6-stellige Codes werden zu `[redacted]`. `Debug` von
  `Serial` gibt nur die maskierte Form aus.

### Lieferkette (A2)

- **Pinning von scrcpy 5.0.1 inkl. adb 37.0.1.** `src-tauri/binaries.lock.json` enthält den
  Archiv-Hash (aus der offiziellen scrcpy-Doku des Tags) und den Hash jeder einzelnen Datei.
  `scripts/fetch-binaries.mjs` bricht bei jeder Abweichung ab, lehnt Archiv-Einträge mit
  `..`, absoluten Pfaden oder Symlinks ab und lädt nur von einer festen URL.
- Die App prüft die Hashes **bei jedem Start**, nicht nur beim ersten: Das kostet
  Millisekunden und erkennt auch spätere Manipulation. Die erwarteten Hashes werden beim
  Kompilieren aus `binaries.lock.json` in das Programm eingebettet, also nicht zur Laufzeit von
  der Platte gelesen. Pfade werden kanonisiert und müssen im Binaries-Ordner liegen (keine
  Symlinks, kein `..`). Bei Abweichung startet die App kein externes Programm.
- **Binaries aus dem PATH (Variante b)** werden nur angeboten, wenn _keine_ mitgelieferten
  Binaries vorhanden sind. Sind mitgelieferte Dateien verändert oder unvollständig, fällt
  die App **nicht** stillschweigend auf PATH zurück, sondern verlangt eine Neuinstallation.
  - Gesucht wird nur in absoluten PATH-Einträgen (kein `.`). Dateien werden kanonisiert;
    unter Linux werden Dateien und Ordner abgelehnt, die für andere Benutzer beschreibbar
    sind.
  - Die App zeigt Pfad und SHA-256 beider Programme mit einer Warnung an. **Vor der
    Bestätigung wird nichts davon ausgeführt.** Die UI schickt die angezeigten Hashes
    zurück, das Backend hasht die Dateien erneut und vertraut nur, wenn alles übereinstimmt
    (Schutz gegen Austausch zwischen Anzeige und Klick).
  - Erst danach Versionsprüfung: adb (Platform-Tools) ab 31 (Pairing, mDNS) und scrcpy ab
    2.4 (UHID). Zu alte Programme werden abgelehnt.
  - Gespeichert werden Pfad und Hash in `settings.json`. Bei jedem Start wird neu gehasht;
    ändert sich eine Datei (z. B. durch ein Update), fragt die App erneut. Die Bestätigung
    lässt sich in den Einstellungen widerrufen.
- Lockfiles (`package-lock.json`, `Cargo.lock`) sind eingecheckt; Versionen sind exakt
  gepinnt. CI prüft mit `npm audit`, `cargo audit` und `cargo deny` (Advisories, Lizenzen,
  Quellen nur crates.io). GitHub Actions sind auf Commit-SHAs gepinnt, der Token hat nur
  Leserechte. Jedes Release enthält CycloneDX-SBOMs und `SHA256SUMS.txt`.

### Webview (A5)

- Strenge CSP: nur `'self'`, keine Inline-Skripte, keine Remote-Inhalte, `object-src 'none'`,
  `frame-ancestors 'none'`. Keine Remote-URLs in der App.
- Minimale Capabilities (`src-tauri/capabilities/main.json`): nur Event-Listen. Keine fs-,
  http-, shell- oder opener-Plugins. Das Global-Shortcut-Plugin ist nur aus Rust nutzbar.
- `freezePrototype` aktiv, `withGlobalTauri` aus, DevTools nur in Debug-Builds (Tauri-Feature
  `devtools` ist nicht aktiviert).
- ESLint verbietet `eval`, `new Function` und `dangerouslySetInnerHTML`. Übersetzungen werden
  als Text gerendert, nie als HTML.

### Daten im Ruhezustand (A4)

- **Einstellungen** (`settings.json` im App-Konfigurationsordner, z. B.
  `~/.config/dev.screencopy.app/` bzw. `%APPDATA%\dev.screencopy.app\`) enthalten nur
  Sprache, Spiegel-Optionen, Profile und ggf. die PATH-Bestätigung (Pfad + Hash). Keine IPs,
  Seriennummern oder Pairing-Daten. Schreiben ist atomar (temporäre Datei + Umbenennen);
  unter Linux Ordner `0700`, Datei `0600`.
  - Die Datei ist versioniert (`version`) und wird über eine Kette von
    Migrationsschritten auf das aktuelle Format gebracht.
  - Beim Laden wird jedes Feld einzeln validiert (gleiche Regeln wie bei Eingaben aus der
    UI). Ein ungültiges Feld fällt auf den Standard zurück, statt die ganze Datei zu
    verwerfen. Gemeldet wird nur der Feldname, nie der Wert.
  - Eine kaputte Datei (kein JSON, > 256 KB, keine Version) wird beiseitegelegt
    (`settings.corrupt-<zeit>.json`), nicht überschrieben.
  - Eine Datei einer **neueren** App-Version wird nie überschrieben (Änderungen gelten dann
    nur bis zum Beenden).
- **Gespeicherte Geräte** (Anzeigename, letzte Adresse `IP:Port` bzw. mDNS-Name,
  mDNS-Instanzname, Zeitpunkt) liegen im OS-Keystore: Windows Credential Manager bzw.
  Linux Secret Service (GNOME Keyring, KWallet, KeePassXC). Unter Linux läuft die
  Verbindung zum Secret Service über eine verschlüsselte Sitzung (Diffie-Hellman), Einträge
  liegen in der Standard-Sammlung (nicht in der flüchtigen „session“-Sammlung).
  - Auch Daten aus dem Keystore werden beim Laden wie Benutzereingaben validiert
    (lokale IP, gültige Seriennummer und GUID, Namenslänge). Ungültige Einträge werden
    verworfen.
  - Der Eintrag bleibt unter 2400 Byte (Windows-Grenze 2560); notfalls werden die ältesten
    Geräte weggelassen.
- **Kein Keystore verfügbar** (kein Dienst, gesperrt, Zugriff verweigert): Es wird nichts
  Sensibles gespeichert, die Liste lebt nur im Arbeitsspeicher. Einstellungen und
  WLAN-Seite sagen das dem Benutzer und nennen die Abhilfe. Der Keystore wird in einem
  eigenen Thread geöffnet, damit ein Entsperr-Dialog die App nicht blockiert.
- Pairing-Codes werden nie gespeichert (Einmal-Codes).
- Für das Audit-Log wird beim ersten Start ein zufälliger 32-Byte-Schlüssel im Keystore
  angelegt (siehe unten). Das Audit-Log enthält nur Ereignis, Zeitpunkt und eine pseudonyme Geräte-ID
  (HMAC-SHA-256 der Seriennummer mit einem lokalen Schlüssel aus dem Keystore) plus Modell,
  keine IPs, keine Seriennummern, keine Inhalte. Rotation bei 1 MB, 5 Dateien.
- Fehlermeldungen an die UI sind Fehlercodes mit übersetzten Texten; IPs, Seriennummern und
  Pairing-Codes werden darin maskiert.

### Sitzungen und Zeitlimits (A1, A4)

- **Jede Spiegelung ist zeitlich begrenzt** (Standard 60 Minuten, einstellbar 5 Minuten bis
  8 Stunden; es gibt absichtlich kein „unbegrenzt“). Zwei Minuten vor Ablauf erscheint eine
  Warnung mit „Verlängern“ (eine weitere volle Periode pro Klick, immer eine ausdrückliche
  Handlung). Danach wird die Spiegelung beendet und ein WLAN-Gerät getrennt (`adb
disconnect`).
- **Trennen bei Inaktivität** (Standard 15 Minuten, 1 Minute bis 4 Stunden): Wird nichts
  gespiegelt und das App-Fenster nicht benutzt, werden alle über die App aufgebauten
  WLAN-Verbindungen getrennt. Als „Benutzung“ zählen nur Klicks, Tastendrücke, Scrollen und
  Fokus **im App-Fenster**. Bewusst **kein** systemweiter Eingabe-Hook, auch nicht im
  scrcpy-Fenster: Das wäre funktional ein Keylogger.
- Die Logik (`domain/session_guard.rs`) ist reine Zeitlogik ohne Seiteneffekte und wird mit
  injizierter Zeit getestet (Warnung genau einmal, Verlängern, mehrere Geräte, Leerlauf nur
  mit WLAN-Gerät, Neustart des Leerlauf-Timers).
- Beim Beenden der App werden alle Kindprozesse beendet und WLAN-Verbindungen getrennt.
  Nach jedem automatischen oder manuellen Trennen erscheint der Hinweis, „Kabelloses
  Debugging“ am Handy wieder abzuschalten.
- Zeitlimits laufen auch, wenn das Fenster im Tray versteckt ist.

### Audit-Log (A4)

- Datei `audit.log` im Log-Ordner der App (Linux `~/.local/share/dev.screencopy.app/logs/`,
  Windows `%LOCALAPPDATA%\dev.screencopy.app\logs\`), Rechte `0600`/`0700` unter Linux.
  Rotation bei 1 MiB, höchstens 5 Dateien (`audit.log`, `.1` … `.4`).
- Eine JSON-Zeile pro Ereignis: UTC-Zeit, Ereignisname, pseudonyme Geräte-ID, Modellname.
  Ereignisse: App-Start/-Ende, Kopplung ok/fehlgeschlagen, Verbinden, Trennen,
  Spiegelung Start/Stop/Fenster geschlossen/Gerät verloren/Fehler, Wiederverbindung,
  Sitzungslimit, Verlängerung, Leerlauf-Trennung, fehlender Schlüsselbund,
  Bestätigung/Widerruf von PATH-Programmen.
- **Nie enthalten:** IP-Adressen, Ports, Seriennummern, Pairing-Codes, Namen, Bildschirm-
  oder Handydaten. Der Modellname wird nur übernommen, wenn er aus `[A-Za-z0-9._-]` besteht.
  Getestet: Seriennummer, IP und Port tauchen nicht in der Datei auf.
- **Pseudonym:** erste 12 Byte von HMAC-SHA-256(Schlüssel, Geräteidentität). Der Schlüssel
  (32 zufällige Byte) liegt im Keystore. Geräteidentität ist die Hardware-Seriennummer
  (USB, oder WLAN-Gerät, das über die App gekoppelt wurde); nur bei einer manuellen
  Verbindung per `IP:Port` ohne Kopplung ist es die Adresse, das Pseudonym ändert sich dann
  mit der Adresse. Das ist der Preis dafür, Adressen nie zu protokollieren.
  Ohne Keystore gilt ein Zufallsschlüssel nur bis zum Beenden der App (die UI weist darauf hin,
  und es wird ein Eintrag „kein Schlüsselbund“ geschrieben). Wer die Datei liest, kann ohne
  Schlüssel keine Seriennummer zurückrechnen.
- Die Protokollansicht in den Einstellungen liest dieselbe Datei (letzte 30 Einträge; Zeilen
  über 1 KB und ungültige Zeilen werden ignoriert).

### Tray und globales Tastenkürzel (A3, A5)

- Das Tray-Symbol (Status, Verbinden, Trennen, Fenster, Beenden) wird vollständig im Code
  gezeichnet; es gibt keine Bilddateien und keine Netzwerkzugriffe. Aktionen aus Menü und
  Tastenkürzel laufen über dieselben Funktionen wie die Oberfläche (gleiche Validierung,
  gleiches Audit-Log, gleiche Zeitlimits). Der Linksklick (Windows) wirkt wie „Verbinden und spiegeln“. „Verbinden“ verbindet das zuletzt benutzte
  WLAN-Gerät nur, wenn kein anderes Gerät bereit ist, und spiegelt nur bei genau einem
  bereiten Gerät mit den zuletzt benutzten Optionen.
- Das Schließen des Fensters beendet die App nicht, solange ein Tray-Symbol existiert
  (einstellbar). Ohne Tray (z. B. fehlendes AppIndicator unter Linux) beendet es die App.
- **Globales Tastenkürzel** über `tauri-plugin-global-shortcut`: standardmäßig aus. Die
  Registrierung erfolgt nur aus Rust, das Fenster hat **keine** Berechtigung für die
  JS-Befehle des Plugins (siehe `capabilities/main.json`). Erlaubt ist nur Strg/Alt/Super
  (optional Shift) plus Buchstabe, Ziffer oder F1–F12, damit die App nie normale
  Tasteneingaben abgreifen kann. Das Kürzel startet/stoppt nur die Spiegelung, nichts
  anderes. Entprellung 0,8 s.
- Neue Abhängigkeiten dieses Schritts: `tray-icon` (Tauri-Feature) mit `libloading` (Lizenz
  ISC, permissiv; in `deny.toml` erlaubt) und das Global-Shortcut-Plugin.

### Diagnose und Einrichtungshilfe (A3, A5)

- Die Diagnose (`run_diagnostics`) ist **nur lesend**: Sie aktualisiert die Geräteliste und
  wertet bekannte Fakten aus (Programme geprüft?, adb-Version, Gerätezustände, Schlüsselbund,
  Tastenkürzel). Sie ändert nichts am System, startet nichts Neues und sendet nichts.
- Das Ergebnis enthält nur feste Codes und Zahlen (z. B. „2 Geräte nicht autorisiert“),
  **keine** Seriennummern, IPs oder Pfade.
- Die App führt **keine** privilegierten Aktionen aus. udev-Regeln und Treiber installiert sie
  nicht selbst (kein `sudo`, keine Skripte): Die Hilfeseite zeigt die Befehle zum Kopieren,
  der Nutzer prüft und führt sie selbst aus. Die vorgeschlagene Regel nutzt `TAG+="uaccess"`
  (Zugriff nur für den angemeldeten Nutzer, nicht für alle).
- Der Test auf installierte udev-Regeln ist eine Heuristik (Dateinamen in den Standardordnern).
  Er ist nur ein Hinweis; ein funktionierendes Gerät hat Vorrang. Bei „keine Berechtigung“ von
  adb gilt die Regel als sicher fehlend.
- Die Hilfetexte sind statisch in der App; es werden keine Inhalte oder Treiber nachgeladen.
  Unter Windows wird ausdrücklich nur auf Treiber des Herstellers oder von Microsoft Update
  verwiesen.

### Zwischenablage, Fensteroptionen und Autostart (A4, A5)

- **Zwischenablage: standardmäßig aus.** scrcpy gleicht die Zwischenablage von Haus aus in
  **beide** Richtungen ab. Vor Schritt h war das auch in dieser App so (der
  Argument-Builder hat es nicht abgeschaltet). Seit Schritt h übergibt der Builder immer
  `--no-clipboard-autosync`, außer der Nutzer schaltet „Zwischenablage automatisch abgleichen“
  ein (pro Profil speicherbar). Ohne Abgleich gelangen kopierte Passwörter nicht auf das andere
  Gerät. Text vom Computer einfügen geht weiterhin gezielt mit Alt+Shift+V (Tastenanschläge,
  kein Abgleich). Ältere Einstellungsdateien werden mit „aus“ migriert (Version 3).
- „Immer im Vordergrund“ und „Rahmenlos“ sind feste, validierte Schalter (`--always-on-top`,
  `--window-borderless`), standardmäßig aus; rahmenlos ist wegen schwer bedienbarer Fenster
  unter manchen Fenstermanagern bzw. Wayland nie voreingestellt.
- **Autostart:** „Im Tray starten“ und „Beim Start spiegeln“ sind standardmäßig aus.
  „Beim Start spiegeln“ spiegelt nur ein **bereits verbundenes, autorisiertes** Gerät und nur,
  wenn genau eines bereit ist (es wartet dafür bis zu 15 Sekunden auf das Handy und zeigt dabei nie das Fenster). Es öffnet **nie** selbst eine WLAN-Verbindung (das bleibt
  Tray-Klick, Tastenkürzel oder Oberfläche vorbehalten). Zeitlimits und Audit-Log gelten
  unverändert.

## 5. Bekannte Restrisiken

- **adb bedeutet Shell-Rechte.** Wer die adb-Verbindung kontrolliert, kann auf dem Handy
  Apps installieren, Daten lesen und Eingaben auslösen. Gegenmaßnahme: Sitzungen kurz halten,
  Wireless Debugging nach Gebrauch abschalten, USB-Debugging-Autorisierungen am Handy
  regelmäßig widerrufen.
- **Kompromittierter Laptop.** Gegen Schadsoftware mit den Rechten des Benutzers (oder Admin)
  schützt die App nicht: Sie könnte adb direkt nutzen, Binaries tauschen (zwischen Prüfung
  und Start, TOCTOU) oder den Keystore auslesen, solange der Benutzer angemeldet ist.
- **adb-Schlüssel im Klartext.** adb speichert seinen privaten RSA-Schlüssel unverschlüsselt
  unter `~/.android/adbkey`. Das liegt außerhalb der Kontrolle dieser App.
- **Andere adb-Clients** (z. B. Android Studio) teilen sich denselben lokalen adb-Server.
- **Kein Code-Signing** der Release-Builds bisher. Prüfe die SHA-256-Prüfsummen.
- **Lokale Prozesse** können den adb-Server auf `127.0.0.1:5037` ebenfalls erreichen
  (Eigenschaft von adb).
- Das scrcpy-Fenster ist ein eigener Prozess; was dort angezeigt wird, kontrolliert die App nicht.
- **Drag & Drop ins scrcpy-Fenster:** scrcpy installiert eine fallengelassene APK-Datei und
  kopiert andere Dateien auf das Handy. Das lässt sich ohne Abschalten der Steuerung nicht
  deaktivieren und ist eine bewusste Nutzeraktion; ziehe nur Dateien aus vertrauenswürdigen
  Quellen in das Fenster.

## 6. Ausnahmen bei Audit-Meldungen

| ID                | Paket         | Art                                 | Begründung                                                                                                                                                                                                                                    |
| ----------------- | ------------- | ----------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RUSTSEC-2026-0543 | chrono 0.4.45 | „unmaintained“, keine Schwachstelle | Nur optionale Abhängigkeit von `serde_with` (über `tauri-utils`), wird nicht kompiliert (`cargo tree -i chrono --target all` ist leer). Nur in `cargo audit` ignoriert, da es nur das Lockfile liest; `cargo deny` sieht das Paket gar nicht. |

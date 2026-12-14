# Manueller Testplan (echte Geräte)

Automatisierte Tests laufen ohne Handy (Fake-Prozesse). Dieser Plan deckt ab, was nur mit
echter Hardware geprüft werden kann. Referenzgerät: Nothing Phone 3, Android 15+.

Notiere bei jedem Durchlauf: Datum, App-Version (Commit), Betriebssystem, Ergebnis je Punkt.

## 0. Vorbereitung am Handy

1. Einstellungen → Über das Telefon → 7× auf „Build-Nummer“ tippen → Entwickleroptionen aktiv.
2. Einstellungen → System → Entwickleroptionen → „USB-Debugging“ einschalten.
3. Für WLAN-Tests zusätzlich „Wireless Debugging“ (Kabelloses Debugging) einschalten.
   Laptop und Handy müssen im selben WLAN sein.

## 1. Projekt-Setup (Schritt a)

| #   | Schritt                                                                                 | Erwartung                                                   |
| --- | --------------------------------------------------------------------------------------- | ----------------------------------------------------------- |
| 1.1 | `npm ci && npm run binaries:fetch`                                                      | „archive hash ok“, „per-file hashes ok“                     |
| 1.2 | Eine Datei unter `src-tauri/resources/binaries/<plattform>/` verändern, 1.1 wiederholen | Skript ersetzt den Ordner neu aus dem geprüften Archiv      |
| 1.3 | Hash in `binaries.lock.json` um ein Zeichen ändern, `.cache/` löschen, 1.1              | Abbruch „archive hash mismatch“                             |
| 1.4 | `npm run tauri dev`                                                                     | Fenster „Screen Copy“ mit Seitenleiste, Version unten links |
| 1.5 | Sprache auf English umstellen                                                           | Alle Texte englisch                                         |
| 1.6 | Nur mit Tastatur (Tab, Shift+Tab, Enter) navigieren                                     | sichtbarer Fokusrahmen, alle Menüpunkte erreichbar          |
| 1.7 | Release-Build: Rechtsklick → „Untersuchen“ / F12                                        | keine DevTools                                              |

## 2. Geräteliste (Schritt b)

| #    | Schritt                                                                                                                                                                                     | Erwartung                                                                                                           |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------- |
| 2.1  | App starten, kein Handy angeschlossen                                                                                                                                                       | Oben „scrcpy 5.0.1 · adb 37.0.1 (Prüfsummen ok)“, Liste leer mit Hinweis                                            |
| 2.2  | Handy per USB anschließen, USB-Debugging an, noch nie autorisiert                                                                                                                           | Innerhalb von ca. 2 s Zeile „Nicht autorisiert“ mit Anleitung                                                       |
| 2.3  | Am Handy „USB-Debugging zulassen“ bestätigen                                                                                                                                                | Status wechselt ohne Klick auf „Verbunden“, Modellname erscheint (Nothing Phone 3: Modellcode, z. B. `A024`/`A065`) |
| 2.4  | „Auswählen“ klicken                                                                                                                                                                         | Button zeigt „Ausgewählt“; Kennung zeigt nur die letzten 4 Zeichen (`•••XXXX`)                                      |
| 2.5  | Kabel abziehen                                                                                                                                                                              | Gerät verschwindet nach ca. 2 s, Auswahl wird aufgehoben                                                            |
| 2.6  | Am Handy USB-Debugging ausschalten, wieder einschalten                                                                                                                                      | Gerät verschwindet und erscheint wieder                                                                             |
| 2.7  | Linux ohne udev-Regeln (z. B. frisches System)                                                                                                                                              | Status „Keine Berechtigung“ mit udev-Hinweis                                                                        |
| 2.8  | Linux: `ss -ltnp \| grep 5037`                                                                                                                                                              | adb lauscht nur auf `127.0.0.1:5037`, nicht auf `0.0.0.0`                                                           |
| 2.9  | Windows: `netstat -ano \| findstr 5037`                                                                                                                                                     | nur `127.0.0.1:5037` im Zustand LISTENING                                                                           |
| 2.10 | Binaries-Manipulation: im installierten Ordner (`/usr/lib/Screen Copy/binaries/adb` bzw. `C:\Program Files\Screen Copy\binaries\adb.exe`) ein Byte ändern (nur Testsystem!) und App starten | Rote Meldung „Prüfsumme stimmt nicht: adb“, keine Geräteliste, kein adb-Prozess                                     |

## 3. Spiegeln (Schritt c)

Voraussetzung: Handy per USB verbunden und autorisiert (Abschnitt 2).

| #    | Schritt                                                                       | Erwartung                                                                                                             |
| ---- | ----------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| 3.1  | Seite „Spiegeln“, Standardoptionen, „Spiegeln starten“                        | Fenster „Screen Copy · <Modell>“ mit dem Handybildschirm, Status „Spiegelt“, auf „Geräte“ zusätzlich Badge „Spiegelt“ |
| 3.2  | Im Spiegelfenster klicken, scrollen, tippen                                   | Eingaben kommen am Handy an                                                                                           |
| 3.3  | Ton am Handy abspielen (z. B. Video)                                          | Ton kommt am Laptop                                                                                                   |
| 3.4  | „Spiegeln stoppen“                                                            | Fenster schließt sich innerhalb von ≤ 3 s, Hinweis „Spiegelung beendet …“, Status „Verbunden“                         |
| 3.5  | Erneut starten, dann das scrcpy-Fenster selbst schließen                      | Hinweis „Das Spiegel-Fenster wurde geschlossen“, Status „Verbunden“                                                   |
| 3.6  | Während der Spiegelung Kabel ziehen                                           | Hinweis „Verbindung … getrennt“, Gerät verschwindet                                                                   |
| 3.7  | Optionen: 1024 px, 2 Mbit/s, 30 fps, Bildschirm aus, Ton aus                  | Bild sichtbar unschärfer; Handy-Display aus, Spiegel läuft; kein Ton am Laptop                                        |
| 3.8  | Nach 3.7 stoppen                                                              | Handy-Display ist wieder an bzw. lässt sich normal einschalten                                                        |
| 3.9  | Modus „UHID“ (vorher Layout am Handy einstellen), Text in ein Textfeld tippen | Umlaute/Sonderzeichen kommen korrekt an                                                                               |
| 3.10 | Bitrate „0,2“ eingeben                                                        | Rote Meldung, Start-Button deaktiviert                                                                                |
| 3.11 | Während der Spiegelung die App normal beenden                                 | scrcpy-Fenster schließt sich mit                                                                                      |
| 3.12 | **Absturz-Test Linux:** während der Spiegelung `pkill -9 -f screen-copy`      | scrcpy-Fenster schließt sich innerhalb von ~1 s (`pgrep scrcpy` leer)                                                 |
| 3.13 | **Absturz-Test Windows:** Task-Manager → „Screen Copy“ → Task beenden         | scrcpy-Fenster schließt sich, kein `scrcpy.exe` mehr im Task-Manager                                                  |
| 3.14 | Zwei Geräte (falls vorhanden) nacheinander starten                            | Beide spiegeln gleichzeitig, Stoppen betrifft nur das gewählte                                                        |

## 4. WLAN-Kopplung und Wiederverbindung (Schritt d)

Voraussetzung: Laptop und Handy im selben WLAN (oder Handy im Hotspot des Laptops), USB-Kabel
abgezogen. Am Handy: Einstellungen → System → Entwickleroptionen → **Kabelloses Debugging**
einschalten und antippen.

| #    | Schritt                                                                                                                          | Erwartung                                                                                        |
| ---- | -------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------ |
| 4.1  | Handy: „Gerät über einen Kopplungscode koppeln“. App: Seite „WLAN-Kopplung“, „Suchen“                                            | Eintrag „Kopplung“ mit maskierter Adresse (z. B. `•••(ip)`), keine volle IP sichtbar             |
| 4.2  | Den 6-stelligen Code vom Handy in das Feld neben dem Eintrag tippen, „Koppeln“                                                   | Meldung „Gekoppelt und verbunden“; das Gerät erscheint auf „Geräte“ als WLAN, Status „Verbunden“ |
| 4.3  | Manuell: IP und Port aus dem Kopplungsdialog (z. B. `192.168.1.20:37123` in das IP-Feld einfügen) + Code                         | Port-Feld wird automatisch gefüllt; Kopplung wie 4.2; Code-Feld ist danach leer                  |
| 4.4  | Falschen Code eingeben                                                                                                           | Meldung „Kopplungscode falsch …“ mit nächstem Schritt                                            |
| 4.5  | Öffentliche IP (z. B. `8.8.8.8`) oder Port `80` eingeben                                                                         | Feld rot markiert, Button deaktiviert                                                            |
| 4.6  | „Verbinden“-Formular: IP + Port von der Hauptseite „Kabelloses Debugging“ (nicht der Kopplungsport)                              | „Verbunden“                                                                                      |
| 4.7  | Spiegeln über WLAN starten (Abschnitt 3)                                                                                         | Funktioniert, ggf. mit „Akku sparen“-ähnlichen Werten flüssiger                                  |
| 4.8  | Am Handy kabelloses Debugging aus- und nach ca. 5 s wieder einschalten                                                           | Hinweis „Verbindung verloren – Versuch n/5 …“, dann „Wieder verbunden“                           |
| 4.9  | Kabelloses Debugging aus und aus lassen                                                                                          | Nach 5 Versuchen (~30 s) rote Meldung „Wiederverbindung fehlgeschlagen …“, Status „Fehler“       |
| 4.10 | Liste „Zuletzt verwendet“: „Verbinden“ (kabelloses Debugging wieder an)                                                          | Verbindung ohne neue Kopplung                                                                    |
| 4.11 | „Vergessen“                                                                                                                      | Eintrag verschwindet                                                                             |
| 4.12 | Seite „Geräte“: „Trennen“ beim WLAN-Gerät                                                                                        | Gerät verschwindet, Hinweis, kabelloses Debugging am Handy abzuschalten; **kein** Reconnect      |
| 4.13 | Mit WLAN-Gerät verbunden, App beenden; dann `adb devices` (gebündeltes adb)                                                      | Gerät ist nicht mehr gelistet                                                                    |
| 4.14 | Kopplungsdialog öffnen, während der Kopplung `ps aux \| grep "adb pair"` (Linux)                                                 | Der Code taucht in keiner Kommandozeile auf                                                      |
| 4.15 | **Offline:** Laptop-Hotspot einschalten (Windows: Mobiler Hotspot; Linux: NetworkManager „Hotspot“), Handy verbinden, Router aus | Kopplung/Verbindung wie oben funktioniert ohne Internet                                          |

## 5. Einstellungen, Profile, Schlüsselbund, PATH-Programme (Schritt e)

Konfigurationsordner: Linux `~/.config/dev.screencopy.app/`, Windows `%APPDATA%\dev.screencopy.app\`.

| #    | Schritt                                                                                                   | Erwartung                                                                                                |
| ---- | --------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| 5.1  | „Spiegeln“: Profil „Akku sparen“ wählen                                                                   | Optionen springen auf 1024 px, 2 Mbit/s, 30 fps, Bildschirm aus, Ton aus                                 |
| 5.2  | Eine Option ändern                                                                                        | Profil-Auswahl wechselt auf „Eigene Einstellungen“                                                       |
| 5.3  | Namen „Test“ eingeben, „Als Profil speichern“                                                             | Meldung „Profil „Test“ gespeichert“, Profil ist ausgewählt                                               |
| 5.4  | Nochmal „test“ speichern; dann einen Namen mit 41 Zeichen                                                 | Fehlermeldung mit Hinweis (Name vergeben bzw. zu lang)                                                   |
| 5.5  | Spiegeln starten, App beenden, neu starten, „Spiegeln“ öffnen                                             | Zuletzt benutztes Profil und Optionen sind wieder da                                                     |
| 5.6  | „Einstellungen“ → Sprache „English“, App neu starten                                                      | Oberfläche englisch; „Systemsprache“ folgt wieder dem System                                             |
| 5.7  | `settings.json` öffnen                                                                                    | Enthält `"version": 1`, Optionen, Profile – **keine** IPs, Seriennummern oder Codes                      |
| 5.8  | App beenden, in `settings.json` `"language": "fr"` eintragen, starten                                     | Hinweis „… zurückgesetzt: language“, restliche Einstellungen bleiben                                     |
| 5.9  | App beenden, `settings.json` mit Unsinn überschreiben (`{kaputt`), starten                                | Hinweis „Datei war beschädigt …“, Datei `settings.corrupt-….json` liegt daneben                          |
| 5.10 | App beenden, `"version": 99` eintragen, starten, Sprache ändern, beenden                                  | Hinweis „neuere Version“; Datei ist danach **unverändert**                                               |
| 5.11 | Linux: `ls -l ~/.config/dev.screencopy.app/settings.json`                                                 | Rechte `-rw-------`                                                                                      |
| 5.12 | WLAN-Gerät verbinden (Abschnitt 4), App neu starten, „WLAN-Kopplung“                                      | Gerät steht unter „Zuletzt verwendet“, Hinweis „Gespeichert im Schlüsselbund“                            |
| 5.13 | Linux: Seahorse („Passwörter und Schlüssel“) bzw. Windows: Anmeldeinformationsverwaltung → Windows-Anm.   | Einträge „Screen Copy (recent-devices)“ und „(audit-key)“ bzw. `recent-devices.dev.screencopy.app` …     |
| 5.14 | Linux ohne Schlüsselbund (z. B. `env -u DBUS_SESSION_BUS_ADDRESS screen-copy`)                            | Einstellungen: „Schlüsselbund nicht verfügbar …“ mit Abhilfe; „Zuletzt verwendet“ ist nach Neustart leer |
| 5.15 | **PATH (nur eigener Build ohne `binaries:fetch`):** `adb`/`scrcpy` per Paketmanager installieren, starten | Gelber Kasten mit Pfaden, SHA-256 und Warnung; nichts startet vorher                                     |
| 5.16 | Mit `sha256sum /usr/bin/adb` vergleichen, dann „Diesen Programmen vertrauen“                              | Geräteliste funktioniert, Statuszeile „(aus dem Systempfad, von dir bestätigt)“                          |
| 5.17 | Zu altes scrcpy (z. B. Ubuntu-Paket 1.25) bestätigen                                                      | Meldung „scrcpy ist zu alt (gefunden: 1.25.0, benötigt: ab 2.4.0) …“                                     |
| 5.18 | Nach 5.16 neu starten                                                                                     | Keine Rückfrage. Nach Update/Austausch der Datei: erneute Rückfrage mit Hinweis „unterscheiden sich …“   |
| 5.19 | „Einstellungen“ → „Bestätigung widerrufen“, neu starten                                                   | Rückfrage erscheint wieder                                                                               |

## 6. Tray, Tastenkürzel, Zeitlimits, Protokoll (Schritt f)

Tipp zum Abkürzen der Wartezeiten: In „Einstellungen“ → „Sitzungen“ die Sitzungsdauer auf
5 Minuten und die Inaktivität auf 1 Minute stellen.

| #    | Schritt                                                                                  | Erwartung                                                                                                             |
| ---- | ---------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------- |
| 6.1  | App starten                                                                              | Tray-Symbol (graues Handy mit grauem Punkt); Tooltip „nicht verbunden“                                                |
| 6.2  | Handy per USB verbinden, Tray-Menü → „Verbinden und spiegeln“                            | Spiegelfenster öffnet sich, Punkt wird grün, Tooltip „spiegelt“                                                       |
| 6.3  | Tray-Menü → „Trennen“                                                                    | Spiegelfenster schließt sich, Punkt wird grau (WLAN-Geräte werden zusätzlich getrennt)                                |
| 6.4  | Fenster schließen (X)                                                                    | App läuft im Tray weiter; Menü „Fenster öffnen“ zeigt das Fenster wieder (Windows: Linksklick spiegelt, s. 8.17)      |
| 6.5  | „Einstellungen“ → „Beim Schließen im Tray weiterlaufen“ ausschalten, Fenster schließen   | App beendet sich; Spiegelfenster und adb-Prozesse sind weg                                                            |
| 6.6  | Tray-Menü → „Beenden“                                                                    | App und scrcpy beenden sich                                                                                           |
| 6.7  | Sprache auf English stellen                                                              | Tray-Menütexte und Tooltip sind englisch                                                                              |
| 6.8  | „Tastenkürzel verwenden“ (Strg+Alt+M), Fenster in den Tray schieben, Kürzel drücken      | Spiegelung startet (bei genau einem bereiten Gerät); nochmal drücken stoppt sie; Doppelklick-Prellen wird ignoriert   |
| 6.9  | Kürzel ohne Strg/Alt/Super (nur Shift + M)                                               | Wird nicht übernommen (kein Speichern, keine Registrierung)                                                           |
| 6.10 | Ein vom System/anderer App belegtes Kürzel wählen (z. B. Strg+Alt+T unter Ubuntu)        | Rote Meldung „Konnte nicht registriert werden …“; Kürzel funktioniert nicht, App läuft normal                         |
| 6.11 | Linux/Wayland: Kürzel aktivieren                                                         | Meldung „Konnte nicht registriert werden“ ist erwartet (Wayland erlaubt keine globalen Kürzel)                        |
| 6.12 | Sitzungsdauer 5 Min., spiegeln, 3 Minuten warten                                         | Nach 3 Min. Warnung „Die Sitzung endet in 2 Min.“ mit „Verlängern“                                                    |
| 6.13 | „Verlängern“ klicken                                                                     | Warnung verschwindet; Sitzung läuft 5 weitere Minuten                                                                 |
| 6.14 | Spiegelung bis zum Ablauf laufen lassen (nicht verlängern)                               | Spiegelfenster schließt sich, WLAN-Gerät wird getrennt, Meldung mit Hinweis „Kabelloses Debugging ausschalten“        |
| 6.15 | WLAN-Gerät verbinden, Inaktivität 1 Min., App-Fenster nicht anfassen, nichts spiegeln    | Nach ca. 1 Min. wird getrennt, Meldung „Wegen Inaktivität … getrennt“                                                 |
| 6.16 | Wie 6.15, aber alle 30 s im App-Fenster klicken                                          | Es wird **nicht** getrennt                                                                                            |
| 6.17 | Wie 6.15 mit Spiegelung läuft                                                            | Kein Leerlauf-Trennen; erst das Sitzungslimit greift                                                                  |
| 6.18 | „Einstellungen“ → „Protokoll“                                                            | Einträge wie „App gestartet“, „Verbunden (WLAN)“, „Spiegelung gestartet“ …, Kennung 8 Zeichen, **keine IP/Seriennr.** |
| 6.19 | `audit.log` im Log-Ordner öffnen, nach Teilen der IP und Seriennummer suchen (`grep -c`) | 0 Treffer                                                                                                             |
| 6.20 | Linux: `ls -l` auf Ordner und Datei                                                      | `drwx------` bzw. `-rw-------`                                                                                        |
| 6.21 | Rotation: `truncate -s 1M audit.log`, App eine Aktion ausführen lassen                   | `audit.log.1` entsteht; nie mehr als 5 Dateien                                                                        |
| 6.22 | Gleiches Handy, App neu starten, wieder verbinden                                        | Gleiche Geräte-Kennung wie zuvor (mit Schlüsselbund)                                                                  |
| 6.23 | Alte `settings.json` (Version 1) hinlegen, starten                                       | Hinweis „aus älterem Format übernommen“; Datei hat danach `"version": 2` und Standardwerte 60/15 Min.                 |

## 7. Diagnose und „Handy einrichten“ (Schritt g)

| #    | Schritt                                                                  | Erwartung                                                                                                |
| ---- | ------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------- |
| 7.1  | App ohne Handy starten, „Geräte“ öffnen                                  | Karte „Zum ersten Mal hier?“ mit Knöpfen zu „Handy einrichten“ und „Diagnose“                            |
| 7.2  | „Diagnose“ öffnen (ohne Handy)                                           | Programme „in Ordnung“, adb-Version „in Ordnung“, Hinweis „Kein Handy gefunden“ mit Link zur Anleitung   |
| 7.3  | Handy per USB anstecken, **USB-Debugging aus** lassen, „Erneut prüfen“   | Weiterhin „Kein Handy gefunden“                                                                          |
| 7.4  | USB-Debugging an, Dialog am Handy **nicht** bestätigen, „Erneut prüfen“  | Hinweis „1 Gerät nicht autorisiert“ mit Anleitung („Zulassen“ antippen)                                  |
| 7.5  | Dialog bestätigen, „Erneut prüfen“                                       | „1 Gerät bereit zum Spiegeln“, Zusammenfassung „Alles in Ordnung“ (ggf. Hinweis zum Schlüsselbund)       |
| 7.6  | Linux ohne udev-Regeln und ohne Handy: Diagnose                          | Hinweis „keine udev-Regeln gefunden“ (kann bei neueren Systemen ausbleiben, wenn das Handy funktioniert) |
| 7.7  | Linux ohne udev-Regeln, Handy angesteckt, Meldung „no permissions“       | Zwei Probleme: „ohne Zugriffsrecht“ und „udev-Regeln fehlen“ mit Link zur Anleitung                      |
| 7.8  | Befehle aus „Handy einrichten“ ausführen, Kabel neu einstecken, Diagnose | Gerät ist erkannt; udev-Zeile „installiert“                                                              |
| 7.9  | Schlüsselbund sperren/beenden, App starten, Diagnose                     | Hinweis „Kein Schlüsselbund …“ mit Anleitung, was zu starten ist                                         |
| 7.10 | Windows ohne Treiber/mit Ladekabel, Diagnose                             | „Kein Handy gefunden“ mit Treiberhinweis (Datenkabel, Geräte-Manager)                                    |
| 7.11 | „Handy einrichten“ auf Linux bzw. Windows öffnen                         | Nur der Abschnitt des jeweiligen Systems (udev bzw. Treiber) wird gezeigt; Befehle lassen sich markieren |
| 7.12 | Abschnitt „Ohne gemeinsames WLAN, Bluetooth?“ lesen                      | Klare Aussage: Bluetooth geht nicht; Alternativen USB und Hotspot des Computers                          |
| 7.13 | Sprache auf English stellen, beide Seiten öffnen                         | Alle Texte englisch, keine fehlenden Übersetzungen                                                       |
| 7.14 | Nur Tastatur: Tab durch beide Seiten                                     | Alle Knöpfe und Befehlsblöcke erreichbar, sichtbarer Fokus                                               |

## 8. Ein-Klick-Start, Handy-Look, Zwischenablage (Schritt h)

| #     | Schritt                                                                                   | Erwartung                                                                                                |
| ----- | ----------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------- |
| 8.1   | App starten (Handy per USB, autorisiert)                                                  | Startseite ist „Spiegeln“ mit Gerät und großem Knopf „Spiegeln starten“; ein Klick öffnet das Fenster    |
| 8.2   | Ohne Handy starten                                                                        | Hinweis „kein Gerät“ mit Knöpfen „Handy einrichten“ und „Diagnose öffnen“                                |
| 8.3   | „Weitere Optionen“ auf- und zuklappen                                                     | Auflösung, Bitrate, FPS, Tastatur, Fenster/Zwischenablage nur dort; Profile bleiben oben sichtbar        |
| 8.4   | **Zwischenablage aus (Standard):** am PC Text kopieren, im Handy in ein Textfeld einfügen | Es wird **nicht** der PC-Text eingefügt                                                                  |
| 8.5   | Zwischenablage aus: am Handy Text kopieren, am PC einfügen (Strg+V)                       | Es erscheint **nicht** der Text vom Handy                                                                |
| 8.6   | Zwischenablage aus: PC-Text kopieren, im Handyfenster Alt+Shift+V                         | Text wird getippt eingefügt                                                                              |
| 8.7   | „Zwischenablage automatisch abgleichen“ einschalten, 8.4 und 8.5 wiederholen              | Beide Richtungen funktionieren                                                                           |
| 8.8   | „Immer im Vordergrund“ einschalten, Spiegeln starten, anderes Fenster anklicken           | Handyfenster bleibt oben                                                                                 |
| 8.9   | „Fenster ohne Rahmen“ einschalten, Spiegeln starten                                       | Fenster ohne Titelleiste; Beenden mit Alt+Q funktioniert                                                 |
| 8.10  | Linux/Wayland mit rahmenlosem Fenster                                                     | Evtl. schwer verschiebbar (bekannt); Alt+Q beendet                                                       |
| 8.11  | Kürzel im Fenster: Alt+B, Alt+H, Alt+S, Alt+N, Alt+↑/↓, Rechtsklick, Mittelklick          | Zurück, Home, Übersicht, Benachrichtigungen, Lautstärke wie in der Übersichtskarte beschrieben           |
| 8.12  | Einstellungen → „Beim Start im Tray bleiben“ an, App neu starten                          | Kein Fenster; nur Tray-Symbol; „Fenster öffnen“ zeigt es (ohne Tray-Symbol öffnet sich das Fenster)      |
| 8.13  | „Beim Start spiegeln“ an, Handy **schon vor dem Start** per USB angesteckt, App starten   | Spiegelung startet nach wenigen Sekunden von selbst; Audit-Log enthält „Spiegelung gestartet“            |
| 8.13b | Wie 8.13, aber Handy erst **nach** dem Start (innerhalb von 15 s) anstecken               | Spiegelung startet, sobald das Handy bereit ist; nach 15 s ohne Handy passiert nichts mehr               |
| 8.14  | Wie 8.13 mit zwei bereiten Handys                                                         | Nichts startet automatisch, **kein Fenster** erscheint                                                   |
| 8.15  | Wie 8.13 ohne USB, nur WLAN-Gerät in „Zuletzt verwendet“                                  | Es wird **nicht** automatisch per WLAN verbunden, kein Fenster                                           |
| 8.15b | „Im Tray starten“ **und** „Beim Start spiegeln“ an, Handy angesteckt                      | Nur das Handyfenster erscheint, das Hauptfenster bleibt verborgen                                        |
| 8.17  | Windows: Linksklick aufs Tray-Symbol (Handy bereit, nichts gespiegelt)                    | Spiegelung startet; erneuter Linksklick während der Spiegelung zeigt nur das Hauptfenster                |
| 8.16  | Alte `settings.json` (Version 2) mit eigenem Profil hinlegen, starten                     | Hinweis „aus älterem Format übernommen“; Profil bleibt, Zwischenablage ist aus; Datei hat `"version": 3` |

## 9. Abschlussprüfung (Definition of Done)

1. Frische Installation aus dem CI-Artefakt (Prüfsumme geprüft) auf Windows **und** Linux.
2. Handy per USB: finden, spiegeln, trennen; adb/scrcpy-Prozesse sind danach weg.
3. Handy per WLAN (Kopplung): spiegeln, trennen, Hinweis „Kabelloses Debugging ausschalten“.
4. App beenden während der Spiegelung: scrcpy und WLAN-Verbindung sind beendet.
5. `grep` im Log-Ordner und in `settings.json` nach IP, Seriennummer und Kopplungscode: 0 Treffer.
6. `ss -ltnp | grep 5037` (Linux) bzw. `netstat -ano` (Windows): adb lauscht nur auf `127.0.0.1`.

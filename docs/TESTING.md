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

Weitere Abschnitte (WLAN, Tray, Diagnose) folgen mit den jeweiligen Schritten.

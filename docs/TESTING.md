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

Weitere Abschnitte (Geräteliste, Spiegeln, WLAN, Tray, Diagnose) folgen mit den
jeweiligen Schritten.

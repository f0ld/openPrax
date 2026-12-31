# openPrax – Schnellstart

> **Vorabversion 0.1 (Alpha).** Bitte nur mit erfundenen Testdaten arbeiten,
> nicht mit echten Patientendaten. Das Datenformat kann sich bis zur Version
> 1.0 noch ändern.

## 1. Herunterladen und starten

Die Vorabversionen sind nicht signiert. Das Betriebssystem warnt deshalb
beim ersten Start; so geht es trotzdem:

**Windows (10/11, 64 Bit)**
1. Die `.msi`-Datei doppelklicken: `…-windows-x86_64.msi` für die meisten
   Rechner, `…-windows-aarch64.msi` für Windows auf ARM (Snapdragon).
2. Erscheint „Der Computer wurde durch Windows geschützt“: auf
   „Weitere Informationen“ klicken, dann „Trotzdem ausführen“. Bei der Frage
   nach dem unbekannten Herausgeber „Ja“ wählen.
3. openPrax aus dem Startmenü starten.

Praxisdaten bleiben beim Aktualisieren und auch beim Deinstallieren erhalten.
Ohne Installation geht es mit der ZIP-Datei: entpacken und `openprax.exe`
starten.

**macOS (ab 13, Apple-Chip und Intel)**
1. Die `.dmg`-Datei doppelklicken und `openPrax` auf „Programme“ ziehen.
2. openPrax starten. macOS meldet, dass es das Programm nicht prüfen konnte;
   die Meldung schließen.
3. Systemeinstellungen → Datenschutz & Sicherheit → unten „Dennoch öffnen“.
   Das ist nur beim ersten Mal nötig. (Bis macOS 14 geht auch Rechtsklick →
   „Öffnen“.)

**Linux (x86_64 oder ARM64, glibc ab 2.35, z. B. Ubuntu 22.04, Fedora 36)**

Drei Wege:

- **Debian, Ubuntu, Linux Mint:** die `.deb`-Datei (`…_amd64.deb`, ARM:
  `…_arm64.deb`) herunterladen, doppelklicken und „Paket installieren“ wählen.
  Danach steht openPrax im Anwendungsmenü. Im Terminal:
  `sudo apt install ./openprax_*_amd64.deb`.
- **Jede Distribution, ohne Installation:** die `.AppImage`-Datei
  herunterladen. Rechtsklick → „Eigenschaften“ → „Zugriffsrechte“ → „Datei als
  Programm ausführen“ ankreuzen (je nach Desktop etwas anders benannt), dann
  doppelklicken. Ohne diesen Haken geschieht beim Doppelklick nichts. Im
  Terminal: `chmod +x openprax-*.AppImage && ./openprax-*.AppImage`. Im
  Anwendungsmenü steht openPrax so nicht.
- **Flatpak (z. B. Fedora Silverblue, nur x86_64):**
  `flatpak install --user openprax-*.flatpak`. Das Programm darf nur auf den
  persönlichen Ordner und auf USB-Laufwerke zugreifen, nicht ins Netz.

Das Archiv `…-linux-….tar.gz` gibt es weiterhin: entpacken und
`./openprax` starten.

**Neue Versionen**

openPrax fragt auf der Startseite, ob es einmal pro Woche nach neuen Versionen
suchen darf. Gibt es eine, erscheint sie dort mit dem Knopf „Jetzt
aktualisieren“: openPrax lädt sie, prüft ihre Echtheit, sichert die Praxis und
startet neu. Windows fragt dabei um Erlaubnis („Ja“). Beim `.deb`-Paket und auf
dem Mac öffnet openPrax die geprüfte Datei zum Installieren; danach openPrax
schließen und neu starten. Beim Flatpak, der ZIP-Datei und dem Archiv die neue
Datei bitte selbst herunterladen.

## 2. Einrichtung (einmalig)

Beim ersten Start führt ein Assistent durch fünf Schritte; oben im Fenster steht
„Schritt x von 5“:

1. **Willkommen:** Hinweise zur Vorabversion und zum Zweck des Programms.
2. **Praxisdaten:** Name der Praxis, Inhaberin oder Inhaber, Anschrift.
3. **Ihr Konto:** Anmeldename und ein Passwort mit mindestens 10 Zeichen.
   Das Passwort schützt alle Daten; es gibt kein „Passwort vergessen“ per
   E-Mail.
4. **Speicherorte:** wo die Praxisdaten liegen und wohin gesichert wird
   (am besten ein USB-Stick oder eine externe Festplatte).
5. **Notfallschlüssel:** „Zum Drucken öffnen (PDF)“, ausdrucken und an einem
   sicheren Ort aufbewahren (Tresor, Steuerberatung). Zur Bestätigung den
   Schlüssel einmal abtippen. Ohne Passwort *und* ohne diesen Schlüssel
   kann niemand die Daten wiederherstellen.

Danach öffnet sich die Startseite.

## 3. Der Praxisalltag

| Aufgabe | So geht es |
| --- | --- |
| Patient suchen | „Patienten“ (oder Strg+K) und lostippen: Name, Geburtsdatum (`12.03.1980` oder `1980`), Patientennummer oder Telefon |
| Liste filtern | Unter der Suche „Status“ (Alle, Aktiv, Inaktiv, Verstorben) und „Reihenfolge“ (Zuletzt behandelt, Alphabetisch) wählen; „Weitere anzeigen“ zeigt die nächsten 200. Gesuchte Treffer sind immer nach Namen sortiert. „Inaktiv“ ist, wer seit mehr als einem Jahr keinen Eintrag und keine Leistung hat und keinen kommenden Termin |
| Verstorben | Auf der Karteikarte „Bearbeiten“, „Verstorben“ ankreuzen. openPrax sagt keine Termine ab und behält die Akte so lange wie sonst |
| Neuer Patient | Strg+N; Pflicht sind nur Nachname, Vorname, Geburtsdatum. Bei möglichen Doppelten warnt openPrax |
| Karteikarte | Enter in der Liste öffnet sie: links Stammdaten, Behandlung, Einwilligungen, Anhänge; Mitte der Verlauf |
| Eintrag schreiben | Unten tippen, Strg+Enter speichert. Vorsilben legen die Art fest: `A:` Anamnese, `S:` Spontanbericht, `B:` Befund, `D:` Diagnose, `Ü:` Überlegungen, `T:` Therapie, `M:` Medikation, `N:` Notiz. Ausgeschrieben geht es auch: `Befund:`, `Therapie:`, `Verlauf:`, `Aufklärung:` … Oder Sie wählen die Art in der Liste über dem Eintrag |
| Später nachtragen | Über dem Eintrag steht „Behandlungstag“: „Gestern“ drücken oder einen früheren Tag eingeben, zum Beispiel `Freitag`, `23.12.` oder `23.12. 14:30`. Einträge, Diagnosen und Leistungen bekommen dann diesen Tag, die Leistungen auch auf der Rechnung. Am Eintrag steht zusätzlich, wann er geschrieben wurde |
| Textbausteine | In den Einstellungen anlegen; im Eintrag `#kürzel` und Leertaste tippen |
| Diagnose mit ICD | Strg+D (ICD-10-GM vorher in den Einstellungen aus dem eigenen BfArM-Download importieren; Freitext geht immer) |
| Eintrag korrigieren | Eintrag anklicken (oder mit Tab wählen und Enter), ändern, Grund angeben. Das Original bleibt erhalten |
| Anhang | Datei auf das Fenster ziehen oder Pfad eingeben. Wird verschlüsselt gespeichert |
| Einwilligung | Auf der Karteikarte „Einwilligung erfassen“; Widerruf mit Datum |
| Volltextsuche | Strg+Umschalt+F: findet auch Wortteile in allen Einträgen |
| Alles andere | Strg+K öffnet die Befehlspalette; F1 zeigt alle Tastenkürzel |

openPrax sichert ungespeicherte Einträge alle zwei Sekunden als Entwurf und
sperrt sich nach 5 Minuten ohne Eingabe (einstellbar). Strg+L sperrt sofort.

### Umstieg von SoliPrax

1. In SoliPrax die Patientendaten exportieren. Es entsteht die Datei
   „Patientendaten.xls“.
2. In openPrax „Einstellungen“ → „Patienten und Karteikarten importieren“ →
   „Import öffnen“, die
   Datei wählen und „Datei lesen“. openPrax zeigt alle Personen zur Prüfung.
3. „Patienten importieren“. Ein zweiter Import derselben Datei legt niemanden
   doppelt an.
4. Die Karteikarten ergänzen. SoliPrax gibt sie für jeden Patienten einzeln
   heraus, in zwei Dateien, die zusammengehören:
   - „Patientenakte Nachname, Vorname.rps“ enthält das Journal mit Datum.
   - Die Auskunft nach DSGVO (PDF) enthält Anamnese, Befunde, Therapien,
     Medikation und Dauerdiagnose, aber das Journal nur ohne Datum.

   Beide auf derselben Seite wählen, einzeln oder als Ordner mit den Dateien
   vieler Patienten. openPrax zeigt vor dem Übernehmen, zu wem eine Datei gehört
   und was neu ist. Heißen mehrere gleich, fragt es nach. Dieselbe oder eine
   neuere Datei kann später noch einmal gewählt werden: Es kommt nur dazu, was
   fehlt.
5. Einige Karteikarten mit SoliPrax vergleichen. Dann die exportierten Dateien
   löschen, auch aus dem Papierkorb: Sie enthalten Patientendaten und sind nicht
   verschlüsselt.

Fehlt in SoliPrax ein Geburtsdatum, zeigt openPrax das in der Liste und auf der
Karteikarte. Es lässt sich in den Stammdaten ergänzen.

### Kalender

Seitenleiste „Kalender“ (Strg+T). Neuer Termin von jeder Seite mit
Strg+Umschalt+T.

| Aufgabe | So geht es |
| --- | --- |
| Termin eintragen | „Neuer Termin“ oder Strg+Umschalt+T, dann eine Zeile tippen, zum Beispiel „fr 9:30 müller 45“ (Tag, Uhrzeit, Name, Länge in Minuten; die Reihenfolge ist egal, auch der Name einer Terminart geht). Was nicht eindeutig ist, fragt openPrax nach. Auch für Personen ohne Akte (Name und Telefon) |
| Verschieben, absagen | Termin wählen, dann „Verschieben (V)“ oder „Absagen (Entf)“; bei einer Serie „Nur dieser Termin“ oder „Dieser und alle folgenden“ |
| Serie | „Wiederholen“ im Terminformular; die Vorschau zeigt Feiertage, Abwesenheiten und Überschneidungen |
| Freie Zeit | „Freie Zeit suchen“, ebenfalls im Terminformular, nennt die nächsten zehn freien Zeiten |
| Wartende am Bildschirm | „Namen verbergen“ blendet die Namen aus (nur der Bildschirm) |
| Nach dem Termin | „Erledigt“ öffnet für Benutzer, die Leistungen erfassen, die Karteikarte mit den vorgeschlagenen Leistungen (nicht bei verborgenen Namen); „Nachbereitung“ zeigt, was noch offen ist, und die versäumten Termine |
| Drucken | „Drucken …“: die Tagesliste. Den Terminzettel zum Mitgeben druckt die Karteikarte unter „Termine“ („Terminzettel drucken“) |
| Handy | „Einrichten“ → „Kalender auf dem Handy“ → „Kalender verbinden“: Anbieter wählen (iCloud, Nextcloud, GMX, WEB.DE, mailbox.org, Posteo oder ein anderer mit CalDAV), anmelden, Kalender wählen. Danach trägt openPrax die Termine von selbst dort ein. Nur für Inhaber |
| Andere Kalenderprogramme | „Drucken …“ → „Kalenderdatei“: Datei (`.ics`) speichern, auf Wunsch „Nach jeder Änderung aktualisieren“. Ob Namen darin stehen, stellt die Inhaberin oder der Inhaber unter „Einrichten“ ein |

Zu wissen:

- **Termine gehören nicht in die Karteikarte.** Was für die Behandlung wichtig
  ist, tragen Sie dort ein. Termine löscht openPrax nach der eingestellten
  Frist selbst (voreingestellt 3 Monate nach dem Tag). In Sicherungen bleiben
  sie bis zu einem Jahr.
- **Die Kalenderdatei ist nicht verschlüsselt.** Sie enthält nur Zeiten und
  das Wort „Belegt“. Nur die Inhaberin oder der Inhaber kann unter „Kalender
  einrichten“ Namen einschalten, nach einer Bestätigung. Namen von Menschen mit
  Termin sind Gesundheitsdaten; Handys kopieren Kalender oft in eine Cloud.
  Fragen Sie im Zweifel Ihre Datenschutzbeauftragte oder Ihren
  Datenschutzbeauftragten.
- **Der verbundene Kalender** bekommt nur Zeiten und das Wort „Belegt“, wenn
  Sie nicht ausdrücklich Namen wählen. Er geht nur in eine Richtung: Was Sie am
  Handy ändern, kommt nicht in openPrax an. Aktuell ist er, solange openPrax
  entsperrt ist und Internet hat. Nehmen Sie am besten einen eigenen Kalender
  für die Praxis und ein App-Passwort. Google und Microsoft lassen diese Art der
  Verbindung nicht zu.
- **Abrechnung** sieht den Kalender nicht.
- **Nur die eigenen Termine:** Unter „Kalender einrichten“ lässt sich
  einstellen, dass Therapeuten nur ihren eigenen Kalender sehen; dafür braucht
  jede und jeder dort einen Kalender mit dem eigenen Zugang.

## 4. Abrechnung

Einmalig einrichten (Praxisinhaber):

1. „Rechnungen“ → „Angaben“: Anschrift, Steuernummer und IBAN eintragen. Die
   Bankverbindung bestätigen Sie mit Ihrem Passwort, auch bei jeder Änderung. Wer
   während des Jahres von einem anderen Programm wechselt, legt dort auch fest,
   mit welcher Nummer es weitergeht. Nach dem Wiederherstellen einer älteren
   Sicherung bitte ebenso prüfen.
2. „Rechnungen“ → „Preisliste“: Leistungen aus der Beihilfeliste übernehmen
   oder eigene anlegen. Das GebüH darf openPrax nicht mitliefern; wer es als
   Tabelle hat, kann es als CSV-Datei einlesen. Es lassen sich mehrere
   Verzeichnisse einlesen und benennen, zum Beispiel eines je Versicherung und
   eines mit eigenen Ziffern. Die Datei braucht die Spalten Ziffer, Leistung
   und Betrag bis; möglich sind auch Betrag von, Gruppe und Hinweis.

Danach:

| Aufgabe | So geht es |
| --- | --- |
| Leistung erfassen | Karteikarte, Strg+G: Ziffer oder Text tippen, Enter übernimmt den ersten Treffer, Strg+Enter speichert |
| Nach dem Verzeichnis einer Versicherung abrechnen | Beim Erfassen neben der Suche unter „Preise aus“ das Verzeichnis wählen. openPrax merkt es sich für diesen Patienten und schlägt es beim nächsten Mal wieder vor |
| Leistung ändern | Links auf der Karteikarte anklicken, solange sie nicht auf einer Rechnung steht |
| Kosten vorher mitteilen | Karteikarte „Kosteninformation“: geplante Leistungen und Anzahl eintragen, „PDF erstellen“, dann „Drucken“ und unterschreiben lassen. Den unterschriebenen Bogen als Scan anhängen |
| Preisliste aushängen | „Rechnungen“ → „Preisliste“ → „Preisliste drucken“ |
| Rechnung schreiben | Karteikarte „Rechnung schreiben“ oder „Rechnungen“ → „Nicht abgerechnet“. Rechts steht die Vorschau; erst „Jetzt ausstellen“ vergibt die Nummer |
| Fehler auf einer Rechnung | Rechnung öffnen, „Stornieren“. openPrax legt gleich einen neuen Entwurf an |
| Zahlung eintragen | „Rechnungen“ → „Offen“, Rechnung öffnen, „Zahlung erfassen“ |
| Zahlungen vom Kontoauszug | Im Online-Banking die Umsätze im Format „CAMT“ (XML oder ZIP) herunterladen, dann „Rechnungen“ → „Kontoauszug“. Vorschläge ansehen, „Zahlungen buchen“. Die heruntergeladene Datei gehört zu den Buchungsbelegen: geschützt aufbewahren, nicht im Download-Ordner lassen |
| Bar bezahlt | Ins eigene Kassenbuch eintragen und die Rechnung als „Erledigt“ markieren. openPrax ist keine Kasse |
| Daten für die Steuerberatung | „Rechnungen“ → „Für die Steuer“: Liste, Buchungsstapel für DATEV oder Daten für die Betriebsprüfung wählen, Zeitraum einstellen, „Speichern“. Der Inhaber kann die Buchhaltung dazunehmen; die Konten für DATEV nennt die Steuerberatung. Die Datei ist nicht verschlüsselt: nur auf sicherem Weg weitergeben und danach löschen |
| Erinnern und mahnen | Überfällige Rechnung öffnen, „Zahlungserinnerung oder Mahnung“ |

Eine ausgestellte Rechnung lässt sich nicht mehr ändern oder löschen. Das
verlangt das Steuerrecht.

Ausgaben erfassen (Vorschau, nicht fachlich geprüft; Inhaber und Abrechnung):
„Buchhaltung“ öffnen, Beleg-Datei hineinziehen oder Strg+Umschalt+E drücken,
ausfüllen und mit Strg+Enter buchen. Eine falsche Buchung nehmen Sie unter
„Buchungen“ zurück und erfassen sie neu. Was vom Konto abging, steht nach dem
Einlesen des Kontoauszugs („Rechnungen“ → „Kontoauszug“) unter „Abbuchungen“.
Von dort geht es mit Name, Tag und Betrag in dasselbe Formular. Privates lassen
Sie stehen: Es wird nicht gespeichert.

Jahresübersicht (Vorschau; nur Inhaber): „Buchhaltung“ → „Jahr“. Zuerst unter
„Angaben zum Jahr“ die Fragen beantworten, dann unter „Zeilen“ die offenen
Punkte abarbeiten. Unter „Drucken und abschließen“ die Ausfüllhilfe drucken
oder speichern und, wenn das Jahr vorbei ist, abschließen. Am Ende der
Ausfüllhilfe steht das Anlageverzeichnis. Was aus der Zeit vor openPrax noch
abgeschrieben wird, tragen Sie unter „Anlagen“ ein.

Auswertung (Inhaber und Abrechnung): Seitenleiste „Auswertung“ oder Strg+K und
„Auswertung“, Jahr wählen, dann die Abschnitte ansehen. Leistungen,
Kostenträger, Patienten und Ausgaben sieht nur der Inhaber. Unter „Speichern
und drucken“ gibt es PDF und CSV; wo weniger als 5 Patientinnen und Patienten
dahinterstehen, steht darin „unter 5 Personen“ statt der Zahl.

## 5. Rezepte und Produkte

Einmalig einrichten (Praxisinhaber):

1. „Datenschutz“ → „Angaben der Praxis“: die Telefonnummer. „Benutzer“ → „Name
   und Beruf …“: die Berufsbezeichnung, die auf dem Blatt stehen soll. Fehlt
   etwas, nennt openPrax es beim Schreiben.
2. „Produkte“: Mittel anlegen, die Sie oft aufschreiben, oder als CSV-Datei
   einlesen. openPrax liefert keine Produkte mit. Tragen Sie bei „Abgabe“ ein,
   was auf der Packung steht; davon hängt ab, was sich verordnen lässt.

Danach:

| Aufgabe | So geht es |
| --- | --- |
| Rezept oder Empfehlung schreiben | Karteikarte, Strg+R: Mittel tippen, Enter übernimmt den ersten Treffer, Einnahmetext prüfen. Rechts steht die Vorschau; Strg+Enter stellt aus und druckt. Im Druckdialog „Tatsächliche Größe“ wählen, dann unterschreiben |
| Wie beim letzten Mal | Strg+R, Enter übernimmt das letzte Blatt. Was sich an den Produkten geändert hat, steht dabei |
| Rezept erneut drucken, zurückziehen | Links auf der Karteikarte unter „Rezepte“ das Blatt anklicken |
| Angewendetes Mittel eintragen | Karteikarte, Strg+M: Mittel, Menge und Charge („Ch.-B.“). Strg+Enter übernimmt es in den Eintrag, dort noch speichern |
| Rückruf einer Charge | „Produkte“ → „Charge suchen …“ zeigt, wer etwas daraus bekommen hat |
| Produkte verkaufen | „Produkte“ → „Verkauf …“ einschalten (nur Praxisinhaber, vorher mit der Steuerberatung klären). Preis beim Produkt eintragen, dann auf der Karteikarte „Mittel verkauft“ |

Verschreibungspflichtige Mittel dürfen Heilpraktikerinnen und Heilpraktiker
nicht verordnen; openPrax lehnt sie auf einem Privatrezept ab. Dosierungen und
Wechselwirkungen prüft openPrax nicht.

## 6. Datensicherung

openPrax sichert von selbst: beim Schließen des Fensters und einmal am Tag,
sobald die eingestellte Stunde erreicht (Vorgabe: 12 Uhr) und die Praxis
entsperrt ist. Jede Sicherung ist verschlüsselt und wird sofort geprüft; Sie
können währenddessen weiterarbeiten. „Jetzt sichern“ auf der Startseite geht
jederzeit zusätzlich.

- Ziel und Stunde stehen unter „Einstellungen“ → „Datensicherung“. Das Ziel
  gehört auf ein anderes Gerät (USB-Laufwerk, Netzlaufwerk): Eine Sicherung auf
  derselben Festplatte hilft nicht, wenn diese ausfällt.
- Fehlt das Ziel oder schlägt eine Sicherung fehl, steht das auf der Startseite
  und in der Statuszeile.
- Ist openPrax gesperrt, wenn Sie das Fenster schließen, entfällt die Sicherung.
  Sie wird nach der nächsten Anmeldung nachgeholt.
- „Wiederherstellung testen“ spielt die neueste Sicherung probeweise zurück –
  bitte mindestens alle drei Monate; die Startseite erinnert daran.
- Ältere Sicherungen werden automatisch ausgedünnt (7 tägliche, 4 wöchentliche,
  12 monatliche).

Einmal am Tag prüft openPrax nach der Anmeldung außerdem die Datenbank und das
Änderungsprotokoll. Findet es Abweichungen, zeigt die Startseite sie an, und
automatische Sicherungen halten an, damit keine gute Sicherung ersetzt wird.

Jede Sicherung und jeder Karteikarten-Ausdruck enthält einen Prüfwert des
Änderungsprotokolls. Passt eine ältere Sicherung nicht mehr dazu, meldet
openPrax das und löscht sie nicht.

## 7. Datenschutz-Funktionen

- **Behandlung abschließen** (Karteikarte): openPrax berechnet, bis wann die
  Akte aufzubewahren ist (10 Jahre, § 630f BGB).
- **Länger aufbewahren** (Karteikarte, nur Praxisinhaber): im Einzelfall und
  mit Grund, z. B. bei einem Behandlungsfehlervorwurf. Der Grund steht auch in
  einer Datenauskunft.
- **Aufbewahrung** (nur Praxisinhaber): Liste der Akten mit abgelaufener
  Frist, gesperrte Akten, Löschprotokoll. Einmal im Jahr erinnert die
  Startseite.
- **Akte sperren** (Art. 18 DSGVO): z. B. bei einem Löschwunsch während der
  Frist. Gesperrte Akten verschwinden aus allen Listen.
- **Akte löschen**: erst nach Fristablauf, nur durch die Praxisleitung.
- **Datenauskunft** (Art. 15 DSGVO): Karteikarte → „Datenauskunft“ erzeugt
  eine ZIP-Datei mit allem, was gespeichert ist, auch mit Rezepten, Rechnungen,
  Zahlungen und den Zeitpunkten der Zugriffe (ohne Namen). Bitte vor der
  Übergabe prüfen, ob darin andere Personen genannt sind.
- **Karteikarte als PDF**: ohne Rechnungen; „Mit Rechnungen“ nimmt Leistungen
  und Rechnungen dazu.
- **Unterlagen** (Seitenleiste „Datenschutz“, nur Praxisinhaber): Angaben der
  Praxis eintragen, dann Patienteninformation, Verarbeitungsverzeichnis,
  Schutzmaßnahmen, Folgenabschätzung und Verfahrensdokumentation als PDF
  speichern. Es sind Muster, keine Rechtsberatung: bitte prüfen und ergänzen.
- **Patienteninformation aushändigen**: Text prüfen und freigeben, dann auf der
  Karteikarte „Information drucken“ und „Heute ausgehändigt“.
- **Zugriffsprotokoll**: wer wann welche Akte geöffnet hat.

## 8. Benutzer und Rollen

Die Praxisinhaberin bzw. der Praxisinhaber sieht alles. Weitere Rollen:
Therapeut (Karteikarte, Rezepte und Leistungen; bitte nur an Personen
vergeben, die behandeln dürfen), Abrechnung (Stammdaten, Leistungen und
Rechnungen, keine Karteikarte) und Empfang (nur Stammdaten). Weitere
Benutzer legt die Inhaberin oder der Inhaber unter „Benutzer“ in der
Seitenleiste an; dort lassen sich auch Name, Beruf und Rolle ändern,
Passwörter zurücksetzen und Benutzer deaktivieren. Für das eigene Passwort und
für alles, was jemandem die Rolle Inhaber oder Zugang zu einem Inhaber-Konto
gibt, fragt openPrax nach Ihrem jetzigen Passwort.

Für die Einrichtung per Skript geht es auch mit dem mitgelieferten
Kommandozeilenprogramm (openPrax vorher schließen):

```sh
openprax-cli --dir <Datenverzeichnis> user-add --login <Ihr Anmeldename> \
  --neu tom --name "Tom Beispiel" --rolle Therapeut
```

Rollen: `Inhaber`, `Therapeut`, `Empfang`, `Abrechnung`.

## 9. Wo liegen die Daten?

Einstellungen → „Über openPrax“ zeigt das Datenverzeichnis. Alles darin ist
verschlüsselt. Zum Entfernen: Programm löschen, dann das Datenverzeichnis
(vorher sichern!).

## Rückmeldungen

Fehler und Wünsche bitte als Issue im Projekt melden – ohne echte
Patientendaten, auch nicht in Bildschirmfotos.

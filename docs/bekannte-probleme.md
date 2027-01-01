# Bekannte Einschränkungen – openPrax 0.1 (Alpha)

## Allgemein

- **Nur Testdaten.** Die Vorabversion ist nicht für echte Patientendaten
  freigegeben. Datenformat und Funktionen können sich bis 1.0 ändern;
  vorhandene Daten werden beim Aktualisieren automatisch übernommen (vorher
  wird gesichert), eine Garantie dafür gibt es vor 1.0 nicht.
- **Unsignierte Programme.** Windows und macOS warnen beim ersten Start
  (siehe Schnellstart).
- **Kein Terminmodul.** Termine und E-Mail folgen in späteren Phasen.
- **Ein Arbeitsplatz.** Die Daten können nicht von mehreren Rechnern
  gleichzeitig benutzt werden.
- **Aktualisieren mit einem Klick** geht beim AppImage und bei der
  Installation unter Windows. Das `.deb`-Paket und die Mac-Version öffnet
  openPrax zum Installieren. Flatpak, ZIP-Datei und Archiv müssen von Hand
  ersetzt werden. Windows fragt bei jeder neuen Version nach der Erlaubnis und
  nennt dabei einen unbekannten Herausgeber.
  Unter Windows und auf dem Mac ist das noch nicht auf einem echten Gerät
  erprobt.

## Bedienung

- **Dateiauswahl unter Linux** braucht den Desktop-Dienst
  `xdg-desktop-portal` (bei GNOME und KDE vorhanden). Fehlt er, öffnet
  „Durchsuchen …“ nichts; der Pfad kann dann eingetippt werden.
- **PDF-Vorschau** zeigt Seiten als Bild in Fenstergröße, ohne Zoom und ohne
  Textauswahl. Passwortgeschützte PDFs werden nicht angezeigt; sie lassen
  sich über „Exportieren“ öffnen.
- **Eigenes Passwort ändern** geht noch nicht selbst; der Praxisinhaber setzt
  es unter „Benutzer“ zurück.
- **Mausrad über einer Auswahlliste:** Gleich nach dem Auswählen wechselt das
  Mausrad den Eintrag, statt die Seite zu bewegen, solange der Zeiger auf der
  Liste steht. Bitte vor dem Weiterscrollen den Zeiger zur Seite nehmen.
- **Schriftgröße 200 % auf kleinen Bildschirmen** (etwa 1280 × 800): Ist in
  der Karteikarte die Anhangvorschau mit Export-Bestätigung offen, ist der
  untere Rand von „Speichern“ knapp abgeschnitten; in der schmalen linken
  Spalte werden lange Knopfbeschriftungen gekürzt. „Diagnosen erfassen“ ist
  breiter als das Fenster, und die Knöpfe darunter sind nicht zu sehen;
  Strg+Enter speichert trotzdem. Ein größeres Fenster behebt alles.
- **Screenreader** sind angebunden, aber noch nicht mit Betroffenen getestet.

## Sicherheit

- **Ruhezustand:** openPrax sperrt sich, bevor der Rechner einschläft. Ist
  gerade ein Dateiauswahl-Dialog offen oder läuft ein Wiederherstellungstest,
  wird erst nach dem Aufwachen gesperrt. Unter Linux braucht das systemd-logind (bei
  allen gängigen Distributionen vorhanden).
- **Drucken:** Zum Drucken öffnet openPrax eine unverschlüsselte Kopie im
  PDF-Programm; sie liegt im temporären Ordner des Benutzers. Hält das
  PDF-Programm sie unter Windows noch geöffnet, kann openPrax sie nicht sofort
  löschen und versucht es beim nächsten Sperren, Beenden oder Start erneut.
  Schließen Sie das PDF-Programm nach dem Drucken, vor allem beim Bogen mit
  dem Notfallschlüssel.
- **Exporte** (PDF, Datenauskunft, Anhänge) sind bewusst unverschlüsselt;
  openPrax fragt vorher nach und protokolliert sie.
- **Löschen nach Fristablauf:** In vorhandenen Datensicherungen bleibt eine
  gelöschte Akte enthalten, bis diese turnusgemäß ersetzt werden (etwa ein
  Jahr).
- **Automatische Sicherung** braucht eine entsperrte Praxis. Sie entfällt, wenn
  openPrax beim Schließen gesperrt ist oder der Rechner heruntergefahren wird,
  ohne dass das Fenster vorher geschlossen wurde. Nach der nächsten Anmeldung
  wird sie nachgeholt.
- **Sicherungsziel:** Voreingestellt ist ein Ordner auf demselben Rechner. Bitte
  auf ein USB- oder Netzlaufwerk umstellen.

## Abrechnung

- **Noch nicht steuerlich geprüft.** Eine Steuerberatung hat die Rechnungen und
  Abläufe noch nicht angesehen (P4-22).
- **Keine Kasse.** Barzahlungen lassen sich nicht erfassen.
- **Der Text der Kosteninformation** und der Honorarvereinbarung ist ein Muster,
  keine Rechtsberatung, und noch nicht anwaltlich geprüft.
- **Daten für die Steuerberatung und die Betriebsprüfung** hat noch niemand in
  DATEV oder in der Prüfsoftware IDEA eingelesen. Die vorgeschlagenen Konten
  sind nicht abgestimmt. Bitte die erste Datei gemeinsam mit der
  Steuerberatung prüfen.
- **Bar bezahlte Rechnungen** stehen in diesen Dateien ohne Zahlung, denn das
  Geld steht im eigenen Kassenbuch.
- **Kontoauszüge** liest openPrax nur im Format CAMT, nicht MT940 oder CSV. Das
  Einlesen ist mit nachgebauten Auszügen nach der Beschreibung der Deutschen
  Kreditwirtschaft geprüft, noch nicht mit Dateien echter Banken.
- **Zwei gleiche Zahlungen am selben Tag** (gleicher Name, Betrag und Text)
  erkennt openPrax nur, wenn beide in derselben Datei stehen. Stehen sie in
  verschiedenen Dateien, gilt die zweite als Wiederholung und wird ausgelassen.
  Die Zusammenfassung nennt solche Fälle; bitte die zweite von Hand erfassen.
- **Rückgaben der Bank**, etwa eine geplatzte Lastschrift, zählt openPrax beim
  Einlesen nur. Die Zahlung muss auf der Rechnung zurückgenommen werden.
- **Nach dem Wiederherstellen einer älteren Sicherung** fehlen Rechnungen, die
  danach verschickt wurden. openPrax weist darauf hin; die nächste Nummer muss
  die Praxisleitung unter „Rechnungen“, „Angaben“ selbst höher setzen.
- **Korrekturen nach dem Export:** Wird eine Zahlung zurückgenommen, deren
  Zeitraum schon an die Steuerberatung ging, zeigt openPrax das unter „Für die
  Steuer“ an. Eine eigene Korrekturdatei für DATEV gibt es noch nicht.
- **Kleinunternehmer:** openPrax überwacht die Umsatzgrenzen nicht. Beginn und
  Ende der Regelung trägt die Praxis ein.
- **Das GebüH** liegt nicht bei. Die mitgelieferte Liste der Beihilfe weicht
  stellenweise davon ab.
- **Rechnungen gehen nur auf Papier oder als PDF-Datei** hinaus, nicht per
  E-Mail und nicht als E-Rechnung. Für Rechnungen an Privatpersonen ist keine
  E-Rechnung vorgeschrieben.
- **Rechnungen aus dem vorigen Programm** werden nicht übernommen. Sie müssen
  dort oder als PDF weiter aufbewahrt werden.

## Buchhaltung (Vorschau)

- Niemand hat die Buchhaltung fachlich geprüft. Sie ersetzt keine
  Steuerberatung, und openPrax sendet nichts an das Finanzamt.
- Solange die Fragen zum Jahr (Reiter „Jahr“) nicht beantwortet sind, bucht
  openPrax ohne Abzug von Vorsteuer, und der Sammelposten lässt sich nicht
  wählen.
- Der Verkauf einer Anlage (Kategorie „Verkauf einer Anlage“) wird nicht mit
  der Anlage im Verzeichnis verknüpft. Den Abgang tragen Sie dort selbst ein.
- Das Drucken der Ausfüllhilfe steht nicht im Zugriffsprotokoll, das
  Speichern schon.
- Der Buchungsstapel für DATEV enthält keine Abschreibungen, Pauschalen und
  anderen Angaben zum ganzen Jahr. Sie stehen in der Ausfüllhilfe.
- Die Anlage EÜR für 2027 gibt es noch nicht. Bis openPrax sie kennt, stehen
  auf der Seite „Jahr“ für 2027 nur die Kennzahlen, keine Zeilennummern.
- Mehrere Stücke in einer Anlage lassen sich nur zusammen verkaufen oder
  ausmustern. Was einzeln gehen kann, bitte einzeln erfassen.
- Wird eine Buchung zu einer Anlage zurückgenommen und mit einem anderen Betrag
  neu erfasst, bleiben die Kosten im Verzeichnis, wie sie waren. Die Seite „Jahr“
  weist darauf hin; ändern müssen Sie sie unter „Anlagen“.
- Mit einer Akte löscht openPrax nach Ablauf der Frist auch die Zahlungen der
  Person. Ist das Jahr dieser Zahlungen dann noch nicht abgeschlossen, fehlen
  sie in seinen Summen. Bitte jedes Jahr abschließen.
- Eigenbeleg, neue Anlage und „Beträge zum Jahr“ werden nicht zwischengespeichert:
  Was noch nicht eingetragen ist, geht beim Sperren oder beim Wechsel des
  Reiters verloren. Beim Buchen bleiben die Eingaben erhalten.
- Zu einer Buchung gehört in der Oberfläche höchstens ein Beleg.
- Ein Geschenk je Zeile: für mehrere Empfänger je eine Zeile anlegen.
- Dateien im Beleg-Ordner übernimmt openPrax erst, wenn Sie es sagen, und
  löscht sie dann dort. Gelöscht heißt nicht überschrieben.
- Eine E-Rechnung sagt nicht, wann gezahlt wurde: Der Tag der Zahlung bleibt
  leer. Ist auf ihr ein Teil abgezogen (zum Beispiel Pfand), tragen Sie die
  Beträge selbst ein.

## Auswertung

- Monatssummen der Einnahmen und Rechnungen und die offenen Posten werden auch
  in Datei und Ausdruck vollständig ausgegeben, auch wenn nur eine Rechnung
  dahintersteht. Geben Sie sie bei sehr wenigen Rechnungen nicht weiter.
- Die Namen der Leistungen stehen so in Datei und Ausdruck, wie sie auf den
  Rechnungen stehen. Ein Name einer Person darin kommt also mit.
- Die Auswertung wird beim Öffnen berechnet; bei sehr großen Beständen dauert
  das spürbar.

## Kalender

- **Noch nicht rechtlich geprüft.** Die Löschfrist von 3 Monaten ist eine
  Einschätzung, keine Vorgabe (keine Quelle nennt eine Zahl). Die Texte zur
  Kalenderdatei mit Namen und die Datenschutz-Unterlagen zum Kalender hat noch
  keine Datenschutzbeauftragte oder Anwältin angesehen (P5-26).
- **Die Kalenderdatei ist nicht verschlüsselt** und läuft nur in eine Richtung:
  Änderungen im Handy kommen nicht zurück. Mit eingeschalteten Namen liegen
  Gesundheitsdaten offen auf dem Handy und womöglich in einer Cloud. Schalten
  Sie die Namen aus, schreibt openPrax die Datei neu; Kopien auf Handys und in
  Clouds lassen sich nicht zurückholen. Ist der Ort der Datei (Stick) dann
  nicht erreichbar, enthält sie noch Namen; openPrax warnt und ersetzt sie
  sobald der Ort wieder da ist.
- **Kalender auf dem Handy: noch nicht mit echten Konten erprobt.** Getestet
  ist die Verbindung mit einem nachgestellten Anbieter. Klappt sie bei Ihrem
  nicht, sagt openPrax warum und verbindet nichts; bitte melden Sie das.
  - Nur in eine Richtung. Ein am Handy gelöschter Eintrag kommt wieder; ein dort
    geänderter bleibt geändert, bis sich der Termin in openPrax ändert.
  - Das Handy ist so aktuell wie die letzte Übertragung: Ist openPrax gesperrt
    oder der Rechner aus, zeigt es den alten Stand, auch alte Namen.
  - Verbinden Sie nur auf einem Rechner: Läuft dieselbe Praxis noch einmal,
    etwa aus einer Sicherung zum Ausprobieren, nehmen beide einander die
    Einträge weg. Trennen Sie dort den Kalender nicht, das würde sie ebenfalls
    löschen, sondern lassen Sie diesen Rechner offline.
  - Nicht mit Google, Outlook.com und Microsoft 365, und nicht in der
    Flatpak-Fassung.
- **Keine Erinnerungen.** openPrax verschickt nichts an Patienten.
- **Kein Ausfallhonorar.** Versäumte Termine werden nur aufgelistet, es entsteht
  keine Rechnung (wartet auf eine Steuerberatung, P5-21).
- **Feiertage:** Die Tabelle ist ab 2017 gesichtet, bei sechs Ländern am
  Gesetzestext. Ändert ein Land sein Gesetz, tragen Sie einen eigenen
  Schließtag ein.
- **„Namen verbergen“ ist nur für den Bildschirm:** „Namen verbergen“ gilt nicht
  für Ausdrucke und nicht für die Kalenderdatei.
- **Nur die eigenen Termine:** Wer so eingeschränkt ist, hat keine
  Raumansicht (sie sähe freier aus, als der Raum ist); ob ein Raum belegt ist,
  sagt openPrax beim Eintragen. Abwesenheiten der anderen zeigt der Kalender
  dann nicht an. Ohne eigenen Kalender nennt die Befehlspalette „Neuer Termin“
  trotzdem und führt nur zur Erklärung.
- **Ein Bedientest mit Zielgruppe** steht noch aus (P5-27).

## Rezepte und Produkte

- **Noch nicht rechtlich geprüft.** Aufbau und Überschrift des Blatts
  („Privatrezept“), die Sperre für verschreibungspflichtige Mittel und der
  Verkauf beruhen auf eigener Prüfung der Gesetze; eine Anwältin oder ein
  Anwalt und eine Steuerberatung haben sie noch nicht angesehen (P6-21). Ob
  mit einer auf ein Gebiet beschränkten Erlaubnis (zum Beispiel Psychotherapie)
  ein Rezept geschrieben werden darf, müssen Sie selbst klären.
- **Keine Arzneimitteldaten.** openPrax kennt keine Mittel und prüft weder
  Dosierung noch Wechselwirkungen oder Allergien. Ob ein Mittel
  verschreibungspflichtig ist, weiß es nur aus Ihrer Eintragung unter „Abgabe“;
  bei freiem Text kann es das nicht erkennen.
- **Nur auf Papier.** Kein E-Rezept. Das Blatt muss unterschrieben werden.
- **Druckgröße:** Manche Drucker verkleinern A6 und A5 von selbst oder ziehen
  das Papier nicht ein. Bitte „Tatsächliche Größe“ wählen oder das Blatt „auf
  einem A4-Blatt, zum Abschneiden“ drucken.
- **Suche nach einer Charge:** In der Karteikarte findet sie abweichende
  Schreibweisen (Leerzeichen, Bindestriche) nur, wenn „Ch.-B.“ davor steht, wie
  es Strg+M einträgt. Sonst muss die Nummer so geschrieben sein wie gesucht.
  Gesperrte Akten werden nur gezählt; ihr Name erscheint nicht.
- **Kein Lager:** openPrax führt keine Bestände und keine Verfallsdaten.
- **„Mittel verkauft“:** Ein angefangener, noch nicht erfasster Verkauf geht
  beim Sperren verloren, wie bei „Leistungen erfassen“.

## Übernahme aus anderen Programmen

- Aus Excel- und CSV-Dateien und Access-Datenbanken werden nur Stammdaten
  übernommen.
- **SoliPrax:** Gelesen werden die Datei „Patientendaten.xls“ und je Patient die
  „Patientenakte … .rps“ und die Auskunft nach DSGVO (PDF). Erfasste Leistungen,
  Rechnungen, Anhänge und Bilder in Texten enthalten sie nicht; das alte
  Programm oder Ausdrucke daraus müssen bis zum Ende der Aufbewahrungsfristen
  lesbar bleiben. Beide Dateien je Patient kennen wir bisher nur aus einer
  Installation: Bitte Karteikarten nach dem Import vergleichen. Eine unbekannte
  Datei lehnt openPrax ganz ab. Anamnese, Befunde und Medikation haben in
  SoliPrax kein Datum; sie stehen unter dem Tag, an dem die PDF-Datei entstand,
  und sagen das dazu. Diagnosen kommen als Text, ohne ICD-Code.
  Angaben ohne eigenes Feld stehen in der Notiz, auch wer statt des Patienten
  die Rechnung bekommt: Beim Schreiben einer Rechnung den Empfänger prüfen. Eine
  in SoliPrax vermerkte Einwilligung ersetzt keinen Eintrag unter
  „Einwilligungen“. Abrechnungsarten, die mit „PKV“ beginnen, werden zu
  „Privat“, unbekannte zu „Selbstzahler“.
- Geschlecht und Versicherungsart werden nur als Wort oder übliche Abkürzung
  erkannt, nicht als Zahlenschlüssel anderer Programme.

## Kataloge

- **ICD-10-GM** muss aus dem eigenen BfArM-Download importiert werden
  (ClaML-XML, TXT-Datei `…syst_kodes.txt` oder CSV); openPrax darf den
  Katalog nicht mitliefern.

## Plattformen

- **Linux:** `.deb`, AppImage und das Archiv benötigen glibc 2.35 oder
  neuer. Das AppImage legt keinen Eintrag im Anwendungsmenü an.
- **ARM64 (Windows, Linux):** automatisch gebaut und getestet, aber noch nicht
  auf einem echten Praxisrechner ausprobiert.
- **Windows:** Das Installationsprogramm unterscheidet Vorabversionen nicht
  nach ihrer Reihenfolge; es ersetzt auch eine neuere durch eine ältere.
- **Leistung** ist auf dem Entwicklungsrechner gemessen (alle Zielwerte
  deutlich unterschritten, siehe `docs/performance.md`), auf dem
  Referenz-Laptop noch nicht.

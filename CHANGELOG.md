# Änderungsprotokoll

Alle nennenswerten Änderungen für Anwenderinnen und Anwender. Format nach
[Keep a Changelog](https://keepachangelog.com/de/1.1.0/), Versionen nach SemVer.

## [Unveröffentlicht]

## [0.1.0-alpha.8] – 2027-01-01

Vorabversion (nur Testdaten). Buchhaltung als Vorschau, Auswertung, zwei
Änderungen aus den Rückmeldungen.

### Neu
- **Buchhaltung, Vorschau** (Seitenleiste „Buchhaltung“, für Inhaber und
  Abrechnung). Noch niemand hat sie fachlich geprüft, sie ersetzt keine
  Steuerberatung, und openPrax sendet nichts an das Finanzamt.
  - Belege hinzufügen, hineinziehen oder aus einem eigenen Beleg-Ordner
    übernehmen (unter „Einstellungen“, aus, bis Sie ihn wählen), ansehen,
    mit Grund aussortieren und zurückholen; Eigenbeleg, wenn es keine
    Rechnung gibt.
  - „Ausgabe buchen“ (Strg+Umschalt+E) neben dem Beleg: was fehlt, steht am
    Feld. Kategorie und privater Anteil werden wie beim letzten Mal
    vorgeschlagen, eine E-Rechnung füllt das Formular bis auf den Zahltag
    aus, Eingaben bleiben auch beim Sperren erhalten.
  - Journal mit Suche, „Sonstige Einnahme“, Zurücknehmen mit Grund und neu
    Erfassen mit den alten Werten.
  - „Anlagen“ (nur Inhaber): Liste mit Kosten und Wert am Jahresende,
    Abschreibung Jahr für Jahr, Zahlungen und Verlauf; Anlage aus der Zeit vor
    openPrax mit ihrem Buchwert erfassen, ändern, als verkauft, ausgemustert
    oder privat übernommen kennzeichnen, Sonderabschreibung, als Irrtum
    kennzeichnen.
  - „Jahr“ (nur Inhaber): Fragen zum Jahr ohne Vorauswahl, offene Punkte mit
    dem Weg dorthin, die Zeilen der Anlage EÜR mit den Posten dahinter,
    Pauschalen, private Nutzung und Monatssummen der Bareinnahmen,
    Ausfüllhilfe als PDF drucken oder speichern (auch CSV), Festschreiben,
    wieder öffnen mit Begründung, Jahr abschließen.
  - Anlageverzeichnis mit einer Zeile je Anlage am Ende der Ausfüllhilfe und
    als CSV, dazu die Liste der sofort abgezogenen Gegenstände über 250 € je
    Stück ohne Umsatzsteuer.
  - Kontoauszug: „Abbuchungen“ zeigt, was abging, mit passendem Beleg,
    letzter Kategorie und einem Hinweis, falls es schon gebucht sein könnte.
    „Buchen …“ füllt das Formular aus. Auch Eingänge ohne Rechnung lassen sich
    von dort als andere Einnahme buchen. Privates bleibt ungespeichert.
  - „Aufbewahrung“ zeigt je Steuerjahr, bis wann die Buchhaltung bleiben muss.
    Danach lässt sich ein festgeschriebenes Jahr als Ganzes löschen.
  - „Für die Steuer“ (nur Inhaber): Der Buchungsstapel für DATEV enthält auf
    Wunsch auch Ausgaben und andere Einnahmen. openPrax nennt die Konten, die
    der Zeitraum braucht, und schlägt keine Nummern vor. Den Daten für die
    Betriebsprüfung liegen Buchungen, Belegliste und Anlagen bei, auf Wunsch
    auch die Dateien der Belege.
  - Die Verfahrensdokumentation beschreibt die Buchhaltung, sobald sie genutzt
    wird, mit einer Arbeitsanweisung zum Einscannen von Papierbelegen.
    Verarbeitungsverzeichnis, Folgenabschätzung und Schutzmaßnahmen nennen
    Buchhaltung und Auswertung. Alles Muster, noch nicht geprüft.
- **Auswertung** (Seitenleiste „Auswertung“, für Inhaber und Abrechnung): das
  gewählte Jahr neben dem Jahr davor. Einnahmen und Rechnungen je Monat als
  Diagramm und Tabelle, offene Posten nach Alter, Zahlungsdauer; nur für
  Inhaber auch Leistungen, Kostenträger, neue und wiederkehrende Patienten,
  Ausgaben und vorläufiges Ergebnis. Als PDF oder CSV speichern oder drucken;
  dort fehlen Angaben zu Gruppen von weniger als 5 Patientinnen und Patienten.

### Geändert
- **„Inaktiv“ in der Patientenliste:** Wer einen kommenden Termin hat, gilt
  jetzt als aktiv, auch wenn der letzte Besuch länger als ein Jahr her ist.
  Abgesagte Termine zählen nicht.
- **„Preise aus“ je Patient gemerkt:** Beim Erfassen steht wieder das
  Verzeichnis, mit dem Sie bei diesem Patienten zuletzt Leistungen gespeichert
  haben, zum Beispiel das seiner Versicherung. Es lässt sich jedes Mal ändern.
  Wird das Verzeichnis gelöscht, steht dort wieder „Preisliste“.
- **Patientenexport:** enthält jetzt auch das gemerkte Verzeichnis. Neuer
  Aufbau: `schema/patient-export-v5.json`.

### Behoben
- **Produktliste einlesen:** Ein Preis über 10.000 € wird jetzt schon beim
  Vergleich mit seiner Zeile genannt, und die übrigen Zeilen lassen sich
  einlesen. Bisher brach erst das Speichern ab, und nichts wurde übernommen.
  Ein Einnahmehinweis, der nur aus Steuerzeichen besteht, gilt als leer.
- **Ende der Seite erreichbar:** Bei großer Schrift oder schmalem Fenster ließen
  sich „Start“, „Einstellungen“, „Datenschutz“, „Preisliste“ und die Anleitung
  zum Import nicht ganz nach unten scrollen; Knöpfe am Ende waren mit Maus und
  Tastatur nicht zu erreichen.
- **Datensicherung:** Wurde eine ältere Sicherung wiederhergestellt und danach
  eine Datei noch einmal hinzugefügt, die schon im Sicherungsziel lag, war diese
  Datei in den folgenden Sicherungen nicht lesbar, obwohl openPrax Erfolg
  meldete. Neue Dateien sind davon nicht mehr betroffen. Haben Sie schon einmal
  eine Sicherung wiederhergestellt, prüfen Sie die jetzige mit „Wiederherstellung
  testen“ oder sichern Sie einmal in einen neuen, leeren Ordner.

### Sicherheit
- **PDF-Dateien:** Eine absichtlich verformte PDF-Datei konnte openPrax beim
  Hinzufügen für lange Zeit anhalten. Jetzt bricht das Lesen ab.
- **Linux:** Die Bibliothek zbus ist aktualisiert (RUSTSEC-2026-0752). Die
  Verbindung zu Hilfsmitteln wie einem Bildschirmleser hätte hängen bleiben
  können. Dass openPrax davon betroffen war, ist nicht nachgewiesen.

## [0.1.0-alpha.7] – 2026-12-31

Vorabversion (nur Testdaten). Aus den Rückmeldungen der ersten Praxen.

### Neu
- **Status, Filter und Reihenfolge in der Patientenliste:** Unter der Suche
  stehen „Status“ (Alle, Aktiv, Inaktiv, Verstorben) und „Reihenfolge“ (Zuletzt
  behandelt oder Alphabetisch); „Weitere anzeigen“ führt die Liste fort.
  „Inaktiv“ ist, wer seit mehr als einem Jahr keinen Eintrag und keine Leistung
  hat; kommende Termine zählen dabei nicht.
- **Verstorben:** beim Bearbeiten der Stammdaten ankreuzen. Der Status steht in
  der Liste, der Befehlspalette, bei der Terminwahl und auf der Karteikarte;
  beim Eintragen eines Termins kommt ein Hinweis. Die Aufbewahrungsfrist ändert
  sich dadurch nicht.
- **Mehrere Gebührenverzeichnisse mit Namen:** Unter „Rechnungen“,
  „Preisliste“ lassen sich jetzt bis zu 50 Listen als CSV-Datei einlesen, zum
  Beispiel eine je Versicherung und eine mit eigenen Ziffern, umbenennen,
  neu einlesen und löschen. Ihr bisheriges Verzeichnis heißt jetzt „Eigenes
  Verzeichnis“.
- **Preise beim Erfassen wählen:** Neben der Suche steht „Preise aus“:
  Preisliste, Beihilfe des Bundes oder eines Ihrer Verzeichnisse. Bei einer
  neuen Karteikarte steht wieder „Preisliste“.
- **Kalender auf dem Handy:** Unter „Kalender einrichten“ lässt sich der
  Kalender mit einem Anbieter verbinden (iCloud, Nextcloud, GMX, WEB.DE,
  mailbox.org, Posteo und andere mit CalDAV). openPrax trägt die Termine dort
  von selbst ein, nimmt abgesagte wieder heraus und rührt andere Einträge nicht
  an. Übertragen werden nur Zeiten und „Belegt“; Namen nur, wenn Sie es
  ausdrücklich wählen. Nur in eine Richtung, nicht mit Google und Microsoft.
- **Neue Arten von Einträgen:** „Spontanbericht“ (S:) und „Überlegungen“ (Ü:).
  Alle Arten, auch „Medikation“, stehen jetzt in einer Liste über dem neuen
  Eintrag.
- **Behandlungsvertrag:** ein eigener Punkt unter „Einwilligungen“, mit dem Tag
  der Unterschrift. Vorgeschlagen wird, was noch fehlt.

### Sicherheit
- **Linux:** Ein anderes Programm auf demselben Rechner konnte openPrax mit
  einer einzigen Nachricht den Arbeitsspeicher füllen lassen oder die Verbindung
  kappen, über die der Ruhezustand angekündigt wird (Sicherheitslücken
  RUSTSEC-2026-0740 und -0741 in den Bibliotheken zbus und zvariant).
  Patientendaten waren dadurch nicht lesbar.

## [0.1.0-alpha.6] – 2026-12-28

Vorabversion (nur Testdaten). Aus den ersten Rückmeldungen.

### Neu
- **Später nachtragen:** Über dem neuen Eintrag steht jetzt der
  „Behandlungstag“. Er ist heute, bis Sie „Gestern“ drücken oder einen
  beliebigen früheren Tag eingeben, zum Beispiel „Freitag“, „23.12.“ oder
  „23.12. 14:30“. Einträge, Diagnosen und Leistungen bekommen diesen Tag, und
  so steht er auch auf der Rechnung. Am Eintrag bleibt sichtbar, wann er
  geschrieben wurde. Der Tag bleibt auch erhalten, wenn openPrax sich sperrt.
- Die Art eines Eintrags lässt sich ausschreiben: „Befund: …“ statt „B: …“.
  Das geht für alle Arten, auch „Verlauf:“, „Aufklärung:“, „Einwilligung:“ und
  „Brief:“.

### Geändert
- Das Fenster öffnet sich maximiert. Wer das nicht möchte, schaltet es in den
  Einstellungen unter „Darstellung“ aus.

## [0.1.0-alpha.5] – 2026-12-28

Vorabversion (nur Testdaten).

### Neu
- **Kalender** (Seitenleiste „Kalender“, Strg+T):
  - Tag, Woche, Monat und Liste, für jede behandelnde Person und jeden Raum.
    Alles geht auch ohne Maus; F1 zeigt die Tasten.
  - Neuer Termin von jeder Seite aus mit Strg+Umschalt+T und einer Zeile, zum
    Beispiel „fr 9:30 müller folgetermin“. Was nicht eindeutig ist, fragt
    openPrax nach. Überschneidungen, Abwesenheiten, Feiertage und Zeiten
    außerhalb der Arbeitszeit werden vor dem Eintragen genannt.
  - Termine auch für Personen ohne Akte, nur mit Name und Telefon. Später
    lassen sie sich einer Akte zuordnen.
  - Verschieben, absagen (mit Zeitpunkt der Absage), „angekommen“, „erledigt“
    und „nicht erschienen“; der Verlauf zeigt, wer wann was geändert hat.
  - Drucken: Tagesliste, auf Wunsch mit Geburtsdatum und Telefon, und ein
    Terminzettel zum Mitgeben.
  - Kalenderdatei (`.ics`) für das Handy, auf Wunsch nach jeder Änderung
    aktualisiert. Sie enthält nur belegte Zeiten, keine Namen. Wer Namen
    darin sehen möchte, kann das unter „Kalender einrichten“ einschalten (nur
    die Inhaberin oder der Inhaber, nach einem Hinweis, den man bestätigt):
    Dann steht der Name der Person mit Termin in der Datei, sonst nichts.
    Gesperrte Akten und Sperrzeiten bleiben „Belegt“. Beim Ausschalten
    schreibt openPrax die Datei, die es aktuell hält, sofort ohne Namen neu;
    klappt das nicht, sagt es, dass sie noch Namen enthält. Kopien auf
    Handys lassen sich nicht zurückholen. Das Zugriffsprotokoll vermerkt, ob
    eine Datei Namen enthielt.
  - Die Inhaberin oder der Inhaber kann unter „Kalender einrichten“
    einstellen, dass Therapeuten nur die Termine im eigenen Kalender sehen und
    ändern. Voreingestellt sehen weiter alle alles; Empfang und Inhaber sehen
    immer alle. Verborgen werden nur die Termine: Dass eine Zeit, ein Raum oder
    eine Person mit Termin belegt ist, sagt openPrax weiterhin. Wer keinen
    eigenen Kalender hat, sieht dann keinen Termin. Das Verzeichnis von
    Verarbeitungstätigkeiten nennt, was eingestellt ist.
  - Die Kalenderdatei, die openPrax aktuell hält, wird jetzt auch nach dem
    Sperren und Entsperren einer Akte, nach einer Namenskorrektur, nach dem
    Löschen einer Akte und nach dem täglichen Löschen alter Termine neu
    geschrieben, nicht nur nach einer Terminänderung. Klappt das nicht, steht
    unten im Fenster eine Meldung, auf jeder Seite, und sie sagt, wenn die
    alte Datei noch Namen enthält.
  - Fehler beim Speichern der Kalenderdatei werden auf Deutsch erklärt (Ordner
    nicht erreichbar, keine Berechtigung, kein Platz).
  - Bei großer Schrift bleibt die Leiste unten mit den Warnungen (Sicherung,
    Auffälligkeiten in den Daten, Datum, Kalenderdatei) immer im Fenster; die
    Seitenleiste lässt sich dafür scrollen, mit Tab wie bisher.
  - Im schmalen Fenster oder bei großer Schrift lässt sich die Seite zum
    Drucken und zur Kalenderdatei jetzt bis zum Ende erreichen.
  - Die Datenschutz-Unterlagen kennen jetzt den Kalender: Verzeichnis von
    Verarbeitungstätigkeiten (Termine und Kalenderdatei), Maßnahmen,
    Folgenabschätzung und Patienteninformation. **Die Patienteninformation
    ist dadurch wieder ein Entwurf, auch wenn Sie die alte schon freigegeben
    haben:** Bitte lesen Sie sie neu durch und geben Sie sie noch einmal frei.
  - „Heute“ auf der Startseite: wer kommt, mit Tasten für „angekommen“,
    „erledigt“ und die Karteikarte. Ein falscher Schritt lässt sich dort
    zurücknehmen.
  - „Erledigt“ öffnet die Karteikarte und schlägt die Leistungen der
    Terminart vor. Erfasst wird erst, was Sie speichern. Sind die Namen
    verborgen, öffnet sich nichts von selbst.
  - „Nachbereitung“: Termine früherer Tage, die noch offen sind, und erledigte,
    zu denen in der Karteikarte weder ein Eintrag noch eine Leistung steht.
    Die Startseite nennt, wie viele es sind. Dazu die Liste der versäumten und
    kurzfristig abgesagten Termine; wer eine Forderung hat, kann sie dort
    behalten. Bei jedem steht, wann er gelöscht wird.
  - Serien: „Wiederholen“ im Terminformular. Sie geben Abstand in Wochen und
    Anzahl selbst ein (höchstens 52 Termine, höchstens 24 Monate voraus). Die
    Vorschau nennt je Datum Feiertag, Abwesenheit, Zeiten außerhalb der
    Arbeitszeit und Überschneidungen; einzelne Termine lassen sich überspringen
    oder verlegen, bevor etwas gespeichert wird. Die Uhrzeit bleibt auch bei
    der Zeitumstellung gleich; eine Zeit, die es nicht gibt, wird abgelehnt.
    Beim Verschieben und Absagen: „Nur dieser Termin“ oder „Dieser und alle
    folgenden“.
  - „Freie Zeit suchen“: die nächsten zehn freien Zeiten für Dauer, Behandler
    und Raum, auf Wunsch nach Wochentagen und Vor- oder Nachmittag. Ein Klick
    oder Enter übernimmt die Zeit in den Termin. Die Befehlspalette kennt
    „Terminserie anlegen“ und „Freie Zeit suchen“.
  - Termine auf der Karteikarte: die nächsten, auf Wunsch alle, dazu neuer
    Termin und Terminzettel.
  - Wer die Karteikarte von einem früheren Termin aus öffnet, dokumentiert mit
    dessen Datum; „eingetragen am“ steht dabei. „Nicht erschienen“ und Absagen
    lassen sich als Entwurf in die Karteikarte übernehmen.
  - Beim Abschließen einer Behandlung, Sperren und Löschen weist openPrax auf
    kommende Termine hin und sagt sie auf Wunsch ab.
  - „Namen verbergen“ zeigt nur Anfangsbuchstaben, wenn andere auf den
    Bildschirm sehen können.
  - „Kalender einrichten“ (nur Praxisinhaber): Behandler, Räume,
    Arbeitszeiten, Abwesenheiten ohne Angabe von Gründen, Terminarten mit
    Leistungen, Feiertage nach Bundesland, Raster und Absagefrist.
  - Vergangene Termine löscht openPrax nach der eingestellten Frist von
    selbst. Passt das Datum des Computers nicht zum letzten Mal, fragt
    openPrax erst nach.
- **Rezepte und Produkte** (für Praxisinhaber und Therapeuten):
  - Eigene Produktliste (Seitenleiste „Produkte“) mit PZN, Abgabe und üblichem
    Einnahmetext. openPrax liefert keine Produkte mit. Änderungen werden als
    neue Fassung gespeichert.
  - Produktliste aus einer CSV-Datei einlesen und als CSV speichern. Vor dem
    Einlesen zeigt openPrax, was neu ist und was sich ändert; ein anderer
    Einnahmetext oder eine andere Abgabe wird nur übernommen, wenn Sie das
    ankreuzen.
  - Privatrezept und Empfehlung auf A6, A5 oder A4, auch in der Ecke eines
    A4-Blatts zum Abschneiden. Die Vorschau ist genau das spätere Blatt.
    Öffnen mit Strg+R auf der Karteikarte; ein unfertiges Blatt bleibt als
    Entwurf erhalten.
  - Mittel, die in der Produktliste als verschreibungspflichtig gekennzeichnet
    sind, lassen sich nicht auf ein Privatrezept setzen (§ 48 AMG). Auf einer
    Empfehlung steht dabei, dass nur eine Ärztin oder ein Arzt sie verordnen
    kann.
  - Ein früheres Blatt wiederholen: openPrax nennt, was sich an den Produkten
    seitdem geändert hat.
  - Jedes Blatt steht als Eintrag in der Karteikarte und lässt sich mit
    Begründung zurückziehen. Blätter sind in Karteikarten-PDF, Datenauskunft
    und Löschung enthalten.
  - Angewendete Mittel mit Menge und Charge eintragen (Strg+M) und für einen
    Rückruf suchen, wer etwas aus einer Charge bekommen hat. Die Suche steht im
    Zugriffsprotokoll.
  - Produkte verkaufen: ausgeschaltet, bis die Praxisleitung es unter
    „Produkte“, „Verkauf …“ einschaltet. Verkäufe stehen mit 7 % oder 19 %
    Umsatzsteuer auf der Rechnung. Apothekenpflichtige und
    verschreibungspflichtige Arzneimittel lassen sich nicht verkaufen
    (§ 43 AMG).
  - openPrax prüft keine Dosierung und keine Wechselwirkungen und schlägt keine
    Mittel vor.
- Benutzer: Name und Berufsbezeichnung lassen sich ändern („Name und
  Beruf …“, nur Praxisinhaber). Die Berufsbezeichnung steht auf den Blättern,
  die diese Person ausstellt. Frühere Namen bleiben vermerkt, Ausgestelltes
  bleibt wie gedruckt.
- Die Datenschutz-Unterlagen und die Verfahrensdokumentation beschreiben jetzt
  auch Rezepte, Produkte und Verkäufe. Eine schon freigegebene
  Patienteninformation muss neu freigegeben werden.
- Beim Schließen des Fensters gehen angefangene Einträge und Entwürfe von
  Rechnungen und Rezepten nicht mehr verloren, auch wenn openPrax gerade mit
  etwas anderem beschäftigt ist.

### Geändert
- Datenauskunft (Art. 15 DSGVO): enthält jetzt auch Rezepte und verkaufte
  Produkte. Neuer Aufbau: `schema/patient-export-v3.json`.
- Das Programm ist trotz Kalender und Rezepten kaum größer geworden und braucht
  im Leerlauf weniger als 150 MB Arbeitsspeicher.

### Sicherheit
- Eine andere Bankverbindung für Rechnungen speichert openPrax nur noch mit
  Ihrem Passwort. So kann niemand an einem offenen Bildschirm Zahlungen
  umleiten.
- Auch das eigene Passwort, ein weiterer Inhaber und das Passwort eines anderen
  Inhabers lassen sich nur noch mit Ihrem jetzigen Passwort ändern oder anlegen.
- Linux: Verliert openPrax die Verbindung zum Systemdienst, der den Ruhezustand
  ankündigt, baut es sie jetzt von selbst wieder auf. Bisher sperrte es sich
  dann bis zum nächsten Start nicht mehr vor dem Einschlafen, sondern erst
  danach. Ein anderes Programm auf demselben Rechner konnte das auslösen
  (Sicherheitslücke RUSTSEC-2026-0724 in der Bibliothek zbus).

### Behoben
- Kurz nach Mitternacht zählte „Erledigt“ bei einer Rechnung für den Vortag, in
  der Neujahrsnacht also für das alte Jahr. Die Daten für die Betriebsprüfung
  und die Aufbewahrungsfrist richten sich jetzt nach dem Tag in der Praxis.

## [0.1.0-alpha.4] – 2026-12-25

Vorabversion (nur Testdaten).

### Neu
- **Karteikarten aus SoliPrax:** openPrax liest jetzt die „Patientenakte … .rps“
  eines Patienten mit allen Einträgen des Journals und die Auskunft nach DSGVO
  (PDF) mit Anamnese, Befunden, Therapien, Medikation und Dauerdiagnose. Beides
  ergänzt Patienten, die schon in openPrax stehen, einzeln oder ein ganzer
  Ordner auf einmal. Vorher ist zu sehen, zu wem eine Datei gehört und was neu
  ist; nichts kommt doppelt, nichts wird überschrieben. Fehlen Geburtsdatum,
  Anschrift oder Versicherung, kommen sie aus der Auskunft. Die Importseite
  führt Schritt für Schritt durch den Umstieg.

### Geändert
- Einträge aus einem Import ohne Uhrzeit zeigen nur noch das Datum.

## [0.1.0-alpha.3] – 2026-12-25

Vorabversion (nur Testdaten). Diese Version muss noch einmal von Hand
installiert werden; ab der nächsten genügt ein Klick.

### Neu
- **Aktualisieren mit einem Klick:** Gibt es eine neue Version, steht das auf
  der Startseite. „Jetzt aktualisieren“ lädt sie, prüft ihre Echtheit, sichert
  die Praxis und startet openPrax neu (AppImage und Windows-Installation). Beim
  `.deb`-Paket und auf dem Mac öffnet openPrax die geprüfte Datei zum
  Installieren.
- openPrax fragt einmal, ob es wöchentlich nach neuen Versionen suchen darf.
  Ohne Ihre Zustimmung geht es nicht ins Internet.

### Behoben
- Wer beim Schließen „Zurück zu openPrax“ wählte, während die Sicherung noch
  lief, dem schloss sich das Programm danach trotzdem.
- Eine beschädigte Excel-Datei konnte beim Import den ganzen Arbeitsspeicher
  belegen. Jetzt erscheint eine Meldung.

## [0.1.0-alpha.2] – 2026-12-25

Vorabversion (nur Testdaten). Schnellstart: `docs/schnellstart.md`, bekannte
Einschränkungen: `docs/bekannte-probleme.md`.

### Neu
- **Umstieg von SoliPrax:** openPrax erkennt die Datei „Patientendaten.xls“ aus
  SoliPrax und legt alle Patienten mit Geburtsdatum, Anschrift, Telefon, E-Mail
  und Warnhinweisen an, ohne dass Spalten zugeordnet werden müssen. Was in
  openPrax kein eigenes Feld hat, steht in der Notiz.
- Patienten lassen sich auch aus anderen Excel-Dateien (`.xls`, `.xlsx`)
  übernehmen.
- Das Geburtsdatum darf nach einem Import fehlen. openPrax zeigt das in der
  Liste und auf der Karteikarte, statt ein falsches Datum einzutragen. Beim
  Anlegen von Hand bleibt es ein Pflichtfeld.
- **Abrechnung** (Seitenleiste „Rechnungen“, für Praxisinhaber und die Rolle
  Abrechnung):
  - Leistungen auf der Karteikarte erfassen (Strg+G): aus der eigenen
    Preisliste, mit freiem Text oder „wie beim letzten Mal“. Solange keine
    Rechnung geschrieben ist, lassen sie sich ändern und löschen.
  - Preisliste mit Übernahme aus den Höchstbeträgen der Beihilfe des Bundes
    oder aus einem eigenen Verzeichnis (CSV), zum Beispiel dem GebüH. openPrax
    weist darauf hin, wenn ein Preis über dem Höchstbetrag liegt.
  - Rechnungen mit Vorschau, Briefkopf, Diagnosen, Steuerbefreiung und
    QR-Code für die Banking-App. Nach dem Ausstellen ist eine Rechnung
    unveränderlich; eine Stornorechnung hebt sie auf.
  - Zahlungen von Hand erfassen, zurücknehmen oder auf eine andere Rechnung
    übertragen; Liste der offenen und überfälligen Rechnungen.
  - Kontoauszug aus dem Online-Banking einlesen (Format CAMT, XML oder ZIP):
    openPrax ordnet Zahlungen nach Rechnungsnummer, Betrag und Namen zu.
    Gebucht wird erst nach Prüfung, jede Zahlung nur einmal. Der Auszug
    selbst wird nicht gespeichert.
    Was schon von Hand erfasst sein könnte, wird nicht vorausgewählt.
  - Zahlungserinnerung und zwei Mahnstufen, auf Wunsch mit Verzugszinsen.
  - Für die Steuer (Seite „Rechnungen“, „Für die Steuer“): Rechnungsliste und
    Zahlungsliste als CSV, Buchungsstapel für DATEV und die Daten für eine
    Betriebsprüfung (Z3), jeweils für ein Jahr, Quartal oder einen Monat.
    Diagnosen sind nie enthalten, Bezeichnungen von Leistungen nur auf Wunsch.
    Buchungen, die nach dem Speichern in einen schon gespeicherten Zeitraum
    fallen, nennt openPrax einzeln.
  - Kleinunternehmer (§ 19 UStG) mit Beginn und Ende; es zählt der Tag der
    Leistung.
  - Die Rechnungsnummern lassen sich mit Begründung höher fortsetzen (nur
    Praxisinhaber), zum Beispiel nach einem Programmwechsel. Nach dem
    Wiederherstellen einer Sicherung und bei einem auffälligen Datum fragt
    openPrax nach, bevor eine Nummer vergeben wird.
  - Kosteninformation mit Honorarvereinbarung (§ 630c Abs. 3 BGB): geplante
    Leistungen auswählen, openPrax legt das PDF in der Karteikarte ab und
    vermerkt die Aushändigung.
  - Preisliste für den Aushang in der Praxis drucken.
  - Verfahrensdokumentation, Patienteninformation, Verarbeitungsverzeichnis,
    Folgenabschätzung und Maßnahmen beschreiben jetzt auch die Abrechnung. Eine
    schon freigegebene Patienteninformation muss neu freigegeben werden.
  - Barzahlungen erfasst openPrax bewusst nicht: Es wäre sonst eine
    elektronische Kasse.
  - Rechnungen, Zahlungen und Mahnungen stehen im Änderungsprotokoll und in
    der Datensicherung und zählen für die Aufbewahrungsfrist.
- Dateiauswahl über den Dialog des Betriebssystems („Durchsuchen …“) für
  Anhänge, Exporte, PDF und Datenauskunft, CSV- und ICD-Import, Scan-Ordner
  sowie Daten- und Sicherungsverzeichnis bei der Einrichtung. Pfade lassen
  sich weiterhin eintippen.
- Datenauskunft (Art. 15 DSGVO): enthält jetzt auch Leistungen, Rechnungen,
  Zahlungen, Mahnungen, unfertige Entwürfe und die Zeitpunkte der Zugriffe
  (ohne Namen). Neuer Aufbau: `schema/patient-export-v2.json`.
- Rechnungen und Mahnungen: Weicht die Bankverbindung von der letzten Rechnung
  ab, zeigt openPrax beide IBAN und wer sie wann geändert hat.
- Akte löschen: openPrax weist auf enthaltene Rechnungen hin und darauf, dass
  die Steuer für diese Jahre abgeschlossen sein muss.
- Karteikarte als PDF: auf Wunsch mit Leistungen und Rechnungen.
- PDF-Anhänge lassen sich direkt aus der Vorschau drucken.
- Karteikarte: Umbrochene Zeilen bei den Einwilligungen überdecken die Anhänge
  nicht mehr.
- Zum Drucken geöffnete Kopien, die nicht gelöscht werden konnten, entfernt
  openPrax beim nächsten Sperren, Beenden oder Start.
- PDF-Anhänge werden in der Karteikarte angezeigt, Seite für Seite. Die
  Vorschau ist größer und lässt die Einträge darüber sichtbar.
- Benutzerverwaltung (nur Praxisinhaber, Seitenleiste „Benutzer“): Benutzer
  anlegen, Rolle ändern, Passwort zurücksetzen, deaktivieren und
  reaktivieren. Der letzte Inhaber bleibt immer Inhaber.
- ICD-10-GM-Import liest auch die TXT-Datei des BfArM
  (`icd10gm20xxsyst_kodes.txt`, UTF-8 oder ISO 8859-1); die Version wird aus
  dem Dateinamen erkannt.
- Linux-Pakete: `.deb` für Debian und Ubuntu, AppImage und Flatpak, mit
  Eintrag im Anwendungsmenü. openPrax hat ein eigenes Programmsymbol, auch
  in der Taskleiste.
- Automatische Datensicherung: beim Schließen und einmal am Tag, im
  Hintergrund. Ziel und Uhrzeit stehen in den Einstellungen; ein fehlendes Ziel
  oder eine fehlgeschlagene Sicherung wird gemeldet.
- openPrax prüft Datenbank und Änderungsprotokoll täglich nach der Anmeldung
  und zeigt Auffälligkeiten auf der Startseite.
- Akte länger aufbewahren (nur Praxisinhaber): im Einzelfall und mit Grund,
  z. B. bei einem laufenden Verfahren, höchstens 30 Jahre im Voraus. Die
  Karteikarte zeigt das neue Fristende; eine Verlängerung lässt sich mit Grund
  wieder aufheben.
- Datenschutz-Unterlagen (nur Praxisinhaber, Seitenleiste „Datenschutz“):
  Patienteninformation, Verzeichnis von Verarbeitungstätigkeiten, technische
  und organisatorische Maßnahmen, Datenschutz-Folgenabschätzung und
  Verfahrensdokumentation als PDF, vorbefüllt mit den Angaben der Praxis. Es
  sind Muster, keine Rechtsberatung. Die Patienteninformation bleibt als
  Entwurf gekennzeichnet, bis die Praxisleitung den Text freigibt.
- Karteikarte: Hinweis, wenn die Patienteninformation noch nicht ausgehändigt
  ist; „Heute ausgehändigt“ vermerkt das Datum.
- Name, Anschrift und weitere Angaben der Praxis lassen sich nach der
  Einrichtung ändern (Seitenleiste „Datenschutz“).
- Patienten lassen sich auch direkt aus einer Access-Datenbank (`.mdb`,
  `.accdb`) übernehmen, nicht nur aus CSV. Die Datei wird nur gelesen; ein
  Kennwort wird abgefragt.
- Installationsprogramm für Windows (`.msi`) mit Eintrag im Startmenü und
  Programmsymbol, Datenträgerabbild für macOS (`.dmg`), beides auch zum
  Aktualisieren. Praxisdaten bleiben beim Aktualisieren und Deinstallieren
  unberührt.
- openPrax gibt es auch für Rechner mit ARM-Prozessor (Windows und Linux).
- Vorbereitet, aber noch nicht eingeschaltet: eine freiwillige Suche nach neuen
  Versionen. Sie zeigt nur einen unterschriebenen Hinweis an und installiert
  nichts von selbst.
- Jeder Veröffentlichung liegt eine Stückliste der verwendeten Bibliotheken bei
  (CycloneDX).
- `openprax-cli access-struktur` beschreibt den Aufbau der Access-Datenbank
  eines anderen Praxisprogramms, ohne Inhalte auszugeben.

### Sicherheit
- openPrax sperrt sich, bevor der Rechner in den Ruhezustand geht (Linux,
  Windows, macOS), nicht erst nach dem Aufwachen.
- Die Datenbankbibliothek (SQLCipher) enthält die Korrektur für
  CVE-2026-119375. Vorhandene Daten und Sicherungen bleiben lesbar.
- Sicherungen sind zusätzlich gegen künftige Quantencomputer verschlüsselt.
  Ältere Sicherungen lassen sich weiterhin zurückspielen; Version
  0.1.0-alpha.1 kann die neuen nicht lesen.
- Jeder Karteikarten-Ausdruck trägt einen Prüfwert des Änderungsprotokolls. Bei
  jeder Sicherung prüft openPrax, ob ältere Sicherungen noch zum Protokoll
  passen, meldet Abweichungen und bewahrt diese Sicherungen auf.

### Verbessert
- Tastenkürzel wirken jetzt auch nach dem Anklicken eines ICD-Treffers (vorher
  blieben Strg+Enter und Esc ohne Wirkung) und bei Bedienung ohne Maus, wenn der
  zuletzt ausgelöste Knopf verschwindet. Dort war auch Strg+L zum Sperren
  betroffen.
- Große Schrift (150–200 %): Seitenleiste, Karteikarte, Diagnosen,
  Benutzer, CSV-Import, Zugriffsprotokoll, Befehlspalette und
  Tastenkürzel-Übersicht passen sich an, statt Text abzuschneiden. Diagnosen
  stehen dafür auf zwei Zeilen; bei sehr großer Schrift rücken die
  Benutzer-Aktionen unter den Namen.
- Tastenkürzel (Strg+N, Strg+K, Strg+L, Strg+Umschalt+F) wirken sofort nach
  dem Entsperren, ohne vorher in das Fenster klicken zu müssen.
- Die linke Spalte der Karteikarte war in Fenstern mit Standardgröße rechts
  abgeschnitten. „Durchsuchen …“ steht dort jetzt unter dem Eingabefeld.
- Der Cursor steht dort, wo man als Nächstes schreibt: im Passwortfeld beim
  Entsperren (auch direkt nach der Einrichtung), im Feld „Nachname“ bei
  Strg+N, im Schnelleintrag beim Öffnen der Karteikarte, im Korrekturtext und
  in der ICD-Suche.

### Behoben
- openPrax startet unter Windows auch auf einem frisch eingerichteten Rechner.
  Bisher fehlte dort unter Umständen `VCRUNTIME140.dll`.
- Eine Diagnose nach dem Behandlungsende verlängert jetzt wie jeder andere
  Eintrag die Aufbewahrungsfrist. Vor dem Löschen einer Akte wird die Frist
  außerdem neu berechnet, damit auch ältere Daten geschützt sind.
- Prüfung beim Start: Kein falscher Alarm mehr, wenn eine Datei mit einer Akte
  gelöscht und später bei einer anderen Person wieder angehängt wurde.
- Von gelöschten Akten bleibt im Änderungsprotokoll nichts mehr zurück, womit
  sich ein vermuteter Inhalt bestätigen ließe. Das gilt für alles, was ab dieser
  Version gespeichert wird.

## [0.1.0-alpha.1] – 2026-11-06

Erste Vorabversion (nur Testdaten). Schnellstart: `docs/schnellstart.md`,
bekannte Einschränkungen: `docs/bekannte-probleme.md`.

### Neu
- `openprax-cli user-add`: weitere Benutzer mit Rolle anlegen (die
  Oberfläche dafür folgt).

### Verbessert
- Bedienung ganz ohne Maus: alle Elemente einschließlich Seitenleiste und
  Listeneinträgen (Anhänge, Einträge, Suchtreffer, Prüflisten) sind mit Tab
  erreichbar und mit Enter oder Leertaste auszulösen; ein Fokusrahmen zeigt,
  wo man ist. Alle Eingabefelder sind für Screenreader beschriftet, alle Texte
  erfüllen den Kontrast nach WCAG 2.2 AA (geprüft bei jedem Build).
- Leistung geprüft am Referenzdatenbestand (20.000 Patienten, 400.000
  Einträge): alle Zielwerte deutlich unterschritten (Ergebnisse in
  `docs/performance.md`); CI bricht ab, wenn ein Zielwert überschritten wird.
  Programmdatei 8 MB kleiner, weniger Speicherbedarf nach dem PDF-Druck.

### Neu
- Patienten aus CSV importieren (Einstellungen oder Strg+K, nur
  Praxisinhaber): Trennzeichen und Zeichensatz (auch Excel unter Windows)
  werden erkannt, Spalten werden anhand der Überschriften vorgeschlagen und
  lassen sich zuordnen. Jede Zeile wird vorab geprüft; fehlerhafte Zeilen und
  mögliche Doppelte (auch „Weiß“/„Weiss“) werden angezeigt und nicht
  übernommen. Der Import erfolgt ganz oder gar nicht.
- Datenauskunft nach Art. 15 DSGVO (Karteikarte → „Datenauskunft“): eine
  ZIP-Datei mit Karteikarte als PDF, allen gespeicherten Daten
  einschließlich aller früheren Fassungen als JSON (Aufbau veröffentlicht in
  `schema/patient-export-v1.json`) und allen Anhängen im Original. Dient auch
  zur Datenübertragung (Art. 20). Protokolliert, überschreibt nie.
- Karteikarte als PDF (Karteikarte → „Drucken“): Stammdaten, Status,
  Einwilligungen und alle Einträge mit Autor, Zeit und Änderungsvermerk;
  Seitenzahlen und Vertraulichkeitshinweis. Der Dateiname enthält nur die
  Patientennummer. Speichern nur nach Bestätigung (die Datei ist nicht
  verschlüsselt) und wird protokolliert; danach „Zum Drucken öffnen“.
- Notfallschlüssel drucken: im Einrichtungsassistenten öffnet „Zum Drucken
  öffnen (PDF)“ ein Blatt mit Schlüssel und Hinweisen. Die Datei wird nach
  dem Bestätigen des Schlüssels wieder gelöscht.
- Zugriffsprotokoll (nur Praxisinhaber): wer wann welche Akte geöffnet,
  Verläufe oder Anhänge angesehen oder exportiert hat, filterbar nach
  Benutzer und Patientennummer. Auf der Karteikarte zeigt „Zugriffe auf diese
  Akte“ das Protokoll einer Akte.
- Behandlung abschließen: auf der Karteikarte das Behandlungsende eintragen;
  openPrax zeigt, bis wann die Akte aufzubewahren ist (10 Jahre, § 630f Abs. 3
  BGB). Wird danach noch etwas dokumentiert, verlängert sich die Frist
  automatisch. „Wieder aufnehmen“ hebt das Behandlungsende auf.
- Aufbewahrung prüfen (nur Praxisinhaber): Liste der Akten mit abgelaufener
  Frist. Einmal im Jahr erinnert die Startseite an die Prüfung.
- Akte sperren (Art. 18 DSGVO, z. B. bei einem Löschwunsch während der
  Aufbewahrungsfrist): gesperrte Akten verschwinden aus Listen und Suchen,
  lassen sich nicht mehr ändern und nur von der Praxisleitung mit Angabe eines
  Grundes öffnen (protokolliert).
- Akte endgültig löschen, frühestens nach Ablauf der Aufbewahrungsfrist und nur
  nach ausdrücklicher Bestätigung durch die Praxisleitung: alle Einträge,
  Diagnosen, Anhänge und Einwilligungen werden entfernt. Das Löschprotokoll
  zeigt nur Patientennummer, Datum und wer gelöscht hat. Nicht mehr benötigte
  Anhänge verschwinden auch aus dem Sicherungsordner, sobald keine Sicherung
  sie mehr enthält.
- Befehlspalette (Strg+K): Aktionen und Patienten in einem Suchfeld finden und
  mit Enter ausführen bzw. öffnen. F1 zeigt alle Tastenkürzel.
- Volltextsuche über alle Einträge (Strg+Umschalt+F): findet auch Wortteile
  („schlaf“ findet „Einschlafen“ und „Durchschlafstörungen“), Umlaute egal.
  Ein Klick öffnet die Karteikarte beim Treffer, farbig markiert.
- Scan-Eingang: in den Einstellungen den Ordner des Scanners angeben. Neue
  Scans erscheinen oben auf der geöffneten Karteikarte und werden mit einem
  Klick verschlüsselt übernommen; das unverschlüsselte Original wird danach aus
  dem Ordner gelöscht.
- Einwilligungen auf der Karteikarte: Datenschutzhinweis erhalten, Kontakt per
  E-Mail, Terminerinnerungen, Datenweitergabe, Fotodokumentation – mit Datum
  und optional dem unterschriebenen Dokument. Ein Widerruf wird mit Datum
  festgehalten (die Einwilligung bleibt nachvollziehbar); vor dem Widerruf
  zeigt openPrax, was er bewirkt. Auch der Empfang kann Einwilligungen erfassen.
- Anhänge auf der Karteikarte: Datei auf das Fenster ziehen oder Pfad angeben;
  Dateien werden verschlüsselt gespeichert. Bilder mit Vorschau im Programm;
  Export einer unverschlüsselten Kopie nur nach ausdrücklicher Bestätigung.
  Öffnen und Export werden protokolliert.
- ICD-10-GM: den eigenen BfArM-Download (ClaML) in den Einstellungen importieren.
- Diagnosen erfassen (Strg+D auf der Karteikarte): ICD-Suche nach Kode oder
  Begriff, Sicherheit (G/V/Z/A) und Seite (rechts/links/beidseits) je Diagnose,
  Freitext-Diagnosen ohne Kode weiterhin möglich.
- Textbausteine: in den Einstellungen anlegen, im Eintrag „#kürzel“ tippen und
  Leertaste drücken – der Text wird eingesetzt (auch beim Speichern).
- Nichts geht verloren: ungespeicherte Einträge werden alle 2 Sekunden und
  beim Sperren verschlüsselt als Entwurf gesichert und beim nächsten Öffnen der
  Karteikarte wiederhergestellt.
- Einträge korrigieren: Klick auf einen Eintrag, Text ändern, optional Grund
  angeben. Das Original bleibt erhalten; der Zeitstrahl zeigt „geändert am …“,
  der Verlauf alle Versionen mit den geänderten Wörtern.
- Patientenliste mit Suche beim Tippen, Pfeiltasten und Enter; „Neuer Patient“
  (Strg+N) mit Warnung vor Doppelanlagen; Stammdaten bearbeiten mit Grund.
- Karteikarte: Kopfzeile mit Alter, Geburtsdatum, Versicherung und rotem
  Warnhinweis (Allergien), Stammdaten links, Zeitstrahl mit neuestem Eintrag
  unten, Schnelleintrag mit Strg+Enter (A: Anamnese, B: Befund, D: Diagnose,
  T: Therapie, ohne Präfix Verlauf), ältere Einträge nachladbar, Esc zurück.
  Empfang und Abrechnung sehen keine medizinischen Einträge.
- Patientenstammdaten mit vollständiger Änderungshistorie: jede Änderung wird als
  neue Version gespeichert, frühere Stände bleiben lesbar. Warnung bei möglichen
  Doppelanlagen (gleicher Name und Geburtsdatum).
- Patientensuche nach Namensanfang (Umlaute egal: „mull“ findet „Müller“),
  Geburtsdatum („12.03.1980“, „1980“, „12.03.“), Patientennummer („#42“) oder
  Telefonnummer; Sortierung wie im Telefonbuch („von Weizsäcker“ unter W).
- Sperrung von Patientenakten (nur Inhaber/in): gesperrte Akten erscheinen nicht
  mehr in Listen und lassen sich nur mit Begründung öffnen; jedes Öffnen wird
  protokolliert.
- Programmfenster: Einrichtungsassistent mit Notfallschlüssel (muss zur Bestätigung
  abgetippt werden), Anmeldung, Startseite mit Datensicherung und
  Wiederherstellungstest, Einstellungen (helles/dunkles Design, Schriftgröße
  100–200 %, Sperrzeit). Automatische Sperre bei Inaktivität und mit Strg+L.
- Verschlüsselte Praxisdatenbank (SQLCipher) mit Benutzerkonten und Rollen
  (Inhaber, Therapeut, Empfang, Abrechnung).
- Notfallschlüssel zum Entsperren, falls alle Passwörter verloren sind.
- Fälschungssicheres Änderungsprotokoll (Hash-Kette) mit Prüfbefehl.
- Verschlüsselte Ablage für Anhänge; gleiche Dateien werden nur einmal gespeichert.
- Verschlüsselte Sicherungen auf Ordner, USB-Stick oder Netzlaufwerk, mit Prüfung
  nach dem Schreiben und automatischem Aufräumen (7 tägliche, 4 wöchentliche,
  12 monatliche Sicherungen).
- Wiederherstellung auf einem neuen Rechner mit Passwort oder Notfallschlüssel,
  und „Wiederherstellung testen“ ohne Risiko für die laufenden Daten.
- Verwaltungsprogramm `openprax-cli`: Praxis anlegen, prüfen, sichern,
  wiederherstellen, Wiederherstellung testen, Schema-Migration.

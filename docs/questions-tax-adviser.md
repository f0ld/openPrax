# Fragen an eine Steuerberatung

Stand: 31. Dezember 2026

openPrax ist ein freies Programm für Heilpraktiker-Praxen. Es schreibt
Rechnungen und soll künftig auch Belege, Ausgaben und Anlagen erfassen und
daraus die Werte für die Anlage EÜR zusammenstellen. Es übermittelt nichts an
das Finanzamt. Die Praxis überträgt die Werte selbst.

Zu jeder Frage steht dabei, wovon das Programm bis zu einer Antwort ausgeht.
Es genügt, die Nummern zu nennen, die falsch oder ungenau sind.

## 1. Bareinnahmen

**1.1** openPrax schreibt Rechnungen und erfasst deshalb keine
Barzahlungen: Sonst wäre es eine Kasse im Sinne von § 146a AO. Für die Anlage
EÜR kann die Praxis aber die Summe der Bareinnahmen eines abgeschlossenen
Monats aus dem Kassenbuch auf Papier übernehmen, getrennt nach steuerfrei, 19 %
und 7 %. Es gibt dabei kein Textfeld und keinen Bezug zu Patient, Rechnung
oder Leistung, und für den laufenden Monat geht es nicht. Darf ein Programm, das
auch Rechnungen schreibt, das (AEAO zu § 146a, FAQ des BMF, Frage 15)? *Bitte
schriftlich.*

> Annahme: Ja, wie bei anderen Buchhaltungsprogrammen. Das ist nicht sicher und
> steht so auch im Programm. Bei einem Nein fällt die Eingabe weg, und die Zeile
> bleibt mit einem Hinweis leer.

**1.2** Barausgaben kennt openPrax nur als „privat ausgelegt“ (siehe unten). Genügt
das für eine Praxis mit einer kleinen Barkasse?

> Annahme: Ja, solange die Praxis ihre Aufzeichnungen über Bargeld weiter führt.

**1.3** Zahlt jemand bar, lässt sich die Rechnung in openPrax als „Erledigt“ von der
Liste der offenen Rechnungen nehmen. Der Vermerk nennt weder Betrag noch Zahlungsweg
noch Zahlungstag. Ist das unschädlich?

> Annahme: Ja. Es ist keine Aufzeichnung einer Barzahlung.

**1.4** Ist die „Erklärung des openPrax-Projekts“ zur fehlenden Kassenfunktion in der
Verfahrensdokumentation (Kapitel 1) so in Ordnung?

> Annahme: Ja. Sie ist als eigene Einschätzung des Projekts formuliert.

## 2. Zeilen der Anlage EÜR

**2.1** Eine Praxis hat nur umsatzsteuerfreie Heilbehandlungen. Gehören ihre
Einnahmen in Zeile 12 (Kleinunternehmer) und noch einmal in Zeile 13 („davon“),
oder in Zeile 16 (umsatzsteuerfreie Einnahmen)?

> Annahme: Zeilen 12 und 13, weil der Gesamtumsatz nach § 19 Abs. 2 UStG unter
> der Grenze liegt. Das Programm fragt danach.

**2.2** Wohin gehören überzahlte Beträge und Mahnkosten?

> Annahme: Zu den umsatzsteuerfreien Einnahmen: Zeile 16, bei Kleinunternehmern
> Zeilen 12 und 13.

**2.3** Passt diese Zuordnung der Ausgaben (Zeilen 2026)?

| Ausgabe | Zeile | Kennzahl |
| --- | --- | --- |
| Waren und Naturheilmittel zum Weiterverkauf | 29 | 100 |
| Labor und andere Fremdleistungen | 30 | 110 |
| Löhne und Sozialabgaben | 31 | 120 |
| Miete und Nebenkosten der Praxis | 40 | 150 |
| Telefon, Internet | 44 | 280 |
| Übernachtung und Reisenebenkosten | 45 | 221 |
| Fortbildung | 46 | 281 |
| Steuer- und Rechtsberatung, Buchführung | 47 | 194 |
| Miete und Leasing von Geräten | 48 | 222 |
| Reparatur und Wartung | 49 | 225 |
| Beiträge, Gebühren, Versicherungen | 50 | 223 |
| Software und laufende EDV-Kosten | 51 | 228 |
| Bürobedarf, Porto, Fachliteratur | 52 | 229 |
| Entsorgung | 53 | 226 |
| Verpackung und Transport | 54 | 227 |
| Werbung, Website | 55 | 224 |
| Praxisbedarf zum Verbrauch (z. B. Nadeln, Handschuhe) | 61 | 183 |
| Bahn, Taxi, Kraftstoff, Kfz-Reparatur | 71 | 146 |

> Annahme: Ja.

**2.4** Gehören die Pauschalen für Fahrten mit dem privaten Auto, für das häusliche
Arbeitszimmer und für den Weg zur Arbeit zu den Einlagen (Kennzahl 123)?

> Annahme: Nein. Einlagen sind nur eingezahltes Geld und privat bezahlte Ausgaben.

## 3. Zahlungen um den Jahreswechsel

**3.1** Gilt die Zehn-Tage-Regel (§ 11 EStG) auch für Miete, Löhne,
Versicherungen und ähnliche wiederkehrende Kosten?

> Annahme: Ja, wenn Fälligkeit und Zahlung beide zwischen dem 22. Dezember und
> dem 10. Januar liegen.

**3.2** Der 10. Januar ist ein Samstag oder Sonntag. Bleibt es für die
Umsatzsteuer beim 10. Januar?

> Annahme: Ja. Eine Überweisung am 12. Januar zählt im neuen Jahr.

**3.3** Die Umsatzsteuer für Dezember wird per Lastschrift eingezogen, das Konto
aber erst nach dem 10. Januar belastet. Zählt sie im alten Jahr?

> Annahme: Ja, wenn sie bis zum 10. Januar fällig war und das Konto gedeckt ist.
> Das Programm lässt das bis zum 31. Januar zu.

**3.4** Gehört eine Umsatzsteuer-Vorauszahlung, die bis zum 10. Januar fällig
ist, immer zum alten Jahr?

> Annahme: Ja. Das Programm ordnet sie auch dann dem alten Jahr zu, wenn jemand
> als Jahr das neue eingibt. Bei Miete, Löhnen und anderem fragt es nach dem Jahr.

**3.5** Eine Zahlung aus einem festgeschriebenen Jahr gehört auf eine andere
Rechnung, weil die erste storniert wurde. Darf man das im laufenden Jahr mit einer
Rückzahlung auf der alten und einer Zahlung auf der neuen Rechnung abbilden,
obwohl kein Geld geflossen ist? Was gilt, wenn die neue Rechnung einen anderen
Steuersatz hat?

> Annahme: Ja, beides mit dem heutigen Datum. Bei gleichem Steuersatz hebt es
> sich auf. Sonst liegt der Unterschied im laufenden Jahr.

## 4. Anlagen und Abschreibung

**4.1** Stimmen diese Beispiele?

| Fall | 2026 | 2027 |
| --- | --- | --- |
| Behandlungsliege, 1.200,00 €, gekauft am 15. April 2026, 10 Jahre, linear | 90,00 € | 120,00 € |
| Dieselbe Liege, degressiv mit 30 % | 270,00 € | 279,00 € |
| Computer, 1.500,00 €, gekauft am 3. November 2026, 1 Jahr | 1.500,00 € | – |
| Sammelposten von 1.000,00 € aus 2026 | 200,00 € | 200,00 € |

> Annahme: Ja.

**4.2** Eine Behandlungsliege steht in keiner AfA-Tabelle. Sind 10 Jahre wie bei
„Praxiseinrichtungen“ richtig?

> Annahme: Ja, als Vorschlag, den die Praxis ändern kann.

**4.3** Eine Anlage wird degressiv abgeschrieben und nie auf linear umgestellt. Wird
der Rest im letzten Jahr der Nutzungsdauer ganz abgeschrieben?

> Annahme: Ja.

**4.4** Eine Anlage wird während des Jahres verkauft. Zählen für die AfA die vollen
Monate vor dem Monat des Verkaufs?

> Annahme: Ja. Der übrige Buchwert kommt in Zeile 39.

**4.5** Eine Anlage mit Sonderabschreibung nach § 7g Abs. 5 EStG: Wird die übliche AfA
fünf Jahre lang von den vollen Anschaffungskosten berechnet und der Rest danach auf
die restliche Nutzungsdauer verteilt?

> Annahme: Ja.

**4.6** Ein Gegenstand bis 800 € netto wird im Dezember geliefert und im Januar
bezahlt. Zählt er im Jahr der Lieferung?

> Annahme: Ja, ebenso bei Anlagen und Sammelposten.

**4.7** Wird die Grenze von 800 € auch dann mit dem Nettopreis geprüft, wenn die Praxis
keine Vorsteuer abzieht?

> Annahme: Ja (R 9b Abs. 2 EStR): 952,00 € brutto sind erlaubt, 953,00 € nicht.

**4.8** Das Anlageverzeichnis nennt jede Anlage, solange sie benutzt wird, auch mit einem
Wert von 0 €. Sofort abgezogene Gegenstände über 250 € netto stehen in einer eigenen
Liste mit Tag und Kosten. Genügt das?

> Annahme: Ja (§ 4 Abs. 3 Satz 5 und § 6 Abs. 2 Satz 4 EStG).

## 5. Gemischte und beschränkt abziehbare Ausgaben

**5.1** Ein Handy für 600 € wird zu 30 % privat genutzt. Dürfen im Jahr des Kaufs 70 %
als geringwertiges Wirtschaftsgut angesetzt werden?

> Annahme: Ja. Bei Gegenständen, die über mehrere Jahre abgeschrieben werden, trägt
> die Praxis die private Nutzung am Jahresende als Entnahme ein (Zeile 21,
> Kennzahl 108).

**5.2** Reicht es, bei Geschenken bis 50 € den Namen der Empfängerin oder des Empfängers
zu erfassen? Wird die Grenze überschritten, zählen dann alle Geschenke des Jahres an
diese Person nicht?

> Annahme: Ja, beides.

**5.3** Darf eine betriebliche Ausgabe, die aus der privaten Geldbörse bezahlt wurde, als
„privat ausgelegt“ erfasst werden, ohne dass das Programm dadurch Bargeld erfasst?

> Annahme: Ja. Sie zählt am Tag der Zahlung als Ausgabe und zugleich als Einlage.

**5.4** Für ein Kfz im Betriebsvermögen berechnet das Programm die private Nutzung nicht,
sondern übernimmt den Betrag, den die Steuerberatung ermittelt hat. Ist das sinnvoll?

> Annahme: Ja.

## 6. Umsatzsteuer

**6.1** Eine Praxis hat steuerfreie und steuerpflichtige Leistungen. Das Programm fragt
bei jeder Ausgabe, ob und in welcher Höhe Vorsteuer abziehbar ist, und berechnet keinen
Schlüssel. Genügt das?

> Annahme: Ja.

**6.2** Wechselt eine Praxis während des Jahres zwischen Kleinunternehmerregelung und
Regelbesteuerung, zeigt das Programm keine Werte, sondern verweist auf die
Steuerberatung. Ist das richtig?

> Annahme: Ja.

**6.3** Ob auf einer Rechnung Umsatzsteuer steht, richtet sich beim Wechsel nach dem Tag der
Leistung, nicht nach dem Tag der Rechnung. Ist das richtig?

> Annahme: Ja.

## 7. Aufbewahrung

**7.1** Gelten für Buchungen, Zahlungslisten und das Anlagenverzeichnis einer EÜR acht
oder zehn Jahre?

> Annahme: Zehn Jahre, gemeinsam mit den Belegen. Alles zu einem Jahr wird
> zusammen gelöscht.

**7.2** Welche Belege sollten auch nach dem Scannen auf Papier bleiben?

> Annahme: Verträge, amtliche Schreiben und Rechnungen über Anlagen.

**7.3** Ist die Arbeitsanweisung „Papierbelege einscannen“ in der
Verfahrensdokumentation so in Ordnung?

> Annahme: Ja. Das Papier bleibt, bis der Beleg gebucht und gesichert ist.

**7.4** Beim Abschluss eines Jahres friert openPrax die Werte ein und sperrt das Jahr. Wieder
öffnen lässt es sich mit einer Begründung, der alte Abschluss bleibt erhalten. Genügt
das für die Unveränderbarkeit (§ 146 Abs. 4 AO)?

> Annahme: Ja.

**7.5** Beginnen die zehn Jahre am Ende des Jahres, in dem zuletzt etwas zu diesem
Steuerjahr eingetragen wurde, und bleibt das Jahr eines Kaufs bis zehn Jahre nach dem
Ende der Abschreibung?

> Annahme: Ja (§ 147 Abs. 4 AO).

## 8. DATEV

**8.1** Welche Konten in SKR03 und SKR04 passen zu den Ausgaben unter 2.3?

> Annahme: Keine. Die Felder sind leer, und die Praxis trägt die Konten ein.

**8.2** Der Buchungsstapel bucht den abziehbaren Teil, die Vorsteuer und den Privatanteil in
eigenen Zeilen und ohne Steuerschlüssel. Passt das, und gehören Abschreibungen mit hinein?

> Annahme: Ja, auf Konten ohne automatische Steuer. Abschreibungen bucht die Steuerberatung.

**8.3** Der Buchungsstapel enthält von den Rechnungen nur die Zahlungen, gebucht am Tag der
Zahlung. Genügt das, und lässt sich die Datei einlesen?

> Annahme: Ja. Noch niemand hat sie in DATEV eingelesen.

**8.4** Wird etwas berichtigt, das schon übergeben ist, nennt openPrax beim nächsten
Speichern die Zahlungen und Buchungen. Genügt der Hinweis, oder braucht es eine eigene
Datei?

> Annahme: Der Hinweis genügt.

**8.5** Lässt sich die Datei für die Betriebsprüfung mit IDEA öffnen, und sollen die Namen auf
den Rechnungen darin stehen?

> Annahme: Die Datei folgt dem Beschreibungsstandard, ausprobiert ist sie nicht. Die Namen
> stehen darin, wenn die Praxis sie nicht abwählt, Leistungen nur auf Wunsch, Diagnosen nie.

## 9. Prüfung

**9.1** Können Sie die Testfälle für ein ganzes Jahr nachrechnen, bevor die Funktion
freigegeben wird?

> Annahme: Bis dahin ist sie als „Vorschau“ gekennzeichnet.

**9.2** Stimmt dieses erfundene Jahr? Eine Praxis nutzt die Kleinunternehmerregelung und
ermittelt den Gewinn für 2025.

| Vorgang | Betrag |
| --- | --- |
| Elf Rechnungen für Heilbehandlungen, bezahlt am 20. jedes Monats von Januar bis November | 11 × 100,00 € |
| Eine Rechnung für eine Heilbehandlung, noch nicht bezahlt | 100,00 € |
| Zahlung am 30. Dezember 2024 für eine Heilbehandlung | 80,00 € |
| Zahlungen am 5. Januar 2025: Heilbehandlung und Massage zur Entspannung | 70,00 € und 59,50 € |
| Bareinnahmen für Heilbehandlungen laut Kassenbuch, Januar bis November | 11 × 10,00 € |
| Miete für zwölf Monate, die für Januar bezahlt am 29. Dezember 2024 und fällig am 1. Januar | 12 × 500,00 € |
| Laborrechnung | 264,88 € |
| Telefon, zu 30 % privat | 50,00 € |
| Fortbildung | 200,00 € |
| Parkgebühr, privat ausgelegt | 4,50 € |
| Behandlungsliege, gekauft am 15. April, 10 Jahre, linear | 1.200,00 € |
| Fahrten mit dem privaten Auto | 240 km |

| Ergebnis | Kennzahl | Betrag |
| --- | --- | --- |
| Einnahmen als Kleinunternehmer | 111 | 1.339,50 € |
| davon steuerfrei | 119 | 1.280,00 € |
| Summe der Einnahmen | 159 | 1.339,50 € |
| Summe der Ausgaben | 199 | 6.666,38 € |
| darin Abschreibung | 490 | 90,00 € |
| Verlust | | 5.326,88 € |
| Entnahmen | 122 | 15,00 € |
| Einlagen | 123 | 4,50 € |

> Annahme: Ja. Das Programm rechnet genau dieses Jahr bei jeder Änderung nach.

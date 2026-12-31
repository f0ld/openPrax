# Fragen an eine Datenschutzbeauftragte oder einen Datenschutzbeauftragten

Stand: 27. Dezember 2026

openPrax ist ein freies Programm für Heilpraktiker-Praxen: Patientenakte,
Rechnungen, Kalender, Rezeptblätter. Es läuft auf dem Rechner der Praxis, die
Datenbank ist verschlüsselt. Patientendaten sendet es nicht.

Ins Internet geht es nur, um nach neuen Versionen zu suchen, und nur, wenn die
Inhaberin oder der Inhaber das eingeschaltet hat (dann etwa einmal in der Woche)
oder „Jetzt suchen“ drückt:

- Es lädt von GitHub (`raw.githubusercontent.com`) eine kleine signierte Datei
  mit Version, Datum, einem Satz und den Prüfsummen der Pakete. Die Anfrage
  nennt den Namen „openPrax“, keine Version und keine Kennung. GitHub erfährt
  die IP-Adresse.
- Drückt die Inhaberin oder der Inhaber „Jetzt aktualisieren“ (ab
  0.1.0-alpha.3), lädt openPrax das neue Paket aus der Veröffentlichung auf
  GitHub; auch dabei erfährt GitHub die IP-Adresse. Geladen und installiert
  wird nichts von selbst.

Zu jeder Frage steht dabei, wovon das Programm bis zu einer Antwort ausgeht.
Es genügt, die Nummern zu nennen, die falsch oder ungenau sind. Die
Einschätzung dahinter steht in [`legal-review.md`](legal-review.md) und
[`assumptions.md`](assumptions.md) (A-Nummern in Klammern).

## 1. Kalenderdatei

Aus dem Kalender lässt sich eine Datei (`.ics`) speichern, die meist auf ein
Handy und in dessen Cloud gelangt. Sie ist nicht verschlüsselt. Üblicherweise
steht darin nur „Belegt“.

**1.1** Darf die Praxis einschalten, dass der Name der Person mit Termin in der
Datei steht? Braucht es dafür eine Einwilligung oder genügt die Information in
der Patienteninformation? Braucht es einen Vertrag mit dem Anbieter der Cloud?
(A-31, L-43)

> Annahme: Die Praxis darf es, wenn die Inhaberin oder der Inhaber es nach
> einem Hinweis selbst einschaltet. Ausgeschaltet ist es voreingestellt.
> Gesperrte und gelöschte Akten und Sperrzeiten bleiben „Belegt“.

**1.2** In der Datei steht der ganze Name, wie in der Patientenliste, auch wenn
am Bildschirm „Namen verbergen“ eingestellt ist. Sollten es Initialen sein?
(A-68)

> Annahme: Der ganze Name.

**1.3** Kann die Datei beim Ausschalten der Namen nicht neu geschrieben werden
(Stick nicht angesteckt), bleibt die Einstellung aus, und das Programm sagt,
dass die alte Datei noch Namen enthält. Eine einmal gespeicherte Datei und
Kopien auf Handys verfolgt es nicht. Reicht das? (A-69)

> Annahme: Ja. Mehr kann das Programm nicht erreichen.

**1.4** Die aktuell gehaltene Datei wird nach jeder Änderung neu geschrieben,
auch wenn ein Konto, das den Kalender nicht sehen darf (Abrechnung), einen
Namen korrigiert oder eine Akte löscht. Die Namen gelangen dabei nur in die
Datei, nicht auf den Bildschirm dieses Kontos. Ist das in Ordnung? (A-70)

> Annahme: Ja. Sonst bliebe ein gesperrter oder alter Name auf dem Handy.

**1.5** Der Bericht über eine fehlgeschlagene Aktualisierung steht in der
Leiste unten auf jeder Seite, für jedes angemeldete Konto, und sagt, dass die
Datei noch alte Namen enthält, ohne Namen zu nennen. (A-70)

> Annahme: Ja, so soll es sein.

**1.6** Die Inhaberin oder der Inhaber kann den Kalender mit einem Anbieter
verbinden (iCloud, Nextcloud, GMX und andere). openPrax trägt die Termine dort
ein, damit sie auf dem Handy erscheinen. Ohne weitere Wahl sind das nur Zeiten
mit dem Wort „Belegt“. Geht das ohne Vertrag mit dem Anbieter? (A-93, L-45)

> Annahme: Ja. Wer den Kalender sieht, erfährt nur, wann die behandelnde
> Person beschäftigt ist.

**1.7** Auf Wunsch überträgt openPrax auch die Namen, nach einem Hinweis auf
den Vertrag nach Art. 28 DSGVO, den Eintrag in der Patienteninformation und
Anbieter außerhalb der EU. Prüfen kann das Programm das nicht. Genügt der
Hinweis, oder sollte es Namen beim Anbieter gar nicht geben? (A-93, L-45)

> Annahme: Der Hinweis genügt, die Entscheidung liegt bei der Praxis.

**1.8** Jedes angemeldete Konto hält den Kalender beim Anbieter aktuell, auch
Abrechnung, die ihn selbst nicht sieht. Vergangene, abgesagte und gelöschte
Termine verschwinden dort bei der nächsten Übertragung. (A-94, A-95)

> Annahme: Beides ist richtig so.

## 2. Kalender

**2.1** Voreingestellt sehen und ändern Therapeutinnen und Therapeuten und der
Empfang die Termine aller. Die Praxis kann die Therapeuten auf den eigenen
Kalender beschränken; Empfang und Inhaber sehen immer alle. Ist „alle“ als
Voreinstellung richtig, oder sollte die Beschränkung voreingestellt sein?
(A-32)

> Annahme: Voreingestellt „alle“. Kleine Praxen vertreten sich.

**2.2** Vergangene Termine werden 3 Monate nach dem Tag gelöscht (einstellbar
1 bis 12). Ist das „eine kurze Frist“? (A-28)

> Annahme: Ja.

**2.3** Gelöschte Termine bleiben in älteren Sicherungen, bis diese ersetzt
werden, also länger als ihre eigene Frist, bis zu einem Jahr. Genügt es, das in
den technischen und organisatorischen Maßnahmen zu beschreiben? (A-37)

> Annahme: Ja.

**2.4** openPrax wertet nicht aus, wie oft jemand absagt, und misst keine
Mitarbeitenden. Wäre eine solche Auswertung zulässig?

> Annahme: Nicht ohne Prüfung; es gibt keine solche Auswertung.

**2.5** Passen die Aussagen zum Kalender in den Vorlagen der Praxis
(Verzeichnis der Verarbeitungstätigkeiten, Maßnahmen,
Datenschutz-Folgenabschätzung, Patienteninformation)? (L-44)

> Annahme: Ja, als Entwurf, den die Praxis prüft und freigibt.

## 3. Rezeptblätter

**3.1** Auf „Privatrezept“ und „Empfehlung“ steht das Geburtsdatum und keine
Diagnose. Ist beides richtig? (A-44, L-35)

> Annahme: Ja. Die Apotheke braucht die Diagnose nicht.

**3.2** Deckt die Ergänzung der Patienteninformation die Blätter ab? (L-35)

> Annahme: Ja.

## 4. Löschen, Sperren, Aufbewahren

**4.1** Dürfen Sicherungen, deren Prüfwert nicht mehr passt, liegen bleiben, bis
die Praxis entscheidet, obwohl sie eine gelöschte Akte enthalten können? (A-02)

> Annahme: Ja. Sie können der einzige Beleg für eine Manipulation sein.

**4.2** Läuft die Frist übernommener Akten ab den ursprünglichen Daten und nicht
ab dem Tag der Übernahme? (A-07)

> Annahme: Ab den ursprünglichen Daten; ohne Datum ab der Übernahme.

**4.3** Dürfen Rechnungen so lange bleiben wie die Akte, meist länger als ihre
eigenen 8 Jahre? (A-13)

> Annahme: Ja.

**4.4** Dürfen Rechnungen und offene Posten einer gesperrten Akte für die
Konten sichtbar bleiben, die Rechnungen schreiben? (A-14)

> Annahme: Ja, wegen Buchführung und Forderungen.

**4.5** Stammdaten von Personen ohne Behandlung sollen auf Wunsch der Inhaberin
oder des Inhabers vor Ablauf von 10 Jahren gelöscht werden dürfen (noch nicht
gebaut). Zulässig? (A-33)

> Annahme: Ja, wenn es keinen Eintrag, keine Leistung, Rechnung oder Datei gibt.

## 5. Zugriff und Inhalte

**5.1** Das Konto „Abrechnung“ sieht die Leistungen, bekommt aber keine Diagnosen
aus der Akte vorgeschlagen. Eine gespeicherte Rechnungsvorlage mit Diagnose
sieht es, weil die Diagnose gedruckt wird. In Ordnung? (A-15)

> Annahme: Ja.

**5.2** Von einem Zahlungseingang speichert openPrax Zahler und Verwendungszweck
bei der Rechnung, sonst nichts. In Ordnung? (A-19)

> Annahme: Ja.

**5.3** Die Daten für eine Betriebsprüfung enthalten die Namen der Empfänger
(abschaltbar), Leistungstexte nur auf Wunsch und nie Diagnosen. Passt das?
(A-20)

> Annahme: Ja.

**5.4** Die Auskunft nach Art. 15 DSGVO enthält alles, auch alte Fassungen,
unfertige Entwürfe, den Text des Kontoauszugs (der eine andere zahlende Person
nennen kann) und wann die Akte geöffnet wurde, ohne Namen. Zu viel oder zu
wenig? (A-26)

> Annahme: So ist es vollständig.

**5.5** Ist die Kettenprüfzahl auf einem ausgehändigten PDF unbedenklich? (A-03)

> Annahme: Ja. Sie sagt nichts über Personen.

**5.6** Darf der Strukturbericht über eine fremde Datenbank (Namen von Tabellen
und Spalten, Anzahlen, Formen, keine Inhalte) die Praxis verlassen? (A-06)

> Annahme: Ja.

## 6. Vorlagen

**6.1** Sind die Vorlagen (Patienteninformation, Verzeichnis, Maßnahmen,
Folgenabschätzung, Verfahrensdokumentation) als Ausgangspunkt richtig und
vollständig genug? (A-10, L-23)

> Annahme: Ja; jede sagt, dass sie nicht geprüft ist.

**6.2** Darf die Verfahrensdokumentation sagen, dass openPrax nach eigener
Einschätzung keine Kassenfunktion hat, und nennt die Patienteninformation die
Rechnungen und Kontoauszüge richtig? (A-25)

> Annahme: Ja.

**6.3** Ist die Aufsichtsbehörde des Bundeslandes richtig eingesetzt? (A-11)

> Annahme: Die Behörde des Landes; die Praxis kann den Text ändern.

**6.4** Braucht eine einzelne Praxis eine Datenschutz-Folgenabschätzung oder
eine Datenschutzbeauftragte oder einen Datenschutzbeauftragten? (L-07)

> Annahme: In der Regel nicht; openPrax bietet Schwellwertprüfung und
> freiwillige Abschätzung an.

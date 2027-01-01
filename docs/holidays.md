# Public holidays (P5-03)

The table is `crates/openprax-domain/src/holiday.rs`. This page says where each
rule comes from, what could not be read in the original, and what to look at
before a release. Everything was read on **2026-12-24**, the seven acts marked so on
**2026-12-28** in a browser. It is not legal advice.

## Rules of the table

- **Years:** valid from 2017. Before that `holidays()` returns an empty list,
  which means „not known“, not „no holidays“. Later years follow the law as it
  stands today.
- **Only in some places:** `everywhere` is `false`. The program does not know
  the municipalities; the practice has to choose, day by day.
- **Two holidays on one day** stay two entries, in a fixed order. This happens
  only when Christi Himmelfahrt falls on 1 May (2008, next in 2160).
- **Easter Sunday and Whit Sunday** are listed for Brandenburg and Hessen, see
  „Where sources disagree“.
- Memorial days (Gedenktage) and days that are only protected from noise and
  dancing are not holidays and not in the table.

## In all states

Neujahr, Karfreitag, Ostermontag, 1 May, Christi Himmelfahrt, Pfingstmontag,
3 October, 25 and 26 December. 3 October comes from federal law (Art. 2 Abs. 2
Einigungsvertrag); most acts repeat it, that of Baden-Württemberg does not.

## By state

„Original“: the text was read on an official page. „Copy“: only a copy by
someone else was found, so the row is **not verified** in the original.

| State | Act | Beyond the nine days | Read in | Status |
| --- | --- | --- | --- | --- |
| Baden-Württemberg | Gesetz über die Sonntage und Feiertage (FTG), § 1 | 6 Jan, Fronleichnam, 1 Nov | [list of the interior ministry](https://im.baden-wuerttemberg.de/de/service/feiertage); text: [copy 1](https://kirchenrecht-ekwue.de/pdf/17174.pdf), [copy 2](https://gesetze.co/BW/FTG/1) | Official list; act only as copy |
| Bayern | Feiertagsgesetz (FTG), Art. 1 | 6 Jan, Fronleichnam, 1 Nov; in some places 15 Aug (mostly Catholic municipalities) and 8 Aug (city of Augsburg) | [gesetze-bayern.de](https://www.gesetze-bayern.de/Content/Document/BayFTG-1) | Original |
| Berlin | Gesetz über die Sonn- und Feiertage, § 1 Abs. 1 | 8 March since 2019; once: 8 May 2020, 8 May 2025, 17 June 2028 | [GVBl. 2019 S. 22](https://pardok.parlament-berlin.de/starweb/adis/citat/VT/18/gvbl/g19030022.pdf), [GVBl. 2024 S. 460](https://pardok.parlament-berlin.de/starweb/adis/citat/VT/19/gvbl/g24280460.pdf), [list of the interior department](https://www.berlin.de/sen/inneres/buerger-und-staat/verfassungs-und-verwaltungsrecht/artikel.1435639.php); full text: [copy](https://gesetze.co/BE/FeiertG_BE/1) | Changes original; full text only as copy |
| Brandenburg | Feiertagsgesetz (FTG), § 2 Abs. 1 | Easter Sunday, Whit Sunday, 31 Oct | [bravors.brandenburg.de](https://bravors.brandenburg.de/gesetze/ftg_2015) | Original |
| Bremen | Gesetz über die Sonn-, Gedenk- und Feiertage, § 2 Abs. 1 | 31 Oct every year since 2018 | [transparenz.bremen.de](https://www.transparenz.bremen.de/metainformationen/gesetz-ueber-die-sonn-gedenk-und-feiertage-vom-12-november-1954-296390?asl=bremen203_tpgesetz.c.55340.de&template=20_gp_ifg_meta_detail_d), [Brem.GBl. 2018 S. 302](https://www.gesetzblatt.bremen.de/fastmedia/218/2018_06_28_GBl_Nr_0063_signed.pdf) | Original |
| Hamburg | Feiertagsgesetz, § 1 | 31 Oct since 2018 (the act gives the date without a name) | [HmbGVBl. 2018 Nr. 9 S. 63](https://www.luewu.de/gvbl/ausgabe-nr-9-vom-20-03-2018-seiten-61-64-groesse-458-kb/); full text: [copy of 2021](https://www.lexaris.de/book/version/documentflat/head/1333111) | Change original; full text only as copy |
| Hessen | Hessisches Feiertagsgesetz (HFeiertagsG), § 1 Abs. 1 | Every Sunday; Fronleichnam | [Hessenrecht](https://www.lareda.hessenrecht.hessen.de/bshe/document/jlr-NNLHE000051B5NN00000000002); a [bill of March 2026](https://starweb.hessen.de/cache/DRS/21/8/04028.pdf) leaves § 1 alone | Original (2026-12-28) |
| Mecklenburg-Vorpommern | Feiertagsgesetz (FTG M-V), § 2 Abs. 1 | 8 March since 2023, 31 Oct | [Landesrecht M-V](https://www.landesrecht-mv.de/bsmv/document/jlr-NNLMV00007A2FNN00000000003), valid from 13 July 2022; 8 March also in [GVOBl. M-V 2022 S. 427](https://www.dokumentation.landtag-mv.de/parldok/dokument/53736/gesetz_und_verordnungsblatt_2022_31.pdf) | Original (2026-12-28) |
| Niedersachsen | Niedersächsisches Feiertagsgesetz (NFeiertagsG), § 2 Abs. 1 | 31 Oct every year since 2018 | [voris.wolterskluwer-online.de](https://voris.wolterskluwer-online.de/browse/document/f74bc6e7-6ded-3c2c-9afb-b34620456e56) | Original |
| Nordrhein-Westfalen | Feiertagsgesetz NW, § 2 Abs. 1 | Fronleichnam, 1 Nov | [recht.nrw.de](https://recht.nrw.de/lrgv/gesetz/01012000-bekanntmachung-der-neufassung-des-gesetzes-ueber-die-sonn-und-feiertage/) | Original |
| Rheinland-Pfalz | Feiertagsgesetz (LFtG), § 2 Abs. 1 | Fronleichnam, 1 Nov | [Landesrecht Rheinland-Pfalz](https://www.landesrecht.rlp.de/bsrp/document/jlr-NNLRP00006125NN00000000004) | Original (2026-12-28) |
| Saarland | Gesetz Nr. 1040 über die Sonn- und Feiertage (SFG), § 2 Abs. 1 | Fronleichnam, 15 Aug, 1 Nov | [Bürgerservice Saarland](https://recht.saarland.de/bssl/document/jlr-NNLSL0000A2D6NN00000000007), valid from 24 December 2010 | Original (2026-12-28) |
| Sachsen | SächsSFG, § 1 Abs. 1; FronleichnamsVO | 31 Oct, Buß- und Bettag; in some places Fronleichnam | [act](https://www.revosax.sachsen.de/vorschrift/3997-SaechsSFG), [ordinance with the list of places](https://www.revosax.sachsen.de/vorschrift/4142-FronleichnamsVO) | Original |
| Sachsen-Anhalt | FeiertG LSA, § 2 | 6 Jan, 31 Oct | [Landesrecht Sachsen-Anhalt](https://www.landesrecht.sachsen-anhalt.de/bsst/document/jlr-NNLST0000411CNN00000000003), valid from 1 January 2004 | Original (2026-12-28) |
| Schleswig-Holstein | Gesetz über Sonn- und Feiertage (SFTG), § 2 Abs. 1 | 31 Oct every year since 2018 (GVOBl. 2018 S. 69, only seen cited) | [Landesvorschriften Schleswig-Holstein](https://www.gesetze-rechtsprechung.sh.juris.de/bssh/document/jlr-NNLSH00003261NN00000000005), valid from 30 March 2018 | Original (2026-12-28) |
| Thüringen | ThürFGtG, § 2 Abs. 1, § 10 Abs. 1 | 20 Sept since 2019, 31 Oct; in some places Fronleichnam | [§ 2](https://landesrecht.thueringen.de/bsth/document/jlr-NNLTH00003E03NN00000000006), valid from 27 March 2019, and § 10 on the same portal; 8 May of the [bill Drs. 8/627](https://parldok.thueringer-landtag.de/ParlDok/dokument/100849) is not in it | Original (2026-12-28) |

The portals of most states give no text to an automatic reader. On 2026-12-28 the
acts of Hessen, Mecklenburg-Vorpommern, Rheinland-Pfalz, Saarland, Sachsen-Anhalt,
Schleswig-Holstein and Thüringen were read there in a browser; the lists are the
same as in the table. Still to be read that way: the full text of the acts of
Baden-Württemberg, Berlin and Hamburg.

## Only in some places

- **15 August in Bayern:** where more Catholics than Protestants live by the
  last census (Art. 1 Abs. 1 Nr. 2, Abs. 3). The municipality announces it.
- **8 August:** only the city of Augsburg (Art. 1 Abs. 2).
- **Fronleichnam in Sachsen:** the places in the annex of the ordinance. If a
  place became part of another municipality, only that part.
- **Fronleichnam in Thüringen:** no ordinance yet, so where it was a holiday in
  1994. The DGB names the Landkreis Eichsfeld and some places in the
  Unstrut-Hainich-Kreis and the Wartburgkreis; there is no official list that we
  found.

## 31 October 2017

A holiday in all states, 500 years after the Reformation. It was one every year
in Brandenburg, Mecklenburg-Vorpommern, Sachsen, Sachsen-Anhalt and Thüringen.

| State | Source | Status |
| --- | --- | --- |
| Bayern | [GVBl. 2016 S. 50](https://www.bayern.landtag.de/www/ElanTextAblage_WP17/GVBl/2016/2016_04/GVBL-2016-04%20S%2051%2017-9083.pdf) | Original |
| Berlin | [GVBl. 2015 S. 378](https://pardok.parlament-berlin.de/starweb/adis/citat/VT/17/gvbl/g15220378.pdf) | Original |
| Bremen | [Brem.GBl. 2013 Nr. 33](https://www.gesetzblatt.bremen.de/fastmedia/218/2013-05-31-gesetzblatt-2013-nr-33-aendg-sonn--und-feiertage.pdf) | Original |
| Nordrhein-Westfalen | [GV. NRW. 2015 S. 496](https://recht.nrw.de/gvnrw/2015-s496) | Original |
| Hessen | Ordinance of 16 October 2013, [copy](https://lexaris.de/book/version/documentflat/head/1324535) | **Not verified** |
| Niedersachsen | Law of 5 June 2013, Nds. GVBl. S. 131, only seen cited | **Not verified** |
| Baden-Württemberg, Hamburg, Rheinland-Pfalz, Saarland, Schleswig-Holstein | [bpb](https://www.bpb.de/kurz-knapp/hintergrund-aktuell/258574/500-jahre-reformation-grosses-finale-des-lutherjahres/): a holiday in the whole country once, by ordinances of the states | **Not verified** |

## Where sources disagree

- **Easter and Whit Sunday in Hessen.** § 1 Abs. 1 HFeiertagsG says „Gesetzliche
  Feiertage sind die Sonntage sowie …“, so both are holidays by law. The
  overviews of Hamburg and the DGB list them only for Brandenburg. We follow the
  act.
- **The same days in Berlin.** § 1 Abs. 1 says „außer den Sonntagen“, which can
  be read both ways; Abs. 3 keeps Sundays and holidays apart. The list of the
  interior department repeats the wording and names neither day, nor do the
  overviews. We do not list them.
- **The same days in the Saarland.** § 3 calls Sundays „allgemeine Feiertage“,
  but the list of statutory holidays in § 2 does not have them. We do not list
  them.
- **The lists by state of the DGB** contradict its own table by holiday: Hessen
  has 31 October instead of Fronleichnam, Mecklenburg-Vorpommern lacks 8 March,
  Sachsen-Anhalt has Fronleichnam, and some dates of Easter Monday are wrong.
  The acts agree with the table by holiday; only that one is used in the tests.
- **Last change of the act of Thüringen:** 26 March 2019 in the act (valid from
  27 March), 19 March 2019 in the Landtag's paper. The page in the gazette
  (S. 22) is the same and the list does not depend on it.

## Compared with

- [DGB, overview of 10 December 2026](https://www.dgb.de/service/ratgeber/feiertage/),
  table by holiday, with dates for 2027 to 2029
- [Hamburg, overview of September 2018](https://www.hamburg.de/resource/blob/134374/7a4a9de67fd46caec0947c11bf23316d/bsb-feiertage-data.pdf)
- The Python package `holidays` 0.111, all states, 2017 to 2099: no difference
  except the two Sundays in Hessen. It leaves out the days that hold only in
  some places, so those rest on the acts and the overviews.
- [US Census Bureau, Easter from 1600 to 2099](https://www2.census.gov/software/x-13arima-seats/win-genhol/download/easter500.txt)

The last two were compared once, by hand, outside the repository. The tests in
`holiday.rs` hold a table by holiday for 2024 to 2030 and a second formula for
Easter.

## Before a release

1. Open the official pages above and the DGB overview; look for a new act in the
   gazettes of the states. On 2026-12-24 no holiday beyond this table was found
   that is already law; a search cannot prove that there is none.
2. A new day gets `.since(year)`, a single one `.only_in(year)`. A rule that ends
   gets its last year and stays: old calendars still show those years.
3. Look at Thüringen (8 May, bill Drs. 8/627) and Hessen (bill Drs. 21/4028)
   again; how these bills ended was not found. On 2026-12-28 neither act had
   changed in § 1 or § 2.
4. Change the table here, the date at the top, and `PUBLISHED` in the tests.

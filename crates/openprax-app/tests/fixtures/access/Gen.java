import com.healthmarketscience.jackcess.*;
import java.io.File;
import java.time.LocalDateTime;

/** Writes the synthetic Access databases used by the tests of access_db.rs.
 *  Invented structure and data; it does not follow any real product. */
public class Gen {
  static final String RTF = "{\\rtf1\\ansi\\ansicpg1252 {\\b Befund:} Druckschmerz \\'fcber L4/L5\\par Beweglichkeit eingeschr\\'e4nkt}";

  public static void main(String[] a) throws Exception {
    make(new File(a[0], "praxis-2000.mdb"), Database.FileFormat.V2000);
    make(new File(a[0], "praxis-2010.accdb"), Database.FileFormat.V2010);
  }

  static void make(File f, Database.FileFormat format) throws Exception {
    f.delete();
    try (Database db = new DatabaseBuilder(f).setFileFormat(format).create()) {
      Table arten = new TableBuilder("Arten")
          .addColumn(new ColumnBuilder("ArtNr", DataType.LONG))
          .addColumn(new ColumnBuilder("Bezeichnung", DataType.TEXT).setLengthInUnits(50))
          .setPrimaryKey("ArtNr").toTable(db);
      String[] namen = {"Anamnese", "Befund", "Diagnose", "Therapie", "Verlauf", "Notiz"};
      for (int i = 0; i < namen.length; i++) arten.addRow(i + 1, namen[i]);

      Table p = new TableBuilder("Patienten")
          .addColumn(new ColumnBuilder("PatNr", DataType.LONG).setAutoNumber(true))
          .addColumn(new ColumnBuilder("Nachname", DataType.TEXT).setLengthInUnits(60))
          .addColumn(new ColumnBuilder("Vorname", DataType.TEXT).setLengthInUnits(60))
          .addColumn(new ColumnBuilder("GebDatum", DataType.SHORT_DATE_TIME))
          .addColumn(new ColumnBuilder("Geschlecht", DataType.BYTE))
          .addColumn(new ColumnBuilder("PLZ", DataType.TEXT).setLengthInUnits(10))
          .addColumn(new ColumnBuilder("Ort", DataType.TEXT).setLengthInUnits(60))
          .addColumn(new ColumnBuilder("Privat", DataType.BOOLEAN))
          .addColumn(new ColumnBuilder("Guthaben", DataType.MONEY))
          .addColumn(new ColumnBuilder("Fax", DataType.TEXT).setLengthInUnits(30))
          .addColumn(new ColumnBuilder("Bemerkung", DataType.MEMO))
          .setPrimaryKey("PatNr").toTable(db);
      String[] nach = {"Müller", "Özdemir", "Groß", "von der Heide", "Straßer", "Šimek"};
      String[] vor = {"Erika", "Çelik", "Jörg", "Anna-Lena", "Uwe", "Žofie"};
      for (int i = 0; i < 24; i++) {
        p.addRow(Column.AUTO_NUMBER, nach[i % 6] + (i < 6 ? "" : "-" + nach[(i + i / 6) % 6]), vor[(i * 5 + 1) % 6],
            i == 7 ? null : LocalDateTime.of(1895 + i * 5, 1 + i % 12, 1 + i, 0, 0), (byte) (1 + i % 2),
            String.format("%05d", 1067 + i * 3111), i % 3 == 0 ? "Köln" : "Dresden", i % 4 != 0,
            new java.math.BigDecimal(i * 10).add(new java.math.BigDecimal("0.55")), null,
            i % 5 == 0 ? "Allergie: Penicillin\r\nRückruf erbeten – abends" : null);
      }

      Table k = new TableBuilder("Kartei")
          .addColumn(new ColumnBuilder("KNr", DataType.LONG).setAutoNumber(true))
          .addColumn(new ColumnBuilder("PatNr", DataType.LONG))
          .addColumn(new ColumnBuilder("Zeitpunkt", DataType.SHORT_DATE_TIME))
          .addColumn(new ColumnBuilder("ArtNr", DataType.LONG))
          .addColumn(new ColumnBuilder("Eintrag", DataType.MEMO))
          .addColumn(new ColumnBuilder("DatumText", DataType.TEXT).setLengthInUnits(10))
          .setPrimaryKey("KNr").toTable(db);
      for (int i = 0; i < 60; i++) {
        k.addRow(Column.AUTO_NUMBER, 1 + i % 24, LocalDateTime.of(2019, 1 + i % 12, 1 + i % 28, 8 + i % 10, 15),
            1 + i % 6, i % 2 == 0 ? RTF : "Verlauf " + i + ": deutlich gebessert, Größe 1,80 m",
            String.format("%02d.%02d.2019", 1 + i % 28, 1 + i % 12));
      }
      // A long text spans several pages in the file.
      k.addRow(Column.AUTO_NUMBER, 3, LocalDateTime.of(2020, 2, 29, 9, 0), 1, "Lange Anamnese. ".repeat(900), "29.02.2020");
      // Deleted rows must not come back.
      Row r = k.getNextRow();
      k.deleteRow(r);

      Table d = new TableBuilder("Dokumente")
          .addColumn(new ColumnBuilder("DokNr", DataType.LONG).setAutoNumber(true))
          .addColumn(new ColumnBuilder("PatNr", DataType.LONG))
          .addColumn(new ColumnBuilder("Dateiname", DataType.TEXT).setLengthInUnits(120))
          .addColumn(new ColumnBuilder("Inhalt", DataType.OLE))
          .setPrimaryKey("DokNr").toTable(db);
      for (int i = 0; i < 6; i++)
        d.addRow(Column.AUTO_NUMBER, 2 + i * 3, "Befund " + i + ".pdf", ("%PDF-1.4 synthetisch " + i).getBytes("UTF-8"));

      new TableBuilder("Leer").addColumn(new ColumnBuilder("Nr", DataType.LONG)).toTable(db);

      new RelationshipBuilder("Patienten", "Kartei").addColumns("PatNr", "PatNr").setReferentialIntegrity().toRelationship(db);
    }
    System.out.println(f + " " + f.length());
  }
}

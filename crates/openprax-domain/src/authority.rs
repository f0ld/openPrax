//! Data-protection authorities of the federal states, as a suggestion for
//! the practice's documents (P3-22, P3-23).
//!
//! Names from the list of the Datenschutzkonferenz, read on 2026-12-23. They
//! change now and then, and the federal government plans to move supervision
//! of companies to the `BfDI` (docs/assumptions.md, A-11), so the practice can
//! always edit the text.

/// `(state, authority with website)`, sorted by state.
pub const AUTHORITIES: [(&str, &str); 16] = [
    (
        "Baden-Württemberg",
        "Landesbeauftragter für den Datenschutz und die Informationsfreiheit Baden-Württemberg, www.baden-wuerttemberg.datenschutz.de",
    ),
    (
        "Bayern",
        "Bayerisches Landesamt für Datenschutzaufsicht, www.lda.bayern.de",
    ),
    (
        "Berlin",
        "Berliner Beauftragte für Datenschutz und Informationsfreiheit, www.datenschutz-berlin.de",
    ),
    (
        "Brandenburg",
        "Landesbeauftragte für den Datenschutz und für das Recht auf Akteneinsicht Brandenburg, www.lda.brandenburg.de",
    ),
    (
        "Bremen",
        "Landesbeauftragte für Datenschutz und Informationsfreiheit der Freien Hansestadt Bremen, www.datenschutz.bremen.de",
    ),
    (
        "Hamburg",
        "Hamburgischer Beauftragter für Datenschutz und Informationsfreiheit, www.datenschutz-hamburg.de",
    ),
    (
        "Hessen",
        "Hessischer Beauftragter für Datenschutz und Informationsfreiheit, www.datenschutz.hessen.de",
    ),
    (
        "Mecklenburg-Vorpommern",
        "Landesbeauftragter für Datenschutz und Informationsfreiheit Mecklenburg-Vorpommern, www.datenschutz-mv.de",
    ),
    (
        "Niedersachsen",
        "Landesbeauftragter für den Datenschutz Niedersachsen, www.lfd.niedersachsen.de",
    ),
    (
        "Nordrhein-Westfalen",
        "Landesbeauftragte für Datenschutz und Informationsfreiheit Nordrhein-Westfalen, www.ldi.nrw.de",
    ),
    (
        "Rheinland-Pfalz",
        "Landesbeauftragter für den Datenschutz und die Informationsfreiheit Rheinland-Pfalz, www.datenschutz.rlp.de",
    ),
    (
        "Saarland",
        "Unabhängiges Datenschutzzentrum Saarland, www.datenschutz.saarland.de",
    ),
    (
        "Sachsen",
        "Sächsische Datenschutz- und Transparenzbeauftragte, www.datenschutz.sachsen.de",
    ),
    (
        "Sachsen-Anhalt",
        "Landesbeauftragte für den Datenschutz Sachsen-Anhalt, datenschutz.sachsen-anhalt.de",
    ),
    (
        "Schleswig-Holstein",
        "Unabhängiges Landeszentrum für Datenschutz Schleswig-Holstein, www.datenschutzzentrum.de",
    ),
    (
        "Thüringen",
        "Thüringer Landesbeauftragter für den Datenschutz und die Informationsfreiheit, www.tlfdi.de",
    ),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_authority_per_state() {
        assert!(AUTHORITIES.is_sorted_by(|a, b| a.0 < b.0));
        assert!(AUTHORITIES.iter().all(|(_, a)| a.contains(", ")));
    }
}

//! The automatic deletion of old appointments (P5-09, REQ-CAL-7): starts it
//! after a check without findings, and asks about the date of the computer if
//! that does not fit the last run.

use jiff::civil::Date;
use openprax_app::CleanUp as Step;
use openprax_domain::Permission;
use openprax_domain::typed::long_day;
use slint::ComponentHandle;

use crate::calendar_paper_ui;
use crate::calendar_ui::{self, attempt, now, with_session};
use crate::{AppWindow, CleanUp};

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<CleanUp>();
    let w = ui.as_weak();
    c.on_confirm(move || confirm(&w.unwrap()));
    let w = ui.as_weak();
    c.on_deny(move || {
        let ui = w.unwrap();
        let c = ui.global::<CleanUp>();
        c.set_after(
            "Bitte stellen Sie das Datum in den Einstellungen des Computers richtig: Auch \
             Einträge und Rechnungen bekämen sonst das falsche. openPrax löscht so lange nichts."
                .into(),
        );
    });
}

pub fn clear(ui: &AppWindow) {
    let c = ui.global::<CleanUp>();
    c.set_text("".into());
    c.set_after("".into());
    c.set_yes("".into());
    c.set_asking(false);
    c.set_is_error(false);
}

/// Once a day, whoever is signed in. Only after a check without findings:
/// in a damaged database nothing more must disappear.
pub fn run(ui: &AppWindow) {
    let done = attempt(|s, state| {
        let step = s.clean_up_calendar(now())?;
        state.asked = match step {
            Step::CheckClock { today, .. } => Some(today),
            _ => None,
        };
        Ok((step, s.user().role.allows(Permission::DeleteRecords)))
    });
    clear(ui);
    let c = ui.global::<CleanUp>();
    match done {
        Ok((Step::CheckClock { today, last, due }, may_answer)) => {
            let text = if may_answer {
                question(today, last, due)
            } else {
                for_others(today)
            };
            c.set_text(text.into());
            c.set_yes(format!("Ja, heute ist {}", long_day(today)).into());
            c.set_asking(may_answer);
        }
        Ok((Step::Done(report), _)) if report.appointments > 0 => {
            calendar_ui::refresh_if_open(ui);
            // Whether or not the calendar is open: the kept file must not name
            // people whose appointments are gone.
            calendar_paper_ui::keep_up_to_date_after_deletion(ui);
        }
        Ok(_) => {}
        Err(e) => {
            c.set_text(format!("Vergangene Termine konnten nicht gelöscht werden: {e}").into());
            c.set_is_error(true);
        }
    }
}

fn question(today: Date, last: Date, due: usize) -> String {
    let before = if last < today {
        format!("Zuletzt lief openPrax am {}.", long_day(last))
    } else {
        format!(
            "Nach dem Datum von openPrax war aber schon {}.",
            long_day(last)
        )
    };
    let what = match due {
        0 => "Dann ist zurzeit kein vergangener Termin zu löschen.".to_owned(),
        1 => "Dann ist die Frist für 1 vergangenen Termin um; er wird ab morgen gelöscht.".into(),
        n => format!(
            "Dann ist die Frist für {n} vergangene Termine um; sie werden ab morgen gelöscht."
        ),
    };
    format!(
        "Dieser Computer sagt: Heute ist {}. {before} Stimmt das Datum von heute? {what}",
        long_day(today)
    )
}

fn for_others(today: Date) -> String {
    format!(
        "Dieser Computer sagt: Heute ist {}. Das passt nicht zum letzten Mal, als openPrax lief. \
         Wenn das Datum falsch ist, stellen Sie es bitte in den Einstellungen des Computers \
         richtig. Wenn es stimmt, bestätigt das die Inhaberin oder der Inhaber nach der \
         Anmeldung.",
        long_day(today)
    )
}

/// The answer holds for the day that was asked about, not for one that the
/// computer has come to since.
fn confirm(ui: &AppWindow) {
    let asked = with_session(|_, state| state.asked).flatten();
    let confirmed = attempt(|s, state| {
        let today = s.calendar_settings()?.zone.today(now());
        if asked != Some(today) {
            return Ok(false);
        }
        s.confirm_date(now())?;
        state.asked = None;
        Ok(true)
    });
    let c = ui.global::<CleanUp>();
    match confirmed {
        Ok(true) => {
            clear(ui);
            c.set_after("Danke. Ab morgen löscht openPrax wieder von selbst.".into());
        }
        Ok(false) => run(ui),
        Err(e) => c.set_after(e.into()),
    }
}

#[cfg(test)]
mod tests {
    use jiff::civil::date;

    use super::*;

    #[test]
    fn the_question_names_both_days_and_what_would_go() {
        let text = question(date(2027, 7, 5), date(2027, 5, 10), 12);
        for part in ["Montag, 5. Juli 2027", "Montag, 10. Mai 2027", "12 verg"] {
            assert!(text.contains(part), "{part}: {text}");
        }
        assert!(text.contains("Zuletzt lief"));
        // The last run lies ahead: one of the two dates was wrong.
        let text = question(date(2027, 5, 10), date(2028, 5, 10), 0);
        assert!(text.contains("war aber schon Mittwoch, 10. Mai 2028"));
        assert!(text.contains("kein vergangener Termin"));
    }

    #[test]
    fn others_are_not_told_how_many() {
        let text = for_others(date(2027, 7, 5));
        assert!(text.contains("5. Juli 2027") && text.contains("Inhaber"));
    }
}

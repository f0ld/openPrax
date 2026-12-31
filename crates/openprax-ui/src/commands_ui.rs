//! Command palette and shortcut overview wiring (P2-17).

use openprax_domain::{PatientId, Permission};
use slint::{ComponentHandle, ModelRc, VecModel};

use crate::commands::{Action, Context, SHORTCUTS, matching};
use crate::{
    AccessLog, AppWindow, Billing, CommandRow, Commands, Dx, Phase, Records, ShortcutRow, Svc,
    patients_ui, with_app,
};

/// Patients shown in the palette below the actions.
const PATIENT_LIMIT: usize = 6;

#[derive(Debug, Clone, Copy)]
enum Item {
    Action(Action),
    Patient(PatientId),
}

#[derive(Default)]
pub struct CommandState {
    items: Vec<Item>,
}

pub fn wire(ui: &AppWindow) {
    let c = ui.global::<Commands>();
    let rows: Vec<ShortcutRow> = SHORTCUTS
        .iter()
        .map(|(k, a)| ShortcutRow {
            keys: (*k).into(),
            action: (*a).into(),
        })
        .collect();
    c.set_shortcuts(ModelRc::new(VecModel::from(rows)));
    let w = ui.as_weak();
    c.on_search(move |q| search(&w.unwrap(), &q));
    let w = ui.as_weak();
    c.on_run(move |i| run(&w.unwrap(), i));
}

fn search(ui: &AppWindow, q: &str) {
    let card_open = ui.get_page() == "card";
    let found = with_app(|app| {
        let Phase::Unlocked(s) = &app.phase else {
            return None;
        };
        let role = s.user().role;
        let mut items: Vec<Item> = matching(q, Context { role, card_open })
            .into_iter()
            .map(Item::Action)
            .collect();
        let mut rows: Vec<CommandRow> = items
            .iter()
            .map(|i| match i {
                Item::Action(a) => CommandRow {
                    title: a.title().into(),
                    hint: "Aktion".into(),
                    shortcut: a.shortcut().into(),
                },
                Item::Patient(_) => unreachable!(),
            })
            .collect();
        if !q.trim().is_empty()
            && role.allows(Permission::ReadMasterData)
            && let Ok(r) = s.search_patients(q, PATIENT_LIMIT)
        {
            let today = patients_ui::today();
            for h in r.hits {
                rows.push(CommandRow {
                    title: h.display_name.clone().into(),
                    hint: format!(
                        "Patient · {} · Nr. {}",
                        patients_ui::born_and_status(&h, today),
                        h.patient_no
                    )
                    .into(),
                    shortcut: "".into(),
                });
                items.push(Item::Patient(h.id));
            }
        }
        app.commands.items = items;
        Some(rows)
    });
    if let Some(rows) = found {
        let c = ui.global::<Commands>();
        c.set_rows(ModelRc::new(VecModel::from(rows)));
        c.set_selected(0);
    }
}

fn run(ui: &AppWindow, i: i32) {
    let item = with_app(|app| {
        usize::try_from(i)
            .ok()
            .and_then(|i| app.commands.items.get(i))
            .copied()
    });
    let c = ui.global::<Commands>();
    c.set_open(false);
    let Some(item) = item else { return };
    match item {
        Item::Patient(id) => patients_ui::open_patient(ui, id),
        Item::Action(a) => match a {
            Action::Patients => ui.invoke_show_patients(),
            Action::NewPatient => ui.invoke_new_patient(),
            Action::Fulltext => ui.set_page("fulltext".into()),
            Action::Diagnosis => {
                ui.global::<Svc>().invoke_cancel();
                ui.global::<crate::Used>().invoke_put_away();
                ui.global::<Dx>().set_open(true);
            }
            Action::RecordServices => ui.global::<Svc>().invoke_start(),
            Action::WriteInvoice => ui.global::<Svc>().invoke_write_invoice(),
            Action::OpenInvoices => ui.global::<Billing>().invoke_load("open".into()),
            Action::Unbilled => ui.global::<Billing>().invoke_load("unbilled".into()),
            Action::PriceList => ui.global::<Billing>().invoke_load("prices".into()),
            Action::RecordExpense => ui.global::<crate::Books>().invoke_record_expense(),
            Action::AddReceipt => ui.global::<crate::Books>().invoke_add_receipt(),
            Action::Bookings => ui.global::<crate::Books>().invoke_load("bookings".into()),
            Action::Assets => ui.global::<crate::Books>().invoke_load("assets".into()),
            Action::YearOverview => ui.global::<crate::Books>().invoke_load("year".into()),
            Action::Statistics => ui.global::<crate::Stats>().invoke_load(),
            Action::Calendar => ui.global::<crate::Calendar>().invoke_load(),
            Action::NewAppointment => ui.global::<crate::Calendar>().invoke_new_appointment(),
            Action::NewSeries => {
                ui.global::<crate::Calendar>().invoke_new_appointment();
                crate::appointment_series_ui::open_series(ui);
            }
            Action::FreeTime => {
                ui.global::<crate::Calendar>().invoke_new_appointment();
                crate::appointment_series_ui::open_free(ui);
            }
            Action::FollowUp => ui.global::<crate::FollowUp>().invoke_load(),
            Action::CalendarSetup => ui.global::<crate::CalendarSetup>().invoke_load(),
            Action::WritePrescription => ui.global::<crate::Rx>().invoke_start(),
            Action::ApplyProduct => ui.global::<crate::Used>().invoke_start("apply".into()),
            Action::Products => ui.global::<crate::Products>().invoke_load(),
            Action::FindBatch => {
                let p = ui.global::<crate::Products>();
                p.invoke_load();
                p.invoke_show("batch".into());
            }
            Action::RetentionReview => ui.global::<Records>().invoke_load_review(),
            Action::Import => ui.global::<crate::Import>().invoke_open_page(),
            Action::Documents => ui.global::<crate::Documents>().invoke_load(),
            Action::AccessLog => {
                ui.set_page("access-log".into());
                ui.global::<AccessLog>().invoke_load();
            }
            Action::Backup => {
                ui.set_page("start".into());
                ui.invoke_backup_now();
            }
            Action::RestoreTest => {
                ui.set_page("start".into());
                ui.invoke_test_restore();
            }
            Action::Settings => ui.set_page("settings".into()),
            Action::Shortcuts => c.set_help_open(true),
            Action::Lock => ui.invoke_lock(),
        },
    }
}

/// Closes the overlays and forgets results (on lock).
pub fn clear(ui: &AppWindow) {
    with_app(|app| app.commands = CommandState::default());
    let c = ui.global::<Commands>();
    c.set_open(false);
    c.set_help_open(false);
    c.set_query("".into());
    c.set_rows(ModelRc::default());
}

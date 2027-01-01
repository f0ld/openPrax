//! Application services: the use cases the UI and CLI call. Every operation
//! runs inside a [`Session`] and checks the user's permissions here, so no
//! front end can bypass them.

mod access;
pub mod access_db;
mod accounting;
mod appointments;
mod asset_register;
mod assets;
mod bank_debits;
mod bank_import;
mod billing;
mod bookkeeping;
pub mod caldav;
mod calendar;
mod calendar_file;
mod calendar_link;
mod calendar_print;
mod calendar_sight;
pub mod camt;
mod costs;
pub mod csv_import;
mod documents;
pub mod einvoice;
pub mod excel;
mod export;
pub mod fee_csv;
mod follow_up;
pub mod install;
pub mod logging;
mod patient_file;
mod prescriptions;
pub mod product_csv;
mod products;
mod receipts;
pub mod rtf;
mod series;
mod session;
pub mod soliprax;
pub mod soliprax_disclosure;
pub mod soliprax_report;
mod statistics;
mod statistics_report;
mod tax_year;
pub mod update;
mod year_closing;

pub use access::action_label;
pub use accounting::BookingView;
pub use appointments::{
    AppointmentRef, AppointmentView, CalendarView, ConflictHint, Hints, Who, initials,
};
pub use asset_register::{Register, RegisterRow, SmallPurchase};
pub use bank_debits::{BankDebit, BankDebits};
pub use bank_import::{BankEntry, BankImport, Fit, Part};
pub use billing::{
    BillingSettings, InvoiceDraft, InvoicePreview, InvoiceProposal, InvoiceView, ReminderProposal,
};
pub use bookkeeping::{
    DatevSettings, ExportSummary, INPUT_TAX, LedgerExport, OUTPUT_TAX, expense_accounts,
};
pub use calendar::{CalendarSettings, CleanUp, GRID_MINUTES, MonthDay, local_holidays};
pub use calendar_file::{IcsFile, KeptWritten};
pub use calendar_link::{LinkSync, LinkView, try_calendar};
pub use calendar_print::DayListOptions;
pub use calendar_sight::Sight;
pub use documents::{NoticeStatus, Workstation};
pub use export::{entry_note, entry_time, time_of};
pub use follow_up::{MissedAppointment, OpenEnd, ServiceProposal, Unfinished};
pub use openprax_catalogs::beihilfe::AS_OF as BEIHILFE_AS_OF;
pub use openprax_docs::compliance::ComplianceDoc;
pub use openprax_docs::preview;
pub use openprax_store::access::AccessRecord;
pub use openprax_store::appointments::{
    AppointmentData, AppointmentPatient, CleanUpReport, Contact, ContactData, NewAttendee,
};
pub use patient_file::{EntryState, FileCheck, FileEntry, Owners, PatientFile, read_patient_file};
pub use series::{Scope, SeriesLine};
pub use tax_year::{
    CASH, CASH_BOOK, CASH_NOTE, ELSTER_NOTE, Finding, NO_CASH, PREVIEW_NOTE, Place, RowSource,
    SheetLine, SheetRow, SheetValue, YearSheet,
};

pub use openprax_domain::patient::PatientStatus;
pub use openprax_store::assets::{
    AssetLink, AssetPayment, AssetVersion, Disposal, Special, StoredAsset,
};
pub use openprax_store::backup::{AnchorReport, BackupReport};
pub use openprax_store::book_purge::{BookPurgeReport, BookYear, DeletedBookYear};
pub use openprax_store::bookings::{BookedAsset, BookingDraft, NewBooking, StoredBooking};
pub use openprax_store::calendar::{
    AbsenceEntry, AppointmentType, AppointmentTypeData, COLOURS, Resource, ResourceData,
    ResourceKind, TypeService,
};
pub use openprax_store::calendar_link::CalendarLink;
pub use openprax_store::consents::Consent;
pub use openprax_store::details::PracticeDetails;
pub use openprax_store::entries::{EntryVersion, TimelineEntry};
pub use openprax_store::fee_lists::{FeeList, FeeListInfo, MAX_FEE_LIST_NAME_LEN};
pub use openprax_store::fulltext::FulltextHit;
pub use openprax_store::icd::IcdHit;
pub use openprax_store::invoices::{
    Closing, Invoice, InvoiceFilter, InvoiceKind, InvoiceLine, NewPayment, Payment, Reminder,
    Unbilled,
};
pub use openprax_store::job::{Cancel, CheckReport};
pub use openprax_store::ledger::LatePayment;
pub use openprax_store::patient_files::Attachment;
pub use openprax_store::patients::{
    ListOrder, PatientHit, PatientList, PatientRecord, SearchResult, StatusFilter,
};
pub use openprax_store::prescriptions::{Sheet, Withdrawal};
pub use openprax_store::product_use::{BatchHit, BatchHits, BatchUse, Sale};
pub use openprax_store::products::{Product, ProductVersion};
pub use openprax_store::purge::{DeletionLogEntry, PurgeReport};
pub use openprax_store::receipts::{Added, Receipt, ReceiptFilter, ReceiptState};
pub use openprax_store::retention::{
    BlockedItem, RetentionExtension, RetentionInfo, ReviewItem, today,
};
pub use openprax_store::services::{PerformedData, PerformedService, Service, ServiceData};
pub use openprax_store::snippets::Snippet;
pub use openprax_store::users::User;
pub use openprax_store::year_close::PeriodLock;
pub use openprax_store::year_items::StoredYearItem;
pub use openprax_store::{DataDir, PracticeInfo};
pub use prescriptions::{ItemChange, SheetPreview, SheetProposal};
pub use receipts::{OwnReceipt, ReceiptCounts};
pub use session::{
    AppError, BackupStatus, BackupTrigger, ImportRow, RESTORE_TEST_INTERVAL, Session, SetupRequest,
    daily_backup_due, recovery_sheet_pdf, setup_practice,
};
pub use statistics::{
    Amount, BillingStatistics, Duration, Expenses, Income, MOST_FREQUENT, Patients,
    PracticeStatistics, PublishedPatients,
};
pub use statistics_report::{
    Cell, INCOME_PARTS, PUBLISHED_NOTE, PUBLISHED_NOTE_BILLING, Row, StatSection, StatisticsFile,
    StatisticsReport, Table,
};
pub use year_closing::{ClosedLine, ClosedSheet, ClosedValue, Difference, YearClosing, YearFile};

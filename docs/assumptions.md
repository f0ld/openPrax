# Assumptions and open uncertainties

openPrax is built while some questions are still open. Where we had to decide
without a confirmed answer, the decision, the reason and what would change if
we are wrong are written down here, so they can be reviewed later. Legal
questions are in [`legal-review.md`](legal-review.md) (L-xx); this list refers
to them. None of this is legal advice.

Status: **open** (nobody qualified has confirmed it), **confirmed** or
**revised** (with date and source).

| ID | Since | We assume | Because | If wrong | Who can confirm | Status |
| --- | --- | --- | --- | --- | --- | --- |
| A-01 | 2026-12-23 | Chain heads in backups and on PDF printouts are enough as external anchors; no qualified timestamp (eIDAS) is needed. | § 630f BGB asks that changes stay recognisable (L-01). | Offer an optional timestamp service, which needs network access and an opt-in. | Lawyer | open |
| A-02 | 2026-12-23 | Backups whose chain head no longer matches may be kept until the practice decides, even though they can contain a record that was deleted after its retention period. | They may be the only evidence of a manipulation; the user is told which files they are. | Rotate them out like the others, or ask for a decision after a set time. | Data-protection officer | open |
| A-03 | 2026-12-23 | The chain head on a PDF handed to a patient is not personal data and tells them nothing about other patients. | It is one SHA-256 value over the whole log and cannot be reversed. | Print it only on the practice's own copies. | Data-protection officer | open |
| A-04 | 2026-12-23 | Hybrid ML-KEM-768 with X25519 as implemented by the `age` crate is a sound choice for backups. | It is the crate's recommended type and stays at least as strong as X25519 if ML-KEM fails. We have not reviewed the implementation. | Change the recipient type; the container version allows it. | Security reviewer | open |

## Gaps between the specification and the code

Found on 2026-12-23. Until they are closed, nobody should be told otherwise.

| Statement | Actual state | Ticket |
| --- | --- | --- |
| Spec 4: database and audit chain are verified at every start. | They are verified on a copy after each backup, in the restore test and by `openprax-cli verify`, not at start. | P3-31 |
| Spec 9.2: automatic backup when the app closes and daily. | Backups start only when the user clicks „Jetzt sichern“. | P3-32 |

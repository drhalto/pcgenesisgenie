//! PCGenesis Genie core.
//!
//! Everything the desktop app can do goes through [`Genie::dispatch`], so the Tauri shell and the
//! development bridge expose exactly the same commands.
//!
//! The screens work on an invented sample district only. The one thing that touches a real
//! PCGenesis is the connection check in [`live`], which is read-only. Genie never writes to
//! PCGenesis: journal entries leave it as an import file that a person loads through PCGenesis's
//! own journal entry import.

pub mod data;
pub mod journal;
pub mod list;
pub mod live;
#[cfg(any(test, feature = "fixture"))]
mod fixture;
pub mod load;
pub mod search;

use data::{AccountKind, Cents, Dataset};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

/// Where PCGenesis's journal entry import looks first (`WS-DEFAULT-FILE-NAME` in JRNL0400).
pub const PCGENESIS_IMPORT_DIR: &str = r"C:\JOURNAL ENTRIES";

pub struct Genie {
    /// What the screens show: nothing until rows are read from PCGenesis. Real rows are held
    /// here in memory only and are never written to disk.
    data: RwLock<Arc<Dataset>>,
    /// What the last load from PCGenesis brought back, for the status line.
    loaded: RwLock<Option<Value>>,
    export_dir: Option<PathBuf>,
}

impl Default for Genie {
    fn default() -> Self {
        Self::new()
    }
}

impl Genie {
    /// Starts with nothing loaded.
    pub fn new() -> Self {
        Genie { data: RwLock::new(Arc::new(Dataset::empty())), loaded: RwLock::new(None), export_dir: None }
    }

    /// Starts on the invented district. For tests and the browser preview only.
    #[cfg(any(test, feature = "fixture"))]
    pub fn sample() -> Self {
        Genie { data: RwLock::new(Arc::new(data::sample())), loaded: RwLock::new(None), export_dir: None }
    }

    /// Sends import files to a fixed folder. Used by tests and the development bridge.
    pub fn with_export_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.export_dir = Some(dir.into());
        self
    }

    pub fn data(&self) -> Arc<Dataset> {
        self.data.read().map(|held| held.clone()).unwrap_or_else(|poisoned| poisoned.into_inner().clone())
    }

    /// Replaces what the screens show. Used after a load from PCGenesis, and by tests.
    pub fn show(&self, data: Dataset) {
        let fresh = Arc::new(data);
        match self.data.write() {
            Ok(mut held) => *held = fresh,
            Err(poisoned) => *poisoned.into_inner() = fresh,
        }
    }

    /// The folder import files are saved to: PCGenesis's own default folder when it exists,
    /// otherwise a Genie folder under the user's Documents.
    pub fn export_dir(&self) -> PathBuf {
        if let Some(dir) = &self.export_dir {
            return dir.clone();
        }
        // Never where PCGenesis looks for import files. Sample entries use invented accounts whose
        // codes can match real ones, and the file layout itself has not yet been loaded into a
        // PCGenesis, so even an entry on real accounts is not ready to post.
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
        home.join("Documents").join("PCGenesis Genie").join("Journal Entries")
    }

    pub fn dispatch(&self, command: &str, args: Value) -> Result<Value, String> {
        let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        match command {
            "status" => Ok(self.status()),
            "overview" => Ok(self.overview()),
            "list" => list::list(&self.data(), &args),
            "search" => Ok(json!(search::search(&self.data(), &text("q"), 6))),
            "account" => self.account(&text("id"), &list::Range::of(&args)),
            "vendor" => self.vendor(&text("id"), &list::Range::of(&args)),
            "po" => self.purchase_order(&text("id")),
            "check" => self.check_detail(&text("id")),
            "journal" => self.journal_detail(&text("id")),
            "receipt" => self.receipt(&text("id")),
            "receivable" => self.receivable(&text("id")),
            "accounts_lookup" => Ok(self.accounts_lookup(&text("q"))),
            "vendors_lookup" => Ok(self.vendors_lookup(&text("q"))),
            "banks" => Ok(json!(self.data().banks)),
            "je_check" => {
                let draft = draft_from(&args)?;
                Ok(json!(journal::check(&self.data(), &draft)))
            }
            "je_preview" => {
                let draft = draft_from(&args)?;
                match journal::export(&self.data(), &draft) {
                    Ok(out) => Ok(json!(out)),
                    Err(issues) => Err(format!("The entry has {} thing(s) to fix first.", issues.len())),
                }
            }
            "je_save" => self.save_journal(&draft_from(&args)?),
            "connect_defaults" => Ok(json!(default_target())),
            "connect_check" => self.connect_check(&args),
            "connect_load" => self.connect_load(&args),
            // Forgets what was read from PCGenesis.
            "unload" => {
                self.show(Dataset::empty());
                if let Ok(mut held) = self.loaded.write() {
                    *held = None;
                }
                Ok(self.status())
            }
            other => Err(format!("Genie has no command named {other}.")),
        }
    }

    fn status(&self) -> Value {
        let pcgenesis = find_pcgenesis();
        let snapshot = self.data();
        json!({
            "mode": if snapshot.is_sample {
                "sample"
            } else if self.loaded.read().map(|held| held.is_some()).unwrap_or(false) {
                "real"
            } else {
                "empty"
            },
            "district": snapshot.district,
            "fiscal_year": snapshot.fiscal_year,
            "loaded": self.loaded.read().ok().and_then(|held| held.clone()),
            "user": std::env::var("USERNAME").or_else(|_| std::env::var("USER")).unwrap_or_default(),
            "pcgenesis": pcgenesis,
            "export_dir": self.export_dir().display().to_string(),
            "pcgenesis_import_dir": PCGENESIS_IMPORT_DIR,
        })
    }

    fn overview(&self) -> Value {
        let snapshot = self.data();
        let d = &*snapshot;
        let unpaid: Vec<_> = d.claims.iter().filter(|c| c.state.is_unpaid()).collect();
        let open: Vec<_> = d.purchase_orders.iter().filter(|p| p.open).collect();
        let mut low: Vec<_> = d
            .accounts
            .iter()
            .filter(|a| a.kind == AccountKind::Expense && a.fiscal_year == d.fiscal_year && a.budget > 0 && d.left(a) * 100 < a.budget * 25)
            .collect();
        low.sort_by_key(|a| d.left(a) * 1000 / a.budget);
        let mut entries: Vec<_> = d.journal_entries.iter().collect();
        entries.sort_by(|a, b| b.date.cmp(&a.date));
        json!({
            "unpaid_claims": { "count": unpaid.len(), "total": unpaid.iter().map(|c| c.amount).sum::<Cents>() },
            // What the open orders still hold: PCGenesis's own sum where there is one.
            "open_orders": { "count": open.len(), "total": open.iter().map(|p| p.amount - p.liquidated.unwrap_or(0)).sum::<Cents>() },
            // The small numbers beside the sidebar's sections.
            "waiting": {
                "vendors": unpaid.iter().map(|c| c.vendor_id).collect::<std::collections::HashSet<_>>().len(),
                "claims": unpaid.len(),
                "checks": d.checks.iter().filter(|k| !k.voided && !k.cleared).count(),
                "orders": open.len(),
                "receivables": d.receivables.iter().filter(|v| v.is_open()).count(),
                "receipts": d.receipts.iter().filter(|r| !r.cancelled && r.deposited.is_empty()).count(),
            },
            "running_low": low.iter().take(5).map(|a| json!({
                "id": a.id, "name": a.name, "remaining": d.left(a), "budget": a.budget,
            })).collect::<Vec<_>>(),
            "recent_entries": entries.iter().take(4).map(|j| json!({
                "voucher": j.voucher, "date": j.date, "reason": j.reason,
                "amount": j.lines.iter().map(|l| l.debit).sum::<Cents>(),
            })).collect::<Vec<_>>(),
        })
    }

    fn receipt(&self, id: &str) -> Result<Value, String> {
        let snapshot = self.data();
        let d = &*snapshot;
        let number: u32 = id.parse().map_err(|_| format!("There is no receipt {id}."))?;
        let r = d.receipts.iter().find(|r| r.number == number).ok_or_else(|| format!("There is no receipt {id}."))?;
        // The receivable it was applied to, when Genie read that one too.
        let against = r.receivable.map(|rid| match d.receivables.iter().find(|v| v.id == rid) {
            Some(v) => json!({ "id": v.id, "label": v.label(), "description": v.description, "known": true }),
            None => json!({ "id": rid, "label": "", "description": "", "known": false }),
        });
        Ok(json!({
            "number": r.number, "date": r.date, "deposited": r.deposited, "amount": r.amount,
            "payer": d.payer_name(r.payer_id), "payer_id": r.payer_id,
            "reference": r.reference, "description": r.description,
            "bank": d.banks.iter().find(|b| b.code == r.bank).map(|b| b.name.clone()).unwrap_or_else(|| r.bank.clone()),
            "status": r.status(), "cancelled_on": r.cancelled_on,
            "receivable": against,
            "lines": r.lines.iter().map(|(account, amount)| json!({ "account": self.account_summary(account), "amount": amount })).collect::<Vec<_>>(),
        }))
    }

    fn receivable(&self, id: &str) -> Result<Value, String> {
        let snapshot = self.data();
        let d = &*snapshot;
        let rid: i32 = id.parse().map_err(|_| format!("There is no receivable {id}."))?;
        let v = d.receivables.iter().find(|v| v.id == rid).ok_or_else(|| format!("There is no receivable {id}."))?;
        let mut receipts: Vec<_> = d.receipts.iter().filter(|r| r.receivable == Some(rid)).collect();
        receipts.sort_by(|a, b| b.date.cmp(&a.date));
        Ok(json!({
            "id": v.id, "label": v.label(), "payer": d.payer_name(v.payer_id), "payer_id": v.payer_id,
            "description": v.description, "opened": v.opened, "closed": v.closed,
            "status": v.status(), "open": v.is_open(),
            "billed": v.billed(), "received": v.received(), "outstanding": v.outstanding(),
            "lines": v.lines.iter().map(|l| json!({ "account": self.account_summary(&l.account_id), "billed": l.billed, "received": l.received, "remaining": if v.is_open() { l.remaining() } else { 0 } })).collect::<Vec<_>>(),
            "receipts": receipts.iter().map(|r| json!({ "number": r.number, "date": r.date, "description": r.description, "amount": r.amount, "status": r.status() })).collect::<Vec<_>>(),
        }))
    }

    fn account_summary(&self, id: &str) -> Value {
        match self.data().account(id) {
            Some(a) => json!({ "id": a.id, "name": a.name, "code": a.code(), "kind": a.kind }),
            None => json!({ "id": id, "name": id, "code": "", "kind": null }),
        }
    }

    /// The range narrows the activity only. Budget, spent and left are PCGenesis's own running
    /// totals for the year and are never recomputed from part of the activity.
    fn account(&self, id: &str, range: &list::Range) -> Result<Value, String> {
        let snapshot = self.data();
        let d = &*snapshot;
        let a = d.account(id).ok_or_else(|| format!("There is no account {id}."))?;
        let named = |name: Option<&&'static str>| name.copied().unwrap_or("");
        let fourth = match a.kind {
            AccountKind::Expense => ("Function", named(d.functions.get(&a.function))),
            AccountKind::Revenue => ("Revenue source", named(d.sources.get(&a.function))),
            AccountKind::Balance => ("Balance sheet account", named(d.balance_accounts.get(&a.function))),
        };
        let pieces = json!([
            { "label": "Fiscal year", "value": format!("{:02}", a.fiscal_year), "name": format!("July 20{:02} to June 20{:02}", a.fiscal_year - 1, a.fiscal_year) },
            { "label": "Fund", "value": format!("{:03}", a.fund), "name": named(d.funds.get(&a.fund)) },
            { "label": "Program", "value": format!("{:04}", a.program), "name": named(d.programs.get(&a.program)) },
            { "label": fourth.0, "value": format!("{:04}", a.function), "name": fourth.1 },
            { "label": "Object", "value": format!("{:05}", a.object), "name": named(d.objects.get(&a.object)) },
            { "label": "Facility", "value": a.facility_code(), "name": named(d.facilities.get(&a.facility)) },
        ]);

        let mut activity: Vec<Value> = Vec::new();
        for c in d.claims.iter().filter(|c| c.account_id == a.id) {
            activity.push(json!({
                "date": c.date, "what": "Claim", "title": format!("{}, {}", c.invoice, c.description),
                "who": d.vendor_name(c.vendor_id), "amount": c.amount,
                "status": c.state.label(),
                "link": { "kind": "vendor", "id": c.vendor_id.to_string() },
            }));
        }
        for p in d.purchase_orders.iter().filter(|p| p.account_id == a.id) {
            activity.push(json!({
                "date": p.date, "what": "Purchase order", "title": format!("PO {}, {}", p.number, p.description),
                "who": d.vendor_name(p.vendor_id), "amount": p.amount,
                "status": p.status(),
                "link": { "kind": "po", "id": p.number.to_string() },
            }));
        }
        for j in &d.journal_entries {
            for l in j.lines.iter().filter(|l| l.account_id == a.id) {
                activity.push(json!({
                    "date": j.date, "what": "Journal entry", "title": format!("Voucher {}, {}", j.voucher, j.reason),
                    "who": if l.debit > 0 { "Debit" } else { "Credit" }, "amount": l.debit.max(l.credit),
                    "status": null,
                    "link": { "kind": "journal", "id": j.voucher.to_string() },
                }));
            }
        }
        activity.sort_by(|x, y| y["date"].as_str().cmp(&x["date"].as_str()));
        let activity_all = activity.len();

        // Travel accounts that share one budget: the page shows the shared figures and each
        // account's own part in them.
        let family = d.family(a).map(|f| json!({
            "budget": f.budget(), "actual": f.actual(), "encumbered": f.encumbered(), "remaining": f.remaining(),
            "has_budget_line": f.parent.is_some(),
            "members": f.members.iter().map(|m| json!({
                "id": m.id, "name": m.name, "code": m.code(),
                "object": format!("{:05}", m.object), "object_name": named(d.objects.get(&m.object)),
                "budget": m.budget, "actual": m.actual, "encumbered": m.encumbered,
                "is_budget_line": m.object % 10 == 0, "current": m.id == a.id,
            })).collect::<Vec<_>>(),
        }));
        activity.retain(|row| range.holds(row["date"].as_str().unwrap_or("")));

        Ok(json!({
            "range": { "from": range.from, "to": range.to }, "activity_all": activity_all,
            "id": a.id, "kind": a.kind, "name": a.name, "code": a.code(), "pieces": pieces,
            "budget": a.budget, "actual": a.actual, "encumbered": a.encumbered, "remaining": a.remaining(),
            "family": family,
            "fund_unbudgeted": a.kind == AccountKind::Expense && !d.fund_has_budget(a),
            "activity": activity,
        }))
    }

    /// The range narrows the claims, the orders and the paid total. What is owed is never
    /// narrowed: an unpaid claim is owed whatever its date.
    fn vendor(&self, id: &str, range: &list::Range) -> Result<Value, String> {
        let snapshot = self.data();
        let d = &*snapshot;
        let number: u32 = id.parse().map_err(|_| format!("{id} is not a vendor number."))?;
        let v = d.vendor(number).ok_or_else(|| format!("There is no vendor numbered {id}."))?;
        let claims: Vec<_> = d.claims.iter().filter(|c| c.vendor_id == number).collect();
        let orders: Vec<_> = d.purchase_orders.iter().filter(|p| p.vendor_id == number).collect();
        let checks: Vec<_> = d.checks.iter().filter(|c| c.vendor_id == number).collect();
        let mut claim_rows: Vec<Value> = claims
            .iter()
            .map(|c| json!({
                "invoice": c.invoice, "date": c.date, "description": c.description, "amount": c.amount,
                "po_number": c.po_number, "check_number": c.check_number, "check_id": c.check_id(), "status": c.state.label(), "paid_by": c.paid_by(),
                "account": self.account_summary(&c.account_id),
            }))
            .collect();
        claim_rows.sort_by(|x, y| y["date"].as_str().cmp(&x["date"].as_str()));
        claim_rows.retain(|row| range.holds(row["date"].as_str().unwrap_or("")));
        // A payment counts in the range by the day it was paid, where PCGenesis recorded one.
        let paid_day = |c: &data::Claim| if c.paid_on.is_empty() { c.date.clone() } else { c.paid_on.clone() };
        // Paid claims, whichever way they were paid: by check, wire transfer or direct deposit.
        let paid_claims: Cents = claims.iter().filter(|c| c.is_paid() && range.holds(&paid_day(c))).map(|c| c.paid).sum();
        // And payments that stand on their own: PCGenesis can issue a check from a journal entry
        // with no claim behind it, and a claim can be older than what Genie read.
        let claimed: std::collections::HashSet<String> = claims.iter().filter_map(|c| c.check_id()).collect();
        let paid_alone: Vec<_> = checks.iter().filter(|c| !c.voided && !claimed.contains(&c.id()) && range.holds(&c.date)).collect();
        Ok(json!({
            "range": { "from": range.from, "to": range.to }, "claims_all": claims.len(), "orders_all": orders.len(),
            "id": v.id, "name": v.name, "city": v.city, "phone": v.phone, "gets_1099": v.gets_1099, "inactive": v.inactive,
                "paid": paid_claims + paid_alone.iter().map(|c| c.amount).sum::<Cents>(),
            "unpaid": claims.iter().filter(|c| c.state.is_unpaid()).map(|c| c.amount).sum::<Cents>(),
            "unpaid_count": claims.iter().filter(|c| c.state.is_unpaid()).count(),
            "open_orders": orders.iter().filter(|p| p.open).count(),
            "last_paid": claims.iter().filter(|c| c.is_paid() && !c.paid_on.is_empty()).map(|c| c.paid_on.as_str()).chain(paid_alone.iter().map(|c| c.date.as_str())).max(),
            "claims": claim_rows,
            "orders": orders.iter().filter(|p| range.holds(&p.date)).map(|p| json!({
                "number": p.number, "date": p.date, "description": p.description, "amount": p.amount, "open": p.open, "status": p.status(),
            })).collect::<Vec<_>>(),
            "checks": checks.iter().map(|c| json!({
                "id": c.id(), "number": c.number, "date": c.date, "amount": c.amount, "cleared": c.cleared, "status": c.status(), "what": c.what(),
            })).collect::<Vec<_>>(),
        }))
    }

    fn purchase_order(&self, id: &str) -> Result<Value, String> {
        let snapshot = self.data();
        let d = &*snapshot;
        let number: u32 = id.parse().map_err(|_| format!("{id} is not a purchase order number."))?;
        let p = d.purchase_orders.iter().find(|p| p.number == number).ok_or_else(|| format!("There is no purchase order {id}."))?;
        let claims: Vec<_> = d.claims.iter().filter(|c| c.po_number == Some(number)).collect();
        let billed: Cents = claims.iter().filter(|c| c.state != data::ClaimState::Cancelled).map(|c| c.amount).sum();
        // What the order still holds is PCGenesis's own sum where there is one: the order amount
        // less what it has liquidated. A closed or cancelled order holds nothing.
        let remaining = if p.open { p.amount - p.liquidated.unwrap_or(billed) } else { 0 };
        Ok(json!({
            "number": p.number, "date": p.date, "description": p.description, "amount": p.amount, "open": p.open, "status": p.status(),
            "vendor": { "id": p.vendor_id, "name": d.vendor_name(p.vendor_id) },
            "account": self.account_summary(&p.account_id),
            "billed": billed, "remaining": remaining,
            "claims": claims.iter().map(|c| json!({
                "invoice": c.invoice, "date": c.date, "description": c.description, "amount": c.amount, "check_number": c.check_number, "check_id": c.check_id(), "status": c.state.label(), "paid_by": c.paid_by(),
            })).collect::<Vec<_>>(),
        }))
    }

    fn check_detail(&self, id: &str) -> Result<Value, String> {
        let snapshot = self.data();
        let d = &*snapshot;
        let k = d.check(id).ok_or_else(|| format!("There is no check {id}."))?;
        let number = k.number;
        Ok(json!({
            "number": k.number, "date": k.date, "amount": k.amount, "cleared": k.cleared, "voided": k.voided, "status": k.status(), "what": k.what(),
            "bank": { "code": k.bank, "name": d.bank(&k.bank).map(|b| b.name.clone()) },
            "vendor": { "id": k.vendor_id, "name": d.vendor_name(k.vendor_id) },
            "claims": d.claims.iter().filter(|c| c.check_number == Some(number) && c.check_id().is_some_and(|id| id.starts_with("W-") == k.wire) && (c.check_bank.is_empty() || c.check_bank.eq_ignore_ascii_case(&k.bank))).map(|c| json!({
                "invoice": c.invoice, "date": c.date, "description": c.description, "amount": c.amount,
                "po_number": c.po_number, "account": self.account_summary(&c.account_id),
            })).collect::<Vec<_>>(),
        }))
    }

    fn journal_detail(&self, id: &str) -> Result<Value, String> {
        let snapshot = self.data();
        let d = &*snapshot;
        let voucher: u32 = id.parse().map_err(|_| format!("{id} is not a voucher number."))?;
        let j = d.journal_entries.iter().find(|j| j.voucher == voucher).ok_or_else(|| format!("There is no journal entry {id}."))?;
        Ok(json!({
            "voucher": j.voucher, "date": j.date, "reason": j.reason,
            "total": j.lines.iter().map(|l| l.debit).sum::<Cents>(),
            "lines": j.lines.iter().map(|l| json!({
                "account": self.account_summary(&l.account_id), "debit": l.debit, "credit": l.credit,
            })).collect::<Vec<_>>(),
        }))
    }

    fn accounts_lookup(&self, query: &str) -> Value {
        let snapshot = self.data();
        let d = &*snapshot;
        let ids: Vec<String> = if query.trim().is_empty() {
            d.accounts.iter().take(8).map(|a| a.id.clone()).collect()
        } else {
            search::search(d, query, 8)
                .into_iter()
                .find(|g| g.kind == "account")
                .map(|g| g.hits.into_iter().map(|h| h.id).collect())
                .unwrap_or_default()
        };
        json!(ids
            .iter()
            .filter_map(|id| d.account(id))
            .map(|a| {
                let (label, amount) = match a.kind {
                    AccountKind::Expense => ("left to spend", d.left(a)),
                    AccountKind::Revenue => ("received so far", a.actual),
                    AccountKind::Balance => ("balance", a.actual),
                };
                json!({
                    "id": a.id, "name": a.name, "code": a.code(), "kind": a.kind,
                    "is_cash": a.is_cash(), "amount": amount, "amount_label": label,
                })
            })
            .collect::<Vec<_>>())
    }

    fn vendors_lookup(&self, query: &str) -> Value {
        let snapshot = self.data();
        let d = &*snapshot;
        let ids: Vec<u32> = if query.trim().is_empty() {
            d.vendors.iter().take(8).map(|v| v.id).collect()
        } else {
            search::search(d, query, 8)
                .into_iter()
                .find(|g| g.kind == "vendor")
                .map(|g| g.hits.into_iter().filter_map(|h| h.id.parse().ok()).collect())
                .unwrap_or_default()
        };
        json!(ids.iter().filter_map(|id| d.vendor(*id)).map(|v| json!({ "id": v.id, "name": v.name, "city": v.city })).collect::<Vec<_>>())
    }

    fn save_journal(&self, draft: &journal::JournalDraft) -> Result<Value, String> {
        let out = journal::export(&self.data(), draft).map_err(|issues| format!("The entry has {} thing(s) to fix first.", issues.len()))?;
        let dir = self.export_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create the folder {}: {e}", dir.display()))?;
        let path = dir.join(&out.file_name);
        let replaced = path.exists();
        std::fs::write(&path, out.content.as_bytes()).map_err(|e| format!("Could not save {}: {e}", path.display()))?;
        Ok(json!({
            "file_name": out.file_name,
            "path": path.display().to_string(),
            "folder": dir.display().to_string(),
            "in_pcgenesis_folder": dir.as_path() == Path::new(PCGENESIS_IMPORT_DIR),
            "replaced": replaced,
            "untested_format": true,
            "records": out.records,
            "voucher": draft.voucher.trim(),
        }))
    }
}

impl Genie {
    /// Runs the read-only connection check and saves its report as a text file.
    fn connect_check(&self, args: &Value) -> Result<Value, String> {
        let defaults = default_target();
        let field = |key: &str, fallback: &str| match args.get(key).and_then(Value::as_str) {
            Some(text) => text.trim().to_string(),
            None => fallback.to_string(),
        };
        let target = live::Target {
            server: field("server", &defaults.server),
            instance: field("instance", &defaults.instance),
            database: field("database", &defaults.database),
        };
        target.validate()?;
        let report = live::check(target, connection_auth());

        let text = report.to_text();
        let name = format!("Genie connection report {}.txt", report.started_utc.replace(':', ""));
        let mut saved = Vec::new();
        for dir in self.report_dirs() {
            if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(dir.join(&name), text.as_bytes()).is_ok() {
                saved.push(dir.join(&name).display().to_string());
            }
        }

        // The full column list stays in the file; the screen gets the summary.
        let tables = {
            let mut names: Vec<(&str, &str)> = report.columns.iter().map(|c| (c.schema.as_str(), c.table.as_str())).collect();
            names.dedup();
            names.len()
        };
        Ok(json!({
            "target": report.target,
            "started_utc": report.started_utc,
            "connected": report.connected,
            "reached": report.reached,
            "refused": report.refused,
            "pipes_only": report.pipes_only,
            "via": report.via,
            "stages": report.stages,
            "identity": report.identity,
            "district": report.district,
            "banks": report.banks,
            "needs": report.needs,
            "tables_seen": tables,
            "columns_seen": report.columns.len(),
            "saved": saved,
        }))
    }

    /// Reads the district's own finance records from PCGenesis and shows them in place of the
    /// sample. A separate, deliberate step from the connection check. The rows stay in memory;
    /// only counts and code values are written to the report file.
    fn connect_load(&self, args: &Value) -> Result<Value, String> {
        let defaults = default_target();
        let field = |key: &str, fallback: &str| match args.get(key).and_then(Value::as_str) {
            Some(text) => text.trim().to_string(),
            None => fallback.to_string(),
        };
        let target = live::Target { server: field("server", &defaults.server), instance: field("instance", &defaults.instance), database: field("database", &defaults.database) };
        target.validate()?;
        let (report, data, summary) = load::load(target, connection_auth());

        let mut text = format!(
            "PCGenesis Genie data load summary
Made {} UTC
Server {}  database {}

This file holds how many records were read and which code values appeared.
It holds no names, no amounts and no account or vendor numbers. Nothing was changed on the server.

STEPS
",
            report.started_utc,
            report.target.display(),
            report.target.database
        );
        for stage in &report.stages {
            text.push_str(&format!("  [{}] {}: {}
", stage.state, stage.label, stage.detail));
        }
        text.push_str("
");
        text.push_str(&summary.to_text());
        let name = format!("Genie data load summary {}.txt", report.started_utc.replace(':', ""));
        let mut saved = Vec::new();
        for dir in self.report_dirs() {
            if std::fs::create_dir_all(&dir).is_ok() && std::fs::write(dir.join(&name), text.as_bytes()).is_ok() {
                saved.push(dir.join(&name).display().to_string());
            }
        }

        let showing = match data {
            Some(data) if summary.loaded_anything() => {
                let info = json!({
                    "district": data.district,
                    "at_utc": report.started_utc,
                    "server": report.target.display(),
                    "counts": {
                        "accounts": data.accounts.len(), "vendors": data.vendors.len(), "orders": data.purchase_orders.len(),
                        "claims": data.claims.len(), "checks": data.checks.len(), "journals": data.journal_entries.len(), "receipts": data.receipts.len(), "receivables": data.receivables.len(),
                    },
                });
                self.show(data);
                if let Ok(mut held) = self.loaded.write() {
                    *held = Some(info);
                }
                true
            }
            _ => false,
        };
        Ok(json!({
            "target": report.target,
            "connected": report.connected,
            "showing": showing,
            "stages": report.stages,
            "kinds": summary.kinds,
            "notes": summary.notes,
            "months_back": load::MONTHS_BACK,
            "saved": saved,
            "status": self.status(),
        }))
    }

    /// Where connection reports go: the user's Documents, and beside the program when it is
    /// running from the test flash drive, so the report travels back with the drive.
    fn report_dirs(&self) -> Vec<PathBuf> {
        if let Some(dir) = &self.export_dir {
            return vec![dir.join("Connection reports")];
        }
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default();
        let mut dirs = vec![home.join("Documents").join("PCGenesis Genie").join("Connection reports")];
        if let Some(beside) = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)) {
            if beside.join("READ ME FIRST.txt").is_file() {
                dirs.push(beside.join("Genie reports"));
            }
        }
        dirs
    }
}

/// The server PCGenesis lives on, worked out rather than asked for: the computer the `K:` drive
/// is shared from, or this computer when `K:` is local or absent.
///
/// A one-line `server.txt` beside the program overrides that, so a test copy can be handed over
/// already pointed at the right machine.
fn default_target() -> live::Target {
    let preset = std::env::current_exe()
        .ok()
        .and_then(|exe| std::fs::read_to_string(exe.parent()?.join("server.txt")).ok())
        .and_then(|text| text.lines().next().map(|line| line.trim().to_string()))
        .filter(|s| !s.is_empty());
    let server =
        preset.or_else(|| mapped_server("K:")).or_else(|| std::env::var("COMPUTERNAME").ok()).filter(|s| !s.is_empty()).unwrap_or_else(|| "localhost".to_string());
    live::Target { server, instance: live::DEFAULT_INSTANCE.to_string(), database: live::DEFAULT_DATABASE.to_string() }
}

#[cfg(not(feature = "dev-sql-login"))]
fn connection_auth() -> live::Auth {
    live::Auth::Integrated
}

/// Development bridge only: a SQL login from the environment, for a throwaway test server.
#[cfg(feature = "dev-sql-login")]
fn connection_auth() -> live::Auth {
    match (std::env::var("GENIE_DEV_SQL_USER"), std::env::var("GENIE_DEV_SQL_PASSWORD")) {
        (Ok(user), Ok(password)) if !user.is_empty() => live::Auth::SqlLogin { user, password },
        // The browser preview's bridge is started without those variables, so a test run can
        // leave them in a two-line file instead. Development builds only.
        _ => match std::fs::read_to_string(std::env::temp_dir().join("pcgenesisgenie-dev-sql.txt")) {
            Ok(text) => {
                let mut lines = text.lines().map(str::trim);
                match (lines.next(), lines.next()) {
                    (Some(user), Some(password)) if !user.is_empty() => live::Auth::SqlLogin { user: user.to_string(), password: password.to_string() },
                    _ => live::Auth::Integrated,
                }
            }
            Err(_) => live::Auth::Integrated,
        },
    }
}

fn draft_from(args: &Value) -> Result<journal::JournalDraft, String> {
    let draft = args.get("draft").cloned().unwrap_or(Value::Null);
    serde_json::from_value(draft).map_err(|e| format!("The entry could not be read: {e}"))
}

/// Looks for a PCGenesis workstation setup: a `K:` drive holding the ACUCOBOL runtime.
/// Read-only. Genie does not connect to anything in this version.
fn find_pcgenesis() -> Value {
    let drive = Path::new(r"K:\");
    if !drive.is_dir() {
        return json!({ "found": false, "drive": null, "server": null, "runtime": false });
    }
    let runtime = Path::new(r"K:\ACUCBL\ACUGT\BIN\WRUN32.EXE").is_file();
    json!({ "found": true, "drive": "K:", "server": mapped_server("K:"), "runtime": runtime })
}

/// The server a mapped drive points at, read from `net use`.
#[cfg(windows)]
fn mapped_server(drive: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let output = std::process::Command::new("net").args(["use", drive]).creation_flags(CREATE_NO_WINDOW).output().ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    let start = text.find(r"\\")?;
    let unc = text[start..].lines().next()?.trim();
    unc.trim_start_matches('\\').split('\\').next().filter(|s| !s.is_empty()).map(str::to_string)
}

#[cfg(not(windows))]
fn mapped_server(_drive: &str) -> Option<String> {
    None
}

#[cfg(test)]
mod tests {
    #[test]
    fn travel_accounts_share_the_budget_on_the_58000_account() {
        let genie = Genie::sample();
        let d = genie.data();
        let budget_line = d.account("E-100-1-9990-2210-58000-0100").unwrap();
        let lodging = d.account("E-100-1-9990-2210-58003-0100").unwrap();
        assert!(budget_line.budget > 0 && budget_line.actual == 0, "the budget sits on 58000 and nothing is spent there");
        assert!(lodging.budget == 0 && lodging.actual > 0, "the spending sits on a detail account with no budget");
        let family = d.family(lodging).expect("a travel family");
        assert_eq!(family.members.len(), 4);
        assert_eq!(family.remaining(), budget_line.budget - family.actual() - family.encumbered());
        assert_eq!((d.left(lodging), d.left(budget_line)), (family.remaining(), family.remaining()), "every account in the family shows what is left of the one budget");
        // An account outside travel keeps its own figures.
        let supplies = d.account("E-100-1-1011-1000-61000-0201").unwrap();
        assert!(d.family(supplies).is_none());
        assert_eq!(d.left(supplies), supplies.remaining());

        let page = genie.dispatch("account", json!({ "id": lodging.id })).unwrap();
        assert_eq!(page["family"]["budget"].as_i64(), Some(budget_line.budget));
        assert_eq!(page["family"]["members"].as_array().unwrap().iter().filter(|m| m["current"] == true).count(), 1);
        assert_eq!(page["fund_unbudgeted"], false);
        assert_eq!(page["code"].as_str(), Some("27-100-1-9990-2210-58003-01000-000000"), "facility prints as five digits, as PCGenesis prints it");

        // The list total counts the budget once, whatever each row shows.
        let list = genie.dispatch("list", json!({ "kind": "accounts", "filter": "budgets", "limit": 500 })).unwrap();
        let own: Cents = d.accounts.iter().filter(|a| a.kind == AccountKind::Expense && a.fiscal_year == d.fiscal_year).map(|a| a.remaining()).sum();
        assert!(list.to_string().contains(&own.to_string()), "the total is every account's own budget less its own spending");
    }

    #[test]
    fn a_detail_account_with_its_own_budget_is_not_rolled_up() {
        let mut data = crate::fixture::sample();
        let id = "E-100-1-9990-2210-58001-0100";
        data.accounts.iter_mut().find(|a| a.id == id).unwrap().budget = 50_000;
        let mileage = data.account(id).unwrap();
        assert!(data.family(mileage).is_none(), "a district that budgets each travel account keeps each account's own figures");
        assert_eq!(data.left(mileage), mileage.remaining());
    }

    #[test]
    fn a_fund_with_no_budget_is_told_apart_from_a_missing_travel_line() {
        let mut data = crate::fixture::sample();
        for a in data.accounts.iter_mut().filter(|a| a.fund == 402) {
            a.budget = 0;
        }
        let spent = data.accounts.iter().find(|a| a.fund == 402 && a.kind == AccountKind::Expense).unwrap();
        assert!(!data.fund_has_budget(spent));
        assert!(data.fund_has_budget(data.account("E-100-1-1011-1000-61000-0201").unwrap()));
    }

    #[test]
    fn a_date_range_narrows_a_vendor_and_an_account_without_touching_what_is_owed_or_budgeted() {
        let genie = Genie::sample();
        let d = genie.data();
        let claim = d.claims.iter().find(|c| c.state.is_unpaid()).expect("the made-up district has an unpaid claim");
        let id = claim.vendor_id.to_string();
        let whole = genie.dispatch("vendor", json!({ "id": id })).unwrap();
        let never = genie.dispatch("vendor", json!({ "id": id, "from": "2999-01-01" })).unwrap();
        assert!(whole["claims"].as_array().unwrap().len() as u64 == whole["claims_all"].as_u64().unwrap());
        assert_eq!((never["claims"].as_array().unwrap().len(), never["paid"].as_i64(), never["range"]["from"].as_str()), (0, Some(0), Some("2999-01-01")));
        assert_eq!((never["unpaid"].clone(), never["claims_all"].clone()), (whole["unpaid"].clone(), whole["claims_all"].clone()), "what is owed does not depend on the dates chosen");
        // One day: only that day's claims are listed.
        let day = genie.dispatch("vendor", json!({ "id": id, "from": claim.date, "to": claim.date })).unwrap();
        assert!(!day["claims"].as_array().unwrap().is_empty());
        assert!(day["claims"].as_array().unwrap().iter().all(|c| c["date"] == claim.date.as_str()));

        let whole = genie.dispatch("account", json!({ "id": claim.account_id })).unwrap();
        let never = genie.dispatch("account", json!({ "id": claim.account_id, "to": "1999-01-01" })).unwrap();
        assert!(whole["activity_all"].as_u64().unwrap() > 0);
        assert_eq!(never["activity"].as_array().unwrap().len(), 0);
        for figure in ["budget", "actual", "encumbered", "remaining", "activity_all"] {
            assert_eq!(never[figure], whole[figure], "{figure} is the year's figure whatever dates are chosen");
        }
    }

    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("genie-core-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    /// Runs the connection check against a throwaway SQL Server (see docs/testing-the-connection.md).
    /// Needs the throwaway SQL Server built by `tools/make-test-db.py`.
    /// `cargo test -p genie-core --features dev-sql-login -- --ignored --nocapture real_layout`
    #[cfg(feature = "dev-sql-login")]
    #[test]
    #[ignore]
    fn loading_from_a_database_in_the_real_layout() {
        let dir = temp_dir("load");
        let genie = Genie::new().with_export_dir(&dir);
        assert_eq!(genie.dispatch("status", json!({})).unwrap()["mode"], "empty");
        let out = genie.dispatch("connect_load", json!({ "server": "127.0.0.1", "instance": "", "database": "PCGenesisDB" })).unwrap();
        let summary = std::fs::read_to_string(out["saved"][0].as_str().expect("a saved summary")).unwrap();
        println!("{summary}");
        assert_eq!(out["showing"], true, "{out}");
        assert!(summary.contains("PO_Status, every order PCGenesis holds"), "the count of every order ran on a real server");
        for kind in out["kinds"].as_array().unwrap() {
            assert_eq!(kind["state"], "ok", "{kind}");
        }

        // The screens now show the database, not the sample.
        let status = genie.dispatch("status", json!({})).unwrap();
        assert_eq!(status["mode"], "real");
        assert_eq!(status["district"], "LAYOUT TEST SCHOOLS");
        assert_eq!(status["loaded"]["counts"], json!({ "accounts": 3, "vendors": 2, "orders": 3, "claims": 5, "checks": 4, "journals": 1, "receipts": 7, "receivables": 3 }));
        let data = genie.data();
        assert!(!data.is_sample);

        // Search finds a vendor by name, and nothing from the sample is left.
        let found = genie.dispatch("search", json!({ "q": "made up paper" })).unwrap();
        assert_eq!(found[0]["kind"], "vendor");
        assert_eq!(found[0]["hits"][0]["id"], "1001");
        assert_eq!(genie.dispatch("search", json!({ "q": "pinebrook" })).unwrap(), json!([]));
        assert_eq!(genie.dispatch("search", json!({ "q": "invented bus" })).unwrap()[0]["hits"][0]["status"], "Inactive");

        // Accounts: code pieces, names and amounts.
        let account = genie.dispatch("account", json!({ "id": "A501" })).unwrap();
        assert_eq!(account["name"], "ZEBRA SUPPLIES ELEM");
        assert_eq!(account["code"], format!("{:02}-100-1-1011-1000-61000-01011-000000", data.fiscal_year));
        assert_eq!((account["budget"].as_i64(), account["actual"].as_i64(), account["encumbered"].as_i64(), account["remaining"].as_i64()), (Some(1_000_000), Some(250_050), Some(100_000), Some(649_950)));
        assert_eq!(account["pieces"][1]["name"], "GENERAL FUND");
        assert_eq!(account["pieces"][5]["name"], "TEST ELEMENTARY");
        assert_eq!(account["activity"].as_array().unwrap().len(), 6, "three claims, two orders, one journal line");
        // The running balance already holds the year's debits and credits; adding them again would give 1,600.00.
        assert_eq!(genie.dispatch("account", json!({ "id": "A701" })).unwrap()["actual"], 130_000);
        // Revenue: 18,000 received, and another 2,000 billed but not yet in.
        let revenue = genie.dispatch("account", json!({ "id": "A601" })).unwrap();
        assert_eq!((revenue["budget"].as_i64(), revenue["actual"].as_i64(), revenue["encumbered"].as_i64()), (Some(5_000_000), Some(1_800_000), Some(200_000)));
        assert_eq!(genie.dispatch("account", json!({ "id": "A601" })).unwrap()["pieces"][3]["name"], "LOCAL TAXES");
        assert!(genie.dispatch("account", json!({ "id": "A502" })).is_err(), "the old fiscal year is not read");

        // Vendor page: paid, unpaid, statuses.
        let vendor = genie.dispatch("vendor", json!({ "id": "1001" })).unwrap();
        assert_eq!(vendor["phone"], "(912) 555-0100");
        assert_eq!(vendor["gets_1099"], true);
        assert_eq!(vendor["paid"], 39_500, "the check, the direct deposit, and a check with no claim behind it");
        assert_eq!(vendor["unpaid_count"], 0);
        let statuses: Vec<&str> = vendor["claims"].as_array().unwrap().iter().map(|c| c["status"].as_str().unwrap()).collect();
        assert_eq!(statuses, ["Paid by direct deposit", "Paid"]);
        assert_eq!(vendor["claims"][1]["check_id"], "TB01-9001");
        assert_eq!((vendor["claims"][0]["paid_by"].as_str(), vendor["claims"][0]["check_id"].as_str()), (Some("Direct deposit"), None));
        let other = genie.dispatch("vendor", json!({ "id": "1002" })).unwrap();
        assert_eq!((other["unpaid"].as_i64(), other["unpaid_count"].as_i64(), other["paid"].as_i64()), (Some(5_525), Some(1), Some(25_000)), "the wire transfer counts as paid; the voided check does not");

        // Purchase orders: open ones however old, recent ones, the largest line's account.
        let order = genie.dispatch("po", json!({ "id": "3001" })).unwrap();
        assert_eq!(order["status"], "Open");
        assert_eq!(order["account"]["id"], "A501");
        assert_eq!((order["billed"].as_i64(), order["remaining"].as_i64()), (Some(30_000), Some(75_000)), "what is still held is the order less PCGenesis's own liquidated amount");
        assert_eq!(genie.dispatch("po", json!({ "id": "3003" })).unwrap()["remaining"], 0, "a closed order holds nothing");

        // The sidebar's lists, over the same rows.
        let list = |kind: &str, filter: &str| genie.dispatch("list", json!({ "kind": kind, "filter": filter })).unwrap();
        let open = list("orders", "open");
        println!("  lists: {} / {} / {} / {}", open["sentence"], list("claims", "")["sentence"], list("checks", "")["sentence"], list("vendors", "")["sentence"]);
        assert_eq!(open["sum"], genie.dispatch("overview", json!({})).unwrap()["open_orders"]["total"], "Home and the list agree");
        let held = open["rows"].as_array().unwrap().iter().find(|r| r["id"] == "3001").expect("order 3001 is open");
        assert_eq!((held["amount"].as_i64(), held["amount_label"].as_str()), (Some(75_000), Some("still set aside")));
        let unpaid = list("claims", "");
        assert_eq!(unpaid["filter"], "unpaid");
        assert_eq!(unpaid["sum"], genie.dispatch("overview", json!({})).unwrap()["unpaid_claims"]["total"]);
        let waiting = list("checks", "");
        assert!(waiting["rows"].as_array().unwrap().iter().any(|r| r["id"] == "W-TB01-9001"), "the wire has not cleared");
        assert!(waiting["rows"].as_array().unwrap().iter().all(|r| r["status"] == "Outstanding"));
        assert_eq!(list("vendors", "inactive")["rows"][0]["id"], "1002");
        let books = list("accounts", "all");
        assert_eq!(books["year"], data.fiscal_year);
        assert!(books["rows"].as_array().unwrap().iter().any(|r| r["id"] == "A701" && r["amount"] == 130_000));
        assert_eq!(list("journals", "")["total"], 1);

        // Money coming in.
        let owed = genie.dispatch("receivable", json!({ "id": "21" })).unwrap();
        println!("  receivable 21: {owed}");
        assert_eq!((owed["label"].as_str(), owed["payer"].as_str(), owed["status"].as_str()), (Some("400100-0001"), Some("STATE OF MAKE BELIEVE"), Some("Open")), "the source is joined by its internal id, shown by its number");
        assert_eq!((owed["billed"].as_i64(), owed["received"].as_i64(), owed["outstanding"].as_i64()), (Some(270_000), Some(85_000), Some(200_000)), "an over-received line does not cancel a short one");
        assert_eq!(owed["receipts"].as_array().unwrap().iter().map(|r| r["number"].as_i64().unwrap()).collect::<Vec<_>>(), vec![9101]);
        let coming = list("receivables", "");
        assert_eq!((coming["filter"].as_str(), coming["total"].as_i64(), coming["sum"].as_i64()), (Some("open"), Some(1), Some(200_000)));
        assert_eq!(coming["sum"], data.account("A601").unwrap().encumbered, "the same figure the revenue account shows as billed but not yet received");
        assert_eq!(coming["rows"][0]["title"], "STATE OF MAKE BELIEVE");
        assert_eq!(genie.dispatch("receivable", json!({ "id": "22" })).unwrap()["status"], "Void");
        assert_eq!(genie.dispatch("receivable", json!({ "id": "22" })).unwrap()["payer"], "OLD GRANT OFFICE");
        assert!(genie.dispatch("receivable", json!({ "id": "24" })).is_err(), "closed long ago, so not read");
        let receipt = |n: &str| genie.dispatch("receipt", json!({ "id": n })).unwrap();
        assert_eq!((receipt("9101")["status"].as_str(), receipt("9101")["bank"].as_str(), receipt("9101")["receivable"]["label"].as_str()), (Some("Deposited"), Some("TEST BANK ONE"), Some("400100-0001")));
        assert_eq!(receipt("9102")["status"], "Not deposited");
        assert_eq!(receipt("9102")["lines"].as_array().unwrap().len(), 2);
        assert_eq!(receipt("9103")["status"], "Not deposited", "a 1900 deposit date is no deposit date");
        assert_eq!(receipt("9104")["status"], "Cancelled");
        assert_eq!(receipt("9106")["receivable"]["known"], false, "its receivable is older than what Genie read");
        assert!(genie.dispatch("receipt", json!({ "id": "9000" })).is_err());
        let received = list("receipts", "");
        assert_eq!((received["filter"].as_str(), received["total"].as_i64(), received["sum"].as_i64()), (Some("received"), Some(6), Some(164_500)));
        assert_eq!(receipt("9107")["receivable"]["known"], false, "it names receivable 21, but 21 belongs to another source, so it is not tied to it");
        assert_eq!(list("receipts", "undeposited")["total"], 2);
        let found = genie.dispatch("search", json!({ "q": "make believe" })).unwrap();
        let kinds: Vec<&str> = found.as_array().unwrap().iter().map(|g| g["kind"].as_str().unwrap()).collect();
        assert!(kinds.contains(&"receivable") && kinds.contains(&"receipt"), "{kinds:?}");
        assert!(!format!("{:?}", data.payers).contains("DO NOT READ"));
        assert_eq!(genie.dispatch("po", json!({ "id": "3004" })).unwrap()["status"], "Open");
        assert!(genie.dispatch("po", json!({ "id": "3002" })).is_err(), "old and cancelled is outside the window");

        // Two banks used the same check number; each opens its own check.
        let first = genie.dispatch("check", json!({ "id": "TB01-9001" })).unwrap();
        assert_eq!((first["status"].as_str(), first["amount"].as_i64(), first["claims"].as_array().map(Vec::len)), (Some("Cleared"), Some(30_000), Some(1)));
        let second = genie.dispatch("check", json!({ "id": "TB02-9001" })).unwrap();
        assert_eq!((second["status"].as_str(), second["amount"].as_i64(), second["claims"].as_array().map(Vec::len)), (Some("Voided"), Some(4_100), Some(0)));

        // A wire transfer with the same bank and number as a check is its own record.
        let wire = genie.dispatch("check", json!({ "id": "W-TB01-9001" })).unwrap();
        assert_eq!((wire["what"].as_str(), wire["status"].as_str(), wire["amount"].as_i64(), wire["claims"].as_array().map(Vec::len)), (Some("Wire transfer"), Some("Outstanding"), Some(25_000), Some(1)));
        assert_eq!(wire["claims"][0]["invoice"], "INV-W1");
        assert_eq!(first["what"], "Check");
        assert!(genie.dispatch("check", json!({ "id": "TB01-9003" })).is_err(), "a check number not yet issued is not a check");
        assert!(genie.dispatch("check", json!({ "id": "W-TB01-999999" })).is_err(), "the wire control row is not a wire");

        let entry = genie.dispatch("journal", json!({ "id": "7001" })).unwrap();
        assert_eq!(entry["total"], 7_500);
        assert_eq!((entry["lines"][0]["debit"].as_i64(), entry["lines"][1]["credit"].as_i64()), (Some(7_500), Some(7_500)));
        assert_eq!(entry["lines"][1]["account"]["name"], "ZEBRA CASH IN BANK");

        // The summary file has counts and codes, and none of the rows.
        assert!(summary.contains("Expense_Status_ID: ") && summary.contains("'42' x1"));
        assert!(summary.contains("1 claim(s) have a status Genie does not know"));
        assert!(summary.contains("1 check(s) had a cancelled or voided date before 1950"), "a placeholder date is not a real one");
        assert_eq!(genie.dispatch("check", json!({ "id": "TB01-9002" })).unwrap()["status"], "Outstanding");
        assert!(summary.contains("For 1 of 1 budget accounts, PCGenesis's own balance is not budget less spent less encumbered"));
        for secret in ["MADE UP", "INVENTED", "ZEBRA", "123456789", "987654321", "999000111", "000111222", "1234.56", "do-not-read-me", "INV-77", "9001"] {
            assert!(!summary.contains(secret), "{secret} leaked into the summary");
        }
        // Nothing sensitive is in memory either: it was never selected.
        let everything = format!("{:?}", *data);
        for secret in ["123456789", "987654321", "999000111", "000111222", "4242"] {
            assert!(!everything.contains(secret), "{secret} was read");
        }
        // A journal entry made on real accounts still stays out of PCGenesis's import folder.
        assert!(!genie.export_dir().starts_with(PCGENESIS_IMPORT_DIR));

        // And it can all be forgotten again.
        assert_eq!(genie.dispatch("unload", json!({})).unwrap()["mode"], "empty");
        assert_eq!(genie.dispatch("search", json!({ "q": "made up paper" })).unwrap(), json!([]));
        assert!(genie.data().vendors.is_empty());
    }

    /// `cargo test -p genie-core --features dev-sql-login -- --ignored --nocapture test_server`
    #[cfg(feature = "dev-sql-login")]
    #[test]
    #[ignore]
    fn connection_check_against_a_test_server() {
        let dir = temp_dir("live");
        let genie = Genie::sample().with_export_dir(&dir);
        let out = genie.dispatch("connect_check", json!({ "server": "127.0.0.1", "instance": "", "database": "PCGenesisDB" })).unwrap();
        println!("{}", serde_json::to_string_pretty(&out).unwrap());
        let saved = out["saved"][0].as_str().expect("a saved report");
        let text = std::fs::read_to_string(saved).unwrap();
        println!("{text}");

        assert_eq!(out["connected"], true);
        if let Ok(expected) = std::env::var("GENIE_DEV_EXPECT_VIA") {
            assert_eq!(out["via"], expected.as_str());
        }
        assert!(out["stages"].as_array().unwrap().iter().all(|s| s["state"] == "ok"), "every step should pass");
        assert_eq!(out["district"]["name"], "Docker Test Schools");
        assert_eq!(out["district"]["highest_transaction_date"], "2027-06-30");
        assert_eq!(out["banks"].as_array().unwrap().len(), 3);
        assert_eq!(out["banks"][0]["name"], "Test Bank Operating");
        assert_eq!(out["banks"][1]["active"], false);
        // Names only: no row values from tables Genie does not read, nothing from payroll.
        for secret in ["do-not-read-me", "000111222", "1234.56", "Made Up Vendor", "TESTUSER", "Employee"] {
            assert!(!text.contains(secret), "{secret} leaked into the report");
        }
        assert!(text.contains("FAR.Vendor") && text.contains("Vendor_Name  varchar(30)"));
        assert!(text.contains("UPA.UPA_File") && text.contains("UPA_PASSWORD  varchar(40)"));
        assert!(text.contains("FAR.view_CONTROL  [view]"));
        assert!(text.contains("FAR_BUDG_NAME  nvarchar(max)"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_search_hit_opens() {
        let genie = Genie::sample();
        for query in ["supply", "repair", "1001", "bk", "pine", "27"] {
            for group in search::search(&genie.data(), query, 50) {
                for hit in group.hits {
                    let (command, id) = match hit.kind {
                        // A claim opens on its vendor's page.
                        "claim" => ("vendor", hit.id.split('-').next().unwrap().to_string()),
                        kind => (kind, hit.id.clone()),
                    };
                    genie.dispatch(command, json!({ "id": id })).unwrap_or_else(|e| panic!("{command} {id}: {e}"));
                }
            }
        }
    }

    #[test]
    fn account_numbers_add_up() {
        let genie = Genie::sample();
        let a = genie.dispatch("account", json!({ "id": "E-100-1-1021-1000-61000-0201" })).unwrap();
        let n = |k: &str| a[k].as_i64().unwrap();
        assert_eq!(n("budget") - n("actual") - n("encumbered"), n("remaining"));
        assert_eq!(a["pieces"][1]["name"], "General Fund");
    }

    #[test]
    fn saving_writes_the_import_file() {
        let dir = temp_dir("save");
        let genie = Genie::sample().with_export_dir(&dir);
        let draft = json!({ "draft": {
            "voucher": "1009", "date": "2026-11-16", "reason": "MOVE SUPPLY BUDGET",
            "lines": [
                { "account_id": "E-100-1-1021-1000-61000-0201", "debit": "125.50" },
                { "account_id": "E-100-1-1011-1000-61000-0201", "credit": "125.50" },
            ],
        }});
        let check = genie.dispatch("je_check", draft.clone()).unwrap();
        assert_eq!(check["ready"], true, "{check}");
        let saved = genie.dispatch("je_save", draft.clone()).unwrap();
        assert_eq!(saved["file_name"], "JE00001009.CSV");
        assert_eq!(saved["replaced"], false);
        let on_disk = std::fs::read_to_string(dir.join("JE00001009.CSV")).unwrap();
        assert!(on_disk.starts_with("V,1,1009,,,11,16,26,27,MOVE SUPPLY BUDGET\r\nL,1,E,,100,1,1021,1000,61000,0201,0,000000,125.50,0.00,,0\r\n"));
        assert!(on_disk.ends_with("C,1,,,0,0,,,,,,,0.00\r\n"));
        assert_eq!(genie.dispatch("je_save", draft).unwrap()["replaced"], true);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn saving_refuses_an_unbalanced_entry() {
        let dir = temp_dir("refuse");
        let genie = Genie::sample().with_export_dir(&dir);
        let draft = json!({ "draft": {
            "voucher": "1010", "date": "2026-11-16", "reason": "TEST",
            "lines": [
                { "account_id": "E-100-1-1021-1000-61000-0201", "debit": "10" },
                { "account_id": "E-100-1-1011-1000-61000-0201", "credit": "9" },
            ],
        }});
        assert!(genie.dispatch("je_save", draft).is_err());
        assert!(!dir.exists());
    }

    #[test]
    fn unknown_commands_and_records_are_errors() {
        let genie = Genie::sample();
        assert!(genie.dispatch("drop_tables", json!({})).is_err());
        assert!(genie.dispatch("vendor", json!({ "id": "1" })).is_err());
    }

    #[test]
    fn the_app_starts_with_nothing_in_it() {
        let genie = Genie::new();
        let status = genie.dispatch("status", json!({})).unwrap();
        assert_eq!((status["mode"].as_str(), status["district"].as_str()), (Some("empty"), Some("")));
        assert_eq!(genie.dispatch("search", json!({ "q": "a" })).unwrap(), json!([]));
        let overview = genie.dispatch("overview", json!({})).unwrap();
        assert_eq!((overview["unpaid_claims"]["count"].as_i64(), overview["open_orders"]["count"].as_i64()), (Some(0), Some(0)));
        let data = genie.data();
        assert!(data.accounts.is_empty() && data.vendors.is_empty() && data.claims.is_empty() && data.checks.is_empty() && data.journal_entries.is_empty());
    }

    #[test]
    fn status_reports_sample_mode() {
        let status = Genie::sample().dispatch("status", json!({})).unwrap();
        assert_eq!(status["mode"], "sample");
        assert_eq!(status["fiscal_year"], 27);
    }
}

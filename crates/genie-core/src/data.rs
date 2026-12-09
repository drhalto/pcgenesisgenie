//! Data model and the invented sample district.
//!
//! The shapes follow what the PCGenesis release scripts show about the FAR tables (vendor,
//! purchase order, expense/claim, check, journal entry, account pieces). Every name and number
//! here is made up. Nothing in this file came from a real district.

use serde::Serialize;
use std::collections::BTreeMap;

/// Money is held in cents.
pub type Cents = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum AccountKind {
    /// PCGenesis account type `E`: a budget (expenditure) account.
    #[serde(rename = "E")]
    Expense,
    /// PCGenesis account type `R`: a revenue account.
    #[serde(rename = "R")]
    Revenue,
    /// PCGenesis account type `B`: a balance sheet (general ledger) account.
    #[serde(rename = "B")]
    Balance,
}

impl AccountKind {
    pub fn letter(self) -> char {
        match self {
            AccountKind::Expense => 'E',
            AccountKind::Revenue => 'R',
            AccountKind::Balance => 'B',
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Account {
    pub id: String,
    pub kind: AccountKind,
    /// Two-digit fiscal year the account belongs to.
    pub fiscal_year: u8,
    pub fund: u16,
    pub fisc: u8,
    pub program: u16,
    /// Function for `E`, revenue source for `R`, balance sheet account for `B`.
    pub function: u16,
    pub object: u32,
    pub facility: u16,
    pub building: u8,
    pub additional: u32,
    pub name: String,
    /// Budget for `E`, estimated revenue for `R`, zero for `B`.
    pub budget: Cents,
    /// Spent for `E`, received for `R`, current balance for `B`.
    pub actual: Cents,
    /// Open purchase order balance (`E` only).
    pub encumbered: Cents,
}

impl Account {
    /// The account code the way PCGenesis prints it: Yr-Fnd-F-Prgm-Fnct-Objct-Fcty-Addt'l.
    /// Facility and building print as one five-digit piece.
    pub fn code(&self) -> String {
        format!(
            "{:02}-{:03}-{}-{:04}-{:04}-{:05}-{:04}{}-{:06}",
            self.fiscal_year,
            self.fund,
            self.fisc,
            self.program,
            self.function,
            self.object,
            self.facility,
            self.building,
            self.additional
        )
    }

    pub fn remaining(&self) -> Cents {
        self.budget - self.actual - self.encumbered
    }

    /// Facility and building as the one five-digit piece PCGenesis prints.
    pub fn facility_code(&self) -> String {
        format!("{:04}{}", self.facility, self.building)
    }

    /// What travel accounts that share one budget have in common: everything but the last
    /// digit of the object. Travel is state object 580; 58000 is the budget line and
    /// 58001 to 58009 are mileage, meals, lodging and so on.
    fn travel_key(&self) -> Option<(u8, u16, u8, u16, u16, u16, u8, u32)> {
        (self.kind == AccountKind::Expense && self.object / 10 == 5800)
            .then_some((self.fiscal_year, self.fund, self.fisc, self.program, self.function, self.facility, self.building, self.additional))
    }

    pub fn is_cash(&self) -> bool {
        self.kind == AccountKind::Balance && self.function == 101
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Vendor {
    pub id: u32,
    pub name: String,
    pub city: String,
    pub phone: String,
    pub gets_1099: bool,
    /// PCGenesis vendor status `I`.
    pub inactive: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct PurchaseOrder {
    pub number: u32,
    pub vendor_id: u32,
    pub account_id: String,
    pub date: String,
    pub description: String,
    pub amount: Cents,
    pub open: bool,
    /// PCGenesis purchase order status 9.
    pub cancelled: bool,
    /// What PCGenesis itself has taken off the order as claims were entered (its "liquidated"
    /// amount), when that is known. A claim marked pay in full liquidates the rest of its line
    /// however small the claim, so this can be more than the claims add up to (EXP0100).
    pub liquidated: Option<Cents>,
}

impl PurchaseOrder {
    pub fn status(&self) -> &'static str {
        if self.cancelled {
            "Cancelled"
        } else if self.open {
            "Open"
        } else {
            "Closed"
        }
    }
}

/// Where a claim stands, from PCGenesis's expense status (0 open, 1 and 2 selected for payment,
/// 3 paid by wire, 4 paid by check, 5 and 6 cancelled, 7 paid by direct deposit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ClaimState {
    Open,
    Selected,
    Paid,
    PaidByWire,
    PaidByDeposit,
    Cancelled,
    /// A status number Genie does not know.
    Other,
}

impl ClaimState {
    pub fn from_pcgenesis(status: i32) -> Self {
        match status {
            0 => ClaimState::Open,
            1 | 2 => ClaimState::Selected,
            3 => ClaimState::PaidByWire,
            4 => ClaimState::Paid,
            5 | 6 => ClaimState::Cancelled,
            7 => ClaimState::PaidByDeposit,
            _ => ClaimState::Other,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            ClaimState::Open => "Unpaid",
            ClaimState::Selected => "Selected to pay",
            ClaimState::Paid => "Paid",
            ClaimState::PaidByWire => "Paid by wire",
            ClaimState::PaidByDeposit => "Paid by direct deposit",
            ClaimState::Cancelled => "Cancelled",
            ClaimState::Other => "Status not known",
        }
    }
    /// Still owed: entered, or picked for a payment run that has not happened yet.
    pub fn is_unpaid(self) -> bool {
        matches!(self, ClaimState::Open | ClaimState::Selected)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Claim {
    pub vendor_id: u32,
    pub sequence: u32,
    pub invoice: String,
    pub date: String,
    pub description: String,
    pub amount: Cents,
    pub account_id: String,
    pub po_number: Option<u32>,
    pub check_number: Option<u32>,
    /// Bank the check was written on, when known.
    pub check_bank: String,
    pub state: ClaimState,
    /// What was paid on this claim and when, once it is paid.
    pub paid: Cents,
    pub paid_on: String,
}

impl Claim {
    /// What opens the check or wire transfer that paid this claim. PCGenesis keeps checks and
    /// wire transfers in separate lists with their own numbers; direct deposits are not read.
    pub fn check_id(&self) -> Option<String> {
        let wire = match self.state {
            ClaimState::Paid => "",
            ClaimState::PaidByWire => "W-",
            _ => return None,
        };
        self.check_number.map(|n| if self.check_bank.is_empty() { format!("{wire}{n}") } else { format!("{wire}{}-{n}", self.check_bank) })
    }
    /// "Check", "Wire transfer" or "Direct deposit".
    pub fn paid_by(&self) -> Option<&'static str> {
        match self.state {
            ClaimState::Paid => Some("Check"),
            ClaimState::PaidByWire => Some("Wire transfer"),
            ClaimState::PaidByDeposit => Some("Direct deposit"),
            _ => None,
        }
    }
    pub fn is_paid(&self) -> bool {
        self.paid_by().is_some()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Check {
    pub bank: String,
    pub number: u32,
    pub date: String,
    pub vendor_id: u32,
    pub amount: Cents,
    pub cleared: bool,
    pub voided: bool,
    /// A wire transfer, which PCGenesis numbers separately from checks.
    pub wire: bool,
}

impl Check {
    pub fn id(&self) -> String {
        format!("{}{}-{}", if self.wire { "W-" } else { "" }, self.bank, self.number)
    }
    pub fn what(&self) -> &'static str {
        if self.wire {
            "Wire transfer"
        } else {
            "Check"
        }
    }
    pub fn status(&self) -> &'static str {
        if self.voided {
            "Voided"
        } else if self.cleared {
            "Cleared"
        } else {
            "Outstanding"
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalLine {
    pub account_id: String,
    pub debit: Cents,
    pub credit: Cents,
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalEntry {
    pub voucher: u32,
    pub date: String,
    pub reason: String,
    pub lines: Vec<JournalLine>,
}

/// Who money comes from: a PCGenesis revenue source (SRCEFD: status A active, I inactive).
#[derive(Debug, Clone, Serialize)]
pub struct Payer {
    /// PCGenesis's source number.
    pub id: u32,
    pub name: String,
    pub inactive: bool,
}

/// Money received (RECEIPFD). Status blank is an open or deposited receipt, depending on whether
/// it has a deposit date; C is cancelled.
#[derive(Debug, Clone, Serialize)]
pub struct Receipt {
    pub number: u32,
    pub date: String,
    /// The deposit date, blank until it is deposited.
    pub deposited: String,
    pub amount: Cents,
    pub payer_id: u32,
    pub reference: String,
    pub description: String,
    pub bank: String,
    pub cancelled: bool,
    pub cancelled_on: String,
    /// The receivable this receipt was applied to, by PCGenesis's internal id.
    pub receivable: Option<i32>,
    /// (account, amount)
    pub lines: Vec<(String, Cents)>,
}

impl Receipt {
    pub fn status(&self) -> &'static str {
        if self.cancelled {
            "Cancelled"
        } else if self.deposited.is_empty() {
            "Not deposited"
        } else {
            "Deposited"
        }
    }
    pub fn account_id(&self) -> String {
        self.lines.iter().max_by_key(|(_, amount)| amount.abs()).map(|(id, _)| id.clone()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ReceivableLine {
    pub account_id: String,
    /// What was billed on this line (PCGenesis's estimated amount).
    pub billed: Cents,
    /// What receipts have brought in on this line so far.
    pub received: Cents,
}

impl ReceivableLine {
    /// What is still to come, the way PCGenesis works it out (AR0200): nothing once receipts
    /// reach the billed amount, and the same in reverse for a negative line.
    pub fn remaining(&self) -> Cents {
        if self.billed >= 0 {
            (self.billed - self.received).max(0)
        } else {
            (self.billed - self.received).min(0)
        }
    }
}

/// Money someone owes the district (RCVFD). Status 0 open, 1 closed, 9 void.
#[derive(Debug, Clone, Serialize)]
pub struct Receivable {
    /// PCGenesis's internal id. People know a receivable by its source number and sequence.
    pub id: i32,
    pub payer_id: u32,
    pub sequence: u32,
    pub state: i32,
    pub description: String,
    pub opened: String,
    pub closed: String,
    pub lines: Vec<ReceivableLine>,
}

impl Receivable {
    pub fn is_open(&self) -> bool {
        self.state == 0
    }
    pub fn status(&self) -> &'static str {
        match self.state {
            0 => "Open",
            1 => "Closed",
            9 => "Void",
            _ => "Status not known",
        }
    }
    /// "400100-0001", the way PCGenesis keys it.
    pub fn label(&self) -> String {
        format!("{}-{:04}", self.payer_id, self.sequence)
    }
    pub fn billed(&self) -> Cents {
        self.lines.iter().map(|l| l.billed).sum()
    }
    pub fn received(&self) -> Cents {
        self.lines.iter().map(|l| l.received).sum()
    }
    /// What is still to come in. Only an open receivable is waiting on anything.
    pub fn outstanding(&self) -> Cents {
        if self.is_open() { self.lines.iter().map(|l| l.remaining()).sum() } else { 0 }
    }
    pub fn account_id(&self) -> String {
        self.lines.iter().max_by_key(|l| l.billed.abs()).map(|l| l.account_id.clone()).unwrap_or_default()
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Bank {
    pub code: String,
    pub name: String,
}

#[derive(Debug, Clone)]
pub struct Dataset {
    /// True for the invented district the tests use. It is not in the installed app.
    pub is_sample: bool,
    pub district: String,
    pub fiscal_year: u8,
    pub accounts: Vec<Account>,
    pub vendors: Vec<Vendor>,
    pub purchase_orders: Vec<PurchaseOrder>,
    pub claims: Vec<Claim>,
    pub checks: Vec<Check>,
    pub journal_entries: Vec<JournalEntry>,
    pub payers: Vec<Payer>,
    pub receipts: Vec<Receipt>,
    pub receivables: Vec<Receivable>,
    pub banks: Vec<Bank>,
    pub funds: BTreeMap<u16, &'static str>,
    pub programs: BTreeMap<u16, &'static str>,
    pub functions: BTreeMap<u16, &'static str>,
    pub objects: BTreeMap<u32, &'static str>,
    pub facilities: BTreeMap<u16, &'static str>,
    pub sources: BTreeMap<u16, &'static str>,
    pub balance_accounts: BTreeMap<u16, &'static str>,
}

/// Travel accounts that share one budget. The travel object codes are the same everywhere
/// PCGenesis is used: travel is budgeted on the 58000 account and spent on 58001 to 58009
/// (mileage, meals, lodging and so on). PCGenesis keeps each account's own figures and adds nothing
/// up, so the detail accounts show a zero budget and the 58000 account shows nothing spent.
pub struct Family<'a> {
    /// The 58000 account, when there is one.
    pub parent: Option<&'a Account>,
    /// Every account in the family, the 58000 account first.
    pub members: Vec<&'a Account>,
}

impl Family<'_> {
    pub fn budget(&self) -> Cents {
        self.members.iter().map(|a| a.budget).sum()
    }
    pub fn actual(&self) -> Cents {
        self.members.iter().map(|a| a.actual).sum()
    }
    pub fn encumbered(&self) -> Cents {
        self.members.iter().map(|a| a.encumbered).sum()
    }
    pub fn remaining(&self) -> Cents {
        self.budget() - self.actual() - self.encumbered()
    }
}

impl Dataset {
    /// The travel family an account belongs to. There is one only when the accounts are
    /// really kept this way: at least one detail account, and no detail account with a
    /// budget of its own.
    pub fn family(&self, account: &Account) -> Option<Family<'_>> {
        let key = account.travel_key()?;
        let mut members: Vec<&Account> = self.accounts.iter().filter(|a| a.travel_key() == Some(key)).collect();
        members.sort_by_key(|a| a.object);
        let mut details = members.iter().filter(|a| a.object % 10 != 0).peekable();
        if details.peek().is_none() || details.any(|a| a.budget != 0) {
            return None;
        }
        let parent = members.iter().copied().find(|a| a.object % 10 == 0);
        Some(Family { parent, members })
    }

    /// What is left to spend: of the shared travel budget for a travel account, of its own
    /// budget for any other.
    pub fn left(&self, account: &Account) -> Cents {
        self.family(account).map(|f| f.remaining()).unwrap_or_else(|| account.remaining())
    }

    /// False when no expense account in this account's fund and year has a budget, which is
    /// how a fund that is spent without a budget in PCGenesis looks.
    pub fn fund_has_budget(&self, account: &Account) -> bool {
        self.accounts.iter().any(|a| a.kind == AccountKind::Expense && a.fiscal_year == account.fiscal_year && a.fund == account.fund && a.budget != 0)
    }

    /// Nothing loaded: what the app holds until a person loads their own PCGenesis data.
    pub fn empty() -> Dataset {
        Dataset {
            is_sample: false,
            district: String::new(),
            fiscal_year: 0,
            accounts: Vec::new(),
            vendors: Vec::new(),
            purchase_orders: Vec::new(),
            claims: Vec::new(),
            checks: Vec::new(),
            journal_entries: Vec::new(),
            payers: Vec::new(),
            receipts: Vec::new(),
            receivables: Vec::new(),
            banks: Vec::new(),
            funds: BTreeMap::new(),
            programs: BTreeMap::new(),
            functions: BTreeMap::new(),
            objects: BTreeMap::new(),
            facilities: BTreeMap::new(),
            sources: BTreeMap::new(),
            balance_accounts: BTreeMap::new(),
        }
    }

    pub fn account(&self, id: &str) -> Option<&Account> {
        self.accounts.iter().find(|a| a.id == id)
    }
    pub fn vendor(&self, id: u32) -> Option<&Vendor> {
        self.vendors.iter().find(|v| v.id == id)
    }
    /// Finds a check by `BANK-NUMBER`, or by number alone when that is all there is.
    pub fn check(&self, id: &str) -> Option<&Check> {
        let (wire, id) = match id.strip_prefix("W-") {
            Some(rest) => (true, rest),
            None => (false, id),
        };
        match id.rsplit_once('-') {
            Some((bank, number)) => {
                let number: u32 = number.parse().ok()?;
                self.checks.iter().find(|k| k.wire == wire && k.number == number && k.bank.eq_ignore_ascii_case(bank))
            }
            None => {
                let number: u32 = id.parse().ok()?;
                self.checks.iter().find(|k| k.wire == wire && k.number == number)
            }
        }
    }
    pub fn bank(&self, code: &str) -> Option<&Bank> {
        self.banks.iter().find(|b| b.code.eq_ignore_ascii_case(code))
    }
    pub fn payer_name(&self, id: u32) -> String {
        self.payers.iter().find(|p| p.id == id).map(|p| p.name.clone()).unwrap_or_else(|| if id == 0 { "No source".to_string() } else { format!("Source {id}") })
    }

    pub fn vendor_name(&self, id: u32) -> String {
        self.vendor(id).map(|v| v.name.clone()).unwrap_or_else(|| format!("Vendor {id}"))
    }
    pub fn account_name(&self, id: &str) -> String {
        self.account(id).map(|a| a.name.clone()).unwrap_or_else(|| id.to_string())
    }
}


#[cfg(any(test, feature = "fixture"))]
pub use crate::fixture::sample;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_is_internally_consistent() {
        let data = sample();
        assert!(data.accounts.len() > 30);
        for claim in &data.claims {
            assert!(data.account(&claim.account_id).is_some());
            assert!(data.vendor(claim.vendor_id).is_some());
        }
        for entry in &data.journal_entries {
            let debit: Cents = entry.lines.iter().map(|l| l.debit).sum();
            let credit: Cents = entry.lines.iter().map(|l| l.credit).sum();
            assert_eq!(debit, credit, "voucher {} must balance", entry.voucher);
            for l in &entry.lines {
                assert!(data.account(&l.account_id).is_some(), "{}", l.account_id);
            }
        }
        // Claims against a purchase order never exceed the order.
        for po in &data.purchase_orders {
            let billed: Cents = data.claims.iter().filter(|c| c.po_number == Some(po.number)).map(|c| c.amount).sum();
            assert!(billed <= po.amount);
        }
    }

    #[test]
    fn account_code_matches_pcgenesis_order() {
        let data = sample();
        let a = data.account("E-100-1-1011-1000-61000-0201").unwrap();
        assert_eq!(a.code(), "27-100-1-1011-1000-61000-02010-000000");
    }
}

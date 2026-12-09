//! Journal entry checks and the PCGenesis journal entry import file.
//!
//! Both follow GaDOE's JRNL0400 program, Release 26.03.00:
//!
//! * The file layout is the three `UNSTRING ... DELIMITED BY ","` lists in paragraphs
//!   8140 (voucher line), 8150 (account line) and 8160 (check line), with the field sizes from the
//!   `CHKSTR` calls beside them.
//! * The checks are a hand-ported subset of the screen validation in paragraphs 2800 to 2840 and
//!   3200 to 3400. Each issue carries the message PCGenesis itself would show.
//!
//! What this cannot check is listed in [`NOT_CHECKED`]. PCGenesis repeats every check when the
//! file is loaded, and it has the final say.

use crate::data::{AccountKind, Cents, Dataset};
use serde::{Deserialize, Serialize};

/// PCGenesis accepts account lines numbered 1 to 998 (`JE-MAX-LINES`).
pub const MAX_LINES: usize = 998;
/// The import record is `PIC X(132)`.
pub const MAX_RECORD: usize = 132;
/// `CHKSTR ... CHK-LEN-20 ... "REASON;"`
pub const MAX_REASON: usize = 20;

/// Checks PCGenesis makes that need its live database, so Genie cannot make them yet.
pub const NOT_CHECKED: &[&str] = &[
    "Whether the fiscal year or the month is already closed",
    "Whether the date is past the highest date PCGenesis allows",
    "Whether each account is still active for this date",
    "Fund balance and transfer-in and transfer-out totals",
    "Whether the voucher number is already in use",
];

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct JournalDraft {
    /// The voucher number the user will type into PCGenesis. Genie never invents one.
    pub voucher: String,
    /// `YYYY-MM-DD`.
    pub date: String,
    pub reason: String,
    pub lines: Vec<LineDraft>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct LineDraft {
    pub account_id: String,
    pub debit: String,
    pub credit: String,
    /// Bank code, used only on cash-in-bank (balance sheet 0101) lines.
    pub bank: String,
    /// Vendor number, optional on expense and revenue lines.
    pub vendor: String,
}

impl LineDraft {
    fn is_blank(&self) -> bool {
        [&self.account_id, &self.debit, &self.credit, &self.bank, &self.vendor].iter().all(|s| s.trim().is_empty())
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Issue {
    /// 1-based line number, or `None` for the entry as a whole.
    pub line: Option<usize>,
    /// Which input the issue belongs to: voucher, date, reason, account, amount, bank, vendor, totals.
    pub field: &'static str,
    /// Plain-language explanation and what to do.
    pub message: String,
    /// The message PCGenesis shows for the same problem, when there is one.
    pub pcgenesis: Option<&'static str>,
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalCheck {
    pub issues: Vec<Issue>,
    pub total_debit: Cents,
    pub total_credit: Cents,
    /// Debits minus credits.
    pub difference: Cents,
    pub balanced: bool,
    /// Two-digit fiscal year worked out from the date (July to June), when the date is valid.
    pub fiscal_year: Option<u8>,
    /// Number of lines that will be written to the file.
    pub line_count: usize,
    pub ready: bool,
    pub not_checked: &'static [&'static str],
}

#[derive(Debug, Clone, Serialize)]
pub struct JournalExport {
    pub file_name: String,
    pub content: String,
    pub records: Vec<String>,
}

fn issue(line: Option<usize>, field: &'static str, message: impl Into<String>, pcgenesis: Option<&'static str>) -> Issue {
    Issue { line, field, message: message.into(), pcgenesis }
}

/// Parses `YYYY-MM-DD` and checks it is a real calendar date.
pub fn parse_date(text: &str) -> Option<(u32, u32, u32)> {
    let mut parts = text.trim().split('-');
    let year: u32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() || !(1900..=2099).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    (1..=days).contains(&day).then_some((year, month, day))
}

/// PCGenesis `FISCAL-RTN`: a date after June belongs to the next year's fiscal year.
pub fn fiscal_year_of(year: u32, month: u32) -> u8 {
    let fiscal = if month > 6 { year + 1 } else { year };
    (fiscal % 100) as u8
}

/// Reads an amount such as `1,250`, `125.5` or `$40.00` into cents.
/// Returns `Ok(None)` for an empty field.
pub fn parse_amount(text: &str) -> Result<Option<Cents>, &'static str> {
    let cleaned: String = text.trim().chars().filter(|c| !matches!(c, ',' | '$' | ' ')).collect();
    if cleaned.is_empty() {
        return Ok(None);
    }
    let (negative, digits) = match cleaned.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, cleaned.as_str()),
    };
    let (whole, fraction) = digits.split_once('.').unwrap_or((digits, ""));
    if whole.is_empty() && fraction.is_empty() {
        return Err("not a number");
    }
    if !whole.chars().all(|c| c.is_ascii_digit()) || !fraction.chars().all(|c| c.is_ascii_digit()) {
        return Err("not a number");
    }
    if fraction.len() > 2 {
        return Err("more than two decimal places");
    }
    // PCGenesis reads amounts as 11 whole digits and 2 decimals.
    if whole.trim_start_matches('0').len() > 11 {
        return Err("too large");
    }
    let whole_value: i64 = if whole.is_empty() { 0 } else { whole.parse().map_err(|_| "too large")? };
    let fraction_value: i64 = match fraction.len() {
        0 => 0,
        1 => fraction.parse::<i64>().unwrap() * 10,
        _ => fraction.parse().unwrap(),
    };
    let cents = whole_value * 100 + fraction_value;
    Ok(Some(if negative { -cents } else { cents }))
}

fn format_amount(cents: Cents) -> String {
    format!("{}.{:02}", cents / 100, cents % 100)
}

struct CheckedLine<'a> {
    account: &'a crate::data::Account,
    debit: Cents,
    credit: Cents,
    bank: String,
    vendor: u32,
}

struct Checked<'a> {
    report: JournalCheck,
    voucher: u32,
    date: Option<(u32, u32, u32)>,
    reason: String,
    lines: Vec<CheckedLine<'a>>,
}

fn run<'a>(data: &'a Dataset, draft: &JournalDraft) -> Checked<'a> {
    let mut issues = Vec::new();

    // Voucher: numeric, up to 8 digits, not zero.
    let voucher_text = draft.voucher.trim();
    let mut voucher = 0u32;
    if voucher_text.is_empty() {
        issues.push(issue(None, "voucher", "Enter the voucher number you will use in PCGenesis.", None));
    } else if !voucher_text.chars().all(|c| c.is_ascii_digit()) || voucher_text.len() > 8 {
        issues.push(issue(None, "voucher", "The voucher number is up to 8 digits, with no letters or spaces.", None));
    } else {
        voucher = voucher_text.parse().unwrap_or(0);
        if voucher == 0 {
            issues.push(issue(
                None,
                "voucher",
                "The voucher number cannot be zero.",
                Some("Journal voucher number cannot be zero"),
            ));
        }
    }

    // Date and the fiscal year that follows from it.
    let date = parse_date(&draft.date);
    let fiscal_year = date.map(|(y, m, _)| fiscal_year_of(y, m));
    if date.is_none() {
        issues.push(issue(None, "date", "Enter the transaction date.", Some("Invalid Transaction Date!")));
    }

    // Reason: required, 20 characters, and no commas because the import file has no quoting.
    let reason = draft.reason.trim().to_string();
    if reason.is_empty() {
        issues.push(issue(None, "reason", "Enter a reason for this entry.", Some("Reason Cannot be Blank!")));
    } else {
        if reason.chars().count() > MAX_REASON {
            issues.push(issue(
                None,
                "reason",
                format!("PCGenesis keeps {MAX_REASON} characters of the reason. Shorten it by {}.", reason.chars().count() - MAX_REASON),
                Some("Import data value too large for field:"),
            ));
        }
        if reason.contains(',') {
            issues.push(issue(None, "reason", "Take the comma out of the reason. The import file uses commas to separate fields.", None));
        }
        if !reason.chars().all(|c| c.is_ascii() && !c.is_ascii_control()) {
            issues.push(issue(None, "reason", "Use plain letters, numbers and punctuation in the reason.", None));
        }
    }

    let mut lines = Vec::new();
    let mut total_debit = 0;
    let mut total_credit = 0;
    let mut cash_banks: Vec<String> = Vec::new();

    for (index, line) in draft.lines.iter().enumerate() {
        if line.is_blank() {
            continue;
        }
        let number = index + 1;
        let mut ok = true;
        let fail = |issues: &mut Vec<Issue>, field, message: String, pcgenesis| {
            issues.push(issue(Some(number), field, message, pcgenesis));
        };

        let account = data.account(line.account_id.trim());
        if account.is_none() {
            ok = false;
            fail(&mut issues, "account", "Choose an account for this line.".into(), None);
        }

        let debit = parse_amount(&line.debit);
        let credit = parse_amount(&line.credit);
        for (side, parsed) in [("debit", &debit), ("credit", &credit)] {
            if let Err(why) = parsed {
                ok = false;
                fail(&mut issues, "amount", format!("The {side} amount is {why}."), None);
            }
        }
        let debit = debit.ok().flatten().unwrap_or(0);
        let credit = credit.ok().flatten().unwrap_or(0);
        if debit < 0 {
            ok = false;
            fail(&mut issues, "amount", "A debit cannot be negative. Enter it as a credit instead.".into(), Some("Negative DEBIT amt not allowed"));
        }
        if credit < 0 {
            ok = false;
            fail(&mut issues, "amount", "A credit cannot be negative. Enter it as a debit instead.".into(), Some("Negative CREDIT amt not allowed!"));
        }
        if debit == 0 && credit == 0 {
            ok = false;
            fail(&mut issues, "amount", "Enter a debit or a credit amount.".into(), Some("Invalid Debit/Credit Entry!"));
        } else if debit != 0 && credit != 0 {
            ok = false;
            fail(&mut issues, "amount", "A line is a debit or a credit, not both. Split it into two lines.".into(), Some("Invalid Debit/Credit Entry!"));
        }

        let bank = line.bank.trim().to_ascii_uppercase();
        let vendor_text = line.vendor.trim();
        let mut vendor = 0u32;
        if !vendor_text.is_empty() {
            match vendor_text.parse::<u32>() {
                Ok(id) if data.vendor(id).is_some() => vendor = id,
                _ => {
                    ok = false;
                    fail(&mut issues, "vendor", format!("There is no vendor numbered {vendor_text}."), Some("Vendor # is Invalid!"));
                }
            }
        }

        if let Some(account) = account {
            if let Some(year) = fiscal_year {
                if account.fiscal_year != year {
                    ok = false;
                    fail(
                        &mut issues,
                        "account",
                        format!("This account belongs to fiscal year {:02}, but the date falls in fiscal year {year:02}.", account.fiscal_year),
                        Some("JE Fiscal YR & Trans. Date FY must Agree!"),
                    );
                }
            }
            match account.kind {
                AccountKind::Balance => {
                    if account.is_cash() {
                        if bank.is_empty() {
                            ok = false;
                            fail(&mut issues, "bank", "Choose which bank account this cash line is for.".into(), Some("Bank Required for Blnc '0101' !"));
                        } else if data.bank(&bank).is_none() {
                            ok = false;
                            fail(&mut issues, "bank", format!("There is no bank with the code {bank}."), Some("Bank Code is Invalid!"));
                        } else if !cash_banks.contains(&bank) {
                            cash_banks.push(bank.clone());
                        }
                    } else if !bank.is_empty() {
                        ok = false;
                        fail(&mut issues, "bank", "Only a cash-in-bank line takes a bank. Clear the bank on this line.".into(), Some("Bank NOT Valid if Not '0101' !"));
                    }
                    if vendor != 0 {
                        ok = false;
                        fail(&mut issues, "vendor", "A balance sheet line cannot carry a vendor. Clear the vendor on this line.".into(), Some("Source/Vendor NOT Allowed for Type 'B'!"));
                    }
                }
                AccountKind::Expense if !bank.is_empty() => {
                    ok = false;
                    fail(&mut issues, "bank", "An expense line cannot carry a bank. Clear the bank on this line.".into(), Some("Bank not valid on 'E' account line!"));
                }
                AccountKind::Revenue if !bank.is_empty() => {
                    ok = false;
                    fail(&mut issues, "bank", "A revenue line cannot carry a bank. Clear the bank on this line.".into(), Some("Bank not valid on 'R' account line!"));
                }
                _ => {}
            }
        }

        total_debit += debit.max(0);
        total_credit += credit.max(0);
        if let (true, Some(account)) = (ok, account) {
            lines.push(CheckedLine { account, debit, credit, bank, vendor });
        }
    }

    let entered = draft.lines.iter().filter(|l| !l.is_blank()).count();
    if entered < 2 {
        issues.push(issue(
            None,
            "totals",
            "A journal entry needs at least two lines: one debit and one credit.",
            Some("Import file must have at least 2 account lines"),
        ));
    } else if entered > MAX_LINES {
        issues.push(issue(None, "totals", format!("PCGenesis takes at most {MAX_LINES} lines in one entry."), Some("Import file must not have more than 998 account lines")));
    }
    if cash_banks.len() > 2 {
        issues.push(issue(None, "bank", "One entry can use at most two different banks on its cash lines.", Some("Only 2 banks allowed for '0101' accts")));
    }

    let difference = total_debit - total_credit;
    if entered >= 2 {
        if total_debit == 0 && total_credit == 0 {
            issues.push(issue(None, "totals", "The entry has no amounts yet.", Some("Journal Entry Cannot Be Zero!")));
        } else if difference != 0 {
            let (short, amount) = if difference > 0 { ("credits", difference) } else { ("debits", -difference) };
            issues.push(issue(
                None,
                "totals",
                format!("Debits and credits must match. The {short} are short by {}.", format_amount(amount)),
                Some("Totals Out of Balance!"),
            ));
        }
    }

    let balanced = difference == 0 && total_debit > 0;
    let ready = issues.is_empty();
    Checked {
        report: JournalCheck {
            issues,
            total_debit,
            total_credit,
            difference,
            balanced,
            fiscal_year,
            line_count: lines.len(),
            ready,
            not_checked: NOT_CHECKED,
        },
        voucher,
        date,
        reason,
        lines,
    }
}

/// Checks a draft the way PCGenesis would, as far as Genie can without the live database.
pub fn check(data: &Dataset, draft: &JournalDraft) -> JournalCheck {
    run(data, draft).report
}

/// Builds the PCGenesis journal entry import file. Fails with the outstanding issues if the draft is not ready.
pub fn export(data: &Dataset, draft: &JournalDraft) -> Result<JournalExport, Vec<Issue>> {
    let checked = run(data, draft);
    if !checked.report.ready {
        return Err(checked.report.issues);
    }
    let (year, month, day) = checked.date.expect("a ready draft has a date");
    let fiscal_year = fiscal_year_of(year, month);

    let mut records = Vec::with_capacity(checked.lines.len() + 2);

    // 8140-PROCESS-VOUCHER-LINE:
    // type, number, voucher, (unused), (unused), month, day, year, fiscal year, reason
    records.push(format!(
        "V,1,{},,,{:02},{:02},{:02},{:02},{}",
        checked.voucher,
        month,
        day,
        year % 100,
        fiscal_year,
        checked.reason
    ));

    // 8150-PROCESS-ACCOUNT-LINE:
    // type, number, account type, 1099 flag, fund, fiscal indicator, program, function, object,
    // facility, building, additional, debit, credit, bank, source/vendor
    for (index, line) in checked.lines.iter().enumerate() {
        let a = line.account;
        records.push(format!(
            "L,{},{},,{:03},{},{:04},{:04},{:05},{:04},{},{:06},{},{},{},{}",
            index + 1,
            a.kind.letter(),
            a.fund,
            a.fisc,
            a.program,
            a.function,
            a.object,
            a.facility,
            a.building,
            a.additional,
            format_amount(line.debit),
            format_amount(line.credit),
            line.bank,
            line.vendor
        ));
    }

    // 8160-PROCESS-CHECK-LINE:
    // type, number, check bank, (unused), check number, vendor, payee, five unused, amount.
    // PCGenesis requires exactly one check line even when the entry issues no check.
    records.push("C,1,,,0,0,,,,,,,0.00".to_string());

    debug_assert!(records.iter().all(|r| r.len() <= MAX_RECORD));
    let file_name = format!("JE{:08}.CSV", checked.voucher);
    let content = records.iter().map(|r| format!("{r}\r\n")).collect();
    Ok(JournalExport { file_name, content, records })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::sample;

    const SUPPLIES_PRIMARY: &str = "E-100-1-1021-1000-61000-0201";
    const SUPPLIES_K: &str = "E-100-1-1011-1000-61000-0201";
    const CASH: &str = "B-100-0-0000-0101-00000-0000";
    const QBE: &str = "R-100-1-0000-3120-00000-0000";

    fn line(account: &str, debit: &str, credit: &str) -> LineDraft {
        LineDraft { account_id: account.into(), debit: debit.into(), credit: credit.into(), ..Default::default() }
    }

    fn good() -> JournalDraft {
        JournalDraft {
            voucher: "1009".into(),
            date: "2026-11-16".into(),
            reason: "MOVE SUPPLY BUDGET".into(),
            lines: vec![line(SUPPLIES_PRIMARY, "125.50", ""), line(SUPPLIES_K, "", "125.5")],
        }
    }

    fn pcgenesis_messages(report: &JournalCheck) -> Vec<&'static str> {
        report.issues.iter().filter_map(|i| i.pcgenesis).collect()
    }

    #[test]
    fn amounts_parse_like_a_person_types_them() {
        assert_eq!(parse_amount("1,250"), Ok(Some(125_000)));
        assert_eq!(parse_amount("$40.00"), Ok(Some(4_000)));
        assert_eq!(parse_amount("125.5"), Ok(Some(12_550)));
        assert_eq!(parse_amount(".75"), Ok(Some(75)));
        assert_eq!(parse_amount("  "), Ok(None));
        assert_eq!(parse_amount("-3"), Ok(Some(-300)));
        assert!(parse_amount("12.345").is_err());
        assert!(parse_amount("abc").is_err());
        assert!(parse_amount("1.2.3").is_err());
    }

    #[test]
    fn fiscal_year_turns_over_in_july() {
        assert_eq!(fiscal_year_of(2026, 6), 26);
        assert_eq!(fiscal_year_of(2026, 7), 27);
        assert_eq!(fiscal_year_of(2026, 11), 27);
        assert_eq!(fiscal_year_of(2027, 1), 27);
    }

    #[test]
    fn dates_must_be_real() {
        assert_eq!(parse_date("2026-11-16"), Some((2026, 11, 16)));
        assert_eq!(parse_date("2026-02-29"), None);
        assert_eq!(parse_date("2028-02-29"), Some((2028, 2, 29)));
        assert_eq!(parse_date("2026-13-01"), None);
        assert_eq!(parse_date(""), None);
    }

    #[test]
    fn a_good_entry_is_ready() {
        let data = sample();
        let report = check(&data, &good());
        assert!(report.ready, "{:?}", report.issues);
        assert!(report.balanced);
        assert_eq!(report.total_debit, 12_550);
        assert_eq!(report.fiscal_year, Some(27));
    }

    #[test]
    fn out_of_balance_uses_the_pcgenesis_message() {
        let data = sample();
        let mut draft = good();
        draft.lines[1].credit = "100".into();
        let report = check(&data, &draft);
        assert!(!report.ready);
        assert_eq!(report.difference, 2_550);
        assert!(pcgenesis_messages(&report).contains(&"Totals Out of Balance!"));
    }

    #[test]
    fn header_rules() {
        let data = sample();
        let draft = JournalDraft { voucher: "0".into(), date: "".into(), reason: "".into(), lines: good().lines };
        let messages = pcgenesis_messages(&check(&data, &draft));
        assert!(messages.contains(&"Journal voucher number cannot be zero"));
        assert!(messages.contains(&"Invalid Transaction Date!"));
        assert!(messages.contains(&"Reason Cannot be Blank!"));
    }

    #[test]
    fn reason_cannot_break_the_file() {
        let data = sample();
        let mut draft = good();
        draft.reason = "MOVE, THEN FIX".into();
        assert!(check(&data, &draft).issues.iter().any(|i| i.field == "reason"));
        draft.reason = "THIS REASON IS FAR TOO LONG".into();
        assert!(check(&data, &draft).issues.iter().any(|i| i.field == "reason"));
    }

    #[test]
    fn line_rules() {
        let data = sample();
        let mut draft = good();
        draft.lines[0].credit = "5".into(); // both sides
        draft.lines.push(line(SUPPLIES_K, "", "")); // neither side
        let report = check(&data, &draft);
        let both: Vec<_> = report.issues.iter().filter(|i| i.pcgenesis == Some("Invalid Debit/Credit Entry!")).collect();
        assert_eq!(both.len(), 2);
        assert_eq!(both[0].line, Some(1));
        assert_eq!(both[1].line, Some(3));
    }

    #[test]
    fn bank_and_vendor_rules_follow_the_account_type() {
        let data = sample();
        let mut draft = good();
        draft.lines = vec![line(CASH, "500", ""), line(QBE, "", "500")];
        // Cash needs a bank.
        assert!(pcgenesis_messages(&check(&data, &draft)).contains(&"Bank Required for Blnc '0101' !"));
        draft.lines[0].bank = "zz99".into();
        assert!(pcgenesis_messages(&check(&data, &draft)).contains(&"Bank Code is Invalid!"));
        draft.lines[0].bank = "bk01".into();
        assert!(check(&data, &draft).ready);
        // Revenue cannot carry a bank; balance sheet cannot carry a vendor.
        draft.lines[1].bank = "BK01".into();
        assert!(pcgenesis_messages(&check(&data, &draft)).contains(&"Bank not valid on 'R' account line!"));
        draft.lines[1].bank.clear();
        draft.lines[0].vendor = "100010".into();
        assert!(pcgenesis_messages(&check(&data, &draft)).contains(&"Source/Vendor NOT Allowed for Type 'B'!"));
        draft.lines[0].vendor = "999999".into();
        assert!(pcgenesis_messages(&check(&data, &draft)).contains(&"Vendor # is Invalid!"));
    }

    #[test]
    fn a_date_in_another_fiscal_year_is_caught() {
        let data = sample();
        let mut draft = good();
        draft.date = "2026-06-30".into();
        assert!(pcgenesis_messages(&check(&data, &draft)).contains(&"JE Fiscal YR & Trans. Date FY must Agree!"));
    }

    #[test]
    fn one_line_is_not_an_entry() {
        let data = sample();
        let mut draft = good();
        draft.lines.truncate(1);
        assert!(pcgenesis_messages(&check(&data, &draft)).contains(&"Import file must have at least 2 account lines"));
    }

    /// Splits a record the way `UNSTRING ... DELIMITED BY ","` does.
    fn fields(record: &str) -> Vec<&str> {
        record.split(',').collect()
    }

    #[test]
    fn export_matches_the_jrnl0400_field_order() {
        let data = sample();
        let mut draft = good();
        draft.lines = vec![
            line(SUPPLIES_PRIMARY, "125.50", ""),
            LineDraft { vendor: "100010".into(), ..line(SUPPLIES_K, "", "25.50") },
            LineDraft { bank: "BK01".into(), ..line(CASH, "", "100") },
        ];
        let out = export(&data, &draft).expect("ready");
        assert_eq!(out.file_name, "JE00001009.CSV");
        assert_eq!(out.records.len(), 5);

        // 8140: TYPE, NUMBER, VOUCHER, FILLER, FILLER, TRAN-MM, TRAN-DD, TRAN-YY, FISCAL-YR, REASON
        let v = fields(&out.records[0]);
        assert_eq!(v, ["V", "1", "1009", "", "", "11", "16", "26", "27", "MOVE SUPPLY BUDGET"]);

        // 8150: TYPE, NUMBER, ACCT-TYPE, 1099, FUND, FISC, PRGM, FUNC, OBJECT, FACL, BUILDING,
        //       ADDL, DEBIT-AMT, CREDIT-AMT, ACCT-BANK, SRC-VENDOR
        let l1 = fields(&out.records[1]);
        assert_eq!(l1, ["L", "1", "E", "", "100", "1", "1021", "1000", "61000", "0201", "0", "000000", "125.50", "0.00", "", "0"]);
        let l2 = fields(&out.records[2]);
        assert_eq!(l2[..3], ["L", "2", "E"]);
        assert_eq!(l2[12..], ["0.00", "25.50", "", "100010"]);
        let l3 = fields(&out.records[3]);
        assert_eq!(l3, ["L", "3", "B", "", "100", "0", "0000", "0101", "00000", "0000", "0", "000000", "0.00", "100.00", "BK01", "0"]);

        // 8160: TYPE, NUMBER, CHECK-BANK, FILLER, CHECK-NUM, CHECK-VENDOR, CHECK-PAYEE,
        //       five FILLER, CHECK-AMOUNT
        let c = fields(&out.records[4]);
        assert_eq!(c.len(), 13);
        assert_eq!(c[0], "C");
        assert_eq!(c[12], "0.00");
    }

    #[test]
    fn export_file_shape() {
        let data = sample();
        let out = export(&data, &good()).unwrap();
        assert!(out.content.ends_with("\r\n"));
        assert_eq!(out.content.matches("\r\n").count(), out.records.len());
        assert_eq!(out.records.iter().filter(|r| r.starts_with("V,")).count(), 1);
        assert_eq!(out.records.iter().filter(|r| r.starts_with("C,")).count(), 1);
        assert!(out.records.iter().all(|r| r.len() <= MAX_RECORD && !r.contains('"')));
    }

    #[test]
    fn export_refuses_a_draft_with_issues() {
        let data = sample();
        let mut draft = good();
        draft.lines[1].credit = "1".into();
        assert!(export(&data, &draft).is_err());
    }

    #[test]
    fn blank_rows_are_skipped_and_lines_renumbered() {
        let data = sample();
        let mut draft = good();
        draft.lines.insert(1, LineDraft::default());
        draft.lines.push(LineDraft::default());
        let out = export(&data, &draft).unwrap();
        assert!(out.records[1].starts_with("L,1,"));
        assert!(out.records[2].starts_with("L,2,"));
        assert_eq!(out.records.len(), 4);
    }
}

//! The lists behind the sidebar: vendors, claims, checks and wires, purchase orders, accounts and
//! journal entries. Each opens on the view a person most often wants (what is unpaid, what is
//! open, what has not cleared) and says the answer in one sentence above the rows.
//!
//! Everything here works on what is already in memory. It reads nothing new from PCGenesis.
//! Filtering, sorting and paging happen here, so a screen never holds a whole district's records.

use crate::data::{AccountKind, Cents, Dataset};
use crate::search::score;
use serde::Serialize;
use serde_json::{Value, json};
use std::collections::HashMap;

pub const KINDS: [&str; 8] = ["vendors", "claims", "checks", "orders", "receivables", "receipts", "accounts", "journals"];

/// A from-and-to date range a person picked, either end optional. Dates are YYYY-MM-DD text, so
/// they compare as text. Anything that is not a date in that shape is ignored.
#[derive(Debug, Clone, Default)]
pub(crate) struct Range {
    pub from: String,
    pub to: String,
}

impl Range {
    pub fn of(args: &Value) -> Range {
        let day = |key: &str| {
            let text = args.get(key).and_then(Value::as_str).unwrap_or("").trim();
            let bytes = text.as_bytes();
            let shaped = bytes.len() == 10 && bytes.iter().enumerate().all(|(i, c)| if i == 4 || i == 7 { *c == b'-' } else { c.is_ascii_digit() });
            if shaped { text.to_string() } else { String::new() }
        };
        let (mut from, mut to) = (day("from"), day("to"));
        if !from.is_empty() && !to.is_empty() && from > to {
            std::mem::swap(&mut from, &mut to);
        }
        Range { from, to }
    }

    pub fn is_set(&self) -> bool {
        !self.from.is_empty() || !self.to.is_empty()
    }

    /// With a range set, a record with no date is left out: it cannot be said to fall inside it.
    pub fn holds(&self, date: &str) -> bool {
        !self.is_set() || (!date.is_empty() && (self.from.is_empty() || date >= self.from.as_str()) && (self.to.is_empty() || date <= self.to.as_str()))
    }
}

#[derive(Debug, Clone, Serialize)]
struct Row {
    /// What opens the record: account, vendor, po, claim, check or journal.
    kind: &'static str,
    id: String,
    title: String,
    detail: String,
    date: String,
    amount: Option<Cents>,
    /// What the amount is, when it is not simply the record's amount: "owed", "left of ...".
    amount_label: String,
    status: Option<&'static str>,
    #[serde(skip)]
    bucket: &'static str,
    #[serde(skip)]
    also: Option<&'static str>,
    /// What this row adds to the sentence above the list.
    #[serde(skip)]
    sum: Cents,
    #[serde(skip)]
    sort_text: String,
}

impl Row {
    fn is_in(&self, filter: &str) -> bool {
        filter == "all" || self.bucket == filter || self.also == Some(filter)
    }
}

/// (id, label). The first is what the list opens on.
fn filters(kind: &str) -> &'static [(&'static str, &'static str)] {
    match kind {
        "vendors" => &[("active", "Active"), ("owed", "You owe"), ("inactive", "Inactive"), ("all", "All")],
        "claims" => &[("unpaid", "Unpaid"), ("paid", "Paid"), ("cancelled", "Cancelled"), ("all", "All")],
        "checks" => &[("outstanding", "Not cleared"), ("cleared", "Cleared"), ("voided", "Voided"), ("all", "All")],
        "orders" => &[("open", "Open"), ("closed", "Closed"), ("cancelled", "Cancelled"), ("all", "All")],
        "receivables" => &[("open", "Open"), ("closed", "Closed"), ("void", "Void"), ("all", "All")],
        "receipts" => &[("received", "Received"), ("undeposited", "Not deposited"), ("cancelled", "Cancelled"), ("all", "All")],
        "accounts" => &[("budgets", "Budgets"), ("revenue", "Revenue"), ("balance", "Balance sheet"), ("all", "All")],
        _ => &[("all", "All")],
    }
}

fn sorts(kind: &str, filter: &str) -> &'static [(&'static str, &'static str)] {
    match (kind, filter) {
        ("vendors", _) => &[("largest", "Most owed first"), ("name", "Name")],
        ("accounts", "budgets") => &[("smallest", "Least left first"), ("code", "Account code"), ("name", "Name"), ("largest", "Most left first")],
        ("accounts", _) => &[("code", "Account code"), ("name", "Name"), ("largest", "Largest first")],
        _ => &[("newest", "Newest first"), ("oldest", "Oldest first"), ("largest", "Largest first")],
    }
}

fn title(kind: &str) -> &'static str {
    match kind {
        "vendors" => "Vendors",
        "claims" => "Claims",
        "checks" => "Checks and wire transfers",
        "orders" => "Purchase orders",
        "receivables" => "Receivables",
        "receipts" => "Receipts",
        "accounts" => "Accounts",
        _ => "Journal entries",
    }
}

/// 1234567 becomes "1,234,567".
fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// "No unpaid claims", "1 unpaid claim", "1,204 unpaid claims".
fn count(n: usize, one: &str, many: &str) -> String {
    match n {
        0 => format!("No {many}"),
        1 => format!("1 {one}"),
        _ => format!("{} {many}", grouped(n)),
    }
}

/// The sentence above the list. `{sum}` is where the screen puts the money figure.
fn sentence(kind: &str, filter: &str, n: usize, sum: Cents, owed_to: usize) -> String {
    let with = |text: String, tail: &str| if n > 0 && sum != 0 { format!("{text}{tail}") } else { text };
    match (kind, filter) {
        ("vendors", "owed") => with(format!("You owe {}", count(n, "vendor", "vendors").replacen("No vendors", "no vendors anything", 1)), " {sum}"),
        ("vendors", "active") if owed_to > 0 => format!("{}, and you owe {} of them {{sum}}", count(n, "active vendor", "active vendors"), grouped(owed_to)),
        ("vendors", "active") => count(n, "active vendor", "active vendors"),
        ("vendors", "inactive") => count(n, "inactive vendor", "inactive vendors"),
        ("vendors", _) => with(count(n, "vendor", "vendors"), ", and you owe {sum} in all"),
        ("claims", "unpaid") => with(count(n, "unpaid claim", "unpaid claims"), ", {sum} in all"),
        ("claims", "paid") => with(count(n, "paid claim", "paid claims"), ", {sum} in all"),
        ("claims", "cancelled") => count(n, "cancelled claim", "cancelled claims"),
        ("claims", _) => count(n, "claim", "claims"),
        ("checks", "outstanding") if n == 0 => "Every payment has cleared the bank".into(),
        ("checks", "outstanding") => with(format!("{} not cleared the bank", count(n, "payment has", "payments have")), ", {sum} in all"),
        ("checks", "cleared") => with(count(n, "cleared payment", "cleared payments"), ", {sum} in all"),
        ("checks", "voided") => count(n, "voided payment", "voided payments"),
        ("checks", _) => count(n, "check or wire transfer", "checks and wire transfers"),
        ("orders", "open") => with(count(n, "open purchase order", "open purchase orders"), ", with {sum} still set aside"),
        ("orders", "closed") => count(n, "closed purchase order", "closed purchase orders"),
        ("orders", "cancelled") => count(n, "cancelled purchase order", "cancelled purchase orders"),
        ("orders", _) => count(n, "purchase order", "purchase orders"),
        ("receivables", "open") => with(count(n, "open receivable", "open receivables"), ", with {sum} still to come in"),
        ("receivables", "closed") => count(n, "closed receivable", "closed receivables"),
        ("receivables", "void") => count(n, "void receivable", "void receivables"),
        ("receivables", _) => count(n, "receivable", "receivables"),
        ("receipts", "received") => with(count(n, "receipt", "receipts"), ", {sum} in all"),
        ("receipts", "undeposited") if n == 0 => "Every receipt has been deposited".into(),
        ("receipts", "undeposited") => with(format!("{} not been deposited", count(n, "receipt has", "receipts have")), ", {sum} in all"),
        ("receipts", "cancelled") => count(n, "cancelled receipt", "cancelled receipts"),
        ("receipts", _) => count(n, "receipt, cancelled ones included", "receipts, cancelled ones included"),
        ("accounts", "budgets") if n > 0 => format!("{{sum}} left to spend across {}", count(n, "budget account", "budget accounts")),
        ("accounts", "budgets") => count(n, "budget account", "budget accounts"),
        ("accounts", "revenue") if n > 0 => format!("{{sum}} received so far across {}", count(n, "revenue account", "revenue accounts")),
        ("accounts", "revenue") => count(n, "revenue account", "revenue accounts"),
        ("accounts", "balance") => count(n, "balance sheet account", "balance sheet accounts"),
        ("accounts", _) => count(n, "account", "accounts"),
        _ => count(n, "journal entry", "journal entries"),
    }
}

/// One page of a list. Arguments: `kind` (one of [`KINDS`]), and optionally `filter`, `q` (words
/// every row must match, the same way search matches them), `sort`, `year` (accounts only; 0 for
/// every year), `from` and `to` (dates; ignored for vendors and accounts, which have none),
/// `offset` and `limit`.
pub fn list(d: &Dataset, args: &Value) -> Result<Value, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).unwrap_or("").trim().to_string();
    let number = |key: &str| args.get(key).and_then(Value::as_u64);
    let kind = text("kind");
    let kind = KINDS.iter().copied().find(|k| *k == kind).ok_or_else(|| format!("Genie has no list named {kind}."))?;
    let dated = !matches!(kind, "vendors" | "accounts");
    let range = if dated { Range::of(args) } else { Range::default() };
    let offered = filters(kind);
    let filter = offered.iter().map(|f| f.0).find(|f| *f == text("filter")).unwrap_or(offered[0].0);
    let words: Vec<String> = text("q").split_whitespace().map(|w| w.trim_start_matches('#').to_lowercase()).filter(|w| !w.is_empty()).collect();
    let matches = |haystacks: &[&str]| words.is_empty() || score(&words, haystacks) > 0;

    let vendors: HashMap<u32, &str> = d.vendors.iter().map(|v| (v.id, v.name.as_str())).collect();
    let vendor_name = |id: u32| vendors.get(&id).map(|name| name.to_string()).unwrap_or_else(|| format!("Vendor {id}"));

    // Accounts are kept once per fiscal year, so the list shows one year at a time.
    let mut years: Vec<u8> = d.accounts.iter().map(|a| a.fiscal_year).collect();
    years.sort_unstable_by(|a, b| b.cmp(a));
    years.dedup();
    let year = match number("year") {
        Some(0) => 0,
        Some(y) if years.contains(&(y as u8)) => y as u8,
        _ if years.contains(&d.fiscal_year) => d.fiscal_year,
        _ => years.first().copied().unwrap_or(0),
    };

    let mut rows: Vec<Row> = Vec::new();
    match kind {
        "vendors" => {
            let mut owed: HashMap<u32, Cents> = HashMap::new();
            for c in d.claims.iter().filter(|c| c.state.is_unpaid()) {
                *owed.entry(c.vendor_id).or_default() += c.amount;
            }
            for v in &d.vendors {
                let id = v.id.to_string();
                if !matches(&[&v.name, &id, &v.city]) {
                    continue;
                }
                let due = owed.get(&v.id).copied().unwrap_or(0);
                rows.push(Row {
                    kind: "vendor",
                    title: v.name.clone(),
                    detail: [format!("Vendor {id}"), v.city.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", "),
                    id,
                    date: String::new(),
                    amount: (due != 0).then_some(due),
                    amount_label: "owed".into(),
                    status: v.inactive.then_some("Inactive"),
                    bucket: if v.inactive { "inactive" } else { "active" },
                    also: (due != 0).then_some("owed"),
                    sum: due,
                    sort_text: v.name.to_lowercase(),
                });
            }
        }
        "claims" => {
            for c in &d.claims {
                let vendor = vendor_name(c.vendor_id);
                if !matches(&[&c.invoice, &c.description, &vendor]) {
                    continue;
                }
                rows.push(Row {
                    kind: "claim",
                    id: format!("{}-{}", c.vendor_id, c.sequence),
                    title: vendor,
                    detail: [c.invoice.as_str(), c.description.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", "),
                    date: c.date.clone(),
                    amount: Some(c.amount),
                    amount_label: String::new(),
                    status: Some(c.state.label()),
                    bucket: if c.state.is_unpaid() {
                        "unpaid"
                    } else if c.is_paid() {
                        "paid"
                    } else if c.state == crate::data::ClaimState::Cancelled {
                        "cancelled"
                    } else {
                        "other"
                    },
                    also: None,
                    sum: c.amount,
                    sort_text: String::new(),
                });
            }
        }
        "checks" => {
            for k in &d.checks {
                let number = k.number.to_string();
                let vendor = vendor_name(k.vendor_id);
                if !matches(&[&number, &vendor]) {
                    continue;
                }
                rows.push(Row {
                    kind: "check",
                    id: k.id(),
                    title: vendor,
                    detail: format!("{} {number}, {}", k.what(), d.banks.iter().find(|b| b.code == k.bank).map(|b| b.name.as_str()).unwrap_or(&k.bank)),
                    date: k.date.clone(),
                    amount: Some(k.amount),
                    amount_label: String::new(),
                    status: Some(k.status()),
                    bucket: if k.voided {
                        "voided"
                    } else if k.cleared {
                        "cleared"
                    } else {
                        "outstanding"
                    },
                    also: None,
                    sum: k.amount,
                    sort_text: String::new(),
                });
            }
        }
        "orders" => {
            for p in &d.purchase_orders {
                let number = p.number.to_string();
                let vendor = vendor_name(p.vendor_id);
                if !matches(&[&number, &p.description, &vendor]) {
                    continue;
                }
                // What an open order still holds: PCGenesis's own sum where there is one.
                let held = if p.open { p.liquidated.map(|l| p.amount - l) } else { None };
                rows.push(Row {
                    kind: "po",
                    title: vendor,
                    detail: format!("PO {number}, {}", p.description),
                    id: number,
                    date: p.date.clone(),
                    amount: Some(held.unwrap_or(p.amount)),
                    amount_label: if held.is_some() { "still set aside".into() } else { String::new() },
                    status: Some(p.status()),
                    bucket: if p.cancelled {
                        "cancelled"
                    } else if p.open {
                        "open"
                    } else {
                        "closed"
                    },
                    also: None,
                    sum: held.unwrap_or(p.amount),
                    sort_text: String::new(),
                });
            }
        }
        "receivables" => {
            let payers: HashMap<u32, &str> = d.payers.iter().map(|p| (p.id, p.name.as_str())).collect();
            for v in &d.receivables {
                let payer = payers.get(&v.payer_id).map(|n| n.to_string()).unwrap_or_else(|| d.payer_name(v.payer_id));
                let label = v.label();
                if !matches(&[&payer, &v.description, &label]) {
                    continue;
                }
                let waiting = v.outstanding();
                rows.push(Row {
                    kind: "receivable",
                    id: v.id.to_string(),
                    title: payer,
                    detail: [format!("Receivable {label}"), v.description.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", "),
                    date: v.opened.clone(),
                    amount: Some(if v.is_open() { waiting } else { v.billed() }),
                    amount_label: if v.is_open() { "still to come in".into() } else { "billed".into() },
                    status: Some(v.status()),
                    bucket: match v.state {
                        0 => "open",
                        1 => "closed",
                        9 => "void",
                        _ => "other",
                    },
                    also: None,
                    sum: waiting,
                    sort_text: String::new(),
                });
            }
        }
        "receipts" => {
            let payers: HashMap<u32, &str> = d.payers.iter().map(|p| (p.id, p.name.as_str())).collect();
            for r in &d.receipts {
                let payer = payers.get(&r.payer_id).map(|n| n.to_string()).unwrap_or_else(|| d.payer_name(r.payer_id));
                let number = r.number.to_string();
                if !matches(&[&number, &payer, &r.description, &r.reference]) {
                    continue;
                }
                rows.push(Row {
                    kind: "receipt",
                    title: payer,
                    detail: [format!("Receipt {number}"), r.description.clone()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(", "),
                    id: number,
                    date: r.date.clone(),
                    amount: Some(r.amount),
                    amount_label: String::new(),
                    status: Some(r.status()),
                    bucket: if r.cancelled { "cancelled" } else { "received" },
                    also: (!r.cancelled && r.deposited.is_empty()).then_some("undeposited"),
                    sum: r.amount,
                    sort_text: String::new(),
                });
            }
        }
        "accounts" => {
            for a in d.accounts.iter().filter(|a| year == 0 || a.fiscal_year == year) {
                let code = a.code();
                if !matches(&[&a.name, &code, &a.id]) {
                    continue;
                }
                let (bucket, amount, label) = match a.kind {
                    AccountKind::Expense => ("budgets", d.left(a), "left to spend"),
                    AccountKind::Revenue => ("revenue", a.actual, "received so far"),
                    AccountKind::Balance => ("balance", a.actual, "balance"),
                };
                rows.push(Row {
                    kind: "account",
                    id: a.id.clone(),
                    title: a.name.clone(),
                    sort_text: code.clone(),
                    // Says so when the amount is a budget shared with other travel accounts.
                    detail: match d.family(a) {
                        _ if a.kind == AccountKind::Expense && a.budget == 0 && !d.fund_has_budget(a) => format!("{code}, no budget in this fund"),
                        Some(f) if f.budget() == 0 => format!("{code}, no travel budget"),
                        Some(_) => format!("{code}, shared travel budget"),
                        None => code,
                    },
                    date: String::new(),
                    amount: Some(amount),
                    amount_label: label.into(),
                    status: None,
                    bucket,
                    also: None,
                    // A travel account shows what is left of the budget it shares; the total counts each
                    // account's own figures, which add up to the same thing once.
                    sum: match a.kind {
                        AccountKind::Balance => 0,
                        AccountKind::Expense => a.remaining(),
                        AccountKind::Revenue => amount,
                    },
                });
            }
        }
        _ => {
            for j in &d.journal_entries {
                let voucher = j.voucher.to_string();
                if !matches(&[&voucher, &j.reason]) {
                    continue;
                }
                rows.push(Row {
                    kind: "journal",
                    title: if j.reason.is_empty() { format!("Voucher {voucher}") } else { j.reason.clone() },
                    detail: format!("Voucher {voucher}, {}", count(j.lines.len(), "line", "lines").to_lowercase()),
                    id: voucher,
                    date: j.date.clone(),
                    amount: Some(j.lines.iter().map(|l| l.debit).sum()),
                    amount_label: String::new(),
                    status: None,
                    bucket: "all",
                    also: None,
                    sum: 0,
                    sort_text: String::new(),
                });
            }
        }
    }

    rows.retain(|r| range.holds(&r.date));
    let counts: Vec<Value> = offered.iter().map(|&(id, label)| json!({ "id": id, "label": label, "count": rows.iter().filter(|r| r.is_in(id)).count() })).collect();
    rows.retain(|r| r.is_in(filter));

    let choices = sorts(kind, filter);
    let sort = choices.iter().map(|s| s.0).find(|s| *s == text("sort")).unwrap_or(choices[0].0);
    let money = |r: &Row| r.amount.unwrap_or(0);
    match sort {
        "newest" => rows.sort_by(|a, b| b.date.cmp(&a.date).then_with(|| a.title.cmp(&b.title))),
        "oldest" => rows.sort_by(|a, b| a.date.cmp(&b.date).then_with(|| a.title.cmp(&b.title))),
        "largest" => rows.sort_by(|a, b| money(b).cmp(&money(a)).then_with(|| a.title.cmp(&b.title))),
        "smallest" => rows.sort_by(|a, b| money(a).cmp(&money(b)).then_with(|| a.title.cmp(&b.title))),
        "code" => rows.sort_by(|a, b| a.sort_text.cmp(&b.sort_text)),
        _ => rows.sort_by(|a, b| a.title.cmp(&b.title).then_with(|| a.id.cmp(&b.id))),
    }

    let total = rows.len();
    let sum: Cents = rows.iter().map(|r| r.sum).sum();
    let owed_to = rows.iter().filter(|r| r.also == Some("owed")).count();
    let offset = (number("offset").unwrap_or(0) as usize).min(total);
    let limit = (number("limit").unwrap_or(50) as usize).clamp(1, 200);
    let page: Vec<&Row> = rows.iter().skip(offset).take(limit).collect();

    Ok(json!({
        "kind": kind,
        "title": title(kind),
        "filters": counts,
        "filter": filter,
        "sorts": choices.iter().map(|&(id, label)| json!({ "id": id, "label": label })).collect::<Vec<_>>(),
        "sort": sort,
        "years": if kind == "accounts" { json!(years) } else { Value::Null },
        "year": if kind == "accounts" { json!(year) } else { Value::Null },
        "dated": dated,
        "from": range.from,
        "to": range.to,
        "sentence": sentence(kind, filter, total, sum, owed_to),
        "sum": sum,
        "total": total,
        "offset": offset,
        "rows": page,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::sample;

    fn ask(d: &Dataset, args: Value) -> Value {
        list(d, &args).unwrap()
    }

    #[test]
    fn a_date_range_narrows_the_rows_and_the_counts() {
        let d = sample();
        let mut dates: Vec<String> = d.claims.iter().map(|c| c.date.clone()).collect();
        dates.sort();
        let (first, middle, last) = (dates[0].clone(), dates[dates.len() / 2].clone(), dates[dates.len() - 1].clone());
        assert!(first < last, "the made-up claims span more than a day");
        let expected = dates.iter().filter(|day| **day >= middle).count();
        assert!(expected < dates.len());

        let later = ask(&d, json!({ "kind": "claims", "filter": "all", "from": middle }));
        assert_eq!((later["total"].as_u64(), later["from"].as_str(), later["dated"].as_bool()), (Some(expected as u64), Some(middle.as_str()), Some(true)));
        // The chips count what is in the range too, and the pieces still add up to "All".
        let chip = |name: &str| later["filters"].as_array().unwrap().iter().find(|f| f["id"] == name).unwrap()["count"].as_u64().unwrap();
        assert_eq!(chip("all"), expected as u64);
        assert!(chip("unpaid") + chip("paid") + chip("cancelled") <= chip("all"));
        // Every row shown is inside the range, and the sum is only theirs.
        let amounts: Cents = d.claims.iter().filter(|c| c.date >= middle && c.is_paid()).map(|c| c.amount).sum();
        assert_eq!(ask(&d, json!({ "kind": "claims", "filter": "paid", "from": middle }))["sum"], amounts);
        assert!(later["rows"].as_array().unwrap().iter().all(|r| r["date"].as_str().unwrap() >= middle.as_str()));

        // One day, both ends given the wrong way round, and an end that is not a date.
        let one_day = dates.iter().filter(|day| **day == first).count() as u64;
        assert_eq!(ask(&d, json!({ "kind": "claims", "filter": "all", "from": first, "to": first }))["total"], one_day);
        let swapped = ask(&d, json!({ "kind": "claims", "filter": "all", "from": last, "to": middle }));
        assert_eq!((swapped["total"].as_u64(), swapped["from"].as_str()), (Some(expected as u64), Some(middle.as_str())));
        let junk = ask(&d, json!({ "kind": "claims", "filter": "all", "from": "12/01/2026" }));
        assert_eq!((junk["total"].as_u64(), junk["from"].as_str()), (Some(dates.len() as u64), Some("")));

        // Vendors and accounts have no dates, so a range leaves them alone.
        for kind in ["vendors", "accounts"] {
            let plain = ask(&d, json!({ "kind": kind, "filter": "all" }));
            let ranged = ask(&d, json!({ "kind": kind, "filter": "all", "from": "2999-01-01" }));
            assert_eq!((ranged["total"].clone(), ranged["dated"].as_bool(), ranged["from"].as_str()), (plain["total"].clone(), Some(false), Some("")));
        }
        // Every dated list takes a range.
        for kind in ["checks", "orders", "receivables", "receipts", "journals"] {
            assert_eq!(ask(&d, json!({ "kind": kind, "filter": "all", "from": "2999-01-01" }))["total"], 0, "{kind}");
        }
    }

    #[test]
    fn every_list_opens_on_its_useful_view() {
        let d = sample();
        for (kind, opens_on) in [("vendors", "active"), ("claims", "unpaid"), ("checks", "outstanding"), ("orders", "open"), ("receivables", "open"), ("receipts", "received"), ("accounts", "budgets"), ("journals", "all")] {
            let page = ask(&d, json!({ "kind": kind }));
            assert_eq!(page["filter"], opens_on, "{kind}");
            assert!(page["total"].as_u64().unwrap() > 0, "{kind} has rows in the test district");
            assert!(!page["sentence"].as_str().unwrap().is_empty());
            // The counts beside each filter are what choosing it shows.
            for f in page["filters"].as_array().unwrap() {
                let chosen = ask(&d, json!({ "kind": kind, "filter": f["id"] }));
                assert_eq!(chosen["total"], f["count"], "{kind} {}", f["id"]);
            }
        }
        assert!(list(&d, &json!({ "kind": "payroll" })).is_err());
    }

    #[test]
    fn unpaid_claims_add_up_to_what_the_overview_says() {
        let d = sample();
        let page = ask(&d, json!({ "kind": "claims", "limit": 200 }));
        let unpaid: Vec<_> = d.claims.iter().filter(|c| c.state.is_unpaid()).collect();
        assert_eq!(page["total"].as_u64().unwrap() as usize, unpaid.len());
        assert_eq!(page["sum"].as_i64().unwrap(), unpaid.iter().map(|c| c.amount).sum::<Cents>());
        assert!(page["sentence"].as_str().unwrap().contains("{sum}"));
        // Newest first, and every row opens its vendor.
        let rows = page["rows"].as_array().unwrap();
        assert!(rows.windows(2).all(|w| w[0]["date"].as_str() >= w[1]["date"].as_str()));
        assert!(rows.iter().all(|r| r["kind"] == "claim" && r["status"] != "Paid"));
    }

    #[test]
    fn vendors_owed_come_first_and_the_filter_narrows() {
        let d = sample();
        let page = ask(&d, json!({ "kind": "vendors" }));
        let rows = page["rows"].as_array().unwrap();
        let owed: Vec<i64> = rows.iter().map(|r| r["amount"].as_i64().unwrap_or(0)).collect();
        assert!(owed.windows(2).all(|w| w[0] >= w[1]), "most owed first");
        let name = d.vendors[0].name.split_whitespace().next().unwrap().to_lowercase();
        let narrowed = ask(&d, json!({ "kind": "vendors", "filter": "all", "q": name }));
        assert!(narrowed["total"].as_u64().unwrap() >= 1);
        assert!(narrowed["rows"].as_array().unwrap().iter().all(|r| r["title"].as_str().unwrap().to_lowercase().contains(&name)));
        assert_eq!(ask(&d, json!({ "kind": "vendors", "q": "zzzzqq" }))["total"], 0);
    }

    #[test]
    fn accounts_show_one_fiscal_year_at_a_time() {
        let mut d = sample();
        let mut last_year = d.accounts.clone();
        for a in &mut last_year {
            a.fiscal_year -= 1;
            a.id = format!("{}-old", a.id);
        }
        let this_year = d.accounts.iter().filter(|a| a.kind == AccountKind::Expense).count();
        d.accounts.extend(last_year);
        let page = ask(&d, json!({ "kind": "accounts" }));
        assert_eq!(page["year"], d.fiscal_year);
        assert_eq!(page["years"], json!([d.fiscal_year, d.fiscal_year - 1]));
        assert_eq!(page["total"].as_u64().unwrap() as usize, this_year);
        assert_eq!(ask(&d, json!({ "kind": "accounts", "year": 0 }))["total"].as_u64().unwrap() as usize, this_year * 2);
        // Budgets open with the least left on top.
        let left: Vec<i64> = page["rows"].as_array().unwrap().iter().map(|r| r["amount"].as_i64().unwrap()).collect();
        assert!(left.windows(2).all(|w| w[0] <= w[1]));
    }

    #[test]
    fn pages_do_not_overlap_and_an_empty_app_has_empty_lists() {
        let d = sample();
        let first = ask(&d, json!({ "kind": "claims", "filter": "all", "limit": 5 }));
        let second = ask(&d, json!({ "kind": "claims", "filter": "all", "limit": 5, "offset": 5 }));
        let ids = |page: &Value| page["rows"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(ids(&first).len(), 5);
        assert!(ids(&first).iter().all(|id| !ids(&second).contains(id)));

        let empty = Dataset::empty();
        for kind in KINDS {
            let page = ask(&empty, json!({ "kind": kind }));
            assert_eq!(page["total"], 0);
            assert!(page["sentence"].as_str().unwrap().starts_with("No ") || page["sentence"].as_str().unwrap().starts_with("Every ") || page["sentence"].as_str().unwrap().starts_with("You owe no"), "{kind}: {}", page["sentence"]);
        }
    }

    #[test]
    fn a_receivable_waits_only_for_what_pcgenesis_would_still_take() {
        use crate::data::{Receivable, ReceivableLine};
        let line = |billed, received| ReceivableLine { account_id: String::new(), billed, received };
        // Short, over-received, and a negative line already satisfied: only the first is waiting.
        let mut v = Receivable { id: 1, payer_id: 7, sequence: 3, state: 0, description: String::new(), opened: String::new(), closed: String::new(), lines: vec![line(250_000, 50_000), line(30_000, 45_000), line(-10_000, -10_000)] };
        assert_eq!((v.billed(), v.received(), v.outstanding()), (270_000, 85_000, 200_000));
        assert_eq!(line(-10_000, -4_000).remaining(), -6_000, "a negative line counts in reverse");
        assert_eq!(v.label(), "7-0003");
        v.state = 1;
        assert_eq!(v.outstanding(), 0, "a closed receivable is waiting on nothing");

        let d = sample();
        let open = ask(&d, json!({ "kind": "receivables" }));
        assert_eq!(open["sum"].as_i64().unwrap(), d.receivables.iter().map(|v| v.outstanding()).sum::<Cents>());
        let waiting = ask(&d, json!({ "kind": "receipts", "filter": "undeposited" }));
        assert!(waiting["rows"].as_array().unwrap().iter().all(|r| r["status"] == "Not deposited"));
    }

    /// The lists are asked for on every filter change and keystroke, so they have to stay quick.
    #[test]
    fn stays_quick_with_a_real_districts_volume() {
        use crate::data::{Claim, ClaimState, Vendor};
        let mut d = sample();
        d.vendors = (0..8_000u32).map(|i| Vendor { id: i, name: format!("VENDOR NUMBER {i} SUPPLY CO"), city: "SAVANNAH, GA".into(), phone: String::new(), gets_1099: false, inactive: i % 9 == 0 }).collect();
        d.claims = (0..60_000u32)
            .map(|i| Claim { vendor_id: i % 8_000, sequence: i, invoice: format!("INV-{i}"), date: format!("2026-{:02}-{:02}", 1 + i % 12, 1 + i % 28), description: format!("DELIVERY {i}"), amount: 5_000 + i as Cents, account_id: String::new(), po_number: None, check_number: None, check_bank: String::new(), state: if i % 20 == 0 { ClaimState::Open } else { ClaimState::Paid }, paid: 0, paid_on: String::new() })
            .collect();
        let started = std::time::Instant::now();
        let claims = ask(&d, json!({ "kind": "claims", "filter": "all", "q": "delivery", "sort": "largest" }));
        let vendors = ask(&d, json!({ "kind": "vendors" }));
        let took = started.elapsed();
        println!("two lists over 68,000 records took {took:?}");
        assert_eq!(claims["total"], 60_000);
        assert_eq!(claims["rows"].as_array().unwrap().len(), 50, "one page, never the whole list");
        assert_eq!(vendors["rows"].as_array().unwrap().len(), 50);
        assert!(took.as_millis() < 3_000, "{took:?}");
    }
}

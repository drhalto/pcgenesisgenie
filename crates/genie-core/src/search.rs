//! One search box over accounts, vendors, purchase orders, claims, checks and journal entries.

use crate::data::{AccountKind, Cents, Dataset};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Debug, Clone, Serialize)]
pub struct Hit {
    /// account, vendor, po, claim, check or journal.
    pub kind: &'static str,
    /// What the UI passes back to open the record.
    pub id: String,
    pub title: String,
    pub detail: String,
    pub amount: Option<Cents>,
    /// Short state such as "Open" or "Paid".
    pub status: Option<&'static str>,
    #[serde(skip)]
    score: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct Group {
    pub kind: &'static str,
    pub label: &'static str,
    pub total: usize,
    pub hits: Vec<Hit>,
}

/// Scores how well `haystacks` match every word of the query. Zero means no match.
/// Earlier haystacks matter more; an exact or prefix match beats a match in the middle.
pub(crate) fn score(words: &[String], haystacks: &[&str]) -> u32 {
    let lowered: Vec<String> = haystacks.iter().map(|h| h.to_lowercase()).collect();
    let mut total = 0;
    for word in words {
        let mut best = 0;
        for (rank, hay) in lowered.iter().enumerate() {
            let weight = 4u32.saturating_sub(rank as u32).max(1);
            let found = if hay == word {
                30
            } else if hay.starts_with(word.as_str()) || hay.split(|c: char| !c.is_alphanumeric()).any(|part| part.starts_with(word.as_str())) {
                20
            } else if hay.contains(word.as_str()) {
                10
            } else {
                0
            };
            best = best.max(found * weight);
        }
        if best == 0 {
            return 0;
        }
        total += best;
    }
    total
}

pub fn search(data: &Dataset, query: &str, per_group: usize) -> Vec<Group> {
    let words: Vec<String> = query.split_whitespace().map(|w| w.trim_start_matches('#').to_lowercase()).filter(|w| !w.is_empty()).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut hits: Vec<Hit> = Vec::new();
    // Looked up once per record below, so it has to be quick with a real district's volume.
    let vendors: HashMap<u32, &str> = data.vendors.iter().map(|v| (v.id, v.name.as_str())).collect();
    let vendor_name = |id: u32| vendors.get(&id).map(|name| name.to_string()).unwrap_or_else(|| format!("Vendor {id}"));

    for a in &data.accounts {
        let code = a.code();
        let mut s = score(&words, &[&a.name, &code, &a.id]);
        // The same account exists once per fiscal year; this year's comes first.
        if s > 0 && a.fiscal_year == data.fiscal_year {
            s += 5;
        }
        if s > 0 {
            let (detail, amount) = match a.kind {
                AccountKind::Expense => ("left to spend", data.left(a)),
                AccountKind::Revenue => ("received so far", a.actual),
                AccountKind::Balance => ("current balance", a.actual),
            };
            hits.push(Hit { kind: "account", id: a.id.clone(), title: a.name.clone(), detail: format!("{code}, {detail}"), amount: Some(amount), status: None, score: s });
        }
    }
    for v in &data.vendors {
        let id = v.id.to_string();
        let s = score(&words, &[&v.name, &id, &v.city]);
        if s > 0 {
            hits.push(Hit { kind: "vendor", id: id.clone(), title: v.name.clone(), detail: format!("Vendor {id}, {}", v.city), amount: None, status: if v.inactive { Some("Inactive") } else { None }, score: s });
        }
    }
    for p in &data.purchase_orders {
        let number = p.number.to_string();
        let vendor = vendor_name(p.vendor_id);
        let s = score(&words, &[&number, &p.description, &vendor]);
        if s > 0 {
            hits.push(Hit {
                kind: "po",
                id: number.clone(),
                title: format!("PO {number}, {}", p.description),
                detail: format!("{vendor}, {}", p.date),
                amount: Some(p.amount),
                status: Some(p.status()),
                score: s,
            });
        }
    }
    for c in &data.claims {
        let vendor = vendor_name(c.vendor_id);
        let s = score(&words, &[&c.invoice, &c.description, &vendor]);
        if s > 0 {
            hits.push(Hit {
                kind: "claim",
                id: format!("{}-{}", c.vendor_id, c.sequence),
                title: format!("{}, {}", c.invoice, c.description),
                detail: format!("{vendor}, {}", c.date),
                amount: Some(c.amount),
                status: Some(c.state.label()),
                score: s,
            });
        }
    }
    for k in &data.checks {
        let number = k.number.to_string();
        let vendor = vendor_name(k.vendor_id);
        let s = score(&words, &[&number, &vendor]);
        if s > 0 {
            hits.push(Hit {
                kind: "check",
                id: k.id(),
                title: format!("{} {number}", k.what()),
                detail: format!("{vendor}, {}", k.date),
                amount: Some(k.amount),
                status: Some(k.status()),
                score: s,
            });
        }
    }
    for j in &data.journal_entries {
        let voucher = j.voucher.to_string();
        let s = score(&words, &[&voucher, &j.reason]);
        if s > 0 {
            let amount: Cents = j.lines.iter().map(|l| l.debit).sum();
            hits.push(Hit { kind: "journal", id: voucher.clone(), title: format!("Journal entry {voucher}"), detail: format!("{}, {}", j.reason, j.date), amount: Some(amount), status: None, score: s });
        }
    }

    let payers: HashMap<u32, &str> = data.payers.iter().map(|p| (p.id, p.name.as_str())).collect();
    let payer_name = |id: u32| payers.get(&id).map(|name| name.to_string()).unwrap_or_else(|| data.payer_name(id));
    for v in &data.receivables {
        let payer = payer_name(v.payer_id);
        let label = v.label();
        let s = score(&words, &[&label, &v.description, &payer]);
        if s > 0 {
            hits.push(Hit { kind: "receivable", id: v.id.to_string(), title: format!("Receivable {label}, {}", v.description), detail: format!("{payer}, {}", v.opened), amount: Some(if v.is_open() { v.outstanding() } else { v.billed() }), status: Some(v.status()), score: s });
        }
    }
    for r in &data.receipts {
        let payer = payer_name(r.payer_id);
        let number = r.number.to_string();
        let s = score(&words, &[&number, &r.description, &payer, &r.reference]);
        if s > 0 {
            hits.push(Hit { kind: "receipt", id: number.clone(), title: format!("Receipt {number}, {}", r.description), detail: format!("{payer}, {}", r.date), amount: Some(r.amount), status: Some(r.status()), score: s });
        }
    }

    let order: [(&str, &str); 8] = [
        ("account", "Accounts"),
        ("vendor", "Vendors"),
        ("po", "Purchase orders"),
        ("claim", "Claims"),
        ("check", "Checks"),
        ("receivable", "Receivables"),
        ("receipt", "Receipts"),
        ("journal", "Journal entries"),
    ];
    let mut groups: Vec<Group> = order
        .iter()
        .filter_map(|&(kind, label)| {
            let mut group: Vec<Hit> = hits.iter().filter(|h| h.kind == kind).cloned().collect();
            if group.is_empty() {
                return None;
            }
            group.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
            let total = group.len();
            group.truncate(per_group);
            Some(Group { kind, label, total, hits: group })
        })
        .collect();
    // Put the group with the strongest single match first.
    groups.sort_by_key(|g| std::cmp::Reverse(g.hits.first().map(|h| h.score).unwrap_or(0)));
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data::sample;

    #[test]
    fn finds_a_vendor_by_part_of_its_name() {
        let data = sample();
        let groups = search(&data, "pinebrook office", 5);
        assert_eq!(groups[0].kind, "vendor");
        assert_eq!(groups[0].hits[0].title, "Pinebrook Office Supply");
    }

    #[test]
    fn finds_a_purchase_order_by_number() {
        let data = sample();
        let number = data.purchase_orders[3].number.to_string();
        let groups = search(&data, &number, 5);
        assert_eq!(groups[0].kind, "po");
        assert_eq!(groups[0].hits[0].id, number);
    }

    /// A district's worth of records: search runs on every keystroke, so it has to stay quick.
    #[test]
    fn stays_quick_with_a_real_districts_volume() {
        use crate::data::{Account, AccountKind, Check, Claim, ClaimState, Payer, PurchaseOrder, Receipt, Vendor};
        let mut data = sample();
        data.vendors = (0..8_000u32).map(|i| Vendor { id: i, name: format!("VENDOR NUMBER {i} SUPPLY CO"), city: "SAVANNAH, GA".into(), phone: String::new(), gets_1099: false, inactive: false }).collect();
        data.accounts = (0..40_000u32)
            .map(|i| Account { id: format!("A{i}"), kind: AccountKind::Expense, fiscal_year: 24 + (i % 4) as u8, fund: 100, fisc: 1, program: 1011, function: 1000, object: 61000 + i % 90, facility: 101, building: 1, additional: 0, name: format!("SUPPLIES ROOM {i}"), budget: 100_000, actual: 5_000, encumbered: 0 })
            .collect();
        data.purchase_orders = (0..20_000u32).map(|i| PurchaseOrder { number: 300_000 + i, vendor_id: i % 8_000, account_id: format!("A{i}"), date: "2026-10-01".into(), description: format!("ORDER FOR ITEM {i}"), amount: 10_000, open: true, cancelled: false, liquidated: None }).collect();
        data.claims = (0..60_000u32)
            .map(|i| Claim { vendor_id: i % 8_000, sequence: i, invoice: format!("INV-{i}"), date: "2026-10-02".into(), description: format!("DELIVERY {i}"), amount: 5_000, account_id: format!("A{}", i % 40_000), po_number: None, check_number: Some(i), check_bank: "TB01".into(), state: ClaimState::Paid, paid: 5_000, paid_on: "2026-10-03".into() })
            .collect();
        data.checks = (0..60_000u32).map(|i| Check { bank: "TB01".into(), number: i, date: "2026-10-03".into(), vendor_id: i % 8_000, amount: 5_000, cleared: true, voided: false, wire: false }).collect();

        data.payers = (1..=3_000u32).map(|i| Payer { id: 400_000 + i, name: format!("REVENUE SOURCE {i}"), inactive: false }).collect();
        data.receipts = (0..40_000u32)
            .map(|i| Receipt { number: i, date: "2026-10-04".into(), deposited: String::new(), amount: 100, payer_id: 400_001 + i % 3_000, reference: String::new(), description: format!("FEES {i}"), bank: String::new(), cancelled: false, cancelled_on: String::new(), receivable: None, lines: Vec::new() })
            .collect();

        let started = std::time::Instant::now();
        let groups = search(&data, "vendor number 4242", 6);
        let took = started.elapsed();
        println!("search over {} records took {took:?}", data.vendors.len() + data.accounts.len() + data.purchase_orders.len() + data.claims.len() + data.checks.len());
        assert_eq!(groups[0].kind, "vendor");
        assert_eq!(groups[0].hits[0].title, "VENDOR NUMBER 4242 SUPPLY CO");
        // Generous, because tests run unoptimised; the app is built optimised and is far quicker.
        assert!(took.as_millis() < 3_000, "{took:?}");
    }

    #[test]
    fn every_word_must_match() {
        let data = sample();
        assert!(search(&data, "pinebrook zzzz", 5).is_empty());
        assert!(search(&data, "   ", 5).is_empty());
    }

    #[test]
    fn accounts_are_found_by_plain_words() {
        let data = sample();
        let groups = search(&data, "textbooks high school", 5);
        let accounts = groups.iter().find(|g| g.kind == "account").expect("account group");
        assert!(accounts.hits[0].title.contains("Textbooks"));
    }
}

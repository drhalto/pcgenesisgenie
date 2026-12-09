//! An invented district for the tests and the browser preview to run on. This module is only
//! compiled for tests and for the `fixture` feature, so the installed app does not contain it.

use crate::data::*;
use std::collections::BTreeMap;

/// Small deterministic generator so the sample data is the same on every run.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        self.0 >> 33
    }
    fn range(&mut self, low: u64, high: u64) -> u64 {
        low + self.next() % (high - low + 1)
    }
}

const FY: u8 = 27;

fn expense_id(fund: u16, program: u16, function: u16, object: u32, facility: u16) -> String {
    format!("E-{fund:03}-1-{program:04}-{function:04}-{object:05}-{facility:04}")
}

/// The invented district.
pub fn sample() -> Dataset {
    let funds = BTreeMap::from([(100, "General Fund"), (402, "Title I"), (427, "Special Projects"), (600, "School Nutrition")]);
    let programs = BTreeMap::from([
        (1011, "Kindergarten"),
        (1021, "Primary grades 1 to 3"),
        (1051, "Upper elementary 4 to 5"),
        (1061, "Middle grades"),
        (1071, "High school"),
        (2021, "Special education"),
        (9990, "District-wide"),
    ]);
    let functions = BTreeMap::from([
        (1000, "Instruction"),
        (2210, "Improvement of instruction"),
        (2400, "School administration"),
        (2500, "Business services"),
        (2600, "Maintenance and operations"),
        (2700, "Student transportation"),
        (3100, "School nutrition"),
    ]);
    let objects = BTreeMap::from([
        (30000, "Professional services"),
        (43000, "Repairs and maintenance"),
        (53000, "Communication"),
        (58000, "Travel"),
        (58001, "Mileage"),
        (58002, "Meals"),
        (58003, "Lodging"),
        (61000, "Supplies"),
        (61500, "Small equipment"),
        (62000, "Energy"),
        (63000, "Food"),
        (64200, "Textbooks"),
    ]);
    let facilities = BTreeMap::from([
        (100, "District Office"),
        (201, "Pinebrook Elementary"),
        (301, "Harlan Middle"),
        (401, "Sample County High"),
    ]);
    let sources = BTreeMap::from([
        (1110, "Local property taxes"),
        (1611, "Lunch sales"),
        (3120, "State QBE funding"),
        (4520, "Federal Title I grant"),
    ]);
    let balance_accounts =
        BTreeMap::from([(101, "Cash in bank"), (421, "Accounts payable"), (799, "Fund balance")]);

    // (fund, program, function, object, facility, budget in dollars)
    let expense_plan: &[(u16, u16, u16, u32, u16, i64)] = &[
        (100, 1011, 1000, 61000, 201, 18_000),
        (100, 1011, 1000, 64200, 201, 9_500),
        (100, 1021, 1000, 61000, 201, 26_000),
        (100, 1021, 1000, 61500, 201, 12_000),
        (100, 1021, 1000, 64200, 201, 21_000),
        (100, 1051, 1000, 61000, 201, 19_500),
        (100, 1061, 1000, 61000, 301, 31_000),
        (100, 1061, 1000, 61500, 301, 14_000),
        (100, 1061, 1000, 64200, 301, 27_500),
        (100, 1071, 1000, 61000, 401, 44_000),
        (100, 1071, 1000, 61500, 401, 22_000),
        (100, 1071, 1000, 64200, 401, 38_000),
        (100, 2021, 1000, 61000, 301, 11_000),
        (100, 2021, 1000, 30000, 100, 46_000),
        (100, 9990, 2210, 58000, 100, 15_000),
        (100, 9990, 2210, 30000, 100, 24_000),
        (100, 9990, 2400, 61000, 201, 6_500),
        (100, 9990, 2400, 61000, 301, 7_000),
        (100, 9990, 2400, 61000, 401, 9_000),
        (100, 9990, 2500, 53000, 100, 33_000),
        (100, 9990, 2500, 61000, 100, 12_500),
        (100, 9990, 2600, 43000, 201, 40_000),
        (100, 9990, 2600, 43000, 301, 52_000),
        (100, 9990, 2600, 43000, 401, 68_000),
        (100, 9990, 2600, 62000, 100, 210_000),
        (100, 9990, 2700, 43000, 100, 95_000),
        (100, 9990, 2700, 62000, 100, 160_000),
        (402, 1021, 1000, 61000, 201, 30_000),
        (402, 1061, 1000, 61500, 301, 25_000),
        (600, 9990, 3100, 63000, 100, 380_000),
        (600, 9990, 3100, 61000, 100, 28_000),
    ];

    let mut accounts: Vec<Account> = expense_plan
        .iter()
        .map(|&(fund, program, function, object, facility, budget)| Account {
            id: expense_id(fund, program, function, object, facility),
            kind: AccountKind::Expense,
            fiscal_year: FY,
            fund,
            fisc: 1,
            program,
            function,
            object,
            facility,
            building: 0,
            additional: 0,
            name: format!("{}, {}, {}", objects[&object], programs[&program], facilities[&facility]),
            budget: budget * 100,
            actual: 0,
            encumbered: 0,
        })
        .collect();

    // (fund, source, estimated dollars, received dollars)
    let revenue_plan: &[(u16, u16, i64, i64)] = &[
        (100, 1110, 6_400_000, 1_920_000),
        (100, 3120, 11_800_000, 4_916_000),
        (402, 4520, 610_000, 152_500),
        (600, 1611, 420_000, 171_300),
    ];
    for &(fund, source, estimated, received) in revenue_plan {
        accounts.push(Account {
            id: format!("R-{fund:03}-1-0000-{source:04}-00000-0000"),
            kind: AccountKind::Revenue,
            fiscal_year: FY,
            fund,
            fisc: 1,
            program: 0,
            function: source,
            object: 0,
            facility: 0,
            building: 0,
            additional: 0,
            name: format!("{}, {}", sources[&source], funds[&fund]),
            budget: estimated * 100,
            actual: received * 100,
            encumbered: 0,
        });
    }

    // (fund, balance sheet account, balance dollars)
    let balance_plan: &[(u16, u16, i64)] = &[
        (100, 101, 3_284_610),
        (100, 421, 214_900),
        (100, 799, 2_750_000),
        (402, 101, 96_420),
        (600, 101, 188_730),
    ];
    for &(fund, account, balance) in balance_plan {
        accounts.push(Account {
            id: format!("B-{fund:03}-0-0000-{account:04}-00000-0000"),
            kind: AccountKind::Balance,
            fiscal_year: FY,
            fund,
            fisc: 0,
            program: 0,
            function: account,
            object: 0,
            facility: 0,
            building: 0,
            additional: 0,
            name: format!("{}, {}", balance_accounts[&account], funds[&fund]),
            budget: 0,
            actual: balance * 100,
            encumbered: 0,
        });
    }

    let vendor_plan: &[(&str, &str, bool)] = &[
        ("Pinebrook Office Supply", "Macon", false),
        ("Harlan Paper and Print", "Dublin", false),
        ("Ridgeline Textbook Depot", "Atlanta", false),
        ("Blue Heron Classroom Supply", "Savannah", false),
        ("Tri-County Bus Parts", "Perry", false),
        ("Oconee Fuel Cooperative", "Milledgeville", false),
        ("Southern Pines Electric Membership", "Eastman", false),
        ("Magnolia Telecom", "Warner Robins", false),
        ("Carver Heating and Air", "Cochran", true),
        ("Whitfield Plumbing Service", "Hawkinsville", true),
        ("Longleaf Roofing", "Vidalia", true),
        ("Dogwood Speech Therapy", "Macon", true),
        ("Peachtree Assessment Group", "Atlanta", false),
        ("Fall Line Food Service Distributors", "Columbus", false),
        ("Sweetwater Dairy", "Americus", false),
        ("Granite Hill Science Supply", "Athens", false),
        ("Ocmulgee Travel Lodge", "Macon", false),
        ("Redbud Training Associates", "Tifton", true),
        ("Cypress Custodial Supply", "Valdosta", false),
        ("Stillwater Laptop Repair", "Statesboro", true),
        ("Altamaha Athletic Outfitters", "Jesup", false),
        ("Wiregrass Lawn and Grounds", "Douglas", true),
    ];
    let vendors: Vec<Vendor> = vendor_plan
        .iter()
        .enumerate()
        .map(|(i, &(name, city, gets_1099))| Vendor {
            id: 100_010 + (i as u32) * 7,
            name: name.to_string(),
            city: city.to_string(),
            phone: format!("(478) 555-01{:02}", 10 + i),
            gets_1099,
            inactive: false,
        })
        .collect();

    // Which vendors plausibly sell against which object.
    let vendors_for = |object: u32| -> &'static [usize] {
        match object {
            61000 => &[0, 1, 3, 15, 18],
            61500 => &[15, 19, 20],
            64200 => &[2, 3],
            43000 => &[4, 8, 9, 10, 21],
            53000 => &[7],
            62000 => &[5, 6],
            58000 => &[16],
            30000 => &[11, 12, 17],
            63000 => &[13, 14],
            _ => &[0],
        }
    };
    let what_for = |object: u32| -> &'static [&'static str] {
        match object {
            61000 => &["Copy paper and toner", "Classroom consumables", "Art supplies", "Custodial supplies"],
            61500 => &["Student laptops", "Document cameras", "Lab microscopes"],
            64200 => &["Reading series adoption", "Math workbooks", "Science textbooks"],
            43000 => &["HVAC repair", "Plumbing repair", "Roof patching", "Bus brake service", "Grounds upkeep"],
            53000 => &["Phone and internet service"],
            62000 => &["Diesel fuel", "Electric service"],
            58000 => &["Conference lodging"],
            30000 => &["Speech therapy services", "Benchmark assessments", "Staff training"],
            63000 => &["Cafeteria groceries", "Milk delivery"],
            _ => &["Purchase"],
        }
    };

    let months: [(u32, u32); 5] = [(2026, 7), (2026, 8), (2026, 9), (2026, 10), (2026, 11)];
    let mut rng = Lcg(26_03_00);
    let date = |rng: &mut Lcg| -> String {
        let (y, m) = months[rng.range(0, 4) as usize];
        format!("{y:04}-{m:02}-{:02}", rng.range(1, 28))
    };

    let mut purchase_orders = Vec::new();
    let mut claims: Vec<Claim> = Vec::new();
    let mut checks = Vec::new();
    let mut next_po = 270_101u32;
    let mut next_check = 104_200u32;
    let mut next_sequence: BTreeMap<u32, u32> = BTreeMap::new();

    for index in 0..expense_plan.len() {
        let (_, _, _, object, _, budget) = expense_plan[index];
        let account_id = accounts[index].id.clone();
        let choices = vendors_for(object);
        let labels = what_for(object);
        let po_count = rng.range(1, 2);
        for _ in 0..po_count {
            let vendor = &vendors[choices[rng.range(0, choices.len() as u64 - 1) as usize]];
            let label = labels[rng.range(0, labels.len() as u64 - 1) as usize];
            // Each order is 6 to 22 percent of the budget, rounded to whole dollars.
            let amount = (budget * rng.range(6, 22) as i64 / 100) * 100;
            let po_date = date(&mut rng);
            let number = next_po;
            next_po += 1;

            // Bill between none and all of it across one or two claims.
            let billed_percent = [0u64, 40, 60, 100, 100][rng.range(0, 4) as usize];
            let billed = amount * billed_percent as i64 / 100;
            let parts: Vec<Cents> = if billed == 0 {
                vec![]
            } else if rng.range(0, 1) == 0 {
                vec![billed]
            } else {
                let first = billed * 55 / 100;
                vec![first, billed - first]
            };
            for part in parts {
                let sequence = next_sequence.entry(vendor.id).or_insert(0);
                *sequence += 1;
                let paid = rng.range(0, 9) < 8;
                let claim_date = date(&mut rng);
                let paid_date = claim_date.clone();
                let check_number = if paid {
                    let n = next_check;
                    next_check += 1;
                    checks.push(Check {
                        bank: "BK01".into(),
                        number: n,
                        date: claim_date.clone(),
                        vendor_id: vendor.id,
                        amount: part,
                        cleared: rng.range(0, 9) < 7,
                        voided: false,
                        wire: false,
                    });
                    Some(n)
                } else {
                    None
                };
                claims.push(Claim {
                    vendor_id: vendor.id,
                    sequence: *sequence,
                    invoice: format!("INV-{}", rng.range(10_000, 99_999)),
                    date: claim_date,
                    description: label.to_string(),
                    amount: part,
                    account_id: account_id.clone(),
                    po_number: Some(number),
                    check_number,
                    check_bank: "BK01".into(),
                    state: if check_number.is_some() { ClaimState::Paid } else { ClaimState::Open },
                    paid: if check_number.is_some() { part } else { 0 },
                    paid_on: if check_number.is_some() { paid_date } else { String::new() },
                });
            }
            purchase_orders.push(PurchaseOrder {
                number,
                vendor_id: vendor.id,
                account_id: account_id.clone(),
                date: po_date,
                description: label.to_string(),
                amount,
                open: billed_percent < 100,
                cancelled: false,
                liquidated: None,
            });
        }
    }

    // Travel is budgeted on 58000 and spent on the detail accounts, the way travel is
    // kept in PCGenesis: the detail accounts have no budget of their own.
    let travel_budget = expense_id(100, 9990, 2210, 58000, 100);
    let travel_part = |object: u32| expense_id(100, 9990, 2210, object, 100);
    for object in [58001u32, 58002, 58003] {
        accounts.push(Account {
            id: travel_part(object),
            kind: AccountKind::Expense,
            fiscal_year: FY,
            fund: 100,
            fisc: 1,
            program: 9990,
            function: 2210,
            object,
            facility: 100,
            building: 0,
            additional: 0,
            name: format!("{}, {}, {}", objects[&object], programs[&9990], facilities[&100]),
            budget: 0,
            actual: 0,
            encumbered: 0,
        });
    }
    for p in purchase_orders.iter_mut().filter(|p| p.account_id == travel_budget) {
        p.account_id = travel_part(58003);
    }
    for (i, c) in claims.iter_mut().filter(|c| c.account_id == travel_budget).enumerate() {
        c.account_id = travel_part(if c.po_number.is_some() || i % 2 == 0 { 58003 } else { 58001 });
    }

    // Work out spent and encumbered from the records so every page agrees with every other page.
    for account in accounts.iter_mut().filter(|a| a.kind == AccountKind::Expense) {
        account.actual = claims.iter().filter(|c| c.account_id == account.id).map(|c| c.amount).sum();
        account.encumbered = purchase_orders
            .iter()
            .filter(|p| p.account_id == account.id && p.open)
            .map(|p| {
                let billed: Cents = claims.iter().filter(|c| c.po_number == Some(p.number)).map(|c| c.amount).sum();
                p.amount - billed
            })
            .sum();
    }

    // Two cases a real district has. A travel family whose 58000 account has no budget, and
    // a fund that is spent with no budget loaded at all. Their spending is older than the
    // records kept here, so it is set directly.
    for (fund, object, spent) in [(402u16, 58000u32, 0i64), (402, 58001, 318), (427, 58001, 212)] {
        accounts.push(Account {
            id: expense_id(fund, 9990, 2210, object, 100),
            kind: AccountKind::Expense,
            fiscal_year: FY,
            fund,
            fisc: 1,
            program: 9990,
            function: 2210,
            object,
            facility: 100,
            building: 0,
            additional: 0,
            name: format!("{}, {}, {}", objects[&object], programs[&9990], facilities[&100]),
            budget: 0,
            actual: spent * 100,
            encumbered: 0,
        });
    }

    let supplies_k = expense_id(100, 1011, 1000, 61000, 201);
    let supplies_primary = expense_id(100, 1021, 1000, 61000, 201);
    let repairs_high = expense_id(100, 9990, 2600, 43000, 401);
    let repairs_middle = expense_id(100, 9990, 2600, 43000, 301);
    let travel = expense_id(100, 9990, 2210, 58000, 100);
    let training = expense_id(100, 9990, 2210, 30000, 100);
    let line = |account: &str, debit: i64, credit: i64| JournalLine {
        account_id: account.to_string(),
        debit: debit * 100,
        credit: credit * 100,
    };
    let journal_entries = vec![
        JournalEntry {
            voucher: 1001,
            date: "2026-08-14".into(),
            reason: "MOVE SUPPLY BUDGET".into(),
            lines: vec![line(&supplies_primary, 1_250, 0), line(&supplies_k, 0, 1_250)],
        },
        JournalEntry {
            voucher: 1002,
            date: "2026-09-03".into(),
            reason: "RECLASS HVAC REPAIR".into(),
            lines: vec![line(&repairs_middle, 3_480, 0), line(&repairs_high, 0, 3_480)],
        },
        JournalEntry {
            voucher: 1003,
            date: "2026-10-21".into(),
            reason: "CORRECT TRAVEL CODING".into(),
            lines: vec![line(&training, 615, 0), line(&travel, 0, 615)],
        },
        JournalEntry {
            voucher: 1004,
            date: "2026-11-05".into(),
            reason: "RECORD QBE ALLOTMENT".into(),
            lines: vec![
                line("B-100-0-0000-0101-00000-0000", 983_200, 0),
                line("R-100-1-0000-3120-00000-0000", 0, 983_200),
            ],
        },
    ];

    Dataset {
        is_sample: true,
        district: "Sample County Schools".into(),
        fiscal_year: FY,
        accounts,
        vendors,
        purchase_orders,
        claims,
        checks,
        journal_entries,
        payers: vec![
            Payer { id: 400100, name: "Georgia Department of Education".into(), inactive: false },
            Payer { id: 400200, name: "Sample County Tax Commissioner".into(), inactive: false },
            Payer { id: 400300, name: "Pinebrook PTO".into(), inactive: false },
            Payer { id: 400400, name: "Old Mill Foundation".into(), inactive: true },
        ],
        receipts: (0..64u32)
            .map(|i| Receipt {
                number: 520_100 + i,
                date: format!("2026-{:02}-{:02}", 7 + i % 5, 1 + (i * 7) % 27),
                deposited: if i % 9 == 4 { String::new() } else { format!("2026-{:02}-{:02}", 7 + i % 5, 2 + (i * 7) % 27) },
                amount: 12_500 + (i as Cents) * 3_175,
                payer_id: 400_100 + (i % 3) * 100,
                reference: format!("CK {}", 7_000 + i * 13),
                description: ["QBE allotment", "Property taxes", "Field trip fees", "Gate receipts"][(i % 4) as usize].into(),
                bank: "BK01".into(),
                cancelled: i % 21 == 20,
                cancelled_on: if i % 21 == 20 { "2026-11-30".into() } else { String::new() },
                receivable: (i % 8 == 0).then_some(1 + (i / 8 % 5) as i32),
                lines: vec![("R-100-1-0000-3120-00000-0000".into(), 12_500 + (i as Cents) * 3_175)],
            })
            .collect(),
        receivables: (0..7u32)
            .map(|i| Receivable {
                id: 1 + i as i32,
                payer_id: 400_100 + (i % 3) * 100,
                sequence: 1 + i,
                state: [0, 0, 0, 1, 0, 9, 1][i as usize],
                description: ["QBE December", "Tax digest", "Book fair", "Title I draw", "Nutrition claim", "Entered twice", "Summer grant"][i as usize].into(),
                opened: format!("2026-{:02}-05", 7 + i % 5),
                closed: if [3, 6].contains(&i) { "2026-11-20".into() } else { String::new() },
                lines: vec![ReceivableLine { account_id: "R-100-1-0000-3120-00000-0000".into(), billed: 900_000 + (i as Cents) * 125_000, received: if [3, 6].contains(&i) { 900_000 + (i as Cents) * 125_000 } else { (i as Cents) * 90_000 } }],
            })
            .collect(),
        banks: vec![
            Bank { code: "BK01".into(), name: "First Sample Bank, operating".into() },
            Bank { code: "BK02".into(), name: "First Sample Bank, payroll".into() },
            Bank { code: "BK03".into(), name: "Oak Valley Credit Union, nutrition".into() },
        ],
        funds,
        programs,
        functions,
        objects,
        facilities,
        sources,
        balance_accounts,
    }
}

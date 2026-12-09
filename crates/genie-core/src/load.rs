//! Reads a district's own finance records from PCGenesis, read-only, into memory.
//!
//! This is a separate, deliberate step from the connection check in [`crate::live`]: the check
//! reads names only, this reads rows. The same guard applies. Every statement is a constant in
//! [`sql`], none is built from input, and the tests in `live` check each one is a single `SELECT`
//! that names its columns and touches nothing sensitive.
//!
//! What is never read: vendor tax numbers, vendor bank details, bank account numbers and balances,
//! employee numbers, user profiles, and anything in payroll, personnel or CPI.
//!
//! What the rows mean comes from GaDOE's own programs and the notes in their record layouts:
//!
//! - Account pieces are the codes themselves (year 99, fund 999, fiscal flag 9, program 9999,
//!   function 9999, object 99999, facility and building 99999, additional 999999).
//! - Budget account: EXPEND is every claim entered, DISBURS the paid ones, ENCUMB open purchase
//!   orders, and BALANCE = AMOUNT - EXPEND - ENCUMB (BUDGFD).
//! - Revenue account: EXPEND is receivables plus receipts, DISBURS is receipts, so
//!   EXPEND - DISBURS is what is still owed to the district (REVFD).
//! - Balance sheet account: ADJ-BALANCE is the running balance. A journal entry adds its debit
//!   to it and takes its credit from it, and also adds to TOT-DEBIT or TOT-CREDIT (JRNL0400).
//! - Claim status 0 open, 1 and 2 selected for payment, 3 paid by wire transfer, 4 paid by
//!   check, 5 cancelled, 6 cancelled in a later year, 7 paid by direct deposit (EXPENSFD).
//!   Paying a claim stores the check or wire number, its bank and the amount on the claim;
//!   voiding the check puts the claim back to open (EXP1150, EXP1300).
//! - Purchase order status 1 open, 2 closed, 9 cancelled; each line keeps what claims have
//!   liquidated (POFD).
//! - Check status blank not issued, I, J and M issued, V voided, C cancelled by the bank,
//!   which is PCGenesis's word for cleared. Wire transfers: T issued, V voided, C cleared
//!   (CHKCTLFD, WXFERFD). The check list holds every valid check number, issued or not.
//! - Journal entries are keyed by voucher number; a line is D or C (JEFD, JRNL0400).
//! - Vendor status A active, I inactive (VENDFD).

use crate::data::{Payer, Receipt, Receivable, ReceivableLine};
use crate::data::{Account, AccountKind, Bank, Cents, Check, Claim, ClaimState, Dataset, JournalEntry, JournalLine, PurchaseOrder, Vendor};
use crate::live::{self, Auth, Column, Connection, Report, Target};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};
use tiberius::Row;
use tokio::time::timeout;

/// How far back purchase orders, claims, checks and journal entries are read.
pub const MONTHS_BACK: u32 = 24;

/// Every statement the loader can send.
pub mod sql {
    pub const VENDORS: &str = "SELECT TOP 50000 CAST(Vendor_ID AS int), CAST(Vendor_Name AS nvarchar(60)), CAST(Vendor_City_State AS nvarchar(60)), CAST(COALESCE(Vendor_phone, 0) AS bigint), CAST(Vendor_1099 AS nvarchar(2)), CAST(Vendor_Stat AS nvarchar(2)) FROM FAR.Vendor ORDER BY Vendor_ID";

    pub const ACCOUNTS_E: &str = "SELECT TOP 100000 CAST(c.COA_id AS int), CAST(a.FAR_BUDG_Fiscal_Year_ID AS int), CAST(a.FAR_BUDG_FUND_ID AS int), CAST(a.FAR_BUDG_FY_FLAG_ID AS int), CAST(a.FAR_BUDG_PROG_ID AS int), CAST(a.FAR_BUDG_FUNC_ID AS int), CAST(a.FAR_BUDG_OBJC_ID AS int), CAST(a.FAR_BUDG_FAC_BLDG_ID AS int), CAST(a.FAR_BUDG_ADDITIONAL_ID AS int), CAST(a.FAR_BUDG_NAME AS nvarchar(60)), CAST(a.FAR_BUDG_STATUS AS nvarchar(2)), CAST(ROUND(COALESCE(a.FAR_BUDG_AMOUNT, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(a.FAR_BUDG_EXPEND, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(a.FAR_BUDG_ENCUMB, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(a.FAR_BUDG_BALANCE, 0) * 100, 0) AS bigint) FROM FAR.Account a JOIN FAR.Chart_Of_Accounts c ON c.FAR_Budg_ID = a.FAR_BUDG_ID WHERE a.FAR_BUDG_Fiscal_Year_ID >= (YEAR(GETDATE()) + CASE WHEN MONTH(GETDATE()) >= 7 THEN 1 ELSE 0 END) % 100 - 2 ORDER BY c.COA_id";

    pub const ACCOUNTS_R: &str = "SELECT TOP 100000 CAST(c.COA_id AS int), CAST(a.FAR_Rev_Fiscal_Year_ID AS int), CAST(a.FAR_Rev_FUND_ID AS int), CAST(a.FAR_Rev_FY_FLAG_ID AS int), CAST(a.FAR_Rev_PROG_ID AS int), CAST(a.FAR_Rev_SRCE_ID AS int), CAST(a.FAR_Rev_OBJC_ID AS int), CAST(a.FAR_Rev_FAC_BLDG_ID AS int), CAST(a.FAR_Rev_ADDITIONAL_ID AS int), CAST(a.FAR_REV_NAME AS nvarchar(60)), CAST(a.FAR_REV_STATUS AS nvarchar(2)), CAST(ROUND(COALESCE(a.FAR_REV_Amount, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(a.FAR_REV_EXPEND, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(a.FAR_REV_DISBURS, 0) * 100, 0) AS bigint), CAST(0 AS bigint) FROM FAR.AccountR a JOIN FAR.Chart_Of_Accounts c ON c.FAR_Rev_ID = a.FAR_REV_id WHERE a.FAR_Rev_Fiscal_Year_ID >= (YEAR(GETDATE()) + CASE WHEN MONTH(GETDATE()) >= 7 THEN 1 ELSE 0 END) % 100 - 2 ORDER BY c.COA_id";

    /// For balance sheet accounts the first amount is the running balance; total debits and
    /// credits are already in it.
    pub const ACCOUNTS_G: &str = "SELECT TOP 100000 CAST(c.COA_id AS int), CAST(a.FAR_GL_Fiscal_Year_ID AS int), CAST(a.FAR_GL_FUND_ID AS int), CAST(a.FAR_GL_FY_FLAG_ID AS int), CAST(a.FAR_GL_PROG_ID AS int), CAST(a.FAR_BLNC_SHEET_ID AS int), CAST(a.FAR_GL_OBJC_ID AS int), CAST(a.FAR_GL_FAC_BLDG_ID AS int), CAST(a.FAR_GL_ADDITIONAL_ID AS int), CAST(a.FAR_GL_NAME AS nvarchar(60)), CAST(a.FAR_GL_STATUS AS nvarchar(2)), CAST(ROUND(COALESCE(a.FAR_GL_ADJ_BALANCE, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(a.FAR_GL_TOT_DEBIT, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(a.FAR_GL_TOT_CREDIT, 0) * 100, 0) AS bigint), CAST(0 AS bigint) FROM FAR.AccountG a JOIN FAR.Chart_Of_Accounts c ON c.FAR_GL_ID = a.FAR_GL_id WHERE a.FAR_GL_Fiscal_Year_ID >= (YEAR(GETDATE()) + CASE WHEN MONTH(GETDATE()) >= 7 THEN 1 ELSE 0 END) % 100 - 2 ORDER BY c.COA_id";

    pub const ORDERS: &str = "SELECT TOP 20000 CAST(PO_Number_ID AS int), CAST(COALESCE(PO_Status, -1) AS int), CAST(COALESCE(PO_Vendor_ID, 0) AS int), COALESCE(CONVERT(nvarchar(10), PO_Date, 23), ''), CAST(PO_Description AS nvarchar(60)), CAST(ROUND(COALESCE(PO_Amount, 0) * 100, 0) AS bigint) FROM FAR.Purchase_Order WHERE PO_Status = 1 OR PO_Date >= DATEADD(month, -24, GETDATE()) ORDER BY PO_Number_ID DESC";

    /// How many orders PCGenesis holds under each status, and the newest year among them.
    /// Counts only: it tells an office with no purchase orders from a read that missed them.
    pub const ORDER_COUNTS: &str = "SELECT TOP 50 CAST(COALESCE(PO_Status, -1) AS int), CAST(COUNT(*) AS int), CAST(COALESCE(MAX(YEAR(PO_Date)), 0) AS int) FROM FAR.Purchase_Order GROUP BY PO_Status ORDER BY PO_Status";

    pub const ORDER_LINES: &str = "SELECT TOP 100000 CAST(d.PO_Number_ID AS int), CAST(d.PO_Line AS int), CAST(d.COA_ID AS int), CAST(ROUND(COALESCE(d.PO_Distribution_Amount, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(d.PO_Liquid_Amount, 0) * 100, 0) AS bigint) FROM FAR.Purchase_Order_Distribution d JOIN FAR.Purchase_Order p ON p.PO_Number_ID = d.PO_Number_ID WHERE p.PO_Status = 1 OR p.PO_Date >= DATEADD(month, -24, GETDATE()) ORDER BY d.PO_Number_ID DESC, d.PO_Line";

    pub const CLAIMS: &str = "SELECT TOP 60000 CAST(e.Expense_ID AS int), CAST(e.Expense_Vendor_ID AS int), CAST(e.Expense_Sequence AS int), CAST(COALESCE(e.Expense_Status_ID, -1) AS int), CAST(e.Expense_Vend_Ref AS nvarchar(50)), CAST(e.Expense_Description AS nvarchar(60)), COALESCE(CONVERT(nvarchar(10), e.Expense_DATE, 23), ''), CAST(ROUND(COALESCE(e.Expense_Amount, 0) * 100, 0) AS bigint), CAST(COALESCE(e.Expense_PO_Number, 0) AS int), CAST(COALESCE(e.Expense_Pay_Check_1, 0) AS int), CAST(b.bank_file_code AS nvarchar(10)), CAST(ROUND(COALESCE(e.Expense_Pay_Amount_1, 0) * 100, 0) AS bigint), COALESCE(CONVERT(nvarchar(10), e.Expense_Pay_DATE_1, 23), '') FROM FAR.Expense e LEFT JOIN FAR.Bank_File b ON b.bank_file_ID = e.Expense_Check_Bank_File_ID WHERE e.Expense_Status_ID IN (0, 1, 2) OR e.Expense_DATE >= DATEADD(month, -24, GETDATE()) ORDER BY e.Expense_ID DESC";

    pub const CLAIM_LINES: &str = "SELECT TOP 200000 CAST(d.Expense_ID AS int), CAST(COALESCE(d.Expense_Line_Number, 0) AS int), CAST(d.COA_ID AS int), CAST(ROUND(COALESCE(d.Exp_Distribution_Amount, 0) * 100, 0) AS bigint) FROM FAR.Expense_Distribution d JOIN FAR.Expense e ON e.Expense_ID = d.Expense_ID WHERE e.Expense_Status_ID IN (0, 1, 2) OR e.Expense_DATE >= DATEADD(month, -24, GETDATE()) ORDER BY d.Expense_ID DESC, d.Expense_Line_Number";

    pub const CHECKS: &str = "SELECT TOP 60000 CAST(b.bank_file_code AS nvarchar(10)), CAST(COALESCE(k.Vendor_Check_Control_Number, 0) AS int), CAST(k.Vendor_Check_Control_Status AS nvarchar(2)), COALESCE(CONVERT(nvarchar(10), k.Vendor_Check_Control_Date, 23), ''), CAST(COALESCE(k.Vendor_Check_Control_Vendor_ID, 0) AS int), CAST(ROUND(COALESCE(k.Vendor_Check_Control_Amount, 0) * 100, 0) AS bigint), COALESCE(CONVERT(nvarchar(10), k.Vendor_Check_Control_Date_Cancelled, 23), ''), COALESCE(CONVERT(nvarchar(10), k.Vendor_Check_Control_DATE_Voided, 23), '') FROM FAR.Vendor_Check_Control k LEFT JOIN FAR.Bank_File b ON b.bank_file_ID = k.Vendor_Check_Control_Bank_File_ID WHERE k.Vendor_Check_Control_Date >= DATEADD(month, -24, GETDATE()) ORDER BY k.Vendor_Check_Control_Date DESC, k.Vendor_Check_Control_Number DESC";

    /// The control row (number 999999, which only holds the last number used) is left out.
    pub const WIRES: &str = "SELECT TOP 20000 CAST(b.bank_file_code AS nvarchar(10)), CAST(COALESCE(w.Wire_Transfer_Bank_Transfer_Number, 0) AS int), CAST(w.Wire_Transfer_Status AS nvarchar(2)), COALESCE(CONVERT(nvarchar(10), w.Wire_Transfer_Date, 23), ''), CAST(COALESCE(w.Wire_Transfer_Vendor_ID, 0) AS int), CAST(ROUND(COALESCE(w.Wire_Transfer_Amount, 0) * 100, 0) AS bigint), COALESCE(CONVERT(nvarchar(10), w.Wire_Transfer_Cancelled_Date, 23), ''), COALESCE(CONVERT(nvarchar(10), w.Wire_Transfer_Voided_Date, 23), '') FROM FAR.Wire_Transfer w LEFT JOIN FAR.Bank_File b ON b.bank_file_ID = w.Wire_Transfer_Bank_File_ID WHERE w.Wire_Transfer_Bank_Transfer_Number < 999999 AND w.Wire_Transfer_Date >= DATEADD(month, -24, GETDATE()) ORDER BY w.Wire_Transfer_Date DESC, w.Wire_Transfer_Bank_Transfer_Number DESC";

    pub const JOURNALS: &str = "SELECT TOP 5000 CAST(JE_ID AS int), COALESCE(CONVERT(nvarchar(10), JE_Date, 23), ''), CAST(JE_Reason AS nvarchar(40)) FROM FAR.Journal_Entry WHERE JE_Date >= DATEADD(month, -24, GETDATE()) ORDER BY JE_Date DESC, JE_ID DESC";

    pub const JOURNAL_LINES: &str = "SELECT TOP 100000 CAST(d.JE_ID AS int), CAST(d.JEDetail_Sequence AS int), CAST(d.COA_ID AS int), CAST(ROUND(COALESCE(d.JEDetail_Amount, 0) * 100, 0) AS bigint), CAST(d.JEDetail_DB_CR AS nvarchar(2)), CAST(d.JEDetail_TYPE AS nvarchar(2)) FROM FAR.Journal_Entry_Detail d JOIN FAR.Journal_Entry j ON j.JE_ID = d.JE_ID WHERE j.JE_Date >= DATEADD(month, -24, GETDATE()) ORDER BY d.JE_ID DESC, d.JEDetail_Sequence";

    /// Who money comes from. Name and status only: no address, contact or phone.
    pub const PAYERS: &str = "SELECT TOP 50000 CAST(SRCE_KEY AS int), CAST(SRCE_NAME AS nvarchar(60)), CAST(SRCE_STAT AS nvarchar(2)) FROM FAR.Revenue_Source ORDER BY SRCE_KEY";

    /// The receipt's own number is its id. Its source and receivable are joined by their
    /// internal ids (the foreign keys listed in REV0350).
    pub const RECEIPTS: &str = "SELECT TOP 60000 CAST(r.Receipt_ID AS int), COALESCE(CONVERT(nvarchar(10), r.Receipt_Date, 23), ''), COALESCE(CONVERT(nvarchar(10), r.Receipt_Deposit_Date, 23), ''), CAST(ROUND(COALESCE(r.Receipt_Amount, 0) * 100, 0) AS bigint), CAST(COALESCE(s.SRCE_KEY, 0) AS int), CAST(r.Receipt_REF AS nvarchar(20)), CAST(r.Receipt_Description AS nvarchar(40)), CAST(b.bank_file_code AS nvarchar(10)), CAST(r.Receipt_Status AS nvarchar(2)), CAST(COALESCE(r.Receipt_Rcv_ID, 0) AS int), COALESCE(CONVERT(nvarchar(10), r.Receipt_Cancel_Date, 23), '') FROM FAR.Receipt r LEFT JOIN FAR.Revenue_Source s ON s.Revenue_Source_ID = r.Receipt_Revenue_Source_ID LEFT JOIN FAR.Bank_File b ON b.bank_file_ID = r.Receipt_Bank_File_ID WHERE r.Receipt_Date >= DATEADD(month, -24, GETDATE()) ORDER BY r.Receipt_Date DESC, r.Receipt_ID DESC";

    pub const RECEIPT_LINES: &str = "SELECT TOP 200000 CAST(d.Receipt_ID AS int), CAST(COALESCE(d.Receipt_Line_Number, 0) AS int), CAST(d.COA_ID AS int), CAST(ROUND(COALESCE(d.Receipt_Detail_Amount, 0) * 100, 0) AS bigint) FROM FAR.Receipt_Detail d JOIN FAR.Receipt r ON r.Receipt_ID = d.Receipt_ID WHERE r.Receipt_Date >= DATEADD(month, -24, GETDATE()) ORDER BY d.Receipt_ID DESC, d.Receipt_Line_Number";

    /// Billed and received come from the lines, never from the header amount, which the
    /// programs change in ways the recovered source does not fully show.
    pub const RECEIVABLES: &str = "SELECT TOP 20000 CAST(v.Rcv_id AS int), CAST(COALESCE(s.SRCE_KEY, 0) AS int), CAST(COALESCE(v.Receivable_Source_Sequence, 0) AS int), CAST(COALESCE(v.Receivable_Status, -1) AS int), CAST(v.Receivable_Description AS nvarchar(40)), COALESCE(CONVERT(nvarchar(10), v.Receivable_Open_Date, 23), ''), COALESCE(CONVERT(nvarchar(10), v.Receivable_Close_Date, 23), '') FROM FAR.Receivable v LEFT JOIN FAR.Revenue_Source s ON s.Revenue_Source_ID = v.Receivable_Revenue_Source_ID WHERE v.Receivable_Status = 0 OR v.Receivable_Open_Date >= DATEADD(month, -24, GETDATE()) ORDER BY v.Rcv_id DESC";

    pub const RECEIVABLE_LINES: &str = "SELECT TOP 200000 CAST(d.Rcv_id AS int), CAST(COALESCE(d.Rcv_Line, 0) AS int), CAST(d.COA_ID AS int), CAST(ROUND(COALESCE(d.Receivable_Distribution_Amount, 0) * 100, 0) AS bigint), CAST(ROUND(COALESCE(d.Receivable_Distribution_Received_to_date, 0) * 100, 0) AS bigint) FROM FAR.Receivable_Distribution d JOIN FAR.Receivable v ON v.Rcv_id = d.Rcv_id WHERE v.Receivable_Status = 0 OR v.Receivable_Open_Date >= DATEADD(month, -24, GETDATE()) ORDER BY d.Rcv_id DESC, d.Rcv_Line";

    pub const FUNDS: &str = "SELECT TOP 20000 CAST(FAR_FUND_ID AS int), CAST(FAR_FUND_Name AS nvarchar(100)) FROM FAR.Name_02_Fund ORDER BY FAR_FUND_ID";
    pub const PROGRAMS: &str = "SELECT TOP 20000 CAST(FAR_Program_ID AS int), CAST(FAR_Program_Name AS nvarchar(100)) FROM FAR.Name_04_Program ORDER BY FAR_Program_ID";
    pub const FUNCTIONS: &str = "SELECT TOP 20000 CAST(FAR_Function_ID AS int), CAST(FAR_Function_Name AS nvarchar(100)) FROM FAR.Name_05_Function ORDER BY FAR_Function_ID";
    pub const OBJECTS: &str = "SELECT TOP 20000 CAST(FAR_Object_ID AS int), CAST(FAR_Object_Name AS nvarchar(100)) FROM FAR.Name_06_Object ORDER BY FAR_Object_ID";
    pub const FACILITIES: &str = "SELECT TOP 20000 CAST(FAR_FAC_BLDG_ID AS int), CAST(FAR_FAC_BLDG_Name AS nvarchar(100)) FROM FAR.Name_07_Fac_Bldg ORDER BY FAR_FAC_BLDG_ID";
    pub const SOURCES: &str = "SELECT TOP 20000 CAST(FAR_Rev_Srce_ID AS int), CAST(FAR_Rev_Srce_Name AS nvarchar(100)) FROM FAR.Name_09_Rev_Srce ORDER BY FAR_Rev_Srce_ID";
    pub const BALANCE_NAMES: &str = "SELECT TOP 20000 CAST(FAR_BLNC_SHEET_ID AS int), CAST(FAR_BLNC_SHEET_Name AS nvarchar(100)) FROM FAR.Name_10_BLNC_SHEET ORDER BY FAR_BLNC_SHEET_ID";

    pub const QUERIES: [&str; 25] = [
        VENDORS, ACCOUNTS_E, ACCOUNTS_R, ACCOUNTS_G, ORDERS, ORDER_LINES, CLAIMS, CLAIM_LINES, CHECKS, WIRES, JOURNALS, JOURNAL_LINES, FUNDS, PROGRAMS, FUNCTIONS, OBJECTS, FACILITIES, SOURCES,
        BALANCE_NAMES, PAYERS, RECEIPTS, RECEIPT_LINES, RECEIVABLES, RECEIVABLE_LINES, ORDER_COUNTS,
    ];
}

/// The columns each read depends on. A read only runs when every one of them is really there,
/// so a layout that differs from this one empties one list and leaves the rest working.
mod needs {
    pub const VENDORS: &[(&str, &[&str])] = &[("Vendor", &["Vendor_ID", "Vendor_Name", "Vendor_City_State", "Vendor_phone", "Vendor_1099", "Vendor_Stat"])];
    pub const COA: (&str, &[&str]) = ("Chart_Of_Accounts", &["COA_id", "FAR_Budg_ID", "FAR_GL_ID", "FAR_Rev_ID"]);
    pub const ACCOUNTS_E: &[(&str, &[&str])] = &[
        COA,
        (
            "Account",
            &[
                "FAR_BUDG_ID", "FAR_BUDG_Fiscal_Year_ID", "FAR_BUDG_FUND_ID", "FAR_BUDG_FY_FLAG_ID", "FAR_BUDG_PROG_ID", "FAR_BUDG_FUNC_ID", "FAR_BUDG_OBJC_ID", "FAR_BUDG_FAC_BLDG_ID",
                "FAR_BUDG_ADDITIONAL_ID", "FAR_BUDG_NAME", "FAR_BUDG_STATUS", "FAR_BUDG_AMOUNT", "FAR_BUDG_EXPEND", "FAR_BUDG_ENCUMB", "FAR_BUDG_BALANCE",
            ],
        ),
    ];
    pub const ACCOUNTS_R: &[(&str, &[&str])] = &[
        COA,
        (
            "AccountR",
            &[
                "FAR_REV_id", "FAR_Rev_Fiscal_Year_ID", "FAR_Rev_FUND_ID", "FAR_Rev_FY_FLAG_ID", "FAR_Rev_PROG_ID", "FAR_Rev_SRCE_ID", "FAR_Rev_OBJC_ID", "FAR_Rev_FAC_BLDG_ID",
                "FAR_Rev_ADDITIONAL_ID", "FAR_REV_NAME", "FAR_REV_STATUS", "FAR_REV_Amount", "FAR_REV_EXPEND", "FAR_REV_DISBURS",
            ],
        ),
    ];
    pub const ACCOUNTS_G: &[(&str, &[&str])] = &[
        COA,
        (
            "AccountG",
            &[
                "FAR_GL_id", "FAR_GL_Fiscal_Year_ID", "FAR_GL_FUND_ID", "FAR_GL_FY_FLAG_ID", "FAR_GL_PROG_ID", "FAR_BLNC_SHEET_ID", "FAR_GL_OBJC_ID", "FAR_GL_FAC_BLDG_ID", "FAR_GL_ADDITIONAL_ID",
                "FAR_GL_NAME", "FAR_GL_STATUS", "FAR_GL_ADJ_BALANCE", "FAR_GL_TOT_DEBIT", "FAR_GL_TOT_CREDIT",
            ],
        ),
    ];
    pub const ORDERS: &[(&str, &[&str])] = &[
        ("Purchase_Order", &["PO_Number_ID", "PO_Status", "PO_Vendor_ID", "PO_Date", "PO_Description", "PO_Amount"]),
        ("Purchase_Order_Distribution", &["PO_Number_ID", "PO_Line", "COA_ID", "PO_Distribution_Amount", "PO_Liquid_Amount"]),
    ];
    pub const BANK: (&str, &[&str]) = ("Bank_File", &["bank_file_ID", "bank_file_code"]);
    pub const CLAIMS: &[(&str, &[&str])] = &[
        BANK,
        (
            "Expense",
            &[
                "Expense_ID", "Expense_Vendor_ID", "Expense_Sequence", "Expense_Status_ID", "Expense_Vend_Ref", "Expense_Description", "Expense_DATE", "Expense_Amount", "Expense_PO_Number",
                "Expense_Pay_Check_1", "Expense_Check_Bank_File_ID", "Expense_Pay_Amount_1", "Expense_Pay_DATE_1",
            ],
        ),
        ("Expense_Distribution", &["Expense_ID", "Expense_Line_Number", "COA_ID", "Exp_Distribution_Amount"]),
    ];
    pub const CHECKS: &[(&str, &[&str])] = &[
        BANK,
        (
            "Vendor_Check_Control",
            &[
                "Vendor_Check_Control_Bank_File_ID", "Vendor_Check_Control_Number", "Vendor_Check_Control_Status", "Vendor_Check_Control_Date", "Vendor_Check_Control_Vendor_ID",
                "Vendor_Check_Control_Amount", "Vendor_Check_Control_Date_Cancelled", "Vendor_Check_Control_DATE_Voided",
            ],
        ),
    ];
    pub const WIRES: &[(&str, &[&str])] = &[
        BANK,
        (
            "Wire_Transfer",
            &[
                "Wire_Transfer_Bank_File_ID", "Wire_Transfer_Bank_Transfer_Number", "Wire_Transfer_Status", "Wire_Transfer_Date", "Wire_Transfer_Vendor_ID", "Wire_Transfer_Amount",
                "Wire_Transfer_Cancelled_Date", "Wire_Transfer_Voided_Date",
            ],
        ),
    ];
    pub const JOURNALS: &[(&str, &[&str])] = &[
        ("Journal_Entry", &["JE_ID", "JE_Date", "JE_Reason"]),
        ("Journal_Entry_Detail", &["JE_ID", "JEDetail_Sequence", "COA_ID", "JEDetail_Amount", "JEDetail_DB_CR", "JEDetail_TYPE"]),
    ];
    pub const PAYERS: (&str, &[&str]) = ("Revenue_Source", &["Revenue_Source_ID", "SRCE_KEY", "SRCE_NAME", "SRCE_STAT"]);
    pub const RECEIPTS: &[(&str, &[&str])] = &[
        BANK,
        PAYERS,
        (
            "Receipt",
            &[
                "Receipt_ID", "Receipt_Date", "Receipt_Deposit_Date", "Receipt_Amount", "Receipt_Revenue_Source_ID", "Receipt_REF", "Receipt_Description", "Receipt_Bank_File_ID", "Receipt_Status",
                "Receipt_Rcv_ID", "Receipt_Cancel_Date",
            ],
        ),
        ("Receipt_Detail", &["Receipt_ID", "Receipt_Line_Number", "COA_ID", "Receipt_Detail_Amount"]),
    ];
    pub const RECEIVABLES: &[(&str, &[&str])] = &[
        PAYERS,
        ("Receivable", &["Rcv_id", "Receivable_Revenue_Source_ID", "Receivable_Source_Sequence", "Receivable_Status", "Receivable_Description", "Receivable_Open_Date", "Receivable_Close_Date"]),
        ("Receivable_Distribution", &["Rcv_id", "Rcv_Line", "COA_ID", "Receivable_Distribution_Amount", "Receivable_Distribution_Received_to_date"]),
    ];
    pub const NAMES: &[(&str, &[&str])] = &[
        ("Name_02_Fund", &["FAR_FUND_ID", "FAR_FUND_Name"]),
        ("Name_04_Program", &["FAR_Program_ID", "FAR_Program_Name"]),
        ("Name_05_Function", &["FAR_Function_ID", "FAR_Function_Name"]),
        ("Name_06_Object", &["FAR_Object_ID", "FAR_Object_Name"]),
        ("Name_07_Fac_Bldg", &["FAR_FAC_BLDG_ID", "FAR_FAC_BLDG_Name"]),
        ("Name_09_Rev_Srce", &["FAR_Rev_Srce_ID", "FAR_Rev_Srce_Name"]),
        ("Name_10_BLNC_SHEET", &["FAR_BLNC_SHEET_ID", "FAR_BLNC_SHEET_Name"]),
    ];
}

/// How one kind of record came through. Counts and code values only: no names, no amounts.
#[derive(Clone, Debug, Serialize)]
pub struct Kind {
    pub key: &'static str,
    pub label: &'static str,
    /// "ok", "failed" or "skipped".
    pub state: &'static str,
    pub rows: usize,
    /// The read stopped at its row limit, so older records may be missing.
    pub capped: bool,
    pub detail: String,
    pub seconds: f32,
    /// How often each code value appeared, for the codes whose meaning matters.
    pub codes: Vec<Tally>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Tally {
    pub field: &'static str,
    pub values: Vec<(String, usize)>,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Summary {
    pub kinds: Vec<Kind>,
    /// Things that did not fit what Genie expected, in plain words.
    pub notes: Vec<String>,
}

impl Summary {
    pub fn loaded_anything(&self) -> bool {
        self.kinds.iter().any(|k| k.state == "ok" && k.rows > 0)
    }

    /// Plain text for the report file. Holds counts and code values, never names or amounts.
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        let mut line = |text: String| {
            out.push_str(&text);
            out.push_str("\r\n");
        };
        line("WHAT WAS LOADED (counts and code values only; no names, no amounts)".into());
        for kind in &self.kinds {
            line(format!("  [{}] {}: {} rows in {:.1}s{}. {}", kind.state, kind.label, kind.rows, kind.seconds, if kind.capped { ", STOPPED AT ROW LIMIT" } else { "" }, kind.detail));
            for tally in &kind.codes {
                let values: Vec<String> = tally.values.iter().map(|(value, count)| format!("'{value}' x{count}")).collect();
                line(format!("      {}: {}", tally.field, values.join(", ")));
            }
        }
        if !self.notes.is_empty() {
            line(String::new());
            line("NOTES".into());
            for note in &self.notes {
                line(format!("  {note}"));
            }
        }
        out
    }
}

/// Signs in, checks the layout, and reads the district's finance records. Blocks until done.
/// Returns the connection report, the records (when at least the layout could be read) and a
/// summary of what came through.
pub fn load(target: Target, auth: Auth) -> (Report, Option<Dataset>, Summary) {
    if let Err(message) = target.validate() {
        let mut report = Report::new(target);
        report.stage("browser", "Ask the server how to connect", "failed", message);
        return (report, None, Summary::default());
    }
    let fallback = target.clone();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        let out = runtime.block_on(run(target, auth));
        runtime.shutdown_background();
        out
    })
    .join()
    .unwrap_or_else(|_| {
        let mut report = Report::new(fallback);
        report.stage("browser", "Ask the server how to connect", "failed", "The load stopped unexpectedly.");
        (report, None, Summary::default())
    })
}

async fn run(target: Target, auth: Auth) -> (Report, Option<Dataset>, Summary) {
    let mut report = Report::new(target.clone());
    let Some(mut client) = live::open(&target, auth, &mut report).await else {
        return (report, None, Summary::default());
    };
    live::survey(&mut client, &mut report).await;
    let mut summary = Summary::default();
    let data = read_all(&mut client, &report, &mut summary).await;
    let _ = client.close().await;
    (report, Some(data), summary)
}

fn ready(columns: &[Column], wanted: &[(&str, &[&str])]) -> Result<(), String> {
    for (table, names) in wanted {
        if !live::has_columns(columns, table, names) {
            return Err(format!("FAR.{table} does not have the columns Genie expected, so it was not read."));
        }
    }
    Ok(())
}

/// Runs one read with a time limit. `None` means it did not come back; the reason is noted.
async fn fetch(client: &mut Connection, statement: &'static str, problems: &mut Vec<String>) -> Option<Vec<Row>> {
    debug_assert!(sql::QUERIES.contains(&statement));
    match timeout(Duration::from_secs(120), live::rows(client, statement)).await {
        Ok(Ok(found)) => Some(found),
        Ok(Err(error)) => {
            problems.push(format!("The server said: {error}"));
            None
        }
        Err(_) => {
            problems.push("The server did not answer within two minutes.".to_string());
            None
        }
    }
}

fn int(row: &Row, index: usize) -> i32 {
    live::number(row, index)
}

fn cents(row: &Row, index: usize) -> Cents {
    row.try_get::<i64, _>(index).ok().flatten().unwrap_or(0)
}

fn text(row: &Row, index: usize) -> String {
    live::text(row, index)
}

/// A date as text, or nothing when it is a placeholder (PCGenesis's files came from COBOL, where
/// "no date" is often stored as a very old date and not left empty).
fn date(row: &Row, index: usize) -> String {
    let found = text(row, index);
    match found.get(0..4).and_then(|year| year.parse::<u32>().ok()) {
        Some(year) if year >= 1950 => found,
        _ => String::new(),
    }
}

fn placeholder(row: &Row, index: usize) -> bool {
    !text(row, index).is_empty() && date(row, index).is_empty()
}

/// Notes when a read of lines failed or stopped at its limit, since the records then show with
/// lines missing.
fn check_lines(lines: &Option<Vec<Row>>, statement: &str, what: &str, kind: &mut Kind, notes: &mut Vec<String>) {
    match lines {
        None => notes.push(format!("The {what} could not be read, so those records show without their accounts.")),
        Some(found) if found.len() >= limit_of(statement) => {
            kind.capped = true;
            notes.push(format!("The {what} stopped at the row limit, so some older records show without their accounts."));
        }
        Some(_) => {}
    }
}

/// What PCGenesis's status letter on a check or wire transfer means.
#[derive(Debug, PartialEq, Eq)]
enum Payment {
    NotIssued,
    Issued,
    Cleared,
    Voided,
}

fn payment_status(letter: &str) -> Option<Payment> {
    match letter.trim().to_ascii_uppercase().as_str() {
        "" => Some(Payment::NotIssued),
        // Issued by computer, by journal entry, by hand, or (wire transfers) sent.
        "I" | "J" | "M" | "T" => Some(Payment::Issued),
        // "Cancelled by bank": the bank has paid it.
        "C" => Some(Payment::Cleared),
        "V" => Some(Payment::Voided),
        _ => None,
    }
}

fn tally(field: &'static str, values: impl Iterator<Item = String>) -> Tally {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for value in values {
        *counts.entry(value).or_default() += 1;
    }
    let mut values: Vec<(String, usize)> = counts.into_iter().collect();
    values.sort_by(|a, b| b.1.cmp(&a.1));
    values.truncate(15);
    Tally { field, values }
}

/// Real names live as long as the program, like the sample's built-in ones.
fn keep(name: String) -> &'static str {
    Box::leak(name.into_boxed_str())
}

fn limit_of(statement: &str) -> usize {
    statement.strip_prefix("SELECT TOP ").and_then(|rest| rest.split(' ').next()).and_then(|n| n.parse().ok()).unwrap_or(usize::MAX)
}

/// The account a record is shown under when it is split across several: the largest line.
/// Ties each receipt to its receivable. PCGenesis itself finds the receivable by the receipt's
/// source and a sequence number (REV0350), while the table's column is named for the receivable's
/// internal id, so the column could hold either. A real link always shares the receipt's source,
/// so both readings are tried across the whole load and the one that fits more receipts is used.
/// A receipt that fits neither keeps no link (0), which is normal when its receivable is older
/// than what was read. Returns (fit by internal id, fit by sequence, whether sequence was used).
fn link_receipts(receipts: &mut [Receipt], receivables: &[Receivable]) -> (usize, usize, bool) {
    let by_id: HashMap<i32, &Receivable> = receivables.iter().map(|v| (v.id, v)).collect();
    let by_sequence: HashMap<(u32, u32), i32> = receivables.iter().map(|v| ((v.payer_id, v.sequence), v.id)).collect();
    let as_id = |r: &Receipt| r.receivable.and_then(|raw| by_id.get(&raw).filter(|v| v.payer_id == r.payer_id).map(|v| v.id));
    let as_sequence = |r: &Receipt| r.receivable.and_then(|raw| by_sequence.get(&(r.payer_id, raw.max(0) as u32)).copied());
    let ids = receipts.iter().filter(|r| as_id(r).is_some()).count();
    let sequences = receipts.iter().filter(|r| as_sequence(r).is_some()).count();
    let use_sequence = sequences > ids;
    for r in receipts.iter_mut() {
        if r.receivable.is_some() {
            r.receivable = Some(if use_sequence { as_sequence(r) } else { as_id(r) }.unwrap_or(0));
        }
    }
    (ids, sequences, use_sequence)
}

fn main_account(lines: &[(i32, Cents)]) -> String {
    lines.iter().max_by_key(|(_, amount)| amount.abs()).map(|(coa, _)| account_id(*coa)).unwrap_or_default()
}

pub fn account_id(coa: i32) -> String {
    format!("A{coa}")
}

fn phone(number: i64) -> String {
    let digits = number.to_string();
    match digits.len() {
        10 => format!("({}) {}-{}", &digits[0..3], &digits[3..6], &digits[6..]),
        7 => format!("{}-{}", &digits[0..3], &digits[3..]),
        _ if number <= 0 => String::new(),
        _ => digits,
    }
}

/// Splits PCGenesis's combined "city, state" field into the city for display.
fn city_of(city_state: &str) -> String {
    city_state.trim().trim_end_matches(',').to_string()
}

async fn read_all(client: &mut Connection, report: &Report, summary: &mut Summary) -> Dataset {
    let columns = &report.columns;
    let today = live::utc_now();
    let year: u32 = today.get(0..4).and_then(|y| y.parse().ok()).unwrap_or(2026);
    let month: u32 = today.get(5..7).and_then(|m| m.parse().ok()).unwrap_or(1);

    let mut data = Dataset {
        is_sample: false,
        district: report.district.as_ref().map(|d| d.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "PCGenesis".to_string()),
        fiscal_year: crate::journal::fiscal_year_of(year, month),
        accounts: Vec::new(),
        vendors: Vec::new(),
        purchase_orders: Vec::new(),
        claims: Vec::new(),
        checks: Vec::new(),
        journal_entries: Vec::new(),
        payers: Vec::new(),
        receipts: Vec::new(),
        receivables: Vec::new(),
        banks: report.banks.iter().map(|b| Bank { code: b.code.clone(), name: b.name.clone() }).collect(),
        funds: BTreeMap::new(),
        programs: BTreeMap::new(),
        functions: BTreeMap::new(),
        objects: BTreeMap::new(),
        facilities: BTreeMap::new(),
        sources: BTreeMap::new(),
        balance_accounts: BTreeMap::new(),
    };

    // Vendors.
    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "vendors", label: "Vendors", state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    match ready(columns, needs::VENDORS) {
        Err(why) => kind.detail = why,
        Ok(()) => match fetch(client, sql::VENDORS, &mut problems).await {
            None => kind.state = "failed",
            Some(found) => {
                kind.state = "ok";
                kind.capped = found.len() >= limit_of(sql::VENDORS);
                kind.codes.push(tally("Vendor_Stat", found.iter().map(|r| text(r, 5))));
                kind.codes.push(tally("Vendor_1099", found.iter().map(|r| text(r, 4))));
                data.vendors = found
                    .iter()
                    .map(|r| Vendor {
                        id: int(r, 0).max(0) as u32,
                        name: text(r, 1),
                        city: city_of(&text(r, 2)),
                        phone: phone(r.try_get::<i64, _>(3).ok().flatten().unwrap_or(0)),
                        gets_1099: text(r, 4).eq_ignore_ascii_case("Y"),
                        inactive: text(r, 5).eq_ignore_ascii_case("I"),
                    })
                    .collect();
                kind.rows = data.vendors.len();
                kind.detail = "Tax numbers and bank details were not read.".to_string();
            }
        },
    }
    finish(summary, kind, problems, started);

    // Accounts, one read per kind.
    for (key, label, wanted, statement, account_kind) in [
        ("accounts_e", "Budget accounts", needs::ACCOUNTS_E, sql::ACCOUNTS_E, AccountKind::Expense),
        ("accounts_r", "Revenue accounts", needs::ACCOUNTS_R, sql::ACCOUNTS_R, AccountKind::Revenue),
        ("accounts_g", "Balance sheet accounts", needs::ACCOUNTS_G, sql::ACCOUNTS_G, AccountKind::Balance),
    ] {
        let started = Instant::now();
        let mut problems = Vec::new();
        let mut kind = Kind { key, label, state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
        match ready(columns, wanted) {
            Err(why) => kind.detail = why,
            Ok(()) => match fetch(client, statement, &mut problems).await {
                None => kind.state = "failed",
                Some(found) => {
                    kind.state = "ok";
                    kind.capped = found.len() >= limit_of(statement);
                    kind.rows = found.len();
                    kind.codes.push(tally("status", found.iter().map(|r| text(r, 10))));
                    kind.codes.push(tally("fiscal year", found.iter().map(|r| int(r, 1).to_string())));
                    let mut odd = 0;
                    let mut differs = 0;
                    for r in &found {
                        let fac_bldg = int(r, 7).max(0);
                        let (a, b, c) = (cents(r, 11), cents(r, 12), cents(r, 13));
                        let (budget, actual, encumbered) = match account_kind {
                            AccountKind::Expense => {
                                if cents(r, 14) != a - b - c {
                                    differs += 1;
                                }
                                (a, b, c)
                            }
                            // Received so far, and billed but not yet received.
                            AccountKind::Revenue => (a, c, b - c),
                            // The running balance. Debits and credits are already in it.
                            AccountKind::Balance => (0, a, 0),
                        };
                        if !(0..=99).contains(&int(r, 1)) || !(0..=999).contains(&int(r, 2)) || !(0..=9).contains(&int(r, 3)) || int(r, 4) > 9999 || int(r, 5) > 9999 || fac_bldg > 99999 {
                            odd += 1;
                        }
                        data.accounts.push(Account {
                            id: account_id(int(r, 0)),
                            kind: account_kind,
                            fiscal_year: int(r, 1).clamp(0, 99) as u8,
                            fund: int(r, 2).clamp(0, 999) as u16,
                            fisc: int(r, 3).clamp(0, 9) as u8,
                            program: int(r, 4).clamp(0, 9999) as u16,
                            function: int(r, 5).clamp(0, 9999) as u16,
                            object: int(r, 6).max(0) as u32,
                            facility: (fac_bldg / 10).min(9999) as u16,
                            building: (fac_bldg % 10) as u8,
                            additional: int(r, 8).max(0) as u32,
                            name: text(r, 9),
                            budget,
                            actual,
                            encumbered,
                        });
                    }
                    kind.detail = format!("Fiscal years from {:02} on.", data.fiscal_year.saturating_sub(2));
                    if differs > 0 {
                        summary.notes.push(format!("For {differs} of {} budget accounts, PCGenesis's own balance is not budget less spent less encumbered, so Genie's \"left to spend\" will not match PCGenesis for those.", found.len()));
                    }
                    if odd > 0 {
                        summary.notes.push(format!("{odd} {label} rows had an account piece outside the size PCGenesis prints (for example a fund over 999). Their codes may show wrong."));
                    }
                }
            },
        }
        finish(summary, kind, problems, started);
    }

    // Purchase orders.
    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "orders", label: "Purchase orders", state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    match ready(columns, needs::ORDERS) {
        Err(why) => kind.detail = why,
        Ok(()) => {
            let heads = fetch(client, sql::ORDERS, &mut problems).await;
            let lines = fetch(client, sql::ORDER_LINES, &mut problems).await;
            match heads {
                None => kind.state = "failed",
                Some(found) => {
                    kind.state = "ok";
                    kind.capped = found.len() >= limit_of(sql::ORDERS);
                    kind.codes.push(tally("PO_Status", found.iter().map(|r| int(r, 1).to_string())));
                    if let Some(counts) = fetch(client, sql::ORDER_COUNTS, &mut problems).await {
                        let (codes, newest, note) = order_counts(&counts.iter().map(|r| (int(r, 0), int(r, 1), int(r, 2))).collect::<Vec<_>>(), found.len());
                        kind.codes.push(codes);
                        kind.codes.push(newest);
                        summary.notes.extend(note);
                    }
                    check_lines(&lines, sql::ORDER_LINES, "purchase order lines", &mut kind, &mut summary.notes);
                    let by_order = group_lines(lines.as_deref());
                    let mut liquidated: HashMap<i32, Cents> = HashMap::new();
                    for r in lines.as_deref().unwrap_or_default() {
                        *liquidated.entry(int(r, 0)).or_default() += cents(r, 4);
                    }
                    let unknown = found.iter().filter(|r| !matches!(int(r, 1), 1 | 2 | 9)).count();
                    if unknown > 0 {
                        summary.notes.push(format!("{unknown} purchase order(s) have a status other than 1 (open), 2 (closed) or 9 (cancelled). Genie shows them as closed."));
                    }
                    data.purchase_orders = found
                        .iter()
                        .map(|r| PurchaseOrder {
                            number: int(r, 0).max(0) as u32,
                            vendor_id: int(r, 2).max(0) as u32,
                            account_id: by_order.get(&int(r, 0)).map(|l| main_account(l)).unwrap_or_default(),
                            date: date(r, 3),
                            description: text(r, 4),
                            amount: cents(r, 5),
                            open: int(r, 1) == 1,
                            cancelled: int(r, 1) == 9,
                            liquidated: liquidated.get(&int(r, 0)).copied(),
                        })
                        .collect();
                    kind.rows = data.purchase_orders.len();
                    kind.detail = format!("Open orders, and any dated in the last {MONTHS_BACK} months. Each is shown under its largest account line; what an open order still holds is its amount less PCGenesis's own liquidated amount.");
                }
            }
        }
    }
    finish(summary, kind, problems, started);

    // Claims.
    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "claims", label: "Claims", state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    match ready(columns, needs::CLAIMS) {
        Err(why) => kind.detail = why,
        Ok(()) => {
            let heads = fetch(client, sql::CLAIMS, &mut problems).await;
            let lines = fetch(client, sql::CLAIM_LINES, &mut problems).await;
            match heads {
                None => kind.state = "failed",
                Some(found) => {
                    kind.state = "ok";
                    kind.capped = found.len() >= limit_of(sql::CLAIMS);
                    kind.codes.push(tally("Expense_Status_ID", found.iter().map(|r| int(r, 3).to_string())));
                    check_lines(&lines, sql::CLAIM_LINES, "claim lines", &mut kind, &mut summary.notes);
                    let by_claim = group_lines(lines.as_deref());
                    let unknown = found.iter().filter(|r| ClaimState::from_pcgenesis(int(r, 3)) == ClaimState::Other).count();
                    if unknown > 0 {
                        summary.notes.push(format!("{unknown} claim(s) have a status Genie does not know (not 0 to 7)."));
                    }
                    data.claims = found
                        .iter()
                        .map(|r| {
                            let state = ClaimState::from_pcgenesis(int(r, 3));
                            let check = int(r, 9);
                            Claim {
                                vendor_id: int(r, 1).max(0) as u32,
                                sequence: int(r, 2).max(0) as u32,
                                invoice: text(r, 4),
                                date: date(r, 6),
                                description: text(r, 5),
                                amount: cents(r, 7),
                                account_id: by_claim.get(&int(r, 0)).map(|l| main_account(l)).unwrap_or_default(),
                                po_number: Some(int(r, 8)).filter(|n| *n > 0).map(|n| n as u32),
                                check_number: Some(check).filter(|n| *n > 0 && matches!(state, ClaimState::Paid | ClaimState::PaidByWire)).map(|n| n as u32),
                                check_bank: text(r, 10),
                                state,
                                paid: if cents(r, 11) != 0 { cents(r, 11) } else { cents(r, 7) },
                                paid_on: date(r, 12),
                            }
                        })
                        .collect();
                    kind.rows = data.claims.len();
                    // Beside an empty purchase order list, this says whether claims point at orders anyway.
                    kind.codes.push(tally("has a purchase order number", data.claims.iter().map(|c| c.po_number.is_some().to_string())));
                    let pointing = data.claims.iter().filter(|c| c.po_number.is_some()).count();
                    if pointing > 0 && data.purchase_orders.is_empty() {
                        summary.notes.push(format!("{pointing} claim(s) carry a purchase order number, but no purchase orders were read. The orders may be kept somewhere Genie does not read."));
                    }
                    kind.detail = format!("Unpaid claims, and any dated in the last {MONTHS_BACK} months. Vendor bank details on the claim were not read.");
                }
            }
        }
    }
    finish(summary, kind, problems, started);

    // Checks.
    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "checks", label: "Checks", state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    match ready(columns, needs::CHECKS) {
        Err(why) => kind.detail = why,
        Ok(()) => match fetch(client, sql::CHECKS, &mut problems).await {
            None => kind.state = "failed",
            Some(found) => {
                kind.state = "ok";
                kind.capped = found.len() >= limit_of(sql::CHECKS);
                kind.codes.push(tally("Vendor_Check_Control_Status", found.iter().map(|r| text(r, 2))));
                kind.codes.push(tally("has cancelled date", found.iter().map(|r| (!date(r, 6).is_empty()).to_string())));
                kind.codes.push(tally("has voided date", found.iter().map(|r| (!date(r, 7).is_empty()).to_string())));
                let placeholders = found.iter().filter(|r| placeholder(r, 6) || placeholder(r, 7)).count();
                if placeholders > 0 {
                    summary.notes.push(format!("{placeholders} check(s) had a cancelled or voided date before 1950. Genie treated those as no date."));
                }
                let (mut unissued, mut unknown) = (0, 0);
                for r in &found {
                    let (cleared, voided) = match payment_status(&text(r, 2)) {
                        Some(Payment::NotIssued) => {
                            unissued += 1;
                            continue;
                        }
                        Some(Payment::Issued) => (false, false),
                        Some(Payment::Cleared) => (true, false),
                        Some(Payment::Voided) => (false, true),
                        // A letter the programs do not use: fall back on the dates.
                        None => {
                            unknown += 1;
                            (!date(r, 6).is_empty(), !date(r, 7).is_empty())
                        }
                    };
                    data.checks.push(Check { bank: text(r, 0), number: int(r, 1).max(0) as u32, date: date(r, 3), vendor_id: int(r, 4).max(0) as u32, amount: cents(r, 5), cleared, voided, wire: false });
                }
                if unknown > 0 {
                    summary.notes.push(format!("{unknown} check(s) have a status letter PCGenesis's programs do not use (not I, J, M, V or C). Genie went by their cleared and voided dates."));
                }
                kind.rows = data.checks.len();
                kind.detail = format!("Vendor checks dated in the last {MONTHS_BACK} months, by PCGenesis's own status: I, J and M issued, C cleared by the bank, V voided. {unissued} check number(s) not yet issued were left out.");
            }
        },
    }
    finish(summary, kind, problems, started);

    // Wire transfers. PCGenesis keeps them beside checks, with their own numbers.
    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "wires", label: "Wire transfers", state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    match ready(columns, needs::WIRES) {
        Err(why) => kind.detail = why,
        Ok(()) => match fetch(client, sql::WIRES, &mut problems).await {
            None => kind.state = "failed",
            Some(found) => {
                kind.state = "ok";
                kind.capped = found.len() >= limit_of(sql::WIRES);
                kind.codes.push(tally("Wire_Transfer_Status", found.iter().map(|r| text(r, 2))));
                let before = data.checks.len();
                let mut unknown = 0;
                for r in &found {
                    let (cleared, voided) = match payment_status(&text(r, 2)) {
                        Some(Payment::NotIssued) => continue,
                        Some(Payment::Issued) => (false, false),
                        Some(Payment::Cleared) => (true, false),
                        Some(Payment::Voided) => (false, true),
                        None => {
                            unknown += 1;
                            (!date(r, 6).is_empty(), !date(r, 7).is_empty())
                        }
                    };
                    data.checks.push(Check { bank: text(r, 0), number: int(r, 1).max(0) as u32, date: date(r, 3), vendor_id: int(r, 4).max(0) as u32, amount: cents(r, 5), cleared, voided, wire: true });
                }
                if unknown > 0 {
                    summary.notes.push(format!("{unknown} wire transfer(s) have a status letter PCGenesis's programs do not use (not T, V or C). Genie went by their cleared and voided dates."));
                }
                kind.rows = data.checks.len() - before;
                kind.detail = format!("Wire transfers dated in the last {MONTHS_BACK} months: T issued, C cleared by the bank, V voided. Direct deposits are not listed on their own; a claim paid that way says so.");
            }
        },
    }
    finish(summary, kind, problems, started);

    // Journal entries.
    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "journals", label: "Journal entries", state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    match ready(columns, needs::JOURNALS) {
        Err(why) => kind.detail = why,
        Ok(()) => {
            let heads = fetch(client, sql::JOURNALS, &mut problems).await;
            let lines = fetch(client, sql::JOURNAL_LINES, &mut problems).await;
            match heads {
                None => kind.state = "failed",
                Some(found) => {
                    kind.state = "ok";
                    kind.capped = found.len() >= limit_of(sql::JOURNALS);
                    check_lines(&lines, sql::JOURNAL_LINES, "journal entry lines", &mut kind, &mut summary.notes);
                    let lines = lines.unwrap_or_default();
                    kind.codes.push(tally("JEDetail_DB_CR", lines.iter().map(|r| text(r, 4))));
                    kind.codes.push(tally("JEDetail_TYPE", lines.iter().map(|r| text(r, 5))));
                    let mut by_entry: HashMap<i32, Vec<JournalLine>> = HashMap::new();
                    let mut unclear = 0;
                    for r in &lines {
                        let amount = cents(r, 3);
                        let side = text(r, 4).to_ascii_uppercase();
                        let debit = if side.starts_with('D') {
                            true
                        } else if side.starts_with('C') {
                            false
                        } else {
                            unclear += 1;
                            amount >= 0
                        };
                        let amount = amount.abs();
                        by_entry.entry(int(r, 0)).or_default().push(JournalLine { account_id: account_id(int(r, 2)), debit: if debit { amount } else { 0 }, credit: if debit { 0 } else { amount } });
                    }
                    if unclear > 0 {
                        summary.notes.push(format!("{unclear} journal entry line(s) were marked neither D nor C. Genie guessed the side from the sign of the amount."));
                    }
                    data.journal_entries = found
                        .iter()
                        .map(|r| JournalEntry { voucher: int(r, 0).max(0) as u32, date: date(r, 1), reason: text(r, 2), lines: by_entry.remove(&int(r, 0)).unwrap_or_default() })
                        .collect();
                    kind.rows = data.journal_entries.len();
                    kind.detail = format!("Entries dated in the last {MONTHS_BACK} months, by voucher number.");
                }
            }
        }
    }
    finish(summary, kind, problems, started);

    // Money coming in: who pays, receivables and receipts.
    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "receivables", label: "Receivables", state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    match ready(columns, needs::RECEIVABLES) {
        Err(why) => kind.detail = why,
        Ok(()) => {
            if let Some(found) = fetch(client, sql::PAYERS, &mut problems).await {
                kind.codes.push(tally("SRCE_STAT", found.iter().map(|r| text(r, 2))));
                data.payers = found.iter().map(|r| Payer { id: int(r, 0).max(0) as u32, name: text(r, 1), inactive: text(r, 2).eq_ignore_ascii_case("I") }).collect();
            }
            let heads = fetch(client, sql::RECEIVABLES, &mut problems).await;
            let lines = fetch(client, sql::RECEIVABLE_LINES, &mut problems).await;
            match heads {
                None => kind.state = "failed",
                Some(found) => {
                    kind.state = "ok";
                    kind.capped = found.len() >= limit_of(sql::RECEIVABLES);
                    kind.codes.push(tally("Receivable_Status", found.iter().map(|r| int(r, 3).to_string())));
                    check_lines(&lines, sql::RECEIVABLE_LINES, "receivable lines", &mut kind, &mut summary.notes);
                    let mut by_receivable: HashMap<i32, Vec<ReceivableLine>> = HashMap::new();
                    for r in lines.as_deref().unwrap_or_default() {
                        by_receivable.entry(int(r, 0)).or_default().push(ReceivableLine { account_id: account_id(int(r, 2)), billed: cents(r, 3), received: cents(r, 4) });
                    }
                    let unknown = found.iter().filter(|r| ![0, 1, 9].contains(&int(r, 3))).count();
                    if unknown > 0 {
                        summary.notes.push(format!("{unknown} receivable(s) had a status other than 0, 1 or 9. Genie shows those as \"Status not known\"."));
                    }
                    let nameless = found.iter().filter(|r| int(r, 1) == 0).count();
                    if nameless > 0 {
                        summary.notes.push(format!("{nameless} receivable(s) did not match a revenue source, so Genie cannot say who owes them."));
                    }
                    data.receivables = found
                        .iter()
                        .map(|r| Receivable {
                            id: int(r, 0),
                            payer_id: int(r, 1).max(0) as u32,
                            sequence: int(r, 2).max(0) as u32,
                            state: int(r, 3),
                            description: text(r, 4),
                            opened: date(r, 5),
                            closed: date(r, 6),
                            lines: by_receivable.remove(&int(r, 0)).unwrap_or_default(),
                        })
                        .collect();
                    kind.rows = data.receivables.len();
                    kind.detail = format!("Open receivables, and any opened in the last {MONTHS_BACK} months. Billed and received come from each receivable's account lines.");

                    // PCGenesis keeps the same figure on its revenue accounts (recorded less
                    // received). Say so, without amounts, when the two do not agree.
                    let loaded: std::collections::HashSet<&str> = data.accounts.iter().filter(|a| a.kind == AccountKind::Revenue).map(|a| a.id.as_str()).collect();
                    let from_lines: Cents = data.receivables.iter().filter(|v| v.is_open()).flat_map(|v| v.lines.iter()).filter(|l| loaded.contains(l.account_id.as_str())).map(|l| l.remaining()).sum();
                    let from_accounts: Cents = data.accounts.iter().filter(|a| a.kind == AccountKind::Revenue).map(|a| a.encumbered).sum();
                    if !loaded.is_empty() && from_lines != from_accounts {
                        summary.notes.push("The open receivables Genie read do not add up to what PCGenesis's revenue accounts show as billed but not yet received, so one of the two will not match PCGenesis's own reports.".to_string());
                    }
                }
            }
        }
    }
    finish(summary, kind, problems, started);

    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "receipts", label: "Receipts", state: "skipped", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    match ready(columns, needs::RECEIPTS) {
        Err(why) => kind.detail = why,
        Ok(()) => {
            let heads = fetch(client, sql::RECEIPTS, &mut problems).await;
            let lines = fetch(client, sql::RECEIPT_LINES, &mut problems).await;
            match heads {
                None => kind.state = "failed",
                Some(found) => {
                    kind.state = "ok";
                    kind.capped = found.len() >= limit_of(sql::RECEIPTS);
                    kind.codes.push(tally("Receipt_Status", found.iter().map(|r| text(r, 8))));
                    kind.codes.push(tally("has deposit date", found.iter().map(|r| (!date(r, 2).is_empty()).to_string())));
                    kind.codes.push(tally("applied to a receivable", found.iter().map(|r| (int(r, 9) > 0).to_string())));
                    check_lines(&lines, sql::RECEIPT_LINES, "receipt lines", &mut kind, &mut summary.notes);
                    let placeholders = found.iter().filter(|r| placeholder(r, 2) || placeholder(r, 10)).count();
                    if placeholders > 0 {
                        summary.notes.push(format!("{placeholders} receipt(s) had a deposit or cancel date before 1950. Genie treated those as no date."));
                    }
                    let odd = found.iter().filter(|r| !matches!(text(r, 8).to_ascii_uppercase().as_str(), "" | "C")).count();
                    if odd > 0 {
                        summary.notes.push(format!("{odd} receipt(s) had a status other than blank or C. Genie went by their deposit date."));
                    }
                    let by_receipt = group_lines(lines.as_deref());
                    data.receipts = found
                        .iter()
                        .map(|r| Receipt {
                            number: int(r, 0).max(0) as u32,
                            date: date(r, 1),
                            deposited: date(r, 2),
                            amount: cents(r, 3),
                            payer_id: int(r, 4).max(0) as u32,
                            reference: text(r, 5),
                            description: text(r, 6),
                            bank: text(r, 7),
                            cancelled: text(r, 8).eq_ignore_ascii_case("C"),
                            cancelled_on: date(r, 10),
                            receivable: Some(int(r, 9)).filter(|id| *id > 0),
                            lines: by_receipt.get(&int(r, 0)).map(|l| l.iter().map(|(coa, amount)| (account_id(*coa), *amount)).collect()).unwrap_or_default(),
                        })
                        .collect();
                    let nameless = data.receipts.iter().filter(|r| r.payer_id == 0).count();
                    if nameless > 0 {
                        summary.notes.push(format!("{nameless} receipt(s) did not match a revenue source, so Genie cannot say who they came from."));
                    }
                    let applied = data.receipts.iter().filter(|r| r.receivable.is_some()).count();
                    let (ids, sequences, used_sequence) = link_receipts(&mut data.receipts, &data.receivables);
                    kind.codes.push(Tally { field: "receivable link fits", values: vec![("as internal id".to_string(), ids), ("as sequence".to_string(), sequences), ("applied to a receivable".to_string(), applied)] });
                    if used_sequence {
                        summary.notes.push(format!("Receipts were tied to their receivables by sequence number ({sequences} fit) rather than by internal id ({ids} fit)."));
                    }
                    kind.rows = data.receipts.len();
                    kind.detail = format!("Receipts dated in the last {MONTHS_BACK} months. A receipt counts as deposited when it has a deposit date.");
                }
            }
        }
    }
    finish(summary, kind, problems, started);

    // The names behind the account pieces.
    let started = Instant::now();
    let mut problems = Vec::new();
    let mut kind = Kind { key: "names", label: "Fund, program, function, object, facility and source names", state: "ok", rows: 0, capped: false, detail: String::new(), seconds: 0.0, codes: Vec::new() };
    let statements = [sql::FUNDS, sql::PROGRAMS, sql::FUNCTIONS, sql::OBJECTS, sql::FACILITIES, sql::SOURCES, sql::BALANCE_NAMES];
    let mut missing = Vec::new();
    for (index, statement) in statements.into_iter().enumerate() {
        let table = needs::NAMES[index];
        if ready(columns, &[table]).is_err() {
            missing.push(table.0);
            continue;
        }
        let Some(found) = fetch(client, statement, &mut problems).await else {
            missing.push(table.0);
            continue;
        };
        kind.rows += found.len();
        for r in &found {
            let (id, name) = (int(r, 0).max(0), text(r, 1));
            if name.is_empty() {
                continue;
            }
            match index {
                0 => drop(data.funds.insert(id.min(999) as u16, keep(name))),
                1 => drop(data.programs.insert(id.min(9999) as u16, keep(name))),
                2 => drop(data.functions.insert(id.min(9999) as u16, keep(name))),
                3 => drop(data.objects.insert(id as u32, keep(name))),
                // Keyed by facility; the first building's name stands for the facility.
                4 => drop(data.facilities.entry((id / 10).min(9999) as u16).or_insert_with(|| keep(name))),
                5 => drop(data.sources.insert(id.min(9999) as u16, keep(name))),
                _ => drop(data.balance_accounts.insert(id.min(9999) as u16, keep(name))),
            }
        }
    }
    if !missing.is_empty() {
        kind.detail = format!("Not read: {}.", missing.join(", "));
    }
    finish(summary, kind, problems, started);

    // Records that point at an account outside the years that were read.
    let known: std::collections::HashSet<&str> = data.accounts.iter().map(|a| a.id.as_str()).collect();
    let orphans = data.claims.iter().filter(|c| !c.account_id.is_empty() && !known.contains(c.account_id.as_str())).count()
        + data.purchase_orders.iter().filter(|p| !p.account_id.is_empty() && !known.contains(p.account_id.as_str())).count();
    if orphans > 0 {
        summary.notes.push(format!("{orphans} claim(s) or purchase order(s) point at an account from an older fiscal year that was not read. They show without an account name."));
    }
    data
}

/// Every order PCGenesis holds, by status, beside what Genie read. `rows` is (status, how
/// many, newest year). The note says which of the two reasons an empty list has.
fn order_counts(rows: &[(i32, i32, i32)], read: usize) -> (Tally, Tally, Option<String>) {
    let total: i64 = rows.iter().map(|r| r.1 as i64).sum();
    let codes = Tally { field: "PO_Status, every order PCGenesis holds", values: rows.iter().map(|r| (r.0.to_string(), r.1.max(0) as usize)).collect() };
    let newest = Tally { field: "newest order year, by PO_Status (value is the year, count is 1)", values: rows.iter().map(|r| (format!("status {} newest {}", r.0, r.2), 1)).collect() };
    let note = if read > 0 {
        None
    } else if total == 0 {
        Some("The purchase order table in PCGenesis is empty, so there are no purchase orders to list.".to_string())
    } else {
        let latest = rows.iter().map(|r| r.2).max().unwrap_or(0);
        Some(format!("PCGenesis holds {total} purchase order(s), the newest from {latest}, but none has status 1 (open) and none is dated in the last 24 months, so Genie lists none."))
    };
    (codes, newest, note)
}

fn group_lines(lines: Option<&[Row]>) -> HashMap<i32, Vec<(i32, Cents)>> {
    let mut grouped: HashMap<i32, Vec<(i32, Cents)>> = HashMap::new();
    for r in lines.unwrap_or_default() {
        grouped.entry(int(r, 0)).or_default().push((int(r, 2), cents(r, 3)));
    }
    grouped
}

fn finish(summary: &mut Summary, mut kind: Kind, problems: Vec<String>, started: Instant) {
    kind.seconds = started.elapsed().as_secs_f32();
    if !problems.is_empty() {
        kind.detail = format!("{} {}", kind.detail, problems.join(" ")).trim().to_string();
    }
    summary.kinds.push(kind);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_order_list_says_whether_pcgenesis_has_any_orders() {
        assert_eq!(order_counts(&[(1, 4, 2026)], 4).2, None);
        assert!(order_counts(&[], 0).2.unwrap().contains("table in PCGenesis is empty"));
        let old = order_counts(&[(2, 310, 2019), (9, 12, 2018)], 0);
        assert!(old.2.unwrap().contains("holds 322 purchase order(s), the newest from 2019"));
        assert_eq!(old.0.values, vec![("2".to_string(), 310), ("9".to_string(), 12)]);
    }

    #[test]
    fn row_limits_and_windows_are_in_every_bulk_read() {
        for statement in sql::QUERIES {
            assert!(statement.starts_with("SELECT TOP "), "no row limit: {statement}");
            assert!(limit_of(statement) <= 200_000);
        }
        for statement in [sql::ORDERS, sql::ORDER_LINES, sql::CLAIMS, sql::CLAIM_LINES, sql::CHECKS, sql::JOURNALS, sql::JOURNAL_LINES, sql::RECEIPTS, sql::RECEIPT_LINES, sql::RECEIVABLES, sql::RECEIVABLE_LINES] {
            assert!(statement.contains("DATEADD(month, -24, GETDATE())"), "no date window: {statement}");
        }
    }

    #[test]
    fn every_read_names_the_columns_it_depends_on() {
        let all: Vec<(&str, &[&str])> = [needs::VENDORS, needs::ACCOUNTS_E, needs::ACCOUNTS_R, needs::ACCOUNTS_G, needs::ORDERS, needs::CLAIMS, needs::CHECKS, needs::JOURNALS, needs::RECEIPTS, needs::RECEIVABLES, needs::NAMES].concat();
        let joined = sql::QUERIES.join(" ");
        for (table, names) in all {
            assert!(joined.contains(&format!("FAR.{table} ")) || joined.contains(&format!("FAR.{table}")), "{table}");
            for name in names {
                assert!(joined.contains(name), "{table}.{name} is gated but never read");
            }
        }
    }

    #[test]
    fn a_receipt_is_tied_to_a_receivable_only_from_its_own_source() {
        let receivable = |id, payer_id, sequence| Receivable { id, payer_id, sequence, state: 0, description: String::new(), opened: String::new(), closed: String::new(), lines: Vec::new() };
        let receipt = |payer_id, raw: i32| Receipt { number: 1, date: String::new(), deposited: String::new(), amount: 0, payer_id, reference: String::new(), description: String::new(), bank: String::new(), cancelled: false, cancelled_on: String::new(), receivable: Some(raw).filter(|v| *v > 0), lines: Vec::new() };
        // The column holds internal ids: 21 belongs to source 7. A receipt from source 8 naming
        // 21 is not tied to it, and one naming an id that was not read keeps no link.
        let receivables = vec![receivable(21, 7, 1), receivable(23, 7, 2), receivable(30, 8, 5)];
        let mut receipts = vec![receipt(7, 21), receipt(7, 23), receipt(8, 21), receipt(7, 99), receipt(7, 0)];
        assert_eq!(link_receipts(&mut receipts, &receivables), (2, 0, false));
        assert_eq!(receipts.iter().map(|r| r.receivable).collect::<Vec<_>>(), vec![Some(21), Some(23), Some(0), Some(0), None]);
        // The column holds sequence numbers instead: source 7 sequence 2 is receivable 23.
        let mut receipts = vec![receipt(7, 1), receipt(7, 2), receipt(8, 5), receipt(8, 9)];
        assert_eq!(link_receipts(&mut receipts, &receivables), (0, 3, true));
        assert_eq!(receipts.iter().map(|r| r.receivable).collect::<Vec<_>>(), vec![Some(21), Some(23), Some(30), Some(0)]);
    }

    #[test]
    fn small_decoders() {
        assert_eq!(phone(9125551234), "(912) 555-1234");
        assert_eq!(phone(0), "");
        assert_eq!(account_id(42), "A42");
        assert_eq!(main_account(&[(1, 500), (2, -9000), (3, 100)]), "A2");
        assert_eq!(main_account(&[]), "");
        assert_eq!(limit_of(sql::VENDORS), 50000);
        assert_eq!(ClaimState::from_pcgenesis(7), ClaimState::PaidByDeposit);
        assert!(ClaimState::from_pcgenesis(2).is_unpaid());
        assert!(!ClaimState::from_pcgenesis(5).is_unpaid());
    }

    #[test]
    fn the_summary_text_has_counts_and_codes_only() {
        let summary = Summary {
            kinds: vec![Kind {
                key: "vendors",
                label: "Vendors",
                state: "ok",
                rows: 3,
                capped: false,
                detail: "Tax numbers and bank details were not read.".into(),
                seconds: 0.2,
                codes: vec![tally("Vendor_Stat", ["A", "A", "I"].into_iter().map(String::from))],
            }],
            notes: vec!["1 claims have a status Genie does not know (not 0 to 7).".into()],
        };
        let text = summary.to_text();
        assert!(text.contains("[ok] Vendors: 3 rows"));
        assert!(text.contains("Vendor_Stat: 'A' x2, 'I' x1"));
        assert!(text.contains("NOTES"));
        assert!(summary.loaded_anything());
    }
}

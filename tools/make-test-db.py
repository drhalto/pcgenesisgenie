"""Builds a throwaway test database script from a Genie connection report.

The table and column names and types come straight from the report, so the test database has
the same layout as the real PCGenesis one. Every row is made up. Columns are all nullable so
that made-up rows only need the fields Genie reads.

Usage: python make-test-db.py <connection report.txt> <output.sql>
"""
import re
import sys

report, out_path = sys.argv[1], sys.argv[2]
tables = {}  # (database, schema, table) -> [(column, type)]
current = None
in_columns = False
database = "PCGenesisDB"
for raw in open(report, encoding="utf-8"):
    line = raw.rstrip("\r\n")
    if line == "COLUMNS":
        in_columns, database = True, "PCGenesisDB"
        continue
    if line.startswith("USER PROFILE COLUMNS"):
        in_columns, database = True, "PCG_Master"
        continue
    if not in_columns:
        continue
    head = re.match(r"^(\w+)\.(\w+)  \[(table|view)\]$", line)
    if head:
        current = (database, head.group(1), head.group(2)) if head.group(3) == "table" else None
        if current:
            tables[current] = []
        continue
    column = re.match(r"^    (\w+)  (\S+)(  null)?$", line)
    if column and current:
        tables[current].append((column.group(1), column.group(2)))

sql = ["-- Throwaway test database in the real PCGenesis layout. Made-up rows only."]
for name in ("PCGenesisDB", "PCG_Master"):
    sql += [f"CREATE DATABASE {name};", "GO"]
for name in ("PCGenesisDB", "PCG_Master"):
    sql += [f"USE {name};", "GO"]
    for schema in sorted({s for (d, s, _) in tables if d == name}):
        sql += [f"CREATE SCHEMA {schema};", "GO"]
    for (d, schema, table), columns in tables.items():
        if d != name:
            continue
        body = ", ".join(f"[{c}] {t} NULL" for c, t in columns)
        sql += [f"CREATE TABLE [{schema}].[{table}] ({body});"]
    sql += ["GO"]

seed = r"""
USE PCG_Master;
GO
INSERT INTO UPA.UPA_File (UPA_FILE_USER, UPA_FILE_PASSWORD) VALUES ('TESTUSER', 'do-not-read-me');
GO
USE PCGenesisDB;
GO
INSERT INTO FAR.Control_99_System (CTRL_DISTRICT_NO, CTRL_DISTRICT_NAME, CTRL_LAST_CLOSE_YR, CTRL_LAST_CLOSE_MO, CTRL_HIGHEST_TRANS_DATE) VALUES ('8881', 'LAYOUT TEST SCHOOLS', 26, 5, '2026-12-31');
INSERT INTO FAR.Bank_File (bank_file_ID, bank_file_code, BANK_FILE_name, BANK_FILE_isactive, BANK_FILE_ACCOUNT_NUMBER, BANK_FILE_CASH) VALUES (1, 'TB01', 'TEST BANK ONE', 1, '000111222', 1234.56), (2, 'TB02', 'TEST BANK TWO', 0, '000333444', 99.00);

INSERT INTO FAR.Name_02_Fund (FAR_FUND_ID, FAR_FUND_Name) VALUES (100, 'GENERAL FUND');
INSERT INTO FAR.Name_04_Program (FAR_Program_ID, FAR_Program_Name) VALUES (1011, 'KINDERGARTEN');
INSERT INTO FAR.Name_05_Function (FAR_Function_ID, FAR_Function_Name) VALUES (1000, 'INSTRUCTION');
INSERT INTO FAR.Name_06_Object (FAR_Object_ID, FAR_Object_Name) VALUES (61000, 'SUPPLIES');
INSERT INTO FAR.Name_07_Fac_Bldg (FAR_FAC_BLDG_ID, FAR_FAC_BLDG_Name) VALUES (1011, 'TEST ELEMENTARY');
INSERT INTO FAR.Name_09_Rev_Srce (FAR_Rev_Srce_ID, FAR_Rev_Srce_Name) VALUES (1110, 'LOCAL TAXES');
INSERT INTO FAR.Name_10_BLNC_SHEET (FAR_BLNC_SHEET_ID, FAR_BLNC_SHEET_Name) VALUES (101, 'CASH IN BANK');

-- Fiscal year is the current one, worked out the way Genie does (July to June).
DECLARE @fy int = (YEAR(GETDATE()) + CASE WHEN MONTH(GETDATE()) >= 7 THEN 1 ELSE 0 END) % 100;
INSERT INTO FAR.Account (FAR_BUDG_ID, FAR_BUDG_TYPE, FAR_BUDG_Fiscal_Year_ID, FAR_BUDG_FUND_ID, FAR_BUDG_FY_FLAG_ID, FAR_BUDG_PROG_ID, FAR_BUDG_FUNC_ID, FAR_BUDG_OBJC_ID, FAR_BUDG_FAC_BLDG_ID, FAR_BUDG_ADDITIONAL_ID, FAR_BUDG_NAME, FAR_BUDG_STATUS, FAR_BUDG_AMOUNT, FAR_BUDG_EXPEND, FAR_BUDG_ENCUMB, FAR_BUDG_BALANCE)
VALUES (1, 'E', @fy, 100, 1, 1011, 1000, 61000, 1011, 0, 'ZEBRA SUPPLIES ELEM', 'A', 10000.00, 2500.50, 1000.00, 6000.00),
       (2, 'E', 15, 100, 1, 1011, 1000, 61000, 1011, 0, 'OLD YEAR SUPPLIES', 'C', 500.00, 500.00, 0, 0);
INSERT INTO FAR.AccountR (FAR_REV_id, FAR_Rev_TYPE, FAR_Rev_Fiscal_Year_ID, FAR_Rev_FUND_ID, FAR_Rev_FY_FLAG_ID, FAR_Rev_PROG_ID, FAR_Rev_SRCE_ID, FAR_Rev_OBJC_ID, FAR_Rev_FAC_BLDG_ID, FAR_Rev_ADDITIONAL_ID, FAR_REV_NAME, FAR_REV_STATUS, FAR_REV_Amount, FAR_REV_EXPEND, FAR_REV_DISBURS)
VALUES (1, 'R', @fy, 100, 1, 0, 1110, 0, 0, 0, 'ZEBRA LOCAL TAXES', 'A', 50000.00, 20000.00, 18000.00);
INSERT INTO FAR.AccountG (FAR_GL_id, FAR_GL_TYPE, FAR_GL_Fiscal_Year_ID, FAR_GL_FUND_ID, FAR_GL_FY_FLAG_ID, FAR_GL_PROG_ID, FAR_BLNC_SHEET_ID, FAR_GL_OBJC_ID, FAR_GL_FAC_BLDG_ID, FAR_GL_ADDITIONAL_ID, FAR_GL_NAME, FAR_GL_STATUS, FAR_GL_ADJ_BALANCE, FAR_GL_TOT_DEBIT, FAR_GL_TOT_CREDIT)
VALUES (1, 'B', @fy, 100, 1, 0, 101, 0, 0, 0, 'ZEBRA CASH IN BANK', 'A', 1300.00, 500.00, 200.00);
INSERT INTO FAR.Chart_Of_Accounts (COA_id, Account_Type, FAR_Budg_ID, FAR_GL_ID, FAR_Rev_ID) VALUES (501, 'E', 1, NULL, NULL), (502, 'E', 2, NULL, NULL), (601, 'R', NULL, NULL, 1), (701, 'B', NULL, 1, NULL);

INSERT INTO FAR.Vendor (Vendor_ID, Vendor_Name, Vendor_City_State, Vendor_phone, Vendor_1099, Vendor_Stat, Vendor_SSN, Vendor_ACH_Account_Number, Vendor_EmpNo)
VALUES (1001, 'MADE UP PAPER CO', 'SAVANNAH, GA', 9125550100, 'Y', 'A', 123456789, '999000111', 4242),
       (1002, 'INVENTED BUS PARTS', 'JESUP, GA', 0, 'N', 'I', 987654321, '999000222', 0);

INSERT INTO FAR.Purchase_Order (PO_Number_ID, PO_Status, PO_Vendor_ID, PO_Date, PO_Description, PO_Amount)
VALUES (3001, 1, 1001, DATEADD(day, -40, GETDATE()), 'COPY PAPER', 1200.00),
       (3002, 9, 1001, '2019-03-01', 'ANCIENT CANCELLED', 10.00),
       (3003, 2, 1002, DATEADD(day, -10, GETDATE()), 'BRAKE PADS', 640.00),
       (3004, 1, 1002, '2018-01-15', 'OLD BUT STILL OPEN', 75.00);
INSERT INTO FAR.Purchase_Order_Distribution (PODist_ID, PO_Number_ID, PO_Line, COA_ID, PO_Distribution_Amount, PO_Liquid_Amount)
VALUES (1, 3001, 1, 502, 200.00, 150.00), (2, 3001, 2, 501, 1000.00, 300.00), (3, 3003, 1, 501, 640.00, 640.00), (4, 3002, 1, 501, 10.00, 0);

INSERT INTO FAR.Expense (Expense_ID, Expense_Vendor_ID, Expense_Sequence, Expense_Status_ID, Expense_Vend_Ref, Expense_Description, Expense_DATE, Expense_Amount, Expense_PO_Number, Expense_Pay_Check_1, Expense_Check_Bank_File_ID, Vendor_ACH_Account_Number, Expense_Pay_Amount_1, Expense_Pay_DATE_1)
VALUES (1, 1001, 1, 4, 'INV-77', 'PAPER DELIVERY', DATEADD(day, -20, GETDATE()), 300.00, 3001, 9001, 1, '999000111', 300.00, DATEADD(day, -19, GETDATE())),
       (2, 1002, 1, 0, 'INV-88', 'UNPAID FROM LONG AGO', '2019-05-05', 55.25, 0, 0, NULL, NULL, 0, NULL),
       (3, 1001, 2, 7, 'INV-99', 'PAID BY DEPOSIT', DATEADD(day, -5, GETDATE()), 80.00, 0, 31, 1, '999000111', 80.00, DATEADD(day, -4, GETDATE())),
       (4, 1001, 3, 5, 'INV-00', 'OLD CANCELLED', '2019-06-06', 12.00, 0, 0, NULL, NULL, 0, NULL),
       (5, 1002, 2, 42, 'INV-55', 'STRANGE STATUS', DATEADD(day, -2, GETDATE()), 5.00, 0, 0, NULL, NULL, 0, NULL),
       (6, 1002, 3, 3, 'INV-W1', 'PAID BY WIRE', DATEADD(day, -7, GETDATE()), 250.00, 0, 9001, 1, NULL, 250.00, DATEADD(day, -6, GETDATE()));
INSERT INTO FAR.Expense_Distribution (ExpDtl_ID, Expense_ID, Expense_Line_Number, Exp_Distribution_Amount, COA_ID)
VALUES (1, 1, 1, 300.00, 501), (2, 2, 1, 55.25, 502), (3, 3, 1, 80.00, 501), (4, 6, 1, 250.00, 501);

INSERT INTO FAR.Vendor_Check_Control (Vendor_Check_Control_ID, Vendor_Check_Control_Bank_File_ID, Vendor_Check_Control_Number, Vendor_Check_Control_Status, Vendor_Check_Control_Date, Vendor_Check_Control_Payee, Vendor_Check_Control_Amount, Vendor_Check_Control_Vendor_ID, Vendor_Check_Control_Date_Cancelled, Vendor_Check_Control_DATE_Voided)
VALUES (1, 1, 9001, 'C', DATEADD(day, -19, GETDATE()), 'MADE UP PAPER CO', 300.00, 1001, DATEADD(day, -2, GETDATE()), NULL),
       (2, 2, 9001, 'V', DATEADD(day, -18, GETDATE()), 'INVENTED BUS PARTS', 41.00, 1002, NULL, DATEADD(day, -1, GETDATE())),
       (5, 1, 9003, ' ', DATEADD(day, -1, GETDATE()), NULL, 0, NULL, NULL, NULL),
       (3, 1, 9002, 'I', DATEADD(day, -3, GETDATE()), 'MADE UP PAPER CO', 15.00, 1001, '1900-01-01', '1900-01-01'),
       (4, 1, 100, 'I', '2018-02-02', 'MADE UP PAPER CO', 1.00, 1001, NULL, NULL);

-- A wire transfer that shares its number with a check, the control row, and one too old to read.
INSERT INTO FAR.Wire_Transfer (Wxfer_id, Wire_Transfer_Bank_File_ID, Wire_Transfer_Bank_Transfer_Number, Wire_Transfer_Status, Wire_Transfer_Date, Wire_Transfer_Payee, Wire_Transfer_Amount, Wire_Transfer_Vendor_ID, Wire_Transfer_Last_no)
VALUES (1, 1, 9001, 'T', DATEADD(day, -6, GETDATE()), 'INVENTED BUS PARTS', 250.00, 1002, NULL),
       (2, 1, 999999, 'T', GETDATE(), NULL, 0, NULL, 9001),
       (3, 1, 8000, 'C', '2018-03-03', 'INVENTED BUS PARTS', 9.00, 1002, NULL);

INSERT INTO FAR.Journal_Entry (JE_ID, JE_Date, JE_Debits, JE_Credits, JE_Num_Transactions, JE_Reason)
VALUES (7001, DATEADD(day, -3, GETDATE()), 75.00, 75.00, 2, 'CORRECT CODING'), (7000, '2019-01-01', 1.00, 1.00, 2, 'ANCIENT ENTRY');
INSERT INTO FAR.Journal_Entry_Detail (JED_ID, JE_ID, JEDetail_Sequence, JEDetail_TYPE, COA_ID, JEDetail_Amount, JEDetail_DB_CR)
VALUES (1, 7001, 1, 'E', 501, 75.00, 'D'), (2, 7001, 2, 'B', 701, 75.00, 'C'), (3, 7000, 1, 'E', 501, 1.00, 'D');

-- Money coming in. The source's internal id differs from its number on purpose, and the address
-- and contact are there to prove Genie does not read them.
INSERT INTO FAR.Revenue_Source (Revenue_Source_ID, SRCE_KEY, SRCE_SEQ, SRCE_NAME, SRCE_ADDR1, SRCE_CONTACT, SRCE_PHONE, SRCE_STAT)
VALUES (11, 400100, 'STATE OF MAKE BELIEVE', 'STATE OF MAKE BELIEVE', '1 DO NOT READ ST', 'DO NOT READ', '9125550199', 'A'),
       (12, 400200, 'OLD GRANT OFFICE', 'OLD GRANT OFFICE', NULL, NULL, NULL, 'I');
-- 21 open (one short line, one over-received, one negative already met: 2,000.00 still to come,
-- which is what the revenue account above shows as recorded less received), 22 void,
-- 23 closed, 24 closed long ago and outside what Genie reads.
INSERT INTO FAR.Receivable (Rcv_id, Receivable_Revenue_Source_ID, Receivable_Source_Sequence, Receivable_Status, Receivable_Description, Receivable_Open_Date, Receivable_Close_Date, Receivable_Amount, Receivable_Original_Amount)
VALUES (21, 11, 1, 0, 'QBE DECEMBER', DATEADD(day, -40, GETDATE()), NULL, 777.77, 888.88),
       (22, 12, 3, 9, 'ENTERED TWICE', DATEADD(day, -70, GETDATE()), NULL, 0, 50.00),
       (23, 11, 2, 1, 'TITLE DRAW', DATEADD(day, -100, GETDATE()), DATEADD(day, -80, GETDATE()), 1000.00, 1000.00),
       (24, 11, 9, 1, 'LONG AGO', '2019-01-01', '2019-02-01', 5.00, 5.00);
INSERT INTO FAR.Receivable_Distribution (Rcv_Dist_id, Rcv_id, Rcv_Line, COA_ID, Receivable_Distribution_Amount, Receivable_Distribution_Received_to_date)
VALUES (1, 21, 1, 601, 2500.00, 500.00), (2, 21, 2, 601, 300.00, 450.00), (3, 21, 3, 601, -100.00, -100.00),
       (4, 22, 1, 601, 50.00, 0), (5, 23, 1, 601, 1000.00, 1000.00), (6, 24, 1, 601, 5.00, 5.00);
-- 9101 deposited against 21; 9102 not deposited, two lines; 9103 has a placeholder deposit date;
-- 9104 cancelled; 9105 against the closed 23; 9106 against 24, which Genie did not read;
-- 9107 names receivable 21 but comes from another source; 9000 is too old to read.
INSERT INTO FAR.Receipt (Receipt_ID, Receipt_Date, Receipt_Deposit_Date, Receipt_Amount, Receipt_Revenue_Source_ID, Receipt_REF, Receipt_Description, Receipt_Bank_File_ID, Receipt_Status, Receipt_Rcv_ID, Receipt_Cancel_Date)
VALUES (9101, DATEADD(day, -30, GETDATE()), DATEADD(day, -28, GETDATE()), 500.00, 11, 'CK 5512', 'QBE PART', 1, ' ', 21, NULL),
       (9102, DATEADD(day, -8, GETDATE()), NULL, 75.00, 11, 'CASH', 'GATE RECEIPTS', 1, NULL, NULL, NULL),
       (9103, DATEADD(day, -25, GETDATE()), '1900-01-01', 20.00, 12, NULL, 'BOOK FAIR', 1, ' ', 0, NULL),
       (9104, DATEADD(day, -20, GETDATE()), NULL, 60.00, 11, NULL, 'KEYED WRONG', 1, 'C', NULL, DATEADD(day, -19, GETDATE())),
       (9105, DATEADD(day, -82, GETDATE()), DATEADD(day, -81, GETDATE()), 1000.00, 11, 'ACH', 'TITLE DRAW', 1, ' ', 23, NULL),
       (9106, DATEADD(day, -60, GETDATE()), DATEADD(day, -59, GETDATE()), 40.00, 11, NULL, 'LATE PAYMENT', 1, ' ', 24, NULL),
       (9107, DATEADD(day, -15, GETDATE()), DATEADD(day, -14, GETDATE()), 10.00, 12, NULL, 'WRONG LINK', 1, ' ', 21, NULL),
       (9000, '2019-01-15', '2019-01-16', 5.00, 11, NULL, 'LONG AGO', 1, ' ', 24, NULL);
INSERT INTO FAR.Receipt_Detail (Receipt_Detail_ID, Receipt_ID, Receipt_Line_Number, Receipt_Detail_Amount, COA_ID)
VALUES (1, 9101, 1, 500.00, 601), (2, 9102, 1, 50.00, 601), (3, 9102, 2, 25.00, 701), (4, 9000, 1, 5.00, 601);
GO
"""
open(out_path, "w", encoding="utf-8", newline="\n").write("\n".join(sql) + "\n" + seed)
print(f"{len(tables)} tables, {sum(len(c) for c in tables.values())} columns -> {out_path}")

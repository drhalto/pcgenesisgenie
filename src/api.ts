import { invoke } from "@tauri-apps/api/core";

/** True inside the installed app. In a plain browser the UI talks to the genie-dev bridge. */
export const inApp = "__TAURI_INTERNALS__" in window;

export async function call<T>(command: string, args: Record<string, unknown> = {}): Promise<T> {
  if (inApp) {
    return invoke<T>("genie", { command, args });
  }
  const response = await fetch(`/api/${command}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(args),
  });
  const reply = (await response.json()) as { ok?: T; error?: string };
  if (reply.error !== undefined) throw new Error(reply.error);
  return reply.ok as T;
}

export async function showInFolder(path: string): Promise<void> {
  if (!inApp) return;
  const { revealItemInDir } = await import("@tauri-apps/plugin-opener");
  await revealItemInDir(path);
}

export type Kind = "E" | "R" | "B";

export interface Loaded {
  district: string;
  at_utc: string;
  server: string;
  counts: { accounts: number; vendors: number; orders: number; claims: number; checks: number; journals: number; receipts: number; receivables: number };
}

export interface LoadKind {
  key: string;
  label: string;
  state: "ok" | "failed" | "skipped";
  rows: number;
  capped: boolean;
  detail: string;
}

export interface LoadResult {
  target: Target;
  connected: boolean;
  /// Genie's screens now show what was read.
  showing: boolean;
  stages: Stage[];
  kinds: LoadKind[];
  notes: string[];
  months_back: number;
  saved: string[];
  status: Status;
}

export interface Status {
  /// "empty" until a person loads their own PCGenesis data.
  mode: "empty" | "real";
  loaded: Loaded | null;
  district: string;
  fiscal_year: number;
  user: string;
  pcgenesis: { found: boolean; drive: string | null; server: string | null; runtime: boolean };
  export_dir: string;
  pcgenesis_import_dir: string;
}

export interface Overview {
  unpaid_claims: { count: number; total: number };
  open_orders: { count: number; total: number };
  waiting: { vendors: number; claims: number; checks: number; orders: number; receivables: number; receipts: number };
  running_low: { id: string; name: string; remaining: number; budget: number }[];
  recent_entries: { voucher: number; date: string; reason: string; amount: number }[];
}

export type HitKind = "account" | "vendor" | "po" | "claim" | "check" | "journal" | "receipt" | "receivable";

export type ListKind = "vendors" | "claims" | "checks" | "orders" | "receivables" | "receipts" | "accounts" | "journals";

export interface ListRow {
  kind: HitKind;
  id: string;
  title: string;
  detail: string;
  date: string;
  amount: number | null;
  amount_label: string;
  status: string | null;
}

export interface ListPage {
  kind: ListKind;
  title: string;
  filters: { id: string; label: string; count: number }[];
  filter: string;
  sorts: { id: string; label: string }[];
  sort: string;
  years: number[] | null;
  year: number | null;
  /// False for vendors and accounts, which have no dates to narrow by.
  dated: boolean;
  from: string;
  to: string;
  /// "{sum}" marks where the money figure goes.
  sentence: string;
  sum: number;
  total: number;
  offset: number;
  rows: ListRow[];
}

export interface Hit {
  kind: HitKind;
  id: string;
  title: string;
  detail: string;
  amount: number | null;
  status: string | null;
}

export interface Group {
  kind: HitKind;
  label: string;
  total: number;
  hits: Hit[];
}

export interface AccountRef {
  id: string;
  name: string;
  code: string;
  kind: Kind | null;
}

export interface AccountOption extends AccountRef {
  kind: Kind;
  is_cash: boolean;
  amount: number;
  amount_label: string;
}

export interface VendorOption {
  id: number;
  name: string;
  city: string;
}

export interface Bank {
  code: string;
  name: string;
}

export interface AccountDetail {
  id: string;
  kind: Kind;
  name: string;
  code: string;
  pieces: { label: string; value: string; name: string }[];
  budget: number;
  actual: number;
  encumbered: number;
  remaining: number;
  /// Travel accounts that share one budget (the 58000 account's), or null for any other account.
  family: {
    budget: number;
    actual: number;
    encumbered: number;
    remaining: number;
    has_budget_line: boolean;
    members: { id: string; name: string; code: string; object: string; object_name: string; budget: number; actual: number; encumbered: number; is_budget_line: boolean; current: boolean }[];
  } | null;
  /// True when no account in this fund has a budget this year.
  fund_unbudgeted: boolean;
  /// The dates the activity is narrowed to, and how many entries there are before narrowing.
  range: { from: string; to: string };
  activity_all: number;
  activity: {
    date: string;
    what: string;
    title: string;
    who: string;
    amount: number;
    status: string | null;
    link: { kind: HitKind; id: string };
  }[];
}

export interface VendorDetail {
  id: number;
  name: string;
  city: string;
  phone: string;
  gets_1099: boolean;
  paid: number;
  unpaid: number;
  unpaid_count: number;
  open_orders: number;
  last_paid: string | null;
  /// The dates the claims, orders and paid total are narrowed to, and the counts before narrowing.
  range: { from: string; to: string };
  claims_all: number;
  orders_all: number;
  claims: {
    invoice: string;
    date: string;
    description: string;
    amount: number;
    po_number: number | null;
    check_number: number | null;
    check_id: string | null;
    status: string;
    /// "Check", "Wire transfer" or "Direct deposit" once paid.
    paid_by: string | null;
    account: AccountRef;
  }[];
  inactive: boolean;
  orders: { number: number; date: string; description: string; amount: number; open: boolean; status: string }[];
  checks: { id: string; number: number; date: string; amount: number; cleared: boolean; status: string; what: string }[];
}

export interface OrderDetail {
  number: number;
  date: string;
  description: string;
  amount: number;
  open: boolean;
  status: string;
  vendor: { id: number; name: string };
  account: AccountRef;
  billed: number;
  remaining: number;
  claims: { invoice: string; date: string; description: string; amount: number; check_number: number | null; check_id: string | null; status: string; paid_by: string | null }[];
}

export interface ReceiptDetail {
  number: number;
  date: string;
  /// Blank until the receipt is deposited.
  deposited: string;
  amount: number;
  payer: string;
  payer_id: number;
  reference: string;
  description: string;
  bank: string;
  status: string;
  cancelled_on: string;
  /// The receivable it was applied to. `known` is false when Genie did not read that one.
  receivable: { id: number; label: string; description: string; known: boolean } | null;
  lines: { account: AccountRef; amount: number }[];
}

export interface ReceivableDetail {
  id: number;
  /// Source number and sequence, the way PCGenesis keys it.
  label: string;
  payer: string;
  payer_id: number;
  description: string;
  opened: string;
  closed: string;
  status: string;
  open: boolean;
  billed: number;
  received: number;
  outstanding: number;
  lines: { account: AccountRef; billed: number; received: number; remaining: number }[];
  receipts: { number: number; date: string; description: string; amount: number; status: string }[];
}

export interface CheckDetail {
  number: number;
  date: string;
  amount: number;
  cleared: boolean;
  voided: boolean;
  status: string;
  /// "Check" or "Wire transfer".
  what: string;
  bank: { code: string; name: string | null };
  vendor: { id: number; name: string };
  claims: {
    invoice: string;
    date: string;
    description: string;
    amount: number;
    po_number: number | null;
    account: AccountRef;
  }[];
}

export interface JournalDetail {
  voucher: number;
  date: string;
  reason: string;
  total: number;
  lines: { account: AccountRef; debit: number; credit: number }[];
}

export interface LineDraft {
  account_id: string;
  debit: string;
  credit: string;
  bank: string;
  vendor: string;
}

export interface JournalDraft {
  voucher: string;
  date: string;
  reason: string;
  lines: LineDraft[];
}

export interface Issue {
  line: number | null;
  field: "voucher" | "date" | "reason" | "account" | "amount" | "bank" | "vendor" | "totals";
  message: string;
  pcgenesis: string | null;
}

export interface JournalCheck {
  issues: Issue[];
  total_debit: number;
  total_credit: number;
  difference: number;
  balanced: boolean;
  fiscal_year: number | null;
  line_count: number;
  ready: boolean;
  not_checked: string[];
}

export interface Saved {
  file_name: string;
  path: string;
  folder: string;
  in_pcgenesis_folder: boolean;
  replaced: boolean;
  /// The file layout has not yet been loaded into a real PCGenesis.
  untested_format: boolean;
  records: string[];
  voucher: string;
}

export interface Target {
  server: string;
  instance: string;
  database: string;
}

export interface Stage {
  key: string;
  label: string;
  state: "ok" | "failed" | "skipped" | "passed_over";
  detail: string;
}

export interface ConnectionCheck {
  target: Target;
  started_utc: string;
  connected: boolean;
  /// Something on the server accepted a connection, even if sign-in then failed.
  reached: boolean;
  /// The server answered and turned this Windows account away.
  refused: boolean;
  /// The server said it accepts named pipes and not TCP.
  pipes_only: boolean;
  via: string | null;
  stages: Stage[];
  identity: { login: string; server: string; database: string; version: string; edition: string } | null;
  district: { number: string; name: string; last_closed_year: string; last_closed_month: string; highest_transaction_date: string } | null;
  banks: { code: string; name: string; active: boolean }[];
  needs: { table: string; purpose: string; found: boolean; columns: string[] }[];
  tables_seen: number;
  columns_seen: number;
  saved: string[];
}
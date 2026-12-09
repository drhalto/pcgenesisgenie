import { useEffect, useMemo, useRef, useState } from "react";
import { Check, Plus, Trash2 } from "lucide-react";
import {
  call,
  inApp,
  showInFolder,
  type AccountOption,
  type Bank,
  type Issue,
  type JournalCheck,
  type JournalDraft,
  type LineDraft,
  type Saved,
  type VendorOption,
} from "../api";
import { Combobox } from "../components/Combobox";
import { money, moneyShort, plural, today } from "../format";

interface Row extends LineDraft {
  key: number;
  account: AccountOption | null;
  vendorName: string;
  showVendor: boolean;
}

let nextKey = 1;
const blankRow = (): Row => ({ key: nextKey++, account_id: "", debit: "", credit: "", bank: "", vendor: "", account: null, vendorName: "", showVendor: false });

const searchAccounts = (q: string) => call<AccountOption[]>("accounts_lookup", { q });
const searchVendors = (q: string) => call<VendorOption[]>("vendors_lookup", { q });

export function JournalEntry() {
  const [voucher, setVoucher] = useState("");
  const [date, setDate] = useState(today());
  const [reason, setReason] = useState("");
  const [rows, setRows] = useState<Row[]>(() => [blankRow(), blankRow()]);
  const [banks, setBanks] = useState<Bank[]>([]);
  const [check, setCheck] = useState<JournalCheck | null>(null);
  const [attempted, setAttempted] = useState(false);
  const [saved, setSaved] = useState<Saved | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);
  const latest = useRef(0);
  const savedHeading = useRef<HTMLHeadingElement>(null);

  const draft: JournalDraft = useMemo(
    () => ({
      voucher,
      date,
      reason,
      lines: rows.map(({ account_id, debit, credit, bank, vendor }) => ({ account_id, debit, credit, bank, vendor })),
    }),
    [voucher, date, reason, rows],
  );

  useEffect(() => {
    call<Bank[]>("banks").then(setBanks);
  }, []);

  useEffect(() => {
    const ticket = ++latest.current;
    const timer = setTimeout(() => {
      call<JournalCheck>("je_check", { draft }).then((result) => {
        if (ticket === latest.current) setCheck(result);
      });
    }, 120);
    return () => clearTimeout(timer);
  }, [draft]);

  useEffect(() => {
    if (saved) savedHeading.current?.focus();
  }, [saved]);

  const update = (key: number, change: Partial<Row>) => setRows((all) => all.map((row) => (row.key === key ? { ...row, ...change } : row)));

  const issuesFor = (field: Issue["field"], line: number | null = null) =>
    attempted ? (check?.issues.filter((i) => i.field === field && i.line === line) ?? []) : [];
  const invalid = (field: Issue["field"], line: number | null = null) => issuesFor(field, line).length > 0;

  const create = async () => {
    setAttempted(true);
    setFailure(null);
    if (!check?.ready) return;
    try {
      setSaved(await call<Saved>("je_save", { draft }));
    } catch (e) {
      setFailure((e as Error).message);
    }
  };

  const startOver = () => {
    setVoucher("");
    setReason("");
    setDate(today());
    setRows([blankRow(), blankRow()]);
    setAttempted(false);
    setSaved(null);
    setCopied(false);
  };

  if (saved) {
    return (
      <div className="mx-auto max-w-3xl px-8 py-8">
        <p className="flex items-center gap-2 text-sm font-medium text-ledger">
          <Check aria-hidden className="size-4" /> Import file created
        </p>
        <h1 ref={savedHeading} tabIndex={-1} className="mt-2 font-serif text-[28px] leading-tight font-medium tracking-tight outline-none">
          {saved.untested_format ? `${saved.file_name} is written` : `${saved.file_name} is ready for PCGenesis`}
        </h1>
        <p className="mt-3 text-muted">
          Nothing has been posted yet. PCGenesis posts the entry when you load this file, and it checks everything again first.
          {saved.replaced && " This replaced an earlier file with the same voucher number."}
        </p>

        {saved.untested_format && (
          <div role="note" className="mt-6 rounded-md border border-amber bg-amber-soft px-4 py-3">
            <p className="font-semibold text-amber">Do not load this file into PCGenesis yet.</p>
            <p className="mt-1 text-sm">
              The accounts are your own, but this file layout has not yet been tried in a test PCGenesis. Genie kept it out of the folder PCGenesis
              reads. Once the layout is proven, the steps will be:
            </p>
          </div>
        )}

        <ol className="mt-8 space-y-4">
          <Step n={1}>
            In PCGenesis, open journal entry import. The release notes give the path as Financial Accounting, then F1, F11, F5; check it against your menu.
          </Step>
          <Step n={2}>
            Enter voucher number <strong className="money">{saved.voucher}</strong>. It has to match the file, or PCGenesis refuses it.
          </Step>
          <Step n={3}>
            {saved.in_pcgenesis_folder ? (
              <>PCGenesis already looks for <span className="money">{saved.path}</span>, so you can accept the file name it shows.</>
            ) : (
              <>
                Press F10 to browse and choose the file from <span className="money break-all">{saved.folder}</span>.
                {!saved.untested_format && (
                  <>
                    {" "}If you create the folder <span className="money">C:\JOURNAL ENTRIES</span>, Genie saves there and PCGenesis finds the file without browsing.
                  </>
                )}
              </>
            )}
          </Step>
          <Step n={4}>Read what PCGenesis reports. If it finds a problem, fix it here and create the file again.</Step>
        </ol>

        <div className="mt-8 flex flex-wrap gap-3">
          {inApp && (
            <button className="h-10 rounded-md bg-ledger px-4 font-medium text-on-ledger" onClick={() => showInFolder(saved.path)}>
              Show the file in its folder
            </button>
          )}
          <button
            className="h-10 rounded-md border border-line-strong bg-surface px-4 font-medium"
            onClick={() => navigator.clipboard.writeText(saved.path).then(() => setCopied(true))}
          >
            {copied ? "File path copied" : "Copy the file path"}
          </button>
          <button className="h-10 rounded-md border border-line-strong bg-surface px-4 font-medium" onClick={startOver}>
            Start another entry
          </button>
        </div>

        <details className="mt-8 rounded-md border border-line bg-surface">
          <summary className="cursor-pointer px-4 py-3 font-medium">What is in the file</summary>
          <pre className="money overflow-x-auto border-t border-line px-4 py-3 text-sm">{saved.records.join("\n")}</pre>
          <p className="border-t border-line px-4 py-3 text-sm text-muted">
            One voucher line, one line per account, and the check line PCGenesis requires even when no check is issued.
          </p>
        </details>
      </div>
    );
  }

  const debit = check?.total_debit ?? 0;
  const credit = check?.total_credit ?? 0;
  const todo = check?.issues ?? [];

  return (
    <div className="mx-auto grid max-w-6xl gap-10 px-8 py-8 @5xl:grid-cols-[minmax(0,1fr)_18rem]">
      <div>
        <p className="text-[13px] text-muted">Journal entries</p>
        <h1 className="mt-1 font-serif text-[28px] leading-tight font-medium tracking-tight">New journal entry</h1>
        <p className="mt-1 text-muted">Creates an import file. PCGenesis does the posting</p>

        <div className="mt-8 grid gap-5 @2xl:grid-cols-[10rem_11rem_minmax(0,1fr)]">
          <Field label="Voucher number" hint="" issues={issuesFor("voucher")}>
            {(id, describedBy) => (
              <input
                id={id}
                className="field money"
                inputMode="numeric"
                maxLength={8}
                aria-describedby={describedBy}
                aria-invalid={invalid("voucher") || undefined}
                value={voucher}
                onChange={(e) => setVoucher(e.target.value.replace(/\D/g, ""))}
              />
            )}
          </Field>
          <Field
            label="Date"
            hint={check?.fiscal_year != null ? `Fiscal year ${String(check.fiscal_year).padStart(2, "0")}` : "Sets the fiscal year"}
            issues={issuesFor("date")}
          >
            {(id, describedBy) => (
              <input
                id={id}
                type="date"
                className="field"
                aria-describedby={describedBy}
                aria-invalid={invalid("date") || undefined}
                value={date}
                onChange={(e) => setDate(e.target.value)}
              />
            )}
          </Field>
          <Field label="Reason" hint={`${reason.trim().length} of 20 characters`} issues={issuesFor("reason")}>
            {(id, describedBy) => (
              <input
                id={id}
                className="field"
                aria-describedby={describedBy}
                aria-invalid={invalid("reason") || undefined}
                value={reason}
                onChange={(e) => setReason(e.target.value)}
              />
            )}
          </Field>
        </div>

        <div className="mt-10 grid grid-cols-[1.5rem_minmax(0,1fr)_7.5rem_7.5rem_2.5rem] items-end gap-x-3 border-b border-line-strong pb-2 text-sm font-medium text-muted">
          <span />
          <span>Account</span>
          <span className="text-right">Debit</span>
          <span className="text-right">Credit</span>
          <span />
        </div>

        <ol>
          {rows.map((row, index) => {
            const line = index + 1;
            const lineIssues = attempted ? (check?.issues.filter((i) => i.line === line) ?? []) : [];
            return (
              <li key={row.key} className="grid grid-cols-[1.5rem_minmax(0,1fr)_7.5rem_7.5rem_2.5rem] items-start gap-x-3 border-b border-line py-3">
                <span className="money pt-2 text-sm text-muted" aria-hidden>{line}</span>
                <div>
                  <Combobox<AccountOption>
                    label={`Line ${line} account`}
                    selected={row.account?.name ?? ""}
                    placeholder="Account name or code"
                    search={searchAccounts}
                    keyOf={(a) => a.id}
                    invalid={invalid("account", line)}
                    emptyText="No account matches. Try fewer words."
                    onSelect={(a) => update(row.key, { account: a, account_id: a.id, bank: a.is_cash ? row.bank : "", vendor: a.kind === "B" ? "" : row.vendor, vendorName: a.kind === "B" ? "" : row.vendorName })}
                    onClear={() => update(row.key, { account: null, account_id: "", bank: "" })}
                    render={(a) => (
                      <span className="flex items-baseline justify-between gap-4">
                        <span className="min-w-0">
                          <span className="block truncate font-medium">{a.name}</span>
                          <span className="money block text-xs text-muted">{a.code}</span>
                        </span>
                        <span className="money shrink-0 text-right text-sm text-muted">
                          {moneyShort(a.amount)}
                          <span className="block text-xs">{a.amount_label}</span>
                        </span>
                      </span>
                    )}
                  />
                  {row.account && (
                    <p className="money mt-1 text-xs text-muted">
                      <span className="block text-sm text-ink">{row.account.name}</span>
                      {row.account.code},{moneyShort(row.account.amount)} {row.account.amount_label}
                    </p>
                  )}
                  {row.account?.is_cash && (
                    <label className="mt-2 flex items-center gap-2 text-sm">
                      <span className="shrink-0 text-muted">Bank account</span>
                      <select
                        className="field h-9"
                        aria-label={`Line ${line} bank account`}
                        aria-invalid={invalid("bank", line) || undefined}
                        value={row.bank}
                        onChange={(e) => update(row.key, { bank: e.target.value })}
                      >
                        <option value="">Choose a bank</option>
                        {banks.map((bank) => (
                          <option key={bank.code} value={bank.code}>{bank.name} ({bank.code})</option>
                        ))}
                      </select>
                    </label>
                  )}
                  {row.account && row.account.kind !== "B" && (
                    row.showVendor ? (
                      <div className="mt-2">
                        <Combobox<VendorOption>
                          label={`Line ${line} vendor`}
                          selected={row.vendorName}
                          placeholder="Vendor, optional"
                          search={searchVendors}
                          keyOf={(v) => String(v.id)}
                          invalid={invalid("vendor", line)}
                          emptyText="No vendor matches."
                          onSelect={(v) => update(row.key, { vendor: String(v.id), vendorName: `${v.name} (${v.id})` })}
                          onClear={() => update(row.key, { vendor: "", vendorName: "" })}
                          render={(v) => (
                            <span className="flex items-baseline justify-between gap-4">
                              <span className="font-medium">{v.name}</span>
                              <span className="money text-sm text-muted">{v.id}, {v.city}</span>
                            </span>
                          )}
                        />
                      </div>
                    ) : (
                      <button className="mt-1 text-sm text-muted underline underline-offset-2 hover:text-ink" onClick={() => update(row.key, { showVendor: true })}>
                        Tie this line to a vendor
                      </button>
                    )
                  )}
                  {lineIssues.map((issue, i) => (
                    <IssueText key={i} issue={issue} />
                  ))}
                </div>
                <input
                  className="field money text-right"
                  inputMode="decimal"
                  aria-label={`Line ${line} debit`}
                  aria-invalid={invalid("amount", line) || undefined}
                  placeholder="0.00"
                  value={row.debit}
                  onChange={(e) => update(row.key, { debit: e.target.value })}
                />
                <input
                  className="field money text-right"
                  inputMode="decimal"
                  aria-label={`Line ${line} credit`}
                  aria-invalid={invalid("amount", line) || undefined}
                  placeholder="0.00"
                  value={row.credit}
                  onChange={(e) => update(row.key, { credit: e.target.value })}
                />
                <button
                  className="grid size-10 place-items-center rounded-md text-muted hover:bg-surface hover:text-ink disabled:opacity-40"
                  aria-label={`Remove line ${line}`}
                  disabled={rows.length <= 2}
                  onClick={() => setRows((all) => all.filter((r) => r.key !== row.key))}
                >
                  <Trash2 aria-hidden className="size-4" />
                </button>
              </li>
            );
          })}
        </ol>

        <button className="mt-3 flex h-10 items-center gap-2 rounded-md border border-line-strong bg-surface px-3 font-medium" onClick={() => setRows((all) => [...all, blankRow()])}>
          <Plus aria-hidden className="size-4" /> Add a line
        </button>
      </div>

      <aside className="@5xl:sticky @5xl:top-8 @5xl:self-start" aria-label="Entry summary">
        <Balance debit={debit} credit={credit} />

        <button className="mt-6 h-11 w-full rounded-md bg-ledger px-4 font-semibold text-on-ledger" onClick={create}>
          Create import file
        </button>
        {failure && <p role="alert" className="mt-3 rounded-md bg-amber-soft px-3 py-2 text-sm text-amber">{failure}</p>}

        <div className="mt-6" aria-live="polite">
          {todo.length === 0 ? (
            <p className="flex items-start gap-2 text-sm text-ledger">
              <Check aria-hidden className="mt-0.5 size-4 shrink-0" /> Everything Genie can check looks right.
            </p>
          ) : (
            <>
              <h2 className="text-sm font-semibold">{attempted ? `Fix ${plural(todo.length, "thing")} first` : "Still to do"}</h2>
              <ul className="mt-2 space-y-2 text-sm">
                {todo.map((issue, index) => (
                  <li key={index} className={attempted ? "text-amber" : "text-muted"}>
                    {issue.line ? `Line ${issue.line}: ` : ""}
                    {issue.message}
                  </li>
                ))}
              </ul>
            </>
          )}
        </div>

        <details className="mt-6 text-sm">
          <summary className="cursor-pointer text-muted">What Genie cannot check</summary>
          <p className="mt-2 text-muted">These need PCGenesis's own records. PCGenesis checks them when you load the file.</p>
          <ul className="mt-2 list-disc space-y-1 pl-5 text-muted">
            {check?.not_checked.map((item) => <li key={item}>{item}</li>)}
          </ul>
        </details>
      </aside>
    </div>
  );
}

/**
 * The one loud element on the page: debits on the left, credits on the right, and a centre mark.
 * The bar settles on the mark and turns green only when the two sides are equal.
 */
function Balance({ debit, credit }: { debit: number; credit: number }) {
  const total = debit + credit;
  const share = total === 0 ? 50 : (debit / total) * 100;
  const balanced = total > 0 && debit === credit;
  const difference = debit - credit;
  const status =
    total === 0
      ? "No amounts yet"
      : balanced
        ? "Balanced"
        : difference > 0
          ? `Credits are short by ${money(difference)}`
          : `Debits are short by ${money(-difference)}`;

  return (
    <section aria-label="Balance">
      <p className={`font-serif text-2xl leading-snug font-medium ${balanced ? "text-ledger" : ""}`} role="status">
        {status}
      </p>
      <div className="relative mt-4 h-4" aria-hidden>
        <div className="flex h-full overflow-hidden rounded-full bg-line">
          <div className={`h-full transition-[width] duration-300 ${balanced ? "bg-ledger" : total === 0 ? "" : "bg-ink"}`} style={{ width: `${share}%` }} />
          <div className={`h-full flex-1 ${balanced ? "bg-ledger" : total === 0 ? "" : "bg-line-strong"}`} />
        </div>
        <div className="absolute -top-1.5 left-1/2 h-7 w-0.5 -translate-x-1/2 rounded bg-ink" />
      </div>
      <dl className="mt-3 flex justify-between text-sm">
        <div>
          <dt className="text-muted">Debits</dt>
          <dd className="money text-base font-medium">{money(debit)}</dd>
        </div>
        <div className="text-right">
          <dt className="text-muted">Credits</dt>
          <dd className="money text-base font-medium">{money(credit)}</dd>
        </div>
      </dl>
    </section>
  );
}

function Field({
  label,
  hint,
  issues,
  children,
}: {
  label: string;
  hint: string;
  issues: Issue[];
  children: (id: string, describedBy: string) => React.ReactNode;
}) {
  const id = `field-${label.toLowerCase().replace(/\s+/g, "-")}`;
  return (
    <div>
      <label htmlFor={id} className="mb-1 block text-sm font-medium">{label}</label>
      {children(id, `${id}-hint`)}
      <div id={`${id}-hint`}>
        {issues.length === 0 ? <p className="mt-1 text-xs text-muted">{hint}</p> : issues.map((issue, i) => <IssueText key={i} issue={issue} />)}
      </div>
    </div>
  );
}

function IssueText({ issue }: { issue: Issue }) {
  return (
    <p className="mt-1 text-sm text-amber">
      {issue.message}
      {issue.pcgenesis && <span className="block text-xs text-muted">PCGenesis says: “{issue.pcgenesis}”</span>}
    </p>
  );
}

function Step({ n, children }: { n: number; children: React.ReactNode }) {
  return (
    <li className="flex gap-4">
      <span className="money grid size-7 shrink-0 place-items-center rounded-full border border-line-strong text-sm font-medium" aria-hidden>{n}</span>
      <span className="pt-0.5">{children}</span>
    </li>
  );
}

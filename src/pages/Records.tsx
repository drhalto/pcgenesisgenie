import { useEffect, useState, type ReactNode } from "react";
import { call, type AccountDetail, type AccountRef, type CheckDetail, type JournalDetail, type OrderDetail, type ReceiptDetail, type ReceivableDetail, type VendorDetail } from "../api";
import { Empty, Eyebrow, Figures, Page, SectionHead, Status, Table, Tag, Title, cell } from "../components/ui";
import { date, money, moneyShort, plural } from "../format";
import { href, rangeHref } from "../router";
import { DateRange, describe, readFrom, reachesBack, type Range } from "./DateRange";

type Kind = "account" | "vendor" | "po" | "check" | "journal" | "receipt" | "receivable";

export function Record({ kind, id, from, to }: { kind: Kind; id: string; from: string; to: string }) {
  const [data, setData] = useState<unknown>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    // The page stays up while a new date range loads; a different record remounts this.
    setError(null);
    call<unknown>(kind, { id, from, to }).then(setData, (e: Error) => setError(e.message));
  }, [kind, id, from, to]);

  if (error) {
    return (
      <Page>
        <Title>That record isn't here</Title>
        <p className="mt-2 text-muted">{error} <a className={textLink} href="#/">Back to search</a></p>
      </Page>
    );
  }
  if (!data) return <Page><p className="text-muted" aria-live="polite">Loading</p></Page>;

  switch (kind) {
    case "account":
      return <Account a={data as AccountDetail} />;
    case "vendor":
      return <Vendor v={data as VendorDetail} />;
    case "po":
      return <Order p={data as OrderDetail} />;
    case "check":
      return <CheckView k={data as CheckDetail} />;
    case "journal":
      return <Journal j={data as JournalDetail} />;
    case "receipt":
      return <ReceiptView r={data as ReceiptDetail} />;
    case "receivable":
      return <ReceivableView v={data as ReceivableDetail} />;
  }
}

/** Links inside sentences are underlined; links that are a table cell underline on hover. */
const textLink = "underline decoration-line-strong underline-offset-2 transition-colors hover:decoration-ink";
const link = "underline-offset-2 hover:underline";
const sub = "block text-[13px] text-muted";
const none = <span className="text-muted">None</span>;

/** A record's heading: what it is, its name, its state, and one line of where it belongs. */
function Head({ eyebrow, title, status, tags, children }: { eyebrow: ReactNode; title: ReactNode; status?: string; tags?: string[]; children?: ReactNode }) {
  return (
    <header>
      <Eyebrow>{eyebrow}</Eyebrow>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <Title>{title}</Title>
        {status && <span className="mt-1"><Status text={status} /></span>}
        {tags?.map((tag) => <span key={tag} className="mt-1"><Tag>{tag}</Tag></span>)}
      </div>
      {children && <p className="mt-1 text-muted">{children}</p>}
    </header>
  );
}

function AccountLink({ account, inText }: { account: AccountRef; inText?: boolean }) {
  // A claim with no account line, or one charged to a fiscal year Genie did not read.
  if (!account.kind) return <span className="text-muted">{account.id ? "Earlier-year account" : "No account"}</span>;
  return <a className={inText ? textLink : link} href={href("account", account.id)}>{account.name}</a>;
}

/** The small line that says a chosen range reaches past what was read. */
function Incomplete({ range }: { range: Range }) {
  if (!reachesBack(range)) return null;
  return <p className="mt-2 text-[13px] text-muted">Records before {date(readFrom())} are incomplete</p>;
}

function Account({ a }: { a: AccountDetail }) {
  // A travel account shows the budget it shares with the rest of its family.
  const shared = a.family;
  const b = shared ?? a;
  const spent = b.budget > 0 ? Math.min(100, (b.actual / b.budget) * 100) : 0;
  const held = b.budget > 0 ? Math.min(100 - spent, (b.encumbered / b.budget) * 100) : 0;
  const unbudgeted = b.budget !== 0 ? undefined : a.fund_unbudgeted ? "No budget in this fund" : shared ? (shared.has_budget_line ? "Travel line has no budget" : "No travel budget line") : undefined;
  const ranged = !!(a.range.from || a.range.to);
  return (
    <Page>
      <Head eyebrow={<>{a.kind === "E" ? "Budget account" : a.kind === "R" ? "Revenue account" : "Balance sheet account"} <span className="money ml-1">{a.code}</span></>} title={a.name} />

      {a.kind === "E" && (
        <>
          <Figures
            items={[
              { label: shared ? "Travel budget" : "Budget", value: moneyShort(b.budget), note: unbudgeted ?? (shared && shared.members.length > 1 ? `Shared by ${shared.members.length} accounts` : undefined) },
              { label: shared ? "Spent, all travel" : "Spent", value: moneyShort(b.actual), note: shared ? `${moneyShort(a.actual)} on this account` : undefined },
              { label: "On open orders", value: moneyShort(b.encumbered) },
              b.budget === 0
                ? { label: "Left to spend", value: <span className="text-muted">No budget</span> }
                : { label: b.remaining < 0 ? "Over budget" : "Left to spend", value: <span className={b.remaining < 0 ? "text-amber" : ""}>{moneyShort(Math.abs(b.remaining))}</span> },
            ]}
          />
          {b.budget > 0 && (
            <div className="mt-3 flex h-1.5 w-full overflow-hidden rounded-full bg-line" role="img" aria-label={`${Math.round(spent)} percent spent, ${Math.round(held)} percent on open purchase orders`}>
              <div className="bg-ink" style={{ width: `${spent}%` }} />
              <div className="bg-line-strong" style={{ width: `${held}%` }} />
            </div>
          )}
        </>
      )}
      {a.kind === "R" && (
        <Figures
          items={[
            { label: "Estimate", value: moneyShort(a.budget) },
            { label: "Received", value: moneyShort(a.actual) },
            { label: "Billed, not received", value: moneyShort(a.encumbered) },
            { label: "Still expected", value: moneyShort(a.budget - a.actual) },
          ]}
        />
      )}
      {a.kind === "B" && <Figures items={[{ label: a.actual < 0 ? "Credit balance" : "Balance", value: money(Math.abs(a.actual)) }]} />}

      <details className="mt-4 text-[13px]">
        <summary className="cursor-pointer text-muted hover:text-ink">Account code</summary>
        <dl className="mt-2 grid max-w-xl grid-cols-[8rem_4rem_1fr] gap-y-1">
          {a.pieces.map((piece) => (
            <div key={piece.label} className="contents">
              <dt className="text-muted">{piece.label}</dt>
              <dd className="money">{piece.value}</dd>
              <dd>{piece.name}</dd>
            </div>
          ))}
        </dl>
      </details>

      {shared && shared.members.length > 1 && (
        <>
          <SectionHead title="Travel accounts" count={shared.members.length} />
          <Table caption="Accounts that share this travel budget" head={[{ label: "Account" }, { label: "Budget", right: true }, { label: "Spent", right: true }, { label: "On open orders", right: true }]}>
            {shared.members.map((m) => (
              <tr key={m.id}>
                <td className={cell}>
                  {m.current ? <span className="font-medium">{m.name}</span> : <a className={`${link} font-medium`} href={href("account", m.id)}>{m.name}</a>}
                  {m.current && <span className="ml-2 text-xs whitespace-nowrap text-muted">This account</span>}
                  <span className={`${sub} money`}>{m.object} {m.object_name}{m.is_budget_line ? ", budget line" : ""}</span>
                </td>
                <td className={`${cell} money text-right`}>{m.is_budget_line ? moneyShort(m.budget) : ""}</td>
                <td className={`${cell} money text-right`}>{money(m.actual)}</td>
                <td className={`${cell} money text-right`}>{money(m.encumbered)}</td>
              </tr>
            ))}
          </Table>
        </>
      )}

      <SectionHead title="Activity" count={a.activity.length}>
        {a.activity_all > 0 && <DateRange range={a.range} onChange={(next) => (window.location.hash = rangeHref("account", a.id, next.from, next.to))} />}
      </SectionHead>
      <Incomplete range={a.range} />
      {a.activity.length === 0 ? (
        <Empty>{ranged ? "Nothing in these dates" : "No activity"}</Empty>
      ) : (
        <Table caption="Activity on this account" head={[{ label: "Date" }, { label: "Entry" }, { label: "Vendor" }, { label: "Status" }, { label: "Amount", right: true }]}>
          {a.activity.map((row, index) => (
            <tr key={index}>
              <td className={`${cell} whitespace-nowrap text-muted`}>{date(row.date)}</td>
              <td className={cell}>
                <a className={`${link} font-medium`} href={href(row.link.kind, row.link.id)}>{row.title}</a>
                <span className={sub}>{row.what}</span>
              </td>
              <td className={cell}>{row.who}</td>
              <td className={cell}>{row.status && <Status text={row.status} />}</td>
              <td className={`${cell} money text-right`}>{money(row.amount)}</td>
            </tr>
          ))}
        </Table>
      )}
    </Page>
  );
}

function Vendor({ v }: { v: VendorDetail }) {
  const ranged = !!(v.range.from || v.range.to);
  const tags = [v.gets_1099 && "1099", v.inactive && "Inactive"].filter(Boolean) as string[];
  return (
    <Page>
      <Head eyebrow={`Vendor ${v.id}`} title={v.name} tags={tags}>
        {[v.city, v.phone].filter(Boolean).join(", ")}
      </Head>

      <Figures
        items={[
          { label: "Owed", value: <span className={v.unpaid > 0 ? "text-amber" : ""}>{money(v.unpaid)}</span>, note: v.unpaid > 0 ? plural(v.unpaid_count, "unpaid claim") : "Nothing unpaid" },
          { label: "Paid", value: money(v.paid), note: ranged ? describe(v.range) : "Last 24 months" },
          { label: "Open orders", value: v.open_orders.toLocaleString("en-US") },
          { label: "Last paid", value: v.last_paid ? date(v.last_paid) : none },
        ]}
      />

      <SectionHead title="Claims" count={v.claims.length}>
        {v.claims_all + v.orders_all > 0 && <DateRange range={v.range} onChange={(next) => (window.location.hash = rangeHref("vendor", v.id, next.from, next.to))} />}
      </SectionHead>
      <Incomplete range={v.range} />
      {v.claims.length === 0 ? (
        <Empty>{ranged && v.claims_all > 0 ? "No claims in these dates" : "No claims"}</Empty>
      ) : (
        <Table caption="Claims" head={[{ label: "Date" }, { label: "Invoice" }, { label: "Charged to" }, { label: "Payment" }, { label: "Amount", right: true }]}>
          {v.claims.map((claim, index) => (
            <tr key={`${index}-${claim.invoice}`}>
              <td className={`${cell} whitespace-nowrap text-muted`}>{date(claim.date)}</td>
              <td className={cell}>
                <span className="font-medium">{claim.invoice}</span>
                <span className={sub}>
                  {claim.description}
                  {claim.po_number && <>, <a className={link} href={href("po", claim.po_number)}>PO {claim.po_number}</a></>}
                </span>
              </td>
              <td className={cell}><AccountLink account={claim.account} /></td>
              <td className={cell}>
                {claim.check_id ? <a className={link} href={href("check", claim.check_id)}>{claim.paid_by} {claim.check_number}</a> : <Status text={claim.status} />}
              </td>
              <td className={`${cell} money text-right`}>{money(claim.amount)}</td>
            </tr>
          ))}
        </Table>
      )}

      {v.orders_all > 0 && (
        <>
          <SectionHead title="Purchase orders" count={v.orders.length} />
          {v.orders.length === 0 ? (
            <Empty>No orders in these dates</Empty>
          ) : (
            <Table caption="Purchase orders" head={[{ label: "Date" }, { label: "Order" }, { label: "Status" }, { label: "Amount", right: true }]}>
              {v.orders.map((order) => (
                <tr key={order.number}>
                  <td className={`${cell} whitespace-nowrap text-muted`}>{date(order.date)}</td>
                  <td className={cell}>
                    <a className={`${link} font-medium`} href={href("po", order.number)}>PO {order.number}</a>
                    <span className={sub}>{order.description}</span>
                  </td>
                  <td className={cell}><Status text={order.status} /></td>
                  <td className={`${cell} money text-right`}>{money(order.amount)}</td>
                </tr>
              ))}
            </Table>
          )}
        </>
      )}
    </Page>
  );
}

function Order({ p }: { p: OrderDetail }) {
  return (
    <Page>
      <Head eyebrow={`Purchase order ${p.number}`} title={p.description || `PO ${p.number}`} status={p.status}>
        <a className={textLink} href={href("vendor", p.vendor.id)}>{p.vendor.name}</a>, charged to <AccountLink account={p.account} inText />
      </Head>

      <Figures
        items={[
          { label: "Ordered", value: money(p.amount), note: date(p.date) },
          { label: "Claimed", value: money(p.billed), note: plural(p.claims.length, "claim") },
          { label: "Still set aside", value: money(p.open ? p.remaining : 0), note: p.open ? undefined : p.status },
        ]}
      />

      <SectionHead title="Claims" count={p.claims.length} />
      {p.claims.length === 0 ? (
        <Empty>No claims against this order</Empty>
      ) : (
        <Table caption="Claims against this order" head={[{ label: "Date" }, { label: "Invoice" }, { label: "Payment" }, { label: "Amount", right: true }]}>
          {p.claims.map((claim, index) => (
            <tr key={`${index}-${claim.invoice}`}>
              <td className={`${cell} whitespace-nowrap text-muted`}>{date(claim.date)}</td>
              <td className={cell}>
                <span className="font-medium">{claim.invoice}</span>
                <span className={sub}>{claim.description}</span>
              </td>
              <td className={cell}>
                {claim.check_id ? <a className={link} href={href("check", claim.check_id)}>{claim.paid_by} {claim.check_number}</a> : <Status text={claim.status} />}
              </td>
              <td className={`${cell} money text-right`}>{money(claim.amount)}</td>
            </tr>
          ))}
        </Table>
      )}
    </Page>
  );
}

function CheckView({ k }: { k: CheckDetail }) {
  return (
    <Page>
      <Head eyebrow={`${k.what} ${k.number}`} title={<a className={link} href={href("vendor", k.vendor.id)}>{k.vendor.name}</a>} status={k.status} />

      <Figures
        items={[
          { label: "Amount", value: money(k.amount) },
          { label: "Dated", value: date(k.date) },
          { label: "Bank", value: k.bank.name ?? k.bank.code },
        ]}
      />

      <SectionHead title="Paid for" count={k.claims.length} />
      {k.claims.length === 0 ? (
        <Empty>No claims are tied to this payment</Empty>
      ) : (
        <Table caption={`Claims paid by this ${k.what.toLowerCase()}`} head={[{ label: "Invoice" }, { label: "Charged to" }, { label: "Amount", right: true }]}>
          {k.claims.map((claim, index) => (
            <tr key={`${index}-${claim.invoice}`}>
              <td className={cell}>
                <span className="font-medium">{claim.invoice}</span>
                <span className={sub}>
                  {claim.description}
                  {claim.po_number && <>, <a className={link} href={href("po", claim.po_number)}>PO {claim.po_number}</a></>}
                </span>
              </td>
              <td className={cell}><AccountLink account={claim.account} /></td>
              <td className={`${cell} money text-right`}>{money(claim.amount)}</td>
            </tr>
          ))}
        </Table>
      )}
    </Page>
  );
}

function ReceiptView({ r }: { r: ReceiptDetail }) {
  return (
    <Page>
      <Head eyebrow={<>Receipt {r.number}{r.reference && <>, reference {r.reference}</>}</>} title={r.description || `Receipt ${r.number}`} status={r.status}>
        From {r.payer}
      </Head>

      <Figures
        items={[
          { label: "Amount", value: money(r.amount) },
          { label: "Received", value: date(r.date) },
          r.status === "Cancelled"
            ? { label: "Cancelled", value: r.cancelled_on ? date(r.cancelled_on) : "Yes" }
            : { label: "Deposited", value: r.deposited ? date(r.deposited) : <span className="text-amber">Not yet</span>, note: r.deposited ? r.bank : undefined },
          {
            label: "Applied to",
            value: !r.receivable ? none : r.receivable.known ? <a className={textLink} href={href("receivable", r.receivable.id)}>{r.receivable.label}</a> : <span className="text-muted">Not loaded</span>,
            note: r.receivable ? (r.receivable.known ? r.receivable.description || "Receivable" : "An older receivable") : undefined,
          },
        ]}
      />

      <SectionHead title="Recorded to" count={r.lines.length} />
      {r.lines.length === 0 ? (
        <Empty>No account lines</Empty>
      ) : (
        <Table caption="Accounts this receipt was recorded to" head={[{ label: "Account" }, { label: "Amount", right: true }]}>
          {r.lines.map((line, index) => (
            <tr key={index}>
              <td className={cell}>
                <AccountLink account={line.account} />
                <span className={`${sub} money`}>{line.account.code}</span>
              </td>
              <td className={`${cell} money text-right`}>{money(line.amount)}</td>
            </tr>
          ))}
        </Table>
      )}
    </Page>
  );
}

function ReceivableView({ v }: { v: ReceivableDetail }) {
  // A line that took in more than it was billed does not offset one that is short.
  const uneven = v.open && v.outstanding !== v.billed - v.received;
  return (
    <Page>
      <Head eyebrow={`Receivable ${v.label}`} title={v.description || `Receivable ${v.label}`} status={v.status}>
        Owed by {v.payer}
      </Head>

      <Figures
        items={[
          { label: "Billed", value: money(v.billed), note: `Opened ${date(v.opened)}` },
          { label: "Received", value: money(v.received), note: plural(v.receipts.length, "receipt") },
          { label: "Still to come", value: <span className={v.outstanding > 0 ? "text-amber" : ""}>{money(v.outstanding)}</span>, note: v.closed ? `Closed ${date(v.closed)}` : uneven ? "Counted line by line" : undefined },
        ]}
      />

      <SectionHead title="Lines" count={v.lines.length} />
      <Table caption="Account lines of this receivable" head={[{ label: "Account" }, { label: "Billed", right: true }, { label: "Received", right: true }, { label: "Still to come", right: true }]}>
        {v.lines.map((line, index) => (
          <tr key={index}>
            <td className={cell}>
              <AccountLink account={line.account} />
              <span className={`${sub} money`}>{line.account.code}</span>
            </td>
            <td className={`${cell} money text-right`}>{money(line.billed)}</td>
            <td className={`${cell} money text-right`}>{money(line.received)}</td>
            <td className={`${cell} money text-right`}>{money(line.remaining)}</td>
          </tr>
        ))}
      </Table>

      <SectionHead title="Receipts" count={v.receipts.length} />
      {v.receipts.length === 0 ? (
        <Empty>No receipts in the last 24 months</Empty>
      ) : (
        <Table caption="Receipts applied to this receivable" head={[{ label: "Date" }, { label: "Receipt" }, { label: "Status" }, { label: "Amount", right: true }]}>
          {v.receipts.map((receipt) => (
            <tr key={receipt.number}>
              <td className={`${cell} whitespace-nowrap text-muted`}>{date(receipt.date)}</td>
              <td className={cell}>
                <a className={`${link} font-medium`} href={href("receipt", receipt.number)}>Receipt {receipt.number}</a>
                <span className={sub}>{receipt.description}</span>
              </td>
              <td className={cell}><Status text={receipt.status} /></td>
              <td className={`${cell} money text-right`}>{money(receipt.amount)}</td>
            </tr>
          ))}
        </Table>
      )}
    </Page>
  );
}

function Journal({ j }: { j: JournalDetail }) {
  return (
    <Page>
      <Head eyebrow={`Journal entry, voucher ${j.voucher}`} title={j.reason || `Voucher ${j.voucher}`} />

      <Figures
        items={[
          { label: "Amount", value: money(j.total) },
          { label: "Dated", value: date(j.date) },
          { label: "Lines", value: j.lines.length.toLocaleString("en-US") },
        ]}
      />

      <SectionHead title="Lines" />
      <Table caption="Lines of this journal entry" head={[{ label: "Account" }, { label: "Debit", right: true }, { label: "Credit", right: true }]}>
        {j.lines.map((line, index) => (
          <tr key={index}>
            <td className={cell}>
              <AccountLink account={line.account} />
              <span className={`${sub} money`}>{line.account.code}</span>
            </td>
            <td className={`${cell} money text-right`}>{line.debit ? money(line.debit) : ""}</td>
            <td className={`${cell} money text-right`}>{line.credit ? money(line.credit) : ""}</td>
          </tr>
        ))}
      </Table>
    </Page>
  );
}

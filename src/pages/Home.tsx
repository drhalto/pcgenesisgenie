import { useEffect, useRef, useState } from "react";
import { Search } from "lucide-react";
import { call, type Group, type Overview } from "../api";
import { Figures, Page, Status } from "../components/ui";
import { date, money, moneyShort, plural } from "../format";
import { href, LIST_OF, listHref } from "../router";

export { Status };

const count = (n: number) => n.toLocaleString("en-US");

export function Home() {
  const [query, setQuery] = useState("");
  const [groups, setGroups] = useState<Group[] | null>(null);
  const [overview, setOverview] = useState<Overview | null>(null);
  const input = useRef<HTMLInputElement>(null);
  const latest = useRef(0);

  useEffect(() => {
    call<Overview>("overview").then(setOverview);
    input.current?.focus();
  }, []);

  useEffect(() => {
    const text = query.trim();
    if (!text) {
      setGroups(null);
      return;
    }
    const ticket = ++latest.current;
    const timer = setTimeout(() => {
      call<Group[]>("search", { q: text }).then((found) => {
        if (ticket === latest.current) setGroups(found);
      });
    }, 120);
    return () => clearTimeout(timer);
  }, [query]);

  const found = groups?.reduce((sum, group) => sum + group.total, 0) ?? 0;

  return (
    <Page>
      <h1 className="sr-only">Overview</h1>
      <div className="relative">
        <Search aria-hidden className="pointer-events-none absolute top-1/2 left-4 size-5 -translate-y-1/2 text-muted" strokeWidth={1.5} />
        <input
          ref={input}
          type="search"
          aria-label="Search everything"
          className="h-12 w-full rounded-lg border border-line-strong bg-field pr-4 pl-12 text-base placeholder:text-muted"
          placeholder="Search vendors, accounts, orders, checks, receipts"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
        />
      </div>

      <div aria-live="polite" className="sr-only">
        {groups ? (found === 0 ? "No results" : plural(found, "result")) : ""}
      </div>

      {groups && groups.length === 0 && <p className="mt-10 text-center text-muted">Nothing matches “{query.trim()}”</p>}

      {groups?.map((group) => (
        <section key={group.kind} className="mt-8" aria-label={group.label}>
          <h2 className="flex items-baseline justify-between border-b border-line-strong px-3 pb-2 text-xs font-medium text-muted">
            {group.label}
            {group.total > group.hits.length && (
              <a className="font-normal hover:text-ink hover:underline" href={listHref(LIST_OF[group.kind], "all", query.trim(), group.kind === "account" ? 0 : undefined)}>
                All {count(group.total)}<span className="sr-only"> {group.label.toLowerCase()}</span>
              </a>
            )}
          </h2>
          <ul>
            {group.hits.map((hit) => (
              <li key={`${hit.kind}-${hit.id}`} className="border-b border-line">
                <a href={href(hit.kind, hit.id)} className="flex items-center gap-4 px-3 py-2.5 transition-colors hover:bg-surface">
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-medium">{hit.title}</span>
                    <span className="block truncate text-[13px] text-muted">{hit.detail.replace(/\d{4}-\d{2}-\d{2}/g, (day) => date(day))}</span>
                  </span>
                  {hit.status && <Status text={hit.status} />}
                  {hit.amount !== null && <span className="money w-32 text-right">{money(hit.amount)}</span>}
                </a>
              </li>
            ))}
          </ul>
        </section>
      ))}

      {!groups && overview && (
        <>
          <Figures
            className="mt-8"
            items={[
              { label: "Unpaid claims", value: moneyShort(overview.unpaid_claims.total), note: plural(overview.unpaid_claims.count, "claim"), href: listHref("claims", "unpaid") },
              { label: "On open purchase orders", value: moneyShort(overview.open_orders.total), note: plural(overview.open_orders.count, "order"), href: listHref("orders", "open") },
              { label: "Payments not cleared", value: count(overview.waiting.checks), note: "checks and wires", href: listHref("checks", "outstanding") },
              { label: "Receipts not deposited", value: count(overview.waiting.receipts), note: `${count(overview.waiting.receivables)} open receivables`, href: listHref("receipts", "undeposited") },
            ]}
          />

          <div className="mt-10 grid gap-x-12 gap-y-10 @3xl:grid-cols-2">
            <section aria-labelledby="low-heading">
              <h2 id="low-heading" className="border-b border-line-strong px-3 pb-2 text-xs font-medium text-muted">Budgets under a quarter left</h2>
              <ul>
                {overview.running_low.map((account) => {
                  const left = account.budget > 0 ? Math.max(0, Math.min(100, (account.remaining / account.budget) * 100)) : 0;
                  return (
                    <li key={account.id} className="border-b border-line">
                      <a href={href("account", account.id)} className="block px-3 py-2.5 transition-colors hover:bg-surface">
                        <span className="flex items-baseline justify-between gap-4">
                          <span className="truncate font-medium">{account.name}</span>
                          <span className={`money shrink-0 ${account.remaining < 0 ? "text-amber" : ""}`}>{moneyShort(account.remaining)}</span>
                        </span>
                        <span className="mt-1.5 flex items-center gap-3">
                          <span aria-hidden className="h-1 flex-1 overflow-hidden rounded-full bg-line">
                            <span className="block h-full bg-ink" style={{ width: `${100 - left}%` }} />
                          </span>
                          <span className="money shrink-0 text-xs text-muted">of {moneyShort(account.budget)}</span>
                        </span>
                      </a>
                    </li>
                  );
                })}
                {overview.running_low.length === 0 && <li className="px-3 py-6 text-center text-[13px] text-muted">None</li>}
              </ul>
            </section>

            <section aria-labelledby="entries-heading">
              <h2 id="entries-heading" className="flex items-baseline justify-between border-b border-line-strong px-3 pb-2 text-xs font-medium text-muted">
                Latest journal entries
                <a className="font-normal hover:text-ink hover:underline" href={listHref("journals")}>All</a>
              </h2>
              <ul>
                {overview.recent_entries.map((entry) => (
                  <li key={entry.voucher} className="border-b border-line">
                    <a href={href("journal", entry.voucher)} className="flex items-center justify-between gap-4 px-3 py-2.5 transition-colors hover:bg-surface">
                      <span className="min-w-0">
                        <span className="block truncate font-medium">{entry.reason}</span>
                        <span className="text-[13px] text-muted">Voucher {entry.voucher}, {date(entry.date)}</span>
                      </span>
                      <span className="money">{money(entry.amount)}</span>
                    </a>
                  </li>
                ))}
                {overview.recent_entries.length === 0 && <li className="px-3 py-6 text-center text-[13px] text-muted">None</li>}
              </ul>
            </section>
          </div>
        </>
      )}
    </Page>
  );
}

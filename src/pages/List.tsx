import { useEffect, useRef, useState } from "react";
import { Search } from "lucide-react";
import { call, type ListKind, type ListPage } from "../api";
import { Answer, Empty, Eyebrow, Page, Status, control } from "../components/ui";
import { date, money, moneyShort } from "../format";
import { href, listHref } from "../router";
import { DateRange, describe, readFrom, reachesBack } from "./DateRange";

const PAGE = 50;

/** What the first column holds, by list. */
const NAMED: { [K in ListKind]: string } = {
  vendors: "Vendor",
  claims: "Vendor and invoice",
  checks: "Paid to",
  orders: "Vendor and order",
  receivables: "Owed by",
  receipts: "Received from",
  accounts: "Account",
  journals: "Entry",
};

/** One of the sidebar's lists: what is unpaid, what is open, what has not cleared, and so on. */
export function List({ kind, filter, initialQuery, initialYear, from, to }: { kind: ListKind; filter?: string; initialQuery: string; initialYear?: number; from: string; to: string }) {
  const [query, setQuery] = useState(initialQuery);
  const [sort, setSort] = useState("");
  const [year, setYear] = useState<number | undefined>(initialYear);
  const [page, setPage] = useState<ListPage | null>(null);
  const [more, setMore] = useState(false);
  const latest = useRef(0);

  // Arriving by a link (the sidebar, "All" from search) starts from what the link says.
  useEffect(() => {
    setQuery(initialQuery);
    setYear(initialYear);
  }, [initialQuery, initialYear]);

  useEffect(() => {
    const ticket = ++latest.current;
    const timer = setTimeout(
      () => {
        call<ListPage>("list", { kind, filter, q: query, sort, year, from, to, limit: PAGE }).then((found) => {
          if (ticket === latest.current) setPage(found);
        });
      },
      page ? 120 : 0,
    );
    return () => clearTimeout(timer);
    // `page` only decides whether the first request waits; it must not trigger another.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [kind, filter, query, sort, year, from, to]);

  const showMore = async () => {
    if (!page) return;
    setMore(true);
    const ticket = latest.current;
    try {
      const next = await call<ListPage>("list", { kind, filter: page.filter, q: query, sort: page.sort, year: page.year ?? undefined, from: page.from, to: page.to, offset: page.rows.length, limit: PAGE });
      if (ticket === latest.current) setPage({ ...next, offset: 0, rows: [...page.rows, ...next.rows] });
    } finally {
      setMore(false);
    }
  };

  if (!page) return <Page><p className="text-muted" aria-live="polite">Loading</p></Page>;

  const [before, after] = page.sentence.split("{sum}");
  const words = query.trim();
  const range = { from: page.from, to: page.to };
  const ranged = !!(range.from || range.to);
  const dated = page.rows.some((row) => row.date);
  const statused = page.rows.some((row) => row.status);
  // When every amount means the same thing ("left to spend"), the column says it once.
  const labels = new Set(page.rows.filter((row) => row.amount !== null).map((row) => row.amount_label));
  const shared = labels.size === 1 ? [...labels][0] : "";
  const amountHead = shared ? shared.charAt(0).toUpperCase() + shared.slice(1) : "Amount";
  // What narrows the figure above, said once and briefly.
  const scope = [words && `matching “${words}”`, ranged && describe(range)].filter(Boolean).join(", ");

  return (
    <Page>
      <Eyebrow>{page.title}{page.year ? `, fiscal year 20${String(page.year).padStart(2, "0")}` : ""}</Eyebrow>
      <Answer>
        {before}
        {after !== undefined && <span className="money">{moneyShort(page.sum)}</span>}
        {after}
      </Answer>
      {scope && (
        <p className="mt-1 text-[13px] text-muted">
          Only {scope}
          {ranged && reachesBack(range) && `. Records before ${date(readFrom())} are incomplete`}
        </p>
      )}

      <div className="mt-6 border-b border-line-strong">
        <div className="flex flex-wrap gap-x-5" role="group" aria-label={`Which ${page.title.toLowerCase()} to show`}>
          {page.filters.length > 1 &&
            page.filters.map((f) => (
              <button
                key={f.id}
                type="button"
                aria-pressed={f.id === page.filter}
                onClick={() => (window.location.hash = listHref(kind, f.id, words || undefined, year, page.from, page.to))}
                className={`-mb-px h-10 border-b-2 text-sm whitespace-nowrap transition-colors ${f.id === page.filter ? "border-ink font-medium text-ink" : "border-transparent text-muted hover:text-ink"}`}
              >
                {f.label} <span className="money ml-0.5 text-xs font-normal text-muted">{f.count.toLocaleString("en-US")}</span>
              </button>
            ))}
        </div>
      </div>

      <div className="flex flex-wrap items-center gap-2 py-3">
          <div className="relative min-w-48 flex-1">
            <Search aria-hidden className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted" strokeWidth={1.5} />
            <input
              type="search"
              aria-label={`Search these ${page.title.toLowerCase()}`}
              className={`${control} w-full pl-8 placeholder:text-muted`}
              placeholder="Search"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
            />
          </div>
          {page.dated && <DateRange range={range} onChange={(next) => (window.location.hash = listHref(kind, page.filter, words || undefined, year, next.from, next.to))} />}
          {page.years && page.years.length > 1 && (
            <select aria-label="Fiscal year" className={control} value={page.year ?? 0} onChange={(e) => setYear(Number(e.target.value))}>
              {page.years.map((y) => (
                <option key={y} value={y}>FY 20{String(y).padStart(2, "0")}</option>
              ))}
              <option value={0}>Every year</option>
            </select>
          )}
          {page.sorts.length > 1 && (
            <select aria-label="Sort" className={control} value={page.sort} onChange={(e) => setSort(e.target.value)}>
              {page.sorts.map((s) => (
                <option key={s.id} value={s.id}>{s.label}</option>
              ))}
            </select>
          )}
      </div>

      {page.total === 0 ? (
        <Empty>{words ? "Nothing matches" : ranged ? "Nothing in these dates" : "Nothing here"}</Empty>
      ) : (
        <table className="w-full border-collapse text-left">
          <caption className="sr-only">{page.title}</caption>
          <thead>
            <tr className="border-y border-line text-xs text-muted">
              <th scope="col" className="px-3 py-2 font-medium">{NAMED[kind]}</th>
              {dated && <th scope="col" className="w-28 px-3 py-2 font-medium @3xl:w-32">Date</th>}
              {statused && <th scope="col" className="w-28 px-3 py-2 font-medium @3xl:w-32">Status</th>}
              <th scope="col" className="w-32 px-3 py-2 text-right font-medium @3xl:w-44">{amountHead}</th>
            </tr>
          </thead>
          <tbody>
            {page.rows.map((row) => (
              <tr key={`${row.kind}-${row.id}`} className="relative border-b border-line transition-colors hover:bg-surface">
                <td className="max-w-0 px-3 py-2.5">
                  <a href={href(row.kind, row.id)} className="block truncate font-medium after:absolute after:inset-0">{row.title}</a>
                  <span className="block truncate text-[13px] text-muted">{row.detail}</span>
                </td>
                {dated && <td className="px-3 py-2.5 align-top whitespace-nowrap text-muted">{row.date && date(row.date)}</td>}
                {statused && <td className="px-3 py-2.5 align-top">{row.status && <Status text={row.status} />}</td>}
                <td className="px-3 py-2.5 text-right align-top">
                  {row.amount !== null && (
                    <>
                      <span className="money block">{money(row.amount)}</span>
                      {row.amount_label && !shared && <span className="block text-xs text-muted">{row.amount_label}</span>}
                    </>
                  )}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      {page.total > 0 && (
        <div className="flex items-center justify-between gap-4 px-3 py-3 text-[13px] text-muted">
          <p aria-live="polite">
            {page.rows.length < page.total ? `${page.rows.length.toLocaleString("en-US")} of ${page.total.toLocaleString("en-US")}` : `${page.total.toLocaleString("en-US")} in all`}
          </p>
          {page.rows.length < page.total && (
            <button type="button" disabled={more} onClick={showMore} className="h-9 rounded-md border border-line-strong bg-surface px-3 text-sm text-ink transition-colors hover:border-ink disabled:opacity-60">
              {more ? "Loading" : `Show ${Math.min(PAGE, page.total - page.rows.length)} more`}
            </button>
          )}
        </div>
      )}
    </Page>
  );
}

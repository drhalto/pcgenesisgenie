import { useEffect, useState } from "react";
import { ArrowRight, BookOpen, Building2, ChevronRight, FilePlus2, FileText, HandCoins, Inbox, Landmark, LayoutGrid, Receipt, ShoppingCart } from "lucide-react";
import { call, type ListKind, type Overview, type Status } from "./api";
import { Page } from "./components/ui";
import { Connect } from "./pages/Connect";
import { Home } from "./pages/Home";
import { JournalEntry } from "./pages/JournalEntry";
import { List } from "./pages/List";
import { Record } from "./pages/Records";
import { LIST_OF, listHref, useRoute } from "./router";

const icon = { "aria-hidden": true, className: "size-4 shrink-0", strokeWidth: 1.5 } as const;

export default function App() {
  const route = useRoute();
  const [status, setStatus] = useState<Status | null>(null);
  const [offline, setOffline] = useState(false);

  useEffect(() => {
    call<Status>("status").then(setStatus, () => setOffline(true));
  }, []);

  useEffect(() => {
    document.getElementById("main")?.scrollTo(0, 0);
  }, [route]);

  // The numbers beside the sections: what is waiting on someone.
  const [waiting, setWaiting] = useState<Overview["waiting"] | null>(null);
  const loadedAt = status?.loaded?.at_utc;
  useEffect(() => {
    if (status && status.mode !== "empty") call<Overview>("overview").then((o) => setWaiting(o.waiting), () => setWaiting(null));
    else setWaiting(null);
  }, [status?.mode, loadedAt]);

  const ready = !!status && status.mode !== "empty";
  // A record's page belongs to its section: a vendor's page keeps Vendors lit.
  const section: ListKind | null = route.page === "list" ? route.kind : route.page === "record" ? LIST_OF[route.kind] : null;
  const item = (kind: ListKind, label: string, glyph: React.ReactNode, count?: number, countLabel?: string) => (
    <NavLink href={listHref(kind)} current={section === kind} icon={glyph} count={count} countLabel={countLabel}>{label}</NavLink>
  );

  return (
    <div className="flex h-full">
      <a href="#main" className="sr-only focus:not-sr-only focus:absolute focus:top-2 focus:left-2 focus:z-50 focus:rounded-md focus:bg-surface focus:px-3 focus:py-2">
        Skip to content
      </a>

      <nav aria-label="Main" className="flex w-60 shrink-0 flex-col overflow-y-auto border-r border-line bg-rail px-3 pt-5 pb-3">
        <p className="px-3 font-serif text-[17px] font-medium tracking-tight">PCGenesis Genie</p>

        <ul className="mt-5 space-y-0.5">
          <NavLink href="#/" current={route.page === "home"} icon={<LayoutGrid {...icon} />}>Overview</NavLink>
        </ul>

        {ready && (
          <>
            <Section title="Paying">
              {item("vendors", "Vendors", <Building2 {...icon} />, waiting?.vendors, "owed")}
              {item("claims", "Claims", <Receipt {...icon} />, waiting?.claims, "unpaid")}
              {item("checks", "Checks and wires", <Landmark {...icon} />, waiting?.checks, "not cleared")}
            </Section>
            <Section title="Purchasing">
              {item("orders", "Purchase orders", <ShoppingCart {...icon} />, waiting?.orders, "open")}
            </Section>
            <Section title="Receiving">
              {item("receivables", "Receivables", <HandCoins {...icon} />, waiting?.receivables, "open")}
              {item("receipts", "Receipts", <Inbox {...icon} />, waiting?.receipts, "not deposited")}
            </Section>
            <Section title="Books">
              {item("accounts", "Accounts", <BookOpen {...icon} />)}
              {item("journals", "Journal entries", <FileText {...icon} />)}
              <NavLink href="#/new-journal" current={route.page === "new-journal"} icon={<FilePlus2 {...icon} />}>New journal entry</NavLink>
            </Section>
          </>
        )}

        {/* Where the data came from, and the way back to the connection screen. */}
        <a
          href="#/connect"
          aria-current={route.page === "connect" ? "page" : undefined}
          className={`mt-auto flex items-center gap-2.5 rounded-md px-3 py-2 transition-colors ${route.page === "connect" ? "bg-surface shadow-sm" : "hover:bg-surface/60"}`}
        >
          <span aria-hidden className={`size-2 shrink-0 rounded-full ${ready ? "bg-ledger" : "bg-line-strong"}`} />
          <span className="min-w-0 flex-1">
            <span className="block truncate text-sm font-medium">{!status ? "Connection" : ready ? status.district : "Not connected"}</span>
            <span className="block truncate text-xs text-muted">
              {!status ? " " : ready ? `FY ${status.fiscal_year}, read ${loadedTime(status.loaded?.at_utc)}` : "Connect to PCGenesis"}
            </span>
          </span>
          <ChevronRight aria-hidden className="size-4 shrink-0 text-muted" strokeWidth={1.5} />
        </a>
      </nav>

      <main id="main" tabIndex={-1} className="@container min-w-0 flex-1 overflow-y-auto outline-none">
        {offline ? (
          <Page narrow>
            <p role="alert" className="text-amber">
              Genie's data service is not answering. If you are running the browser preview, start it with: cargo run -p genie-dev
            </p>
          </Page>
        ) : route.page === "connect" ? (
          <Connect status={status} onStatus={setStatus} />
        ) : !status ? null : status.mode === "empty" ? (
          <Start entering={route.page === "new-journal"} />
        ) : route.page === "new-journal" ? (
          <JournalEntry />
        ) : route.page === "list" ? (
          <List key={`${route.kind}-${loadedAt ?? ""}`} kind={route.kind} filter={route.filter} initialQuery={route.q} initialYear={route.year} from={route.from} to={route.to} />
        ) : route.page === "record" ? (
          <Record key={`${route.kind}-${route.id}`} kind={route.kind} id={route.id} from={route.from} to={route.to} />
        ) : (
          <Home key={status.loaded?.at_utc ?? "none"} />
        )}
      </main>
    </div>
  );
}

/// What every screen but Connect shows until a person has loaded their own records.
function Start({ entering }: { entering: boolean }) {
  return (
    <div className="flex min-h-full items-center justify-center px-8 py-12">
      <div className="max-w-md text-center">
        <h1 className="font-serif text-[28px] leading-tight font-medium tracking-tight">{entering ? "Load your accounts first" : "Connect to PCGenesis to begin"}</h1>
        <p className="mt-3 text-muted">
          {entering
            ? "A journal entry is built from your own accounts, vendors and banks."
            : "Genie reads your district's finance records with your Windows sign-in. It never changes anything in PCGenesis."}
        </p>
        <a href="#/connect" className="mt-6 inline-flex h-10 items-center gap-2 rounded-md bg-ledger px-4 font-medium text-on-ledger">
          Connect <ArrowRight aria-hidden className="size-4" strokeWidth={1.5} />
        </a>
      </div>
    </div>
  );
}

/// "2026-12-09 13:43" in UTC, shown as the local time of day.
function loadedTime(utc: string | undefined): string {
  if (!utc) return "this session";
  const when = new Date(`${utc.replace(" ", "T")}:00Z`);
  return Number.isNaN(when.getTime()) ? utc : when.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
}

function Section({ title, children }: { title: string; children: React.ReactNode }) {
  const id = `nav-${title.toLowerCase()}`;
  return (
    <>
      <p id={id} className="mt-6 px-3 text-xs text-muted">{title}</p>
      <ul aria-labelledby={id} className="mt-1.5 space-y-0.5">{children}</ul>
    </>
  );
}

function NavLink({ href, current, icon, count, countLabel, children }: { href: string; current: boolean; icon: React.ReactNode; count?: number; countLabel?: string; children: React.ReactNode }) {
  return (
    <li>
      <a
        href={href}
        aria-current={current ? "page" : undefined}
        className={`flex h-[34px] items-center gap-2.5 rounded-md px-3 text-sm transition-colors ${current ? "bg-surface font-medium text-ink shadow-sm" : "text-muted hover:bg-surface/60 hover:text-ink"}`}
      >
        {icon}
        <span className="min-w-0 flex-1 truncate">{children}</span>
        {!!count && (
          <span className="money text-xs font-normal text-muted">
            {count.toLocaleString("en-US")}
            <span className="sr-only"> {countLabel}</span>
          </span>
        )}
      </a>
    </li>
  );
}

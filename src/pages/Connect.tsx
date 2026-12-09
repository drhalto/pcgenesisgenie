import { useEffect, useRef, useState } from "react";
import { Check, Minus, TriangleAlert } from "lucide-react";
import { call, inApp, showInFolder, type ConnectionCheck, type LoadResult, type Stage, type Status, type Target } from "../api";
import { Eyebrow, Page, SectionHead, Table, Title, cell, control } from "../components/ui";
import { plural } from "../format";

const primary = "h-9 rounded-md bg-ledger px-4 text-sm font-medium text-on-ledger transition-opacity disabled:opacity-60";
const secondary = "h-9 rounded-md border border-line-strong bg-surface px-4 text-sm font-medium transition-colors hover:border-ink disabled:opacity-60";

export function Connect({ status, onStatus }: { status: Status | null; onStatus: (status: Status) => void }) {
  const [target, setTarget] = useState<Target | null>(null);
  const [checking, setChecking] = useState(false);
  const [loading, setLoading] = useState(false);
  const [check, setCheck] = useState<ConnectionCheck | null>(null);
  const [loaded, setLoaded] = useState<LoadResult | null>(null);
  const [failure, setFailure] = useState<string | null>(null);
  const checkHeading = useRef<HTMLHeadingElement>(null);
  const outcome = useRef<HTMLParagraphElement>(null);
  const real = status?.mode === "real";
  const busy = checking || loading;

  useEffect(() => {
    call<Target>("connect_defaults").then(setTarget);
  }, []);
  useEffect(() => {
    if (check) checkHeading.current?.focus();
  }, [check]);
  useEffect(() => {
    if (loaded) outcome.current?.focus();
  }, [loaded]);

  const runCheck = async () => {
    if (!target) return;
    setChecking(true);
    setFailure(null);
    try {
      setCheck(await call<ConnectionCheck>("connect_check", { ...target }));
    } catch (e) {
      setFailure((e as Error).message);
    } finally {
      setChecking(false);
    }
  };

  const load = async () => {
    if (!target) return;
    setLoading(true);
    setFailure(null);
    try {
      const result = await call<LoadResult>("connect_load", { ...target });
      setLoaded(result);
      onStatus(result.status);
    } catch (e) {
      setFailure((e as Error).message);
    } finally {
      setLoading(false);
    }
  };

  const forget = async () => {
    setLoaded(null);
    onStatus(await call<Status>("unload"));
  };

  const edit = (change: Partial<Target>) => setTarget((t) => (t ? { ...t, ...change } : t));

  return (
    <Page>
      <Eyebrow>Connection</Eyebrow>
      <Title>{real && status?.loaded ? status.loaded.district : "Connect to PCGenesis"}</Title>
      <p className="mt-1 text-muted">
        {real && status?.loaded ? `Read from ${status.loaded.server}. ` : ""}
        Read-only, with your Windows sign-in{status?.user ? ` (${status.user})` : ""}
      </p>

      {target && (
        <section aria-labelledby="load-heading" className="mt-6 rounded-lg border border-line bg-surface">
          <h2 id="load-heading" className="sr-only">Load data</h2>
          <dl className="grid gap-px overflow-hidden rounded-t-lg bg-line @2xl:grid-cols-3">
            <Fact label="Server" value={`${target.server}${target.instance ? `\\${target.instance}` : ""}`} mono />
            <Fact label="Database" value={target.database} mono />
            <Fact label="PCGenesis on this computer" value={!status ? "" : status.pcgenesis.found ? `Found on ${status.pcgenesis.drive}` : "Not installed (no K: drive)"} />
          </dl>

          <div className="flex flex-wrap items-center gap-2 border-t border-line px-4 py-3">
            <button className={primary} disabled={busy} onClick={load}>
              {loading ? "Loading" : real ? "Load again" : "Load data"}
            </button>
            <button className={secondary} disabled={busy} onClick={runCheck}>
              {checking ? "Checking" : "Check connection"}
            </button>
            {real && !busy && <button className={secondary} onClick={forget}>Clear data</button>}
            <p className="ml-1 text-[13px] text-muted" aria-live="polite">
              {loading ? "A large district can take a minute or two" : checking ? "Up to a minute if the server does not answer" : ""}
            </p>
          </div>

          <details className="border-t border-line px-4 py-3 text-[13px]">
            <summary className="cursor-pointer text-muted hover:text-ink">Use a different server</summary>
            <div className="mt-3 grid gap-3 @2xl:grid-cols-3">
              <TextField label="Server" value={target.server} onChange={(server) => edit({ server })} />
              <TextField label="Instance" value={target.instance} onChange={(instance) => edit({ instance })} />
              <TextField label="Database" value={target.database} onChange={(database) => edit({ database })} />
            </div>
          </details>

          {failure && <p role="alert" className="border-t border-line bg-amber-soft px-4 py-2 text-sm text-amber">{failure}</p>}
          {loaded && <Loaded result={loaded} real={real} outcome={outcome} />}
        </section>
      )}

      {check && <Checked result={check} heading={checkHeading} />}

      <details className="mt-8 text-[13px]">
        <summary className="cursor-pointer text-muted hover:text-ink">What Genie reads</summary>
        <div className="mt-3 grid max-w-4xl gap-x-10 gap-y-4 @2xl:grid-cols-2">
          <div>
            <h3 className="font-medium">Reads</h3>
            <ul className="mt-1 space-y-1 text-muted">
              <li>Vendors: name, city, phone, 1099 flag and status</li>
              <li>Accounts with budgets and balances, this fiscal year and the two before</li>
              <li>Purchase orders, claims, checks, wire transfers and journal entries from the last 24 months, plus any still open</li>
              <li>Receipts from the last 24 months, receivables open or opened in that time, and revenue source names</li>
              <li>A connection check reads only table and column names, the district name and the bank names</li>
            </ul>
          </div>
          <div>
            <h3 className="font-medium">Never</h3>
            <ul className="mt-1 space-y-1 text-muted">
              <li>Changes anything in PCGenesis</li>
              <li>Reads tax numbers, vendor bank details, bank account numbers or balances</li>
              <li>Reads payroll or personnel</li>
              <li>Saves your records: they stay in memory until you close Genie</li>
            </ul>
            <p className="mt-3 text-muted">PCGenesis's per-user menu permissions are not applied yet. Whoever is signed in to Windows here sees every finance record Genie reads.</p>
          </div>
        </div>
      </details>
    </Page>
  );
}

const kindWords = { ok: "", failed: "Could not be read", skipped: "Not read" } as const;

/// What a load brought back: the outcome, what was read, and anything worth a second look.
function Loaded({ result, real, outcome }: { result: LoadResult; real: boolean; outcome: React.RefObject<HTMLParagraphElement | null> }) {
  const stopped = !result.showing ? result.stages.filter((stage) => stage.state === "failed") : [];
  return (
    <div className="border-t border-line px-4 py-4">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <p ref={outcome} tabIndex={-1} className={`flex items-center gap-2 font-medium outline-none ${result.showing ? "text-ledger" : "text-amber"}`}>
          {result.showing ? <Check aria-hidden className="size-4" strokeWidth={1.5} /> : <TriangleAlert aria-hidden className="size-4" strokeWidth={1.5} />}
          {result.showing ? `Genie is now showing ${result.status.district}` : result.connected ? "Genie connected, but could not read any records" : "Genie could not connect, so nothing was loaded"}
        </p>
        {result.showing && <a href="#/" className={`${secondary} inline-flex items-center`}>Open overview</a>}
      </div>
      {!result.showing && (
        <p className="mt-1 text-[13px] text-muted">
          {real ? "Genie still shows what it read before. " : ""}
          {stopped.length > 0 ? `Stopped at “${stopped[stopped.length - 1].label}”: ${stopped[stopped.length - 1].detail}` : ""}
        </p>
      )}

      {result.notes.length > 0 && (
        <ul className="mt-3 space-y-1 rounded-md bg-amber-soft px-3 py-2 text-[13px] text-amber">
          {result.notes.map((note) => (
            <li key={note}>{note}</li>
          ))}
        </ul>
      )}

      {result.kinds.length > 0 && (
        <Table caption="What was read from PCGenesis" head={[{ label: "Records" }, { label: "Read", right: true }, { label: "Notes" }]}>
          {result.kinds.map((kind) => (
            <tr key={kind.key}>
              <th scope="row" className={`${cell} text-left font-medium whitespace-nowrap`}>{kind.label}</th>
              <td className={`${cell} money text-right`}>{kind.state === "ok" ? kind.rows.toLocaleString() : ""}</td>
              <td className={`${cell} text-[13px] text-muted`}>
                {kind.state !== "ok" && <span className="font-medium text-amber">{kindWords[kind.state]}. </span>}
                {kind.capped && <span className="font-medium text-amber">Stopped at the row limit, so older ones are missing. </span>}
                {kind.detail}
              </td>
            </tr>
          ))}
        </Table>
      )}

      {result.saved.length > 0 && (
        <p className="mt-3 text-[13px] text-muted">
          Summary saved, counts and status codes only: <span className="money break-all text-ink">{result.saved[result.saved.length - 1]}</span>
        </p>
      )}
    </div>
  );
}

/// What a connection check found: the verdict, each step, and the report it saved.
function Checked({ result, heading }: { result: ConnectionCheck; heading: React.RefObject<HTMLHeadingElement | null> }) {
  const missing = result.needs.filter((need) => !need.found);
  const found = result.stages.some((stage) => stage.key === "browser" && stage.state === "ok");
  // When the check ends connected, a way that was tried first and did not work is not a failure.
  const shown = (stage: Stage): Stage =>
    result.connected && stage.state === "failed" && (stage.key.startsWith("route_") || stage.key === "browser") ? { ...stage, state: "passed_over" } : stage;
  const why = result.connected
    ? ""
    : result.refused || result.reached
      ? "The steps below have the server's own words."
      : found
        ? result.pipes_only
          ? "The server only accepts named-pipe connections, and this computer could not open one."
          : "The server answered, but none of the ways to connect worked."
        : "Nothing answered at that name. The database may be on a different computer: enter its name under “Use a different server”.";

  return (
    <section aria-labelledby="check-heading">
      <div className="mt-10 flex items-start gap-2">
        {result.connected ? <Check aria-hidden className="mt-1 size-4 shrink-0 text-ledger" strokeWidth={1.5} /> : <TriangleAlert aria-hidden className="mt-1 size-4 shrink-0 text-amber" strokeWidth={1.5} />}
        <div>
          <h2 id="check-heading" ref={heading} tabIndex={-1} className="font-medium outline-none">
            {!result.connected
              ? result.refused
                ? "The PCGenesis server did not accept your Windows account"
                : result.reached
                  ? "Genie reached the PCGenesis server but could not finish signing in"
                  : found
                    ? "Genie found the PCGenesis database but could not open a connection to it"
                    : "Genie could not find a PCGenesis database server from this computer"
              : missing.length > 0
                ? `Connected, but ${plural(missing.length, "table")} Genie needs ${missing.length === 1 ? "was" : "were"} not found`
                : result.district?.name
                  ? `Connected to ${result.district.name}`
                  : "Connected to PCGenesis"}
          </h2>
          {why && <p className="mt-1 text-[13px] text-muted">{why}</p>}
        </div>
      </div>

      {result.identity && (
        <dl className="mt-4 grid gap-px overflow-hidden rounded-lg border border-line bg-line @2xl:grid-cols-3">
          <Fact label="Signed in as" value={result.identity.login} />
          {result.via && <Fact label="Connected over" value={result.via} />}
          <Fact label="SQL Server" value={`${result.identity.server}, version ${result.identity.version}`} />
          {result.district && (
            <>
              <Fact label="District" value={`${result.district.number} ${result.district.name}`} />
              <Fact label="Last closed" value={`Year ${result.district.last_closed_year}, month ${result.district.last_closed_month}`} />
            </>
          )}
          {result.banks.length > 0 && <Fact label={plural(result.banks.length, "bank")} value={result.banks.map((bank) => `${bank.name} (${bank.code})`).join(", ")} />}
          {result.tables_seen > 0 && <Fact label="Table layout" value={`${plural(result.columns_seen, "column")} in ${plural(result.tables_seen, "table")}`} />}
        </dl>
      )}

      <SectionHead title="Steps" />
      <ol className="mt-2 border-t border-line-strong">
        {result.stages.map((stage, index) => (
          <StageRow key={`${index}-${stage.key}`} stage={shown(stage)} />
        ))}
      </ol>

      {result.saved.length > 0 && (
        <div className="mt-6 flex flex-wrap items-center justify-between gap-3 rounded-lg border border-line bg-surface px-4 py-3">
          <div className="min-w-0">
            <p className="font-medium">Connection report saved</p>
            <p className="money text-[13px] break-all text-muted">{result.saved[result.saved.length - 1]}</p>
            <p className="mt-1 text-[13px] text-muted">Plain text: table and column names, bank names, the district and your sign-in name</p>
          </div>
          {inApp && <button className={secondary} onClick={() => showInFolder(result.saved[result.saved.length - 1])}>Show in folder</button>}
        </div>
      )}

      {result.needs.some((need) => need.found) && (
        <details className="mt-4 text-[13px]">
          <summary className="cursor-pointer text-muted hover:text-ink">Tables Genie needs</summary>
          <ul className="mt-2 border-t border-line">
            {result.needs.map((need) => (
              <li key={need.table} className="flex items-baseline justify-between gap-4 border-b border-line px-3 py-2">
                <span>
                  <span className="money font-medium">{need.table}</span> <span className="text-muted">{need.purpose}</span>
                </span>
                <span className={need.found ? "text-muted" : "font-medium text-amber"}>{need.found ? plural(need.columns.length, "column") : "Not found"}</span>
              </li>
            ))}
          </ul>
        </details>
      )}
    </section>
  );
}

const stateWords = { ok: "Done", failed: "Did not work", skipped: "Not tried", passed_over: "Did not work, another way did" } as const;

function StageRow({ stage }: { stage: Stage }) {
  const Icon = stage.state === "ok" ? Check : stage.state === "failed" ? TriangleAlert : Minus;
  const tone = stage.state === "ok" ? "text-ledger" : stage.state === "failed" ? "text-amber" : "text-muted";
  return (
    <li className="flex gap-3 border-b border-line px-3 py-2.5">
      <Icon aria-hidden className={`mt-0.5 size-4 shrink-0 ${tone}`} strokeWidth={1.5} />
      <div className="min-w-0">
        <p className="font-medium">
          {stage.label} <span className={`ml-1 text-[13px] font-normal ${tone}`}>{stateWords[stage.state]}</span>
        </p>
        <p className="text-[13px] break-words text-muted">{stage.detail}</p>
      </div>
    </li>
  );
}

function Fact({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="bg-surface px-4 py-3">
      <dt className="text-xs text-muted">{label}</dt>
      <dd className={`mt-0.5 break-words ${mono ? "money" : ""}`}>{value || " "}</dd>
    </div>
  );
}

function TextField({ label, value, onChange }: { label: string; value: string; onChange: (value: string) => void }) {
  const id = `connect-${label.toLowerCase()}`;
  return (
    <div>
      <label htmlFor={id} className="mb-1 block text-xs text-muted">{label}</label>
      <input id={id} className={`${control} money w-full`} autoComplete="off" spellCheck={false} value={value} onChange={(event) => onChange(event.target.value)} />
    </div>
  );
}

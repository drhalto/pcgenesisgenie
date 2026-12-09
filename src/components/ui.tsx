import type { ReactNode } from "react";

/** The frame every screen sits in: wide enough for a table, never edge to edge. */
export function Page({ children, narrow }: { children: ReactNode; narrow?: boolean }) {
  return <div className={`mx-auto w-full px-8 py-8 ${narrow ? "max-w-3xl" : "max-w-6xl"}`}>{children}</div>;
}

/** The small line above a title: what kind of thing this is and its number. */
export function Eyebrow({ children }: { children: ReactNode }) {
  return <p className="text-[13px] text-muted">{children}</p>;
}

export function Title({ children }: { children: ReactNode }) {
  return <h1 className="mt-1 font-serif text-[28px] leading-tight font-medium tracking-tight">{children}</h1>;
}

/** The one-sentence answer a page leads with. */
export function Answer({ children }: { children: ReactNode }) {
  return <p className="mt-1 font-serif text-[28px] leading-tight font-medium tracking-tight">{children}</p>;
}

/** A quiet tag for a fact about a record, such as "1099" or "Inactive". */
export function Tag({ children }: { children: ReactNode }) {
  return <span className="rounded border border-line-strong px-1.5 py-0.5 text-xs text-muted">{children}</span>;
}

/** Settled states are green, everything still waiting is amber. */
export function Status({ text }: { text: string }) {
  const settled = ["Paid", "Closed", "Cleared", "Deposited"].includes(text);
  return (
    <span className={`inline-block rounded-full px-2 py-0.5 text-xs font-medium whitespace-nowrap ${settled ? "bg-ledger-soft text-ledger" : "bg-amber-soft text-amber"}`}>
      {text}
    </span>
  );
}

export interface Figure {
  label: string;
  value: ReactNode;
  /** A few words under the figure: what it counts or compares to. */
  note?: ReactNode;
  href?: string;
}

const columns: { [n: number]: string } = { 1: "@2xl:grid-cols-1", 2: "@2xl:grid-cols-2", 3: "@2xl:grid-cols-3", 4: "@2xl:grid-cols-4", 5: "@4xl:grid-cols-5" };

/** A row of labelled figures. This is where a page's numbers live, instead of in sentences. */
export function Figures({ items, className = "mt-6" }: { items: Figure[]; className?: string }) {
  return (
    <dl className={`grid grid-cols-2 gap-px overflow-hidden rounded-lg border border-line bg-line ${columns[items.length] ?? "@2xl:grid-cols-4"} ${className}`}>
      {items.map((item) => (
        <div key={item.label} className={`relative bg-surface px-4 py-3 ${item.href ? "transition-colors hover:bg-paper" : ""}`}>
          <dt className="text-xs text-muted">{item.label}</dt>
          <dd className="money mt-1 font-serif text-[22px] leading-7">
            {item.href ? <a href={item.href} className="after:absolute after:inset-0">{item.value}</a> : item.value}
          </dd>
          {item.note && <dd className="mt-0.5 truncate text-xs text-muted">{item.note}</dd>}
        </div>
      ))}
    </dl>
  );
}

/** A section's heading with its controls on the same line. */
export function SectionHead({ title, count, children }: { title: string; count?: number; children?: ReactNode }) {
  return (
    <div className="mt-10 flex min-h-9 flex-wrap items-center justify-between gap-x-4 gap-y-2">
      <h2 className="font-medium">
        {title}
        {count !== undefined && <span className="money ml-2 text-[13px] font-normal text-muted">{count.toLocaleString("en-US")}</span>}
      </h2>
      {children}
    </div>
  );
}

export const cell = "border-b border-line px-3 py-2.5 align-top";

export function Table({ caption, head, children }: { caption: string; head: { label: string; right?: boolean; hidden?: boolean }[]; children: ReactNode }) {
  return (
    <table className="mt-2 w-full border-collapse text-left">
      <caption className="sr-only">{caption}</caption>
      <thead>
        <tr className="border-b border-line-strong text-xs text-muted">
          {head.map((column, index) => (
            <th key={index} scope="col" className={`px-3 py-2 font-medium ${column.right ? "text-right" : ""}`}>
              {column.hidden ? <span className="sr-only">{column.label}</span> : column.label}
            </th>
          ))}
        </tr>
      </thead>
      <tbody>{children}</tbody>
    </table>
  );
}

/** What a section says when it has nothing in it. */
export function Empty({ children }: { children: ReactNode }) {
  return <p className="mt-2 border-t border-line-strong py-6 text-center text-[13px] text-muted">{children}</p>;
}

/** The compact control style shared by every toolbar. */
export const control = "h-9 rounded-md border border-line-strong bg-field px-2.5 text-sm text-ink";

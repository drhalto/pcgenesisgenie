import { useEffect, useRef, useState } from "react";
import { control } from "../components/ui";
import { date, today } from "../format";

export interface Range {
  from: string;
  to: string;
}

const pad = (n: number) => String(n).padStart(2, "0");
const iso = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

function daysAgo(days: number): string {
  const d = new Date();
  d.setDate(d.getDate() - days);
  return iso(d);
}

/** The earliest date Genie reads in full: 24 months back. Older records are only there if still open. */
export function readFrom(): string {
  const d = new Date();
  d.setMonth(d.getMonth() - 24);
  return iso(d);
}

/** The ranges people ask for most. A Georgia fiscal year runs July 1 to June 30. */
function presets(): { id: string; label: string; from: string; to: string }[] {
  const now = new Date();
  const start = now.getMonth() >= 6 ? now.getFullYear() : now.getFullYear() - 1;
  return [
    { id: "fy", label: "This fiscal year", from: `${start}-07-01`, to: `${start + 1}-06-30` },
    { id: "last-fy", label: "Last fiscal year", from: `${start - 1}-07-01`, to: `${start}-06-30` },
    { id: "30", label: "Last 30 days", from: daysAgo(30), to: today() },
    { id: "90", label: "Last 90 days", from: daysAgo(90), to: today() },
  ];
}

/** "Jul 1, 2026 to Jun 30, 2027", "from Jul 1, 2026", "through Jun 30, 2027". */
export function describe(range: Range): string {
  if (range.from && range.to) return range.from === range.to ? date(range.from) : `${date(range.from)} to ${date(range.to)}`;
  if (range.from) return `from ${date(range.from)}`;
  if (range.to) return `through ${date(range.to)}`;
  return "";
}

/** True when a range reaches back past what Genie read, so its totals cannot be complete. */
export function reachesBack(range: Range): boolean {
  const start = range.from || range.to;
  return !!start && start < readFrom();
}

/** A preset picker, with from and to dates beside it once dates are chosen by hand. */
export function DateRange({ range, onChange }: { range: Range; onChange: (range: Range) => void }) {
  const [custom, setCustom] = useState(false);
  // When the page clears the range (a sidebar click, say), the picker goes back to "Any date".
  const set = !!(range.from || range.to);
  const wasSet = useRef(set);
  useEffect(() => {
    if (wasSet.current && !set) setCustom(false);
    wasSet.current = set;
  }, [set]);
  const choices = presets();
  const match = choices.find((p) => p.from === range.from && p.to === range.to);
  const value = match && !custom ? match.id : set || custom ? "custom" : "any";

  return (
    <div className="flex flex-wrap items-center gap-2">
      <select
        aria-label="Dates"
        className={control}
        value={value}
        onChange={(e) => {
          const chosen = choices.find((p) => p.id === e.target.value);
          setCustom(e.target.value === "custom");
          if (chosen) onChange({ from: chosen.from, to: chosen.to });
          else if (e.target.value === "any") onChange({ from: "", to: "" });
        }}
      >
        <option value="any">Any date</option>
        {choices.map((p) => (
          <option key={p.id} value={p.id}>{p.label}</option>
        ))}
        <option value="custom">Custom dates</option>
      </select>
      {value === "custom" && (
        <>
          <span className="text-[13px] text-muted">From</span>
          <input type="date" aria-label="From date" className={`${control} date-field`} value={range.from} max={range.to || undefined} onChange={(e) => onChange({ from: e.target.value, to: range.to })} />
          <span className="text-[13px] text-muted">to</span>
          <input type="date" aria-label="To date" className={`${control} date-field`} value={range.to} min={range.from || undefined} onChange={(e) => onChange({ from: range.from, to: e.target.value })} />
        </>
      )}
    </div>
  );
}

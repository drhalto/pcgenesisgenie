import { useEffect, useState } from "react";
import type { HitKind, ListKind } from "./api";

export type Route =
  | { page: "home" }
  | { page: "new-journal" }
  | { page: "connect" }
  | { page: "list"; kind: ListKind; filter?: string; q: string; year?: number; from: string; to: string }
  | { page: "record"; kind: "account" | "vendor" | "po" | "check" | "journal" | "receipt" | "receivable"; id: string; from: string; to: string };

const LISTS: ListKind[] = ["vendors", "claims", "checks", "orders", "receivables", "receipts", "accounts", "journals"];

/** Which list a kind of record belongs to. */
export const LIST_OF: { [K in HitKind]: ListKind } = { vendor: "vendors", claim: "claims", check: "checks", po: "orders", account: "accounts", journal: "journals", receipt: "receipts", receivable: "receivables" };

function parse(hash: string): Route {
  const [path, extra = ""] = hash.replace(/^#\/?/, "").split("?");
  const parts = path.split("/").map(decodeURIComponent);
  const range = new URLSearchParams(extra);
  const [from, to] = [range.get("from") ?? "", range.get("to") ?? ""];
  if (parts[0] === "list" && LISTS.includes(parts[1] as ListKind)) {
    const more = new URLSearchParams(extra);
    return { page: "list", kind: parts[1] as ListKind, filter: parts[2] || undefined, q: more.get("q") ?? "", year: more.has("year") ? Number(more.get("year")) : undefined, from, to };
  }
  if (parts[0] === "new-journal") return { page: "new-journal" };
  if (parts[0] === "connect") return { page: "connect" };
  if (parts.length === 2 && ["account", "vendor", "po", "check", "journal", "receipt", "receivable"].includes(parts[0])) {
    return { page: "record", kind: parts[0] as "account", id: parts[1], from, to };
  }
  return { page: "home" };
}

export function useRoute(): Route {
  const [route, setRoute] = useState<Route>(() => parse(window.location.hash));
  useEffect(() => {
    const onChange = () => setRoute(parse(window.location.hash));
    window.addEventListener("hashchange", onChange);
    return () => window.removeEventListener("hashchange", onChange);
  }, []);
  return route;
}

/** Link target for a list, optionally on one filter and narrowed to some words. */
export function listHref(kind: ListKind, filter?: string, q?: string, year?: number, from?: string, to?: string): string {
  const more = new URLSearchParams();
  if (q) more.set("q", q);
  if (year !== undefined) more.set("year", String(year));
  if (from) more.set("from", from);
  if (to) more.set("to", to);
  const extra = more.toString();
  return `#/list/${kind}${filter ? `/${filter}` : ""}${extra ? `?${extra}` : ""}`;
}

/** A vendor's or an account's page narrowed to some dates. */
export function rangeHref(kind: "vendor" | "account", id: string | number, from: string, to: string): string {
  const more = new URLSearchParams();
  if (from) more.set("from", from);
  if (to) more.set("to", to);
  const extra = more.toString();
  return `#/${kind}/${encodeURIComponent(String(id))}${extra ? `?${extra}` : ""}`;
}

/** Link target for a record. A claim opens on its vendor's page. */
export function href(kind: HitKind, id: string | number): string {
  const text = String(id);
  if (kind === "claim") return `#/vendor/${encodeURIComponent(text.split("-")[0])}`;
  return `#/${kind}/${encodeURIComponent(text)}`;
}

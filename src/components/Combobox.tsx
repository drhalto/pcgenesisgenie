import { useEffect, useId, useRef, useState, type ReactNode } from "react";

interface Props<T> {
  label: string;
  /** Text shown when something is chosen. */
  selected: string;
  placeholder: string;
  search: (query: string) => Promise<T[]>;
  keyOf: (item: T) => string;
  render: (item: T) => ReactNode;
  onSelect: (item: T) => void;
  onClear?: () => void;
  invalid?: boolean;
  emptyText: string;
}

/**
 * A type-to-search picker following the WAI-ARIA combobox pattern: arrow keys move through the
 * list, Enter chooses, Escape closes.
 */
export function Combobox<T>({ label, selected, placeholder, search, keyOf, render, onSelect, onClear, invalid, emptyText }: Props<T>) {
  const listId = useId();
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [items, setItems] = useState<T[]>([]);
  const [active, setActive] = useState(0);
  const box = useRef<HTMLDivElement>(null);
  const latest = useRef(0);

  useEffect(() => {
    if (!open) return;
    const ticket = ++latest.current;
    search(query).then((found) => {
      if (ticket === latest.current) {
        setItems(found);
        setActive(0);
      }
    });
    // `search` is stable for the life of a row.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [open, query]);

  useEffect(() => {
    if (!open) return;
    const onDown = (event: MouseEvent) => {
      if (!box.current?.contains(event.target as Node)) setOpen(false);
    };
    document.addEventListener("mousedown", onDown);
    return () => document.removeEventListener("mousedown", onDown);
  }, [open]);

  const choose = (item: T) => {
    onSelect(item);
    setOpen(false);
    setQuery("");
  };

  return (
    <div ref={box} className="relative">
      <input
        className="field"
        role="combobox"
        aria-label={label}
        aria-expanded={open}
        aria-controls={listId}
        aria-autocomplete="list"
        aria-activedescendant={open && items[active] ? `${listId}-${active}` : undefined}
        aria-invalid={invalid || undefined}
        autoComplete="off"
        placeholder={placeholder}
        value={open ? query : selected}
        onFocus={() => setOpen(true)}
        onChange={(event) => {
          setQuery(event.target.value);
          setOpen(true);
          if (event.target.value === "" && selected && onClear) onClear();
        }}
        onKeyDown={(event) => {
          if (event.key === "ArrowDown") {
            event.preventDefault();
            setOpen(true);
            setActive((i) => Math.min(i + 1, items.length - 1));
          } else if (event.key === "ArrowUp") {
            event.preventDefault();
            setActive((i) => Math.max(i - 1, 0));
          } else if (event.key === "Enter" && open && items[active]) {
            event.preventDefault();
            choose(items[active]);
          } else if (event.key === "Escape" && open) {
            event.preventDefault();
            setOpen(false);
            setQuery("");
          } else if (event.key === "Tab") {
            setOpen(false);
            setQuery("");
          }
        }}
      />
      {open && (
        <ul
          id={listId}
          role="listbox"
          aria-label={label}
          className="absolute left-0 z-20 mt-1 max-h-72 w-full min-w-[26rem] overflow-auto rounded-md border border-line-strong bg-surface py-1 shadow-lg"
        >
          {items.length === 0 && <li className="px-3 py-2 text-muted">{emptyText}</li>}
          {items.map((item, index) => (
            <li
              key={keyOf(item)}
              id={`${listId}-${index}`}
              role="option"
              aria-selected={index === active}
              className={`cursor-pointer px-3 py-2 ${index === active ? "bg-ledger-soft" : ""}`}
              onMouseEnter={() => setActive(index)}
              onMouseDown={(event) => {
                event.preventDefault();
                choose(item);
              }}
            >
              {render(item)}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

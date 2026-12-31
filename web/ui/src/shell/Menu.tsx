/** What the menu of every product is made of, under its main pages. */
import { useId, useState, type ReactNode } from 'react';

/** A part of the menu with its own heading. */
export function MenuSection({ title, children }: { title: string; children: ReactNode }) {
  const id = useId();
  return (
    <section className="pl-side__section" aria-labelledby={id}>
      <h2 id={id}>{title}</h2>
      {children}
    </section>
  );
}

/** A number after a page in the menu. `more` says that there are more than were counted. */
export function MenuCount({ count, more = false, label }: { count: number; more?: boolean; label: string }) {
  if (count === 0) return null;
  return (
    <span className="pl-side__count">
      {count}
      {more && '+'}
      <span className="pl-hidden"> {label}</span>
    </span>
  );
}

/**
 * Keeps a list in the menu short, with a button for the rest. The item that
 * `isCurrent` points at is always shown.
 */
export function useFolded<T>(items: T[], isCurrent: (item: T) => boolean = () => false, limit = 7) {
  const [all, setAll] = useState(false);
  let shown = items;
  if (!all && items.length > limit + 1) {
    shown = items.slice(0, limit);
    const current = items.find(isCurrent);
    if (current && !shown.includes(current)) shown = [...shown.slice(0, -1), current];
  }
  const more = items.length > limit + 1 && (
    <button type="button" className="pl-side__more" aria-expanded={all} onClick={() => setAll(!all)}>
      {all ? 'Show fewer' : `Show all ${items.length}`}
    </button>
  );
  return { shown, more };
}

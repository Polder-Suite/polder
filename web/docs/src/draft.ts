/**
 * What someone types on top of values that can change on the server.
 * A field they did not touch follows the server. A field that both changed is a
 * conflict, and the person chooses.
 *
 * What was typed is also kept in this browser until it is saved.
 */
import { useState } from 'react';
import { store } from './data';

export type Typed = Record<string, { value: string; base: string } | undefined>;

export function useDraft<F extends string>(current: Record<F, string>, initial: Typed = {}) {
  const [typed, setTyped] = useState<Typed>(initial);
  const fields = Object.keys(current) as F[];
  const value = (field: F) => typed[field]?.value ?? current[field];
  const conflicts = fields.filter((field) => {
    const mine = typed[field];
    return mine !== undefined && current[field] !== mine.base && current[field] !== mine.value;
  });

  return {
    typed,
    value,
    conflicts,
    /** What the person started from, for a field they changed. */
    base: (field: F) => typed[field]?.base ?? current[field],
    /** The fields that saving would change. */
    changed: fields.filter((field) => value(field) !== current[field]),
    set(field: F, next: string) {
      setTyped((old) => {
        const base = old[field]?.base ?? current[field];
        return { ...old, [field]: next === base ? undefined : { value: next, base } };
      });
    },
    /** `next` on top of what is saved now. */
    rebase(field: F, next: string) {
      setTyped((old) => ({ ...old, [field]: { value: next, base: current[field] } }));
    },
    useTheirs(field: F) {
      setTyped((old) => ({ ...old, [field]: undefined }));
    },
    clear: () => setTyped({}),
  };
}

/** A draft that is kept in this browser. */
export interface Stored {
  typed: Typed;
  note: string;
  at: string;
  /** Text that was replaced by someone else's, and not thrown away yet. */
  aside?: string;
}

export const draftKey = (person: string, what: string) => `polder-docs.draft.${person}.${what}`;

export function readDraft(key: string): Stored | undefined {
  try {
    const found = JSON.parse(store.get(key) ?? 'null') as Stored | null;
    if (!found || typeof found.typed !== 'object' || found.typed === null) return undefined;
    for (const field of Object.values(found.typed)) {
      if (field && (typeof field.value !== 'string' || typeof field.base !== 'string')) return undefined;
    }
    const aside = typeof found.aside === 'string' ? found.aside : undefined;
    return { typed: found.typed, note: String(found.note ?? ''), at: String(found.at ?? ''), aside };
  } catch {
    return undefined;
  }
}

/** Without anything typed there is nothing to keep. */
export function writeDraft(key: string, typed: Typed, note: string, aside?: string) {
  if (Object.values(typed).every((field) => field === undefined) && aside === undefined) store.remove(key);
  else store.set(key, JSON.stringify({ typed, note, aside, at: new Date().toISOString() } satisfies Stored));
}

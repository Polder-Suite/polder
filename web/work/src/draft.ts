/**
 * What someone types on top of values that can change on the server.
 * A field they did not touch follows the server. A field that both changed is a
 * conflict, and the person chooses.
 */
import { useState } from 'react';

type Typed = Record<string, { value: string; base: string } | undefined>;

export function useDraft<F extends string>(current: Record<F, string>) {
  const [typed, setTyped] = useState<Typed>({});
  const fields = Object.keys(current) as F[];
  const value = (field: F) => typed[field]?.value ?? current[field];
  const conflicts = fields.filter((field) => {
    const mine = typed[field];
    return mine !== undefined && current[field] !== mine.base && current[field] !== mine.value;
  });

  return {
    value,
    conflicts,
    /** The fields that saving would change. */
    changed: fields.filter((field) => value(field) !== current[field]),
    set(field: F, next: string) {
      setTyped((old) => {
        const base = old[field]?.base ?? current[field];
        return { ...old, [field]: next === base ? undefined : { value: next, base } };
      });
    },
    keepMine(field: F) {
      setTyped((old) => ({ ...old, [field]: { value: value(field), base: current[field] } }));
    },
    useTheirs(field: F) {
      setTyped((old) => ({ ...old, [field]: undefined }));
    },
    clear: () => setTyped({}),
  };
}

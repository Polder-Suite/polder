import { api } from './api';
import { useData } from './useData';

export interface Person {
  id: string;
  key: string;
  name: string;
  email: string | null;
}

/** Everyone in the workspace. */
export function usePeople() {
  return useData('/v1/people', (signal) => api.all<Person>('/v1/people', { signal }));
}

/** A key suggestion from a name: `Noor Bakker` becomes `noor-bakker`. */
export function suggestKey(name: string): string {
  return name
    .normalize('NFKD')
    .replace(/\p{M}/gu, '')
    .toLowerCase()
    .replace(/[^a-z0-9_]+/g, '-')
    .slice(0, 64)
    .replace(/^-+|-+$/g, '');
}

/** The form the server accepts, for the `pattern` of an input. */
export const KEY_PATTERN = '[a-z0-9_\\-]{1,64}';

import { api } from './api';
import { useSharedData } from './shared';

export interface Person {
  id: string;
  key: string;
  name: string;
  email: string | null;
  /** `active` has an account here, and `invited` has an open invitation of Hub. */
  sign_in: 'active' | 'invited' | 'none';
  /** The end of an open invitation. */
  link_expires_at: string | null;
  /** Is known in Polder Hub. */
  linked: boolean;
  /** Deleted their account. Their work names them, and they cannot be chosen anymore. */
  deleted?: boolean;
}

/** Everyone in the organisation. Without `wanted` nothing is asked. */
export function usePeople(wanted = true) {
  return useSharedData(wanted ? '/v1/people' : null, (signal) => api.all<Person>('/v1/people', { signal }));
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

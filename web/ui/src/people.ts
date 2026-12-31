import { api } from './api';
import { useData } from './useData';

export interface Person {
  id: string;
  key: string;
  name: string;
  email: string | null;
  /** `active` can sign in, and `invited` has an open invitation. */
  sign_in: 'active' | 'invited' | 'none';
  /** The end of an open invitation, or of an open link for a new password. */
  link_expires_at: string | null;
  /** Signs in with Polder Hub. */
  linked: boolean;
}

/** Everyone in the workspace. */
export function usePeople() {
  return useData('/v1/people', (signal) => api.all<Person>('/v1/people', { signal }));
}

/** The page where someone chooses a password. */
export const SET_PASSWORD_PATH = '/set-password';

/** The secret goes after the `#`, so that it does not end up in the logs of servers and proxies. */
export function signInLink(secret: string): string {
  return `${window.location.origin}${SET_PASSWORD_PATH}#${secret}`;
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

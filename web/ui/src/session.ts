import { createContext, useContext } from 'react';
import type { InstalledProduct } from './products';
import type { Theme } from './theme';

/** The body of `GET /v1/session`. */
export interface Session {
  product: string;
  organisation: { name: string };
  person: { key: string; name: string };
  permissions: string[];
  /** The role in the organisation. Null for a service, and before a product heard of roles. */
  role?: 'admin' | 'member' | null;
  /** What the profile in Polder Hub says. Null when never chosen there. */
  theme?: Theme | null;
  /** The products of this installation, with this one. */
  products: InstalledProduct[];
}

export interface SessionValue extends Session {
  can: (permission: string) => boolean;
  signOut: () => Promise<void>;
}

export const SessionContext = createContext<SessionValue | null>(null);

export function useSession(): SessionValue {
  const session = useContext(SessionContext);
  if (!session) throw new Error('useSession works only inside PolderApp');
  return session;
}

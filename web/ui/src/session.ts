import { createContext, useContext } from 'react';
import type { InstalledProduct } from './products';

/** The body of `GET /v1/session`. */
export interface Session {
  product: string;
  workspace: { name: string };
  person: { key: string; name: string };
  permissions: string[];
  /** Only Hub says this. */
  has_password?: boolean;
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

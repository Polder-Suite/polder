import { createContext, useContext } from 'react';

import type { HubLink } from './hub';
import type { InstalledProduct } from './products';

/** The body of `GET /v1/session`. */
export interface Session {
  product: string;
  workspace: { name: string };
  person: { key: string; name: string };
  permissions: string[];
  /** The products of this installation, with this one. */
  products: InstalledProduct[];
  sign_in: {
    /** The Hub that people sign in with. */
    with: HubLink | null;
    /** Whether your account here is linked to one there. */
    linked: boolean;
    /** `not_used` for someone who only signs in with Hub. */
    password: 'set' | 'none' | 'not_used';
  };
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

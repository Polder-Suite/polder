/**
 * Signing in with the provider of this Hub: GitHub or an OpenID Connect provider. Hub asks
 * it; the screens only send people there and back. Nothing goes there until someone
 * presses the button.
 */
import { useEffect, useState } from 'react';
import { api, ApiError, browser, Button, useData, type ButtonProps, type Redirect } from '@polder/ui';
import { GoogleButton } from './google';

/** The pages that the providers send people back to. */
export const RETURN_PATHS = ['/github', '/oidc'];
const STORED = 'polder.hub.sign-in';

/** What was started, to try again after coming back. Invitations and setup codes are not kept. */
interface Started {
  return_to: string;
  from: 'page' | 'invitation' | 'setup';
}

export function started(): Started {
  try {
    const found = JSON.parse(window.sessionStorage.getItem(STORED) ?? '') as Started;
    const from = found.from === 'invitation' || found.from === 'setup' ? found.from : 'page';
    return { return_to: String(found.return_to), from };
  } catch {
    return { return_to: '/', from: 'page' };
  }
}

export function useProviderSignIn(options: {
  returnTo: string;
  invitation?: string;
  /** With an invitation, on an installation that has terms. */
  acceptTerms?: boolean;
  /** For the first account on the server. */
  setup?: { code: string; organisation: string };
  /** When the server turns out to have an account already. */
  onAlreadySetUp?: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();

  // The back button can bring this page back as it was left, with the button still busy.
  useEffect(() => {
    const back = (event: PageTransitionEvent) => event.persisted && setBusy(false);
    window.addEventListener('pageshow', back);
    return () => window.removeEventListener('pageshow', back);
  }, []);

  async function start() {
    setBusy(true);
    setError(undefined);
    const { returnTo: return_to, invitation, setup, acceptTerms: accept_terms } = options;
    const from: Started['from'] = invitation !== undefined ? 'invitation' : setup ? 'setup' : 'page';
    try {
      window.sessionStorage.setItem(STORED, JSON.stringify({ return_to, from }));
    } catch {
      // Trying again then starts at the products.
    }
    try {
      browser.go((await api.post<Redirect>('/v1/login/start', { return_to, invitation, setup, accept_terms })).redirect);
    } catch (caught) {
      if (caught instanceof ApiError && caught.code === 'already_set_up' && options.onAlreadySetUp) {
        setBusy(false);
        return options.onAlreadySetUp();
      }
      setError(caught);
      setBusy(false);
    }
  }
  return { busy, error, start };
}

/** As `GET /v1/setup` says. */
export interface Provider {
  kind: 'github' | 'oidc';
  name: string;
}

/** Not there until Hub has answered. */
export function useProvider(): Provider | undefined {
  return useData('/v1/setup', (signal) => api.get<{ provider: Provider }>('/v1/setup', { signal })).data?.provider;
}

/** Works before Hub has said which provider it is, and then only says "Log in". */
export function ProviderButton({ provider, children, ...props }: ButtonProps & { provider?: Provider }) {
  return (
    <Button size="large" {...props}>
      {provider?.kind === 'github' && (
        <svg width="18" height="18" viewBox="0 0 16 16" fill="currentColor" aria-hidden="true">
          <path d="M8 0C3.58 0 0 3.58 0 8c0 3.54 2.29 6.53 5.47 7.59.4.07.55-.17.55-.38 0-.19-.01-.82-.01-1.49-2.01.37-2.53-.49-2.69-.94-.09-.23-.48-.94-.82-1.13-.28-.15-.68-.52-.01-.53.63-.01 1.08.58 1.23.82.72 1.21 1.87.87 2.33.66.07-.52.28-.87.51-1.07-1.78-.2-3.64-.89-3.64-3.95 0-.87.31-1.59.82-2.15-.08-.2-.36-1.02.08-2.12 0 0 .67-.21 2.2.82a7.4 7.4 0 0 1 4 0c1.53-1.04 2.2-.82 2.2-.82.44 1.1.16 1.92.08 2.12.51.56.82 1.27.82 2.15 0 3.07-1.87 3.75-3.65 3.95.29.25.54.73.54 1.48 0 1.07-.01 1.93-.01 2.2 0 .21.15.46.55.38A8.01 8.01 0 0 0 16 8c0-4.42-3.58-8-8-8Z" />
        </svg>
      )}
      {children ?? (provider ? `Log in with ${provider.name}` : 'Log in')}
    </Button>
  );
}

/** Only next to GitHub: an installation with its own provider has no use for it. */
export function OtherProviders({ provider }: { provider?: Provider }) {
  return provider?.kind === 'github' ? <GoogleButton /> : null;
}

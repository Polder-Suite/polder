import { useCallback, useEffect, useState, type ComponentType } from 'react';
import { api, ApiError, onUnauthorized } from '../api';
import { serverOrigin } from '../base';
import { ErrorState, LoadingState } from '../components/states';
import { browser, removeSignInHash, SIGN_IN_HASH, SIGN_IN_LINK_PATH, SIGNED_IN_PATH } from '../hub';
import { matchPath, navigate, usePath, type Route } from '../router';
import { SessionContext, type Session } from '../session';
import { forget, signedOut } from './autoSignIn';
import { Gate, type DoorProps } from './Gate';
import { Layout, type LayoutProps } from './Layout';
import { ProductDoor } from './ProductDoor';
import { SignedInScreen } from './SignedInScreen';
import { adoptTheme } from '../theme';
import { takeCarried } from '../workspaces';
import { SignInLinkScreen } from './SignInLinkScreen';
import { WorkspacesProvider } from './WorkspacesProvider';

export interface AppProps extends LayoutProps {
  /** For someone who is not signed in. */
  door?: ComponentType<DoorProps>;
  /** Pages that sign someone in, whoever is signed in now. */
  entrances?: Record<string, ComponentType<DoorProps>>;
  /** Pages for someone who is signed in, without the menus around them. */
  gates?: Route[];
}

/** Hub is not under the path of this product, so this is not a call to `api`. */
async function endSession(url: string) {
  const answer = await fetch(url, { method: 'DELETE', credentials: 'same-origin' });
  // Without a session there is nothing to end.
  if (!answer.ok && answer.status !== 401) {
    throw new ApiError(answer.status, 'sign_out_failed', 'You are still signed in', 'Try again');
  }
}

type Status =
  | { at: 'loading' }
  | { at: 'failed'; error: unknown }
  | { at: 'out'; notice?: string }
  | { at: 'in'; session: Session };

const PRODUCT_ENTRANCES = { [SIGNED_IN_PATH]: SignedInScreen, [SIGN_IN_LINK_PATH]: SignInLinkScreen };

/** The doors are those of a product, unless Hub brings its own. */
export function PolderApp({ door: Door = ProductDoor, entrances = PRODUCT_ENTRANCES, gates = [], ...layout }: AppProps) {
  const { product, productName } = layout;
  // Before anything reads the address.
  useState(takeCarried);
  const path = usePath();
  const name = `Polder ${productName}`;
  const [status, setStatus] = useState<Status>({ at: 'loading' });
  const signedIn = useCallback((session: Session) => setStatus({ at: 'in', session }), []);

  const load = useCallback(async () => {
    let found: Status;
    try {
      found = { at: 'in', session: await api.get<Session>('/v1/session') };
    } catch (error) {
      const isOut = error instanceof ApiError && error.status === 401;
      found = isOut ? { at: 'out' } : { at: 'failed', error };
    }
    // Someone can be signed in already, by the page they came to.
    setStatus((old) => (old.at === 'in' ? old : found));
  }, []);
  useEffect(() => void load(), [load]);

  // The profile decides, also over what this browser had.
  const theme = status.at === 'in' ? status.session.theme : undefined;
  useEffect(() => {
    if (theme) adoptTheme(theme);
  }, [theme]);

  // Signed in already, so there is nothing to start.
  useEffect(() => {
    if (status.at === 'in' && window.location.hash === SIGN_IN_HASH) removeSignInHash();
  }, [status.at]);

  // The address stays, so that signing in again brings you back to the same page.
  useEffect(
    () =>
      onUnauthorized(() =>
        setStatus((old) =>
          old.at === 'in' ? { at: 'out', notice: 'You are signed out. Sign in again to continue.' } : old,
        ),
      ),
    [],
  );

  /**
   * A product also ends the session at Hub, or it would sign straight back in, and ends
   * on the page of Hub with the button. A page can only do that when Hub is at the same
   * address. Otherwise this tab does not start signing in by itself anymore.
   */
  async function signOut(session: Session) {
    const hub = session.products.find((found) => found.key === 'hub')?.url;
    const isNear = hub != null && new URL(hub).origin === serverOrigin();
    if (isNear) await endSession(`${hub}/v1/session`);
    await api.delete('/v1/session');
    if (isNear) forget();
    else signedOut();
    if (hub) {
      browser.go(`${hub}/sign-in`);
    } else {
      // This is Hub.
      navigate('/');
      setStatus({ at: 'out' });
    }
  }

  const Entrance = entrances[path];
  if (Entrance) {
    const current = status.at === 'in' ? status.session : undefined;
    return <Entrance product={product} name={name} current={current} onDone={signedIn} />;
  }

  switch (status.at) {
    case 'loading':
      return <LoadingState />;
    case 'failed':
      return (
        <Gate product={product} title={name}>
          <ErrorState
            error={status.error}
            onRetry={() => {
              setStatus({ at: 'loading' });
              void load();
            }}
          />
        </Gate>
      );
    case 'out':
      return <Door product={product} name={name} notice={status.notice} onDone={signedIn} />;
    case 'in': {
      const { session } = status;
      const value = {
        ...session,
        can: (permission: string) => session.permissions.includes(permission),
        signOut: () => signOut(session),
      };
      let page = <Layout {...layout} />;
      for (const route of gates) {
        const params = matchPath(route.path, path);
        if (params) page = <>{route.render(params)}</>;
      }
      // Pages without the menus, such as signing in somewhere, need no workspaces.
      const inApp = !gates.some((route) => matchPath(route.path, path));
      return (
        <SessionContext.Provider value={value}>
          {inApp ? (
            // Another organisation has other workspaces and another choice.
            <WorkspacesProvider key={session.organisation.name} hub={product === 'hub'}>
              {page}
            </WorkspacesProvider>
          ) : (
            page
          )}
        </SessionContext.Provider>
      );
    }
  }
}

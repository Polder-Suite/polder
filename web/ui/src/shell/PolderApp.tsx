import { useCallback, useEffect, useState, type ComponentType } from 'react';
import { api, ApiError, onUnauthorized } from '../api';
import { ErrorState, LoadingState } from '../components/states';
import { removeSignInHash, SIGN_IN_HASH, SIGN_IN_LINK_PATH, SIGNED_IN_PATH } from '../hub';
import { matchPath, navigate, usePath, type Route } from '../router';
import { SessionContext, type Session } from '../session';
import { Gate, type DoorProps } from './Gate';
import { Layout, type LayoutProps } from './Layout';
import { ProductDoor } from './ProductDoor';
import { SignedInScreen } from './SignedInScreen';
import { SignInLinkScreen } from './SignInLinkScreen';

export interface AppProps extends LayoutProps {
  /** For someone who is not signed in. */
  door?: ComponentType<DoorProps>;
  /** Pages that sign someone in, whoever is signed in now. */
  entrances?: Record<string, ComponentType<DoorProps>>;
  /** Pages for someone who is signed in, without the menus around them. */
  gates?: Route[];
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
        async signOut() {
          await api.delete('/v1/session');
          navigate('/');
          setStatus({ at: 'out' });
        },
      };
      let page = <Layout {...layout} />;
      for (const route of gates) {
        const params = matchPath(route.path, path);
        if (params) page = <>{route.render(params)}</>;
      }
      return <SessionContext.Provider value={value}>{page}</SessionContext.Provider>;
    }
  }
}

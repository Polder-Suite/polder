import { useCallback, useEffect, useState } from 'react';
import { api, ApiError, onUnauthorized } from '../api';
import { SIGNED_IN_PATH, type HubLink } from '../hub';
import { ErrorState, LoadingState } from '../components/states';
import { SET_PASSWORD_PATH } from '../people';
import { matchPath, navigate, usePath } from '../router';
import { SessionContext, type Session } from '../session';
import { Gate, SetupScreen, SignInScreen } from './Gate';
import { Layout, type LayoutProps } from './Layout';
import { SetPasswordScreen } from './SetPasswordScreen';
import { SignedInScreen } from './SignedInScreen';

type Status =
  | { at: 'loading' }
  | { at: 'failed'; error: unknown }
  | { at: 'setup' }
  | { at: 'signin'; notice?: string }
  | { at: 'in'; session: Session };

export function PolderApp(props: LayoutProps) {
  const { product, productName } = props;
  const path = usePath();
  const name = `Polder ${productName}`;
  const [hub, setHub] = useState<HubLink | null>(null);
  const [status, setStatus] = useState<Status>({ at: 'loading' });
  const signedIn = useCallback((session: Session) => setStatus({ at: 'in', session }), []);

  const load = useCallback(async () => {
    setStatus({ at: 'loading' });
    try {
      const setup = await api.get<{ needed: boolean; sign_in_with: HubLink | null }>('/v1/setup');
      setHub(setup.sign_in_with);
      if (setup.needed) return setStatus({ at: 'setup' });
      signedIn(await api.get<Session>('/v1/session'));
    } catch (error) {
      if (error instanceof ApiError && error.status === 401) setStatus({ at: 'signin' });
      else setStatus({ at: 'failed', error });
    }
  }, [signedIn]);

  // First that page signs someone in. Then it goes to another one, and this loads.
  const returning = product !== 'hub' && path === SIGNED_IN_PATH;
  useEffect(() => {
    if (!returning) void load();
  }, [load, returning]);

  // The address stays, so that signing in again brings you back to the same page.
  useEffect(
    () =>
      onUnauthorized(() =>
        setStatus((old) =>
          old.at === 'in' ? { at: 'signin', notice: 'You are signed out. Sign in again to continue.' } : old,
        ),
      ),
    [],
  );

  if (returning) return <SignedInScreen product={product} name={name} />;

  // Works for everyone, signed in or not.
  if (path === SET_PASSWORD_PATH) {
    return (
      <SetPasswordScreen
        product={product}
        current={status.at === 'in' ? status.session : undefined}
        onDone={(session) => {
          signedIn(session);
          navigate('/', { replace: true });
        }}
      />
    );
  }

  switch (status.at) {
    case 'loading':
      return <LoadingState />;
    case 'failed':
      return (
        <Gate product={product} title={name}>
          <ErrorState error={status.error} onRetry={() => void load()} />
        </Gate>
      );
    case 'setup':
      return (
        <SetupScreen
          product={product}
          name={name}
          onDone={signedIn}
          onAlreadyDone={() => setStatus({ at: 'signin', notice: 'This server is already set up. Sign in.' })}
        />
      );
    case 'signin':
      return <SignInScreen product={product} name={name} notice={status.notice} hub={hub} onDone={signedIn} />;
    case 'in': {
      const { session } = status;
      const value = {
        ...session,
        can: (permission: string) => session.permissions.includes(permission),
        async signOut() {
          await api.delete('/v1/session');
          navigate('/');
          setStatus({ at: 'signin' });
        },
      };
      let page = <Layout {...props} />;
      for (const route of props.gates ?? []) {
        const params = matchPath(route.path, path);
        if (params) page = <>{route.render(params)}</>;
      }
      return (
        <SessionContext.Provider value={value}>
          {page}
        </SessionContext.Provider>
      );
    }
  }
}

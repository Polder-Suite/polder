import { useCallback, useEffect, useState } from 'react';
import { api, ApiError, onUnauthorized } from '../api';
import { ErrorState, LoadingState } from '../components/states';
import { navigate } from '../router';
import { SessionContext, type Session } from '../session';
import { Gate, SetupScreen, SignInScreen } from './Gate';
import { Layout, type LayoutProps } from './Layout';

type Status =
  | { at: 'loading' }
  | { at: 'failed'; error: unknown }
  | { at: 'setup' }
  | { at: 'signin'; notice?: string }
  | { at: 'in'; session: Session };

export function PolderApp(props: LayoutProps) {
  const { product, productName } = props;
  const name = `Polder ${productName}`;
  const [status, setStatus] = useState<Status>({ at: 'loading' });
  const signedIn = useCallback((session: Session) => setStatus({ at: 'in', session }), []);

  const load = useCallback(async () => {
    setStatus({ at: 'loading' });
    try {
      const setup = await api.get<{ needed: boolean }>('/v1/setup');
      if (setup.needed) return setStatus({ at: 'setup' });
      signedIn(await api.get<Session>('/v1/session'));
    } catch (error) {
      if (error instanceof ApiError && error.status === 401) setStatus({ at: 'signin' });
      else setStatus({ at: 'failed', error });
    }
  }, [signedIn]);

  useEffect(() => void load(), [load]);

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
      return <SignInScreen product={product} name={name} notice={status.notice} onDone={signedIn} />;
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
      return (
        <SessionContext.Provider value={value}>
          <Layout {...props} />
        </SessionContext.Provider>
      );
    }
  }
}

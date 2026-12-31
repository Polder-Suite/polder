/** Signing in to a product, and connecting it the first time. Both happen at Hub. */
import { useEffect, useState } from 'react';
import { api, ApiError } from '../api';
import { Button } from '../components/Button';
import { Banner } from '../components/display';
import { TextField } from '../components/fields';
import { ErrorState, LoadingState } from '../components/states';
import { browser, HUB, removeSignInHash, SIGN_IN_HASH, type HubLink, type Redirect } from '../hub';
import { useData } from '../useData';
import { Gate, useSubmit, type DoorProps } from './Gate';

/** The body of `GET /v1/hub/state`. */
interface State {
  hub: HubLink;
  /** `has_accounts` is a product from before Hub. */
  state: 'new' | 'has_accounts' | 'connected';
}

export function ProductDoor(props: DoorProps) {
  const { product, name } = props;
  const found = useData('/v1/hub/state', (signal) => api.get<State>('/v1/hub/state', { signal }));
  if (!found.data) {
    return found.error === undefined ? (
      <LoadingState />
    ) : (
      <Gate product={product} title={name}>
        <ErrorState error={found.error} onRetry={() => void found.refetch()} />
      </Gate>
    );
  }
  const { hub, state } = found.data;
  if (state === 'connected') return <SignInScreen {...props} />;
  return <ConnectScreen {...props} hub={hub} hasAccounts={state === 'has_accounts'} />;
}

function SignInScreen({ product, name, notice }: DoorProps) {
  const { busy, error, onSubmit, run } = useSubmit(async () => {
    const page = window.location.pathname + window.location.search;
    browser.go((await api.post<Redirect>('/v1/hub/sign-in', { return_to: page })).redirect);
  });
  // Someone came from Hub. The hash goes first, so that an error or signing out does not start it again.
  useEffect(() => {
    if (window.location.hash !== SIGN_IN_HASH) return;
    removeSignInHash();
    void run();
  }, []);
  return (
    <Gate product={product} title={`Sign in to ${name}`}>
      {notice && error === undefined && <Banner>{notice}</Banner>}
      {error !== undefined && <ErrorState error={error} />}
      <form onSubmit={onSubmit}>
        <Button type="submit" size="large" busy={busy} autoFocus>
          Sign in with {HUB}
        </Button>
      </form>
    </Gate>
  );
}

function ConnectScreen({ product, name, hub, hasAccounts }: DoorProps & { hub: HubLink; hasAccounts: boolean }) {
  const [key, setKey] = useState('');
  const [password, setPassword] = useState('');
  const { busy, error, onSubmit } = useSubmit(async () => {
    const body = hasAccounts ? { key: key.trim(), password } : {};
    browser.go((await api.post<Redirect>('/v1/hub/connect', body)).redirect);
  });
  const wait = error instanceof ApiError ? error.retryAfter : undefined;
  return (
    <Gate product={product} title={`Connect ${name}`}>
      {hasAccounts ? (
        <p>
          People now sign in with {HUB}. Everybody keeps their account and permissions here. Show first that you have all
          permissions in {name}, with the key and password that you had here.
        </p>
      ) : (
        <p>People sign in with {HUB}. You go there to approve {name}, and become the first person here.</p>
      )}
      <p>
        You need to be an administrator of {HUB} at <a href={hub.address}>{hub.address}</a>.
      </p>
      {error !== undefined && <ErrorState error={error} />}
      {wait !== undefined && <p>You can try again in {wait} seconds.</p>}
      <form onSubmit={onSubmit}>
        {hasAccounts && (
          <>
            <TextField
              label="Your key here"
              value={key}
              onChange={(event) => setKey(event.target.value)}
              autoComplete="username"
              autoCapitalize="none"
              autoFocus
              required
            />
            <TextField
              label="Your password here"
              type="password"
              value={password}
              onChange={(event) => setPassword(event.target.value)}
              autoComplete="current-password"
              required
            />
          </>
        )}
        <Button type="submit" size="large" busy={busy} autoFocus={!hasAccounts}>
          Connect to {HUB}
        </Button>
      </form>
    </Gate>
  );
}

import { useEffect, useRef, useState } from 'react';
import { api } from '../api';
import { Button, LinkButton } from '../components/Button';
import { TextField } from '../components/fields';
import type { Product } from '../components/ProductIcon';
import { ErrorState, LoadingState } from '../components/states';
import { browser, HUB, SIGNED_IN_PATH } from '../hub';
import { navigate } from '../router';
import { Gate, useSubmit } from './Gate';

/** The body of `POST /v1/hub/finish`. */
type Result =
  | { result: 'signed_in' | 'linked'; return_to: string }
  | { result: 'connected'; return_to: string; redirect: string | null }
  | Unknown;

/** Someone signed in at Hub, and this product does not know who they are here. */
interface Unknown {
  result: 'unknown';
  state: string;
  person: { name: string; login: string };
  /** There are accounts here that nobody linked yet. */
  can_claim: boolean;
  /** Everybody in Hub may have an account here. */
  can_join: boolean;
}

/** Where Hub sends people back to, with a code in the address. */
export function SignedInScreen({ product, name }: { product: Product; name: string }) {
  const [unknown, setUnknown] = useState<Unknown>();
  const [error, setError] = useState<unknown>();
  const started = useRef(false);

  useEffect(() => {
    // The code works once, so this must not run twice.
    if (started.current) return;
    started.current = true;
    const asked = new URLSearchParams(window.location.search);
    // Out of the address bar and the history.
    window.history.replaceState(null, '', SIGNED_IN_PATH);
    const body = { state: asked.get('state') ?? '', code: asked.get('code') ?? '' };
    api.post<Result>('/v1/hub/finish', body).then((answer) => {
      if (answer.result === 'unknown') setUnknown(answer);
      else if (answer.result === 'connected' && answer.redirect) browser.go(answer.redirect);
      else navigate(answer.return_to, { replace: true });
    }, setError);
  }, []);

  if (unknown) return <UnknownScreen product={product} name={name} who={unknown} />;
  return (
    <Gate product={product} title={error === undefined ? `Signing in to ${name}` : 'Signing in did not work'}>
      {error === undefined ? (
        <LoadingState label="One moment…" />
      ) : (
        <>
          <ErrorState error={error} />
          <LinkButton variant="secondary" href="/">
            Go to {name}
          </LinkButton>
        </>
      )}
    </Gate>
  );
}

function UnknownScreen({ product, name, who }: { product: Product; name: string; who: Unknown }) {
  const [key, setKey] = useState('');
  const [password, setPassword] = useState('');
  const { state, person } = who;
  const claim = useSubmit(async () => {
    const body = { state, key: key.trim(), password };
    const answer = await api.post<{ return_to: string }>('/v1/hub/claim-account', body);
    navigate(answer.return_to, { replace: true });
  });
  const join = useSubmit(async () => {
    const answer = await api.post<{ return_to: string }>('/v1/hub/new-account', { state });
    navigate(answer.return_to, { replace: true });
  });
  const error = claim.error ?? join.error;

  return (
    <Gate product={product} title={who.can_claim ? 'Which account is yours?' : 'You have no access yet'}>
      <p>
        You are signed in at {HUB} as {person.name}, and {name} does not know that account.
      </p>
      {error !== undefined && <ErrorState error={error} />}
      {who.can_claim ? (
        <>
          <p>Did you have an account here already? Sign in with its password once. After that you only need {HUB}.</p>
          <form onSubmit={claim.onSubmit}>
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
            <Button type="submit" size="large" busy={claim.busy}>
              Link this account
            </Button>
          </form>
        </>
      ) : (
        <p>Ask someone who manages accounts in {name} for an invitation, and open the link that you get.</p>
      )}
      {who.can_join ? (
        <form onSubmit={join.onSubmit}>
          <Button type="submit" variant="secondary" busy={join.busy}>
            I had no account here
          </Button>
        </form>
      ) : (
        who.can_claim && <p>No account here yet? Ask someone who manages accounts for an invitation.</p>
      )}
      <LinkButton variant="quiet" href="/">
        Back to sign in
      </LinkButton>
    </Gate>
  );
}

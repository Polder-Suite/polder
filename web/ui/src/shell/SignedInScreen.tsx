import { useEffect, useRef, useState } from 'react';
import { api } from '../api';
import { Button, LinkButton } from '../components/Button';
import { TextField } from '../components/fields';
import { ErrorState, LoadingState } from '../components/states';
import { HUB, SIGNED_IN_PATH, type SignedIn } from '../hub';
import { navigate } from '../router';
import { Gate, useSubmit, type DoorProps } from './Gate';

/** The body of `POST /v1/hub/finish`. */
type Result = ({ result: 'signed_in' | 'connected' } & SignedIn) | Unknown;

/** Someone signed in at Hub, and this product does not know who they are here. */
interface Unknown {
  result: 'unknown';
  state: string;
  person: { name: string; login: string };
  /** There are accounts here from before Hub that nobody claimed yet. */
  can_claim: boolean;
  /** Everybody in Hub may have an account here. */
  can_join: boolean;
}

/** Where Hub sends people back to, with a code in the address. */
export function SignedInScreen({ product, name, onDone }: DoorProps) {
  const [unknown, setUnknown] = useState<Unknown>();
  const [error, setError] = useState<unknown>();
  const started = useRef(false);
  function enter({ session, return_to: page }: SignedIn) {
    onDone(session);
    navigate(page, { replace: true });
  }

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
      else enter(answer);
    }, setError);
  }, []);

  if (unknown) return <UnknownScreen product={product} name={name} who={unknown} onDone={enter} />;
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

function UnknownScreen({
  product,
  name,
  who,
  onDone,
}: Pick<DoorProps, 'product' | 'name'> & { who: Unknown; onDone: (answer: SignedIn) => void }) {
  const [key, setKey] = useState('');
  const [password, setPassword] = useState('');
  const { state, person } = who;
  const claim = useSubmit(async () => {
    const body = { state, key: key.trim(), password };
    onDone(await api.post<SignedIn>('/v1/hub/claim-account', body));
  });
  const join = useSubmit(async () => {
    onDone(await api.post<SignedIn>('/v1/hub/new-account', { state }));
  });
  const error = claim.error ?? join.error;

  return (
    <Gate product={product} title={who.can_claim ? 'Which account is yours?' : 'You have no access yet'}>
      <p>
        You are signed in at {HUB} as {person.name}, and {name} does not know you yet.
      </p>
      {error !== undefined && <ErrorState error={error} />}
      {who.can_claim ? (
        <>
          <p>Did you have an account here already? Show it with the password that you had here, once. After
            that you only need {HUB}.</p>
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
              This is my account
            </Button>
          </form>
        </>
      ) : (
        <p>Ask someone who manages accounts in {name} to give you access. They choose you from the people in {HUB}.</p>
      )}
      {who.can_join ? (
        <form onSubmit={join.onSubmit}>
          <Button type="submit" variant="secondary" busy={join.busy}>
            I had no account here
          </Button>
        </form>
      ) : (
        who.can_claim && <p>No account here yet? Ask someone who manages accounts to give you access.</p>
      )}
      <LinkButton variant="quiet" href="/">
        Back to sign in
      </LinkButton>
    </Gate>
  );
}

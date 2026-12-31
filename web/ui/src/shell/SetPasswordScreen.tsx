import { useEffect, useState } from 'react';
import { api } from '../api';
import { Button, LinkButton } from '../components/Button';
import { Banner } from '../components/display';
import { TextField } from '../components/fields';
import type { Product } from '../components/ProductIcon';
import { ErrorState, LoadingState } from '../components/states';
import { browser, HUB, type HubLink, type Redirect } from '../hub';
import { SET_PASSWORD_PATH } from '../people';
import type { Session } from '../session';
import { useData } from '../useData';
import { Gate, useSubmit } from './Gate';

/** The body of `POST /v1/sign-in-links/look-up`. */
interface Invitation {
  workspace: { name: string };
  person: { key: string; name: string };
  is_reset: boolean;
  sign_in_with: HubLink | null;
  can_choose_password: boolean;
}

/** The secret after the `#`, which browsers do not send to the server. */
function useSecret(): string {
  const [secret, setSecret] = useState(() => window.location.hash.slice(1));
  useEffect(() => {
    function read() {
      if (!window.location.hash) return;
      setSecret(window.location.hash.slice(1));
      // Out of the address bar, so that it is not shown, shared or saved as a bookmark.
      window.history.replaceState(null, '', SET_PASSWORD_PATH);
    }
    read();
    // Someone can also paste another link while this page is open.
    window.addEventListener('hashchange', read);
    return () => window.removeEventListener('hashchange', read);
  }, []);
  return secret;
}

export function SetPasswordScreen(props: {
  product: Product;
  /** Who is signed in now, in this browser. */
  current?: Session;
  onDone: (session: Session) => void;
}) {
  const secret = useSecret();
  const link = useData(secret || null, (signal) =>
    api.post<Invitation>('/v1/sign-in-links/look-up', { secret }, { signal }),
  );
  const [password, setPassword] = useState('');
  const [typing, setTyping] = useState(false);
  const atHub = useSubmit(async () => {
    browser.go((await api.post<Redirect>('/v1/sign-in-links/hub', { secret })).redirect);
  });
  const own = useSubmit(async () => {
    props.onDone(await api.post<Session>('/v1/sign-in-links/use', { secret, password }));
  });

  if (!link.data) {
    return (
      <Gate product={props.product} title="Choose a password">
        {link.loading && <LoadingState />}
        {link.error !== undefined && <ErrorState error={link.error} />}
        {!secret && <Banner tone="warning">Open the link that you got again. It is no longer in the address bar.</Banner>}
        {!link.loading && (
          <LinkButton variant="secondary" href="/">
            Go to sign in
          </LinkButton>
        )}
      </Gate>
    );
  }

  const { person, workspace, is_reset, sign_in_with: hub, can_choose_password: canChoose } = link.data;
  const error = own.error ?? atHub.error;
  const { current } = props;
  const isOther = current && (current.person.key !== person.key || current.workspace.name !== workspace.name);
  return (
    <Gate product={props.product} title={hub ? 'Your account' : 'Choose a password'}>
      <p>
        For {person.name} in the workspace {workspace.name}. You are signed in after this
        {is_reset && ', and signed out everywhere else'}.
      </p>
      {isOther && (
        <Banner tone="warning">
          This browser is now signed in as {current.person.name}. That changes to {person.name}.
        </Banner>
      )}
      {error !== undefined && <ErrorState error={error} />}
      {hub && (
        <form onSubmit={atHub.onSubmit}>
          <p>
            Sign in with your own account in {HUB}. From then on that one opens this account. Do you have none yet? Ask
            for an invitation to {HUB} first, and then open this link again.
          </p>
          <Button type="submit" size="large" busy={atHub.busy} autoFocus>
            Continue with {HUB}
          </Button>
        </form>
      )}
      {hub && canChoose && !typing && (
        <Button variant="quiet" onClick={() => setTyping(true)}>
          Choose a password instead
        </Button>
      )}
      {(!hub || typing) && (
        <form onSubmit={own.onSubmit}>
          <TextField
            label="Your key"
            hint="You sign in with this, so remember it."
            value={person.key}
            autoComplete="username"
            readOnly
          />
          <TextField
            label="Password"
            hint="At least 12 characters."
            type="password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            autoComplete="new-password"
            minLength={12}
            maxLength={200}
            autoFocus
            required
          />
          <Button type="submit" size="large" variant={hub ? 'secondary' : 'primary'} busy={own.busy}>
            Save and sign in
          </Button>
        </form>
      )}
    </Gate>
  );
}

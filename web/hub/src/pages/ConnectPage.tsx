import { useState, type FormEvent } from 'react';
import {
  api,
  Banner,
  browser,
  Button,
  Checkbox,
  ErrorState,
  Gate,
  isNotEncrypted,
  LinkButton,
  useSearch,
  useSession,
  type Redirect,
} from '@polder/ui';

/** A product asks to use this Hub. Whoever is here comes from its settings. */
export function ConnectPage() {
  const asked = useSearch();
  const { can, person } = useSession();
  const [accepted, setAccepted] = useState(false);
  const [refused, setRefused] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const name = asked.get('name') ?? '';
  const address = asked.get('address') ?? '';

  async function approve(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      const body = {
        name,
        address,
        state: asked.get('state') ?? '',
        challenge: asked.get('challenge') ?? '',
        accept_http: accepted,
      };
      browser.go((await api.put<Redirect>('/v1/products/approve', body)).redirect);
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  const home = (
    <LinkButton variant="secondary" href="/">
      Go to Polder Hub
    </LinkButton>
  );
  if (!name || !address) {
    return (
      <Gate product="hub" title="Connect a product">
        <p>Start from the product itself. Open “Sign-in settings” there, in the menu under your initials.</p>
        {home}
      </Gate>
    );
  }
  if (refused) {
    return (
      <Gate product="hub" title="Not connected">
        <p>You refused {name}. Nothing changed.</p>
        {home}
      </Gate>
    );
  }
  if (!can('accounts:write')) {
    return (
      <Gate product="hub" title="Connect a product">
        <Banner tone="warning" title="You cannot approve this.">
          You are signed in as {person.name}. Only an administrator of Polder Hub can connect {name}.
        </Banner>
        {home}
      </Gate>
    );
  }
  return (
    <Gate product="hub" title={`Connect ${name}?`}>
      <p>This product asks to use Polder Hub for signing in:</p>
      <dl className="pl-facts">
        <dt>Name</dt>
        <dd>{name}</dd>
        <dt>Address</dt>
        <dd>{address}</dd>
      </dl>
      <p>
        Only approve it when you started this yourself and the address is right. People in Polder Hub can then sign in
        there. It hears their name and key, never their password.
      </p>
      <p>Your account there is linked to your account here, {person.name}.</p>
      {error !== undefined && !isNotEncrypted(error) && <ErrorState error={error} />}
      {(isNotEncrypted(error) || accepted) && (
        <>
          <Banner tone="warning" title="That address is not encrypted.">
            Whoever can see the traffic can sign in there as anybody.
          </Banner>
          <Checkbox
            label="I trust this network"
            checked={accepted}
            onChange={(event) => setAccepted(event.target.checked)}
          />
        </>
      )}
      <form onSubmit={approve}>
        <Button type="submit" size="large" busy={busy}>
          Approve
        </Button>
        <Button variant="secondary" onClick={() => setRefused(true)}>
          Refuse
        </Button>
      </form>
    </Gate>
  );
}

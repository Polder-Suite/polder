import { useState } from 'react';
import { api } from '../api';
import { Button } from '../components/Button';
import { Banner } from '../components/display';
import { ErrorState } from '../components/states';
import { navigate } from '../router';
import type { Session } from '../session';
import { useLinkSecret } from '../useLinkSecret';
import { Gate, useSubmit, type DoorProps } from './Gate';

/** For whoever runs the server, when Hub is lost. */
export function SignInLinkScreen({ product, name, onDone }: DoorProps) {
  const secret = useLinkSecret();
  const [wasUsed, setUsed] = useState(false);
  const { busy, error, onSubmit } = useSubmit(async () => {
    setUsed(true);
    onDone(await api.post<Session>('/v1/sign-in-links/use', { secret }));
    navigate('/', { replace: true });
  });
  return (
    <Gate product={product} title={`Sign in to ${name}`}>
      {error !== undefined && <ErrorState error={error} />}
      {secret ? (
        <form onSubmit={onSubmit}>
          <p>This link signs you in once, without Polder Hub.</p>
          <Button type="submit" size="large" busy={busy} disabled={wasUsed && error === undefined} autoFocus>
            Sign in
          </Button>
        </form>
      ) : (
        <Banner tone="warning">Open the link again. It is no longer in the address bar.</Banner>
      )}
    </Gate>
  );
}

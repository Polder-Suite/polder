import { useEffect, useRef, useState } from 'react';
import { api, ApiError } from '../api';
import { withBase } from '../base';
import { Button, LinkButton } from '../components/Button';
import { ErrorState, LoadingState } from '../components/states';
import { browser, HUB, SIGNED_IN_PATH, type Redirect, type SignedIn } from '../hub';
import { navigate } from '../router';
import { started as tried } from './autoSignIn';
import { Gate, useSubmit, type DoorProps } from './Gate';

/** Where Hub sends people back to, with a code in the address. */
export function SignedInScreen({ product, name, onDone }: DoorProps) {
  const [error, setError] = useState<unknown>();
  const once = useRef(false);

  useEffect(() => {
    // The code works once, so this must not run twice.
    if (once.current) return;
    once.current = true;
    const asked = new URLSearchParams(window.location.search);
    // Out of the address bar and the history.
    window.history.replaceState(null, '', withBase(SIGNED_IN_PATH));
    const body = { state: asked.get('state') ?? '', code: asked.get('code') ?? '' };
    api.post<SignedIn>('/v1/hub/finish', body).then(({ session, return_to: page }) => {
      onDone(session);
      navigate(page, { replace: true });
    }, (failure) => {
      // It does not start again by itself from here.
      tried();
      setError(failure);
    });
  }, []);

  return (
    <Gate product={product} title={error === undefined ? `Signing in to ${name}` : 'Signing in did not work'}>
      {error === undefined ? (
        <LoadingState label="One moment…" />
      ) : (
        <>
          <ErrorState error={error} />
          {error instanceof ApiError && error.code === 'no_access' && <BackToHub />}
          <LinkButton variant="secondary" href="/">
            Go to {name}
          </LinkButton>
        </>
      )}
    </Gate>
  );
}

/** Without a session only the address that signing in goes to says where Hub is. */
function BackToHub() {
  const { busy, error, onSubmit } = useSubmit(async () => {
    const { redirect } = await api.post<Redirect>('/v1/hub/sign-in', { return_to: '/' });
    browser.go(new URL(redirect).origin);
  });
  return (
    <form onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      <Button type="submit" busy={busy}>
        Back to {HUB}
      </Button>
    </form>
  );
}

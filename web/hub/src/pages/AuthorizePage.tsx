import { useEffect, useRef, useState } from 'react';
import { api, browser, ErrorState, Gate, LinkButton, LoadingState, type Redirect } from '@polder/ui';

/** Someone comes from a product to sign in, and goes straight back. */
export function AuthorizePage() {
  const [error, setError] = useState<unknown>();
  const started = useRef(false);
  useEffect(() => {
    if (started.current) return;
    started.current = true;
    const asked = Object.fromEntries(new URLSearchParams(window.location.search));
    api.put<Redirect>('/v1/oauth/authorize', asked).then((answer) => browser.go(answer.redirect), setError);
  }, []);
  return (
    <Gate product="hub" title={error === undefined ? 'Signing you in' : 'Signing in did not work'}>
      {error === undefined ? (
        <LoadingState label="One moment…" />
      ) : (
        <>
          <ErrorState error={error} />
          <LinkButton variant="secondary" href="/">
            Go to Polder Hub
          </LinkButton>
        </>
      )}
    </Gate>
  );
}

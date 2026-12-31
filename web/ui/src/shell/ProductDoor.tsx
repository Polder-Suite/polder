/**
 * Signing in to a product. It happens at Hub, and starts by itself: with a live session
 * there someone lands on the page they asked for, without a click.
 */
import { useEffect, useRef, useState } from 'react';
import { api } from '../api';
import { appPath } from '../base';
import { Button } from '../components/Button';
import { Banner } from '../components/display';
import { ErrorState, LoadingState } from '../components/states';
import { browser, removeSignInHash, SIGN_IN_HASH, type Redirect } from '../hub';
import { forget, mayStart, started } from './autoSignIn';
import { Gate, useSubmit, type DoorProps } from './Gate';

export function ProductDoor({ product, name, notice }: DoorProps) {
  const { busy, error, onSubmit, run } = useSubmit(async () => {
    // Without the path of the product: coming back, `navigate` adds it.
    const page = (appPath(window.location.pathname) ?? '/') + window.location.search;
    browser.go((await api.post<Redirect>('/v1/hub/sign-in', { return_to: page })).redirect);
  });
  // Hub opens a product with the hash, which is a click there, so it always starts.
  const [auto] = useState(() => window.location.hash === SIGN_IN_HASH || mayStart());
  const once = useRef(false);
  useEffect(() => {
    if (once.current || !auto) return;
    once.current = true;
    if (window.location.hash === SIGN_IN_HASH) removeSignInHash();
    if (started()) void run();
  }, []);
  // The back button can bring this page back as it was left, still loading.
  useEffect(() => {
    const back = (event: PageTransitionEvent) => event.persisted && window.location.reload();
    window.addEventListener('pageshow', back);
    return () => window.removeEventListener('pageshow', back);
  }, []);

  if (auto && error === undefined) return <LoadingState label="One moment…" />;
  return (
    <Gate product={product} title={`Sign in to ${name}`}>
      {notice && error === undefined && <Banner>{notice}</Banner>}
      {error !== undefined && <ErrorState error={error} />}
      <form
        onSubmit={(event) => {
          forget();
          void onSubmit(event);
        }}
      >
        <Button type="submit" size="large" busy={busy} autoFocus>
          Sign in
        </Button>
      </form>
    </Gate>
  );
}

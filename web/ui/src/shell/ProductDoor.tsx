/** Signing in to a product. It happens at Hub. */
import { useEffect } from 'react';
import { api } from '../api';
import { appPath } from '../base';
import { Button } from '../components/Button';
import { Banner } from '../components/display';
import { ErrorState } from '../components/states';
import { browser, removeSignInHash, SIGN_IN_HASH, type Redirect } from '../hub';
import { Gate, useSubmit, type DoorProps } from './Gate';

export function ProductDoor({ product, name, notice }: DoorProps) {
  const { busy, error, onSubmit, run } = useSubmit(async () => {
    // Without the path of the product: coming back, `navigate` adds it.
    const page = (appPath(window.location.pathname) ?? '/') + window.location.search;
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
          Sign in
        </Button>
      </form>
    </Gate>
  );
}

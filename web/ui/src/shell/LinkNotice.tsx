import { useState } from 'react';
import { api } from '../api';
import { Button } from '../components/Button';
import { Banner } from '../components/display';
import { ErrorState } from '../components/states';
import { browser, HUB, type Redirect } from '../hub';
import { useSession } from '../session';

/** For someone who had an account before this product was connected to Hub. */
export function LinkNotice() {
  const { sign_in: signIn, product } = useSession();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  if (!signIn.with || signIn.linked) return null;

  async function link() {
    setBusy(true);
    setError(undefined);
    try {
      browser.go((await api.put<Redirect>('/v1/hub/link', undefined)).redirect);
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }
  return (
    <div className="pl-notice">
      <Banner
        title={`Link your account to ${HUB}.`}
        action={
          <Button variant="secondary" busy={busy} onClick={() => void link()}>
            Link account
          </Button>
        }
      >
        {product} now uses {HUB} for signing in. Do this once, so that you can get in the next time.
      </Banner>
      {error !== undefined && <ErrorState error={error} />}
    </div>
  );
}

import { useEffect, useRef, useState } from 'react';
import {
  api,
  ApiError,
  Banner,
  ErrorState,
  Gate,
  LinkButton,
  LoadingState,
  navigate,
  type DoorProps,
  withBase,
} from '@polder/ui';
import { OtherProviders, ProviderButton, started, useProvider, useProviderSignIn } from '../provider';
import { NameOrganisation, type Finished, type Needed } from './NameOrganisation';

/** Refusals that trying again does not change. */
const REFUSED: Record<string, { title: string; text: string }> = {
  no_access: {
    title: 'You cannot sign in',
    text: 'Your account is blocked or removed. Ask whoever manages your organisation.',
  },
  already_set_up: {
    title: 'This server is already set up',
    text: 'Someone else made the first account. Ask them to invite you.',
  },
  sign_up_closed: {
    title: 'Sign-up is closed',
    text: 'This server does not take new organisations. Ask a colleague to invite you to theirs.',
  },
};

/** Where the provider sends people back to, with a code or an error in the address. */
export function ReturnPage({ product, onDone }: DoorProps) {
  const [was] = useState(started);
  const [failure, setFailure] = useState<{ error?: unknown; denied?: boolean }>();
  const [needed, setNeeded] = useState<Needed>();
  const retry = useProviderSignIn({ returnTo: was.return_to });
  const provider = useProvider();
  const once = useRef(false);

  useEffect(() => {
    // The code works once, so this must not run twice.
    if (once.current) return;
    once.current = true;
    const asked = new URLSearchParams(window.location.search);
    // Out of the address bar and the history.
    window.history.replaceState(null, '', withBase(window.location.pathname.endsWith('/oidc') ? '/oidc' : '/github'));
    const [state, code] = [asked.get('state'), asked.get('code')];
    if (asked.has('error') || !state || !code) {
      setFailure({ denied: asked.get('error') === 'access_denied' });
      return;
    }
    api.post<Finished | { organisation_needed: Needed }>('/v1/login/finish', { state, code }).then(
      (answer) => ('organisation_needed' in answer ? setNeeded(answer.organisation_needed) : enter(answer)),
      (error) => setFailure({ error }),
    );
  }, []);

  function enter({ return_to: page, is_new: _, ...session }: Finished) {
    onDone(session);
    navigate(page, { replace: true });
  }

  if (needed) return <NameOrganisation product={product} needed={needed} onMade={enter} />;

  if (!failure) {
    return (
      <Gate product={product} title="Signing you in">
        <LoadingState label="One moment…" />
      </Gate>
    );
  }
  const refused = failure.error instanceof ApiError ? REFUSED[failure.error.code] : undefined;
  return (
    <Gate product={product} title={refused?.title ?? 'Signing in did not work'}>
      {refused ? (
        <Banner tone="warning">{refused.text}</Banner>
      ) : failure.error !== undefined ? (
        <ErrorState error={failure.error} />
      ) : (
        <Banner tone="warning">
          {failure.denied
            ? `You did not allow access at ${provider?.name ?? 'the sign-in provider'}.`
            : `${provider?.name ?? 'The sign-in provider'} did not sign you in.`}{' '}
          Nothing was made.
        </Banner>
      )}
      {retry.error !== undefined && <ErrorState error={retry.error} />}
      {/* Without the invitation or the setup code, trying again would do something else. */}
      {!refused && was.from === 'invitation' && <p>Open your invitation link again to try once more.</p>}
      {!refused && was.from === 'page' && (
        <>
          <ProviderButton provider={provider} busy={retry.busy} onClick={() => void retry.start()} />
          <OtherProviders provider={provider} />
        </>
      )}
      <LinkButton variant="secondary" href="/">
        Go to Polder Hub
      </LinkButton>
    </Gate>
  );
}

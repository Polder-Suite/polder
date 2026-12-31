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
  type Session,
  withBase,
} from '@polder/ui';
import { GITHUB_PATH, GitHubButton, started, useGitHub } from '../github';
import { GoogleButton } from '../google';

/** The body of `POST /v1/github/finish`. */
type Finished = Session & { return_to: string; is_new: boolean };

/** Refusals that trying again does not change. */
const REFUSED: Record<string, { title: string; text: string }> = {
  no_access: {
    title: 'You cannot sign in',
    text: 'The account for this GitHub account is blocked or removed. Ask whoever manages your organisation.',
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

/** Where GitHub sends people back to, with a code or an error in the address. */
export function GitHubPage({ product, onDone }: DoorProps) {
  const [was] = useState(started);
  const [failure, setFailure] = useState<{ error?: unknown; denied?: boolean }>();
  const retry = useGitHub({ returnTo: was.return_to });
  const once = useRef(false);

  useEffect(() => {
    // The code works once, so this must not run twice.
    if (once.current) return;
    once.current = true;
    const asked = new URLSearchParams(window.location.search);
    // Out of the address bar and the history.
    window.history.replaceState(null, '', withBase(GITHUB_PATH));
    const [state, code] = [asked.get('state'), asked.get('code')];
    if (asked.has('error') || !state || !code) {
      setFailure({ denied: asked.get('error') === 'access_denied' });
      return;
    }
    api.post<Finished>('/v1/github/finish', { state, code }).then(
      ({ return_to: page, is_new: _, ...session }) => {
        onDone(session);
        navigate(page, { replace: true });
      },
      (error) => setFailure({ error }),
    );
  }, []);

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
          {failure.denied ? 'You did not allow access at GitHub.' : 'GitHub did not sign you in.'} Nothing was made.
        </Banner>
      )}
      {retry.error !== undefined && <ErrorState error={retry.error} />}
      {/* Without the invitation or the setup code, trying again would do something else. */}
      {!refused && was.from === 'invitation' && <p>Open your invitation link again to try once more.</p>}
      {!refused && was.from === 'page' && (
        <>
          <GitHubButton busy={retry.busy} onClick={() => void retry.start()} />
          <GoogleButton />
        </>
      )}
      <LinkButton variant="secondary" href="/">
        Go to Polder Hub
      </LinkButton>
    </Gate>
  );
}

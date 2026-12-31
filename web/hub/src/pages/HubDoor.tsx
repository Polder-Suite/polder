/** Logging in and first-time setup. Only Polder Hub has these. */
import { useEffect, useState } from 'react';
import {
  api,
  ApiError,
  Banner,
  ErrorState,
  Gate,
  LoadingState,
  TextField,
  usePath,
  useSearch,
  type DoorProps,
} from '@polder/ui';
import { GitHubButton, useGitHub } from '../github';
import { GoogleButton } from '../google';
import { SIGN_IN_PATH, SIGN_UP_PATH } from '../paths';

/** The body of `GET /v1/setup`. */
interface Setup {
  needed: boolean;
  sign_up: boolean;
}

export function HubDoor({ product, name, notice }: DoorProps) {
  const [setup, setSetup] = useState<Setup>();
  const [error, setError] = useState<unknown>();
  const [isSetUpByOther, setSetUpByOther] = useState(false);

  async function load() {
    setError(undefined);
    try {
      setSetup(await api.get<Setup>('/v1/setup'));
    } catch (caught) {
      setError(caught);
    }
  }
  useEffect(() => void load(), []);

  if (setup === undefined) {
    return error === undefined ? (
      <LoadingState />
    ) : (
      <Gate product={product} title={name}>
        <ErrorState error={error} onRetry={() => void load()} />
      </Gate>
    );
  }
  if (setup.needed) {
    return (
      <SetupScreen
        product={product}
        name={name}
        onAlreadyDone={() => {
          setSetUpByOther(true);
          setSetup({ needed: false, sign_up: false });
        }}
      />
    );
  }
  const shown = isSetUpByOther ? 'This server is already set up. Log in.' : notice;
  return <LogInScreen product={product} name={name} notice={shown} canSignUp={setup.sign_up} />;
}

function Wait({ error }: { error: unknown }) {
  const wait = error instanceof ApiError ? error.retryAfter : undefined;
  return wait === undefined ? null : <p>You can try again in {wait} seconds.</p>;
}

/** One button. Making an organisation and coming back to one are the same step at GitHub. */
function LogInScreen(props: { product: DoorProps['product']; name: string; notice?: string; canSignUp: boolean }) {
  const path = usePath();
  const search = useSearch();
  const isOwnPage = path === SIGN_IN_PATH || path === SIGN_UP_PATH;
  // Elsewhere the person wanted a page, such as the one a product sent them to.
  const returnTo = isOwnPage ? '/' : `${path}${search.size ? `?${search}` : ''}`;
  const github = useGitHub({ returnTo });
  const isSignUp = path === SIGN_UP_PATH;

  return (
    <Gate product={props.product} title={isSignUp && props.canSignUp ? 'Create an organisation' : `Sign in to ${props.name}`}>
      {props.notice && github.error === undefined && <Banner>{props.notice}</Banner>}
      {isSignUp && !props.canSignUp && (
        <p>This server does not take new organisations. Ask a colleague to invite you to theirs.</p>
      )}
      {github.error !== undefined && <ErrorState error={github.error} />}
      <Wait error={github.error} />
      <GitHubButton busy={github.busy} onClick={() => void github.start()} />
      <GoogleButton />
    </Gate>
  );
}

function SetupScreen(props: { product: DoorProps['product']; name: string; onAlreadyDone: () => void }) {
  const [code, setCode] = useState('');
  const [organisation, setOrganisation] = useState('');
  const github = useGitHub({
    returnTo: '/',
    setup: { code: code.trim(), organisation: organisation.trim() },
    onAlreadySetUp: props.onAlreadyDone,
  });

  return (
    <Gate product={props.product} title={`Set up ${props.name}`}>
      <p>Make the first account. You need the setup code from the server log.</p>
      {github.error !== undefined && <ErrorState error={github.error} />}
      <Wait error={github.error} />
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void github.start();
        }}
      >
        <TextField
          label="Setup code"
          value={code}
          onChange={(event) => setCode(event.target.value)}
          autoComplete="off"
          autoFocus
          required
        />
        <TextField
          label="Organisation name"
          hint="Your company or team."
          value={organisation}
          onChange={(event) => setOrganisation(event.target.value)}
          autoComplete="organization"
          required
        />
        <GitHubButton type="submit" busy={github.busy} />
        <GoogleButton />
      </form>
    </Gate>
  );
}

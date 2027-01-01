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
import { OtherProviders, ProviderButton, useProviderSignIn, type Provider } from '../provider';
import { SIGN_IN_PATH, SIGN_UP_PATH } from '../paths';

/** The body of `GET /v1/setup`. */
interface Setup {
  needed: boolean;
  sign_up: boolean;
  provider: Provider;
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
        provider={setup.provider}
        onAlreadyDone={() => {
          setSetUpByOther(true);
          setSetup({ needed: false, sign_up: false, provider: setup.provider });
        }}
      />
    );
  }
  const shown = isSetUpByOther ? 'This server is already set up. Log in.' : notice;
  return (
    <LogInScreen product={product} name={name} provider={setup.provider} notice={shown} canSignUp={setup.sign_up} />
  );
}

function Wait({ error }: { error: unknown }) {
  const wait = error instanceof ApiError ? error.retryAfter : undefined;
  return wait === undefined ? null : <p>You can try again in {wait} seconds.</p>;
}

/** One button. Making an organisation and coming back to one are the same step at the provider. */
function LogInScreen(props: {
  product: DoorProps['product'];
  name: string;
  provider: Provider;
  notice?: string;
  canSignUp: boolean;
}) {
  const path = usePath();
  const search = useSearch();
  const isOwnPage = path === SIGN_IN_PATH || path === SIGN_UP_PATH;
  // Elsewhere the person wanted a page, such as the one a product sent them to.
  const returnTo = isOwnPage ? '/' : `${path}${search.size ? `?${search}` : ''}`;
  const signIn = useProviderSignIn({ returnTo });
  const isSignUp = path === SIGN_UP_PATH;

  return (
    <Gate product={props.product} title={isSignUp && props.canSignUp ? 'Create an organisation' : `Sign in to ${props.name}`}>
      {props.notice && signIn.error === undefined && <Banner>{props.notice}</Banner>}
      {isSignUp && !props.canSignUp && (
        <p>This server does not take new organisations. Ask a colleague to invite you to theirs.</p>
      )}
      {signIn.error !== undefined && <ErrorState error={signIn.error} />}
      <Wait error={signIn.error} />
      <ProviderButton provider={props.provider} busy={signIn.busy} onClick={() => void signIn.start()} />
      <OtherProviders provider={props.provider} />
    </Gate>
  );
}

function SetupScreen(props: {
  product: DoorProps['product'];
  name: string;
  provider: Provider;
  onAlreadyDone: () => void;
}) {
  const [code, setCode] = useState('');
  const [organisation, setOrganisation] = useState('');
  const signIn = useProviderSignIn({
    returnTo: '/',
    setup: { code: code.trim(), organisation: organisation.trim() },
    onAlreadySetUp: props.onAlreadyDone,
  });

  return (
    <Gate product={props.product} title={`Set up ${props.name}`}>
      <p>Make the first account. You need the setup code from the server log.</p>
      {signIn.error !== undefined && <ErrorState error={signIn.error} />}
      <Wait error={signIn.error} />
      <form
        onSubmit={(event) => {
          event.preventDefault();
          void signIn.start();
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
        <ProviderButton provider={props.provider} type="submit" busy={signIn.busy} />
        <OtherProviders provider={props.provider} />
      </form>
    </Gate>
  );
}

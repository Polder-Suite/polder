/** First-time setup, sign-up and password sign-in. Only Polder Hub has these. */
import { useEffect, useRef, useState } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  ErrorState,
  Gate,
  KEY_PATTERN,
  Link,
  LinkButton,
  LoadingState,
  suggestKey,
  TextField,
  usePath,
  useSearch,
  useSubmit,
  type DoorProps,
  type Session,
} from '@polder/ui';
import { GitHubButton, useGitHub } from '../github';
import { pageAfter, rememberedWorkspace, rememberWorkspace, SIGN_UP_PATH, signUpLink } from '../signUp';

/** The body of `GET /v1/setup`. */
interface Setup {
  needed: boolean;
  sign_up: boolean;
  github: boolean;
}

export function HubDoor(props: DoorProps) {
  const { product, name } = props;
  const [setup, setSetup] = useState<Setup>();
  const path = usePath();
  const [error, setError] = useState<unknown>();
  const [notice, setNotice] = useState(props.notice);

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
        onDone={props.onDone}
        onAlreadyDone={() => {
          setNotice('This server is already set up. Sign in.');
          setSetup({ needed: false, sign_up: false, github: false });
          void api.get<Setup>('/v1/setup').then((found) => setSetup({ ...found, needed: false }), () => {});
        }}
      />
    );
  }
  const withoutGitHub = () => setSetup({ ...setup, github: false });
  if (path === SIGN_UP_PATH) {
    if (setup.sign_up && setup.github) {
      return <GitHubSignUp product={product} onOff={withoutGitHub} />;
    }
    return (
      <SignUpScreen
        product={product}
        name={name}
        isOpen={setup.sign_up}
        onDone={props.onDone}
        onClosed={() => setSetup({ ...setup, sign_up: false })}
        onUseGitHub={() => setSetup({ ...setup, github: true })}
      />
    );
  }
  return (
    <SignInScreen
      product={product}
      name={name}
      notice={notice}
      canSignUp={setup.sign_up}
      github={setup.github}
      onGitHubOff={withoutGitHub}
      onDone={props.onDone}
    />
  );
}

/** The fields for a new workspace and its first person, for setup and for sign-up. */
function useAccountFields() {
  const [workspace, setWorkspace] = useState('');
  const [name, setName] = useState('');
  const [typedKey, setKey] = useState<string>();
  const [password, setPassword] = useState('');
  const key = typedKey ?? suggestKey(name);
  const body = () => ({ workspace: workspace.trim(), key, name: name.trim(), password });
  const fields = (autoFocus: boolean) => (
    <>
      <TextField
        label="Workspace name"
        hint="Your company or team."
        value={workspace}
        onChange={(event) => setWorkspace(event.target.value)}
        autoComplete="organization"
        autoFocus={autoFocus}
        required
      />
      <TextField
        label="Your name"
        value={name}
        onChange={(event) => setName(event.target.value)}
        autoComplete="name"
        required
      />
      <TextField
        label="Your key"
        hint="The name you sign in with. Lowercase letters, digits, hyphens and underscores."
        value={key}
        onChange={(event) => setKey(event.target.value)}
        autoComplete="username"
        autoCapitalize="none"
        pattern={KEY_PATTERN}
        required
      />
      <TextField
        label="Password"
        hint="At least 12 characters."
        type="password"
        value={password}
        onChange={(event) => setPassword(event.target.value)}
        autoComplete="new-password"
        minLength={12}
        maxLength={200}
        required
      />
    </>
  );
  return { fields, body };
}

function Wait({ error }: { error: unknown }) {
  const wait = error instanceof ApiError ? error.retryAfter : undefined;
  return wait === undefined ? null : <p>You can try again in {wait} seconds.</p>;
}

function SignUpScreen(props: {
  product: DoorProps['product'];
  name: string;
  isOpen: boolean;
  onDone: (session: Session) => void;
  onClosed: () => void;
  onUseGitHub: () => void;
}) {
  const next = pageAfter(useSearch());
  const account = useAccountFields();
  const { busy, error, onSubmit } = useSubmit(async () => {
    const body = account.body();
    try {
      const session = await api.post<Session>('/v1/sign-up', body);
      rememberWorkspace(body.workspace);
      props.onDone(session);
    } catch (caught) {
      if (caught instanceof ApiError && caught.code === 'sign_up_closed') return props.onClosed();
      if (caught instanceof ApiError && caught.code === 'use_github') return props.onUseGitHub();
      throw caught;
    }
  });

  if (!props.isOpen) {
    return (
      <Gate product={props.product} title="Sign-up is closed">
        <p>This server does not take new workspaces. Ask a colleague to invite you to theirs.</p>
        <LinkButton variant="secondary" href={next}>
          Sign in
        </LinkButton>
      </Gate>
    );
  }
  return (
    <Gate product={props.product} title="Create a workspace">
      {error !== undefined && <ErrorState error={error} />}
      <Wait error={error} />
      <form onSubmit={onSubmit}>
        {account.fields(true)}
        <Button type="submit" size="large" busy={busy}>
          Create workspace
        </Button>
      </form>
      <p>
        Already have an account? <Link href={next}>Sign in</Link>
      </p>
    </Gate>
  );
}

/** Goes to GitHub by itself, once. Coming back to this page shows a button instead. */
function GitHubSignUp(props: { product: DoorProps['product']; onOff: () => void }) {
  const next = pageAfter(useSearch());
  // Kept with this page in the history, so that the back button does not start it again.
  const [first] = useState(() => !window.history.state?.toGitHub);
  const github = useGitHub({ returnTo: next, onOff: props.onOff, starting: first });
  const once = useRef(false);
  useEffect(() => {
    if (!first || once.current) return;
    once.current = true;
    window.history.replaceState({ toGitHub: true }, '');
    void github.start();
  }, []);

  return (
    <Gate product={props.product} title={github.busy ? 'Taking you to GitHub' : 'Create a workspace'}>
      {github.error !== undefined && <ErrorState error={github.error} />}
      <Wait error={github.error} />
      {github.busy ? (
        <LoadingState label="One moment…" />
      ) : (
        <>
          <GitHubButton onClick={() => void github.start()} />
          <p>
            Already have an account? <Link href={next}>Sign in</Link>
          </p>
        </>
      )}
    </Gate>
  );
}

function SetupScreen(props: {
  product: DoorProps['product'];
  name: string;
  onDone: (session: Session) => void;
  onAlreadyDone: () => void;
}) {
  const [code, setCode] = useState('');
  const account = useAccountFields();
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      const body = { code: code.trim(), ...account.body() };
      props.onDone(await api.post<Session>('/v1/setup', body));
      rememberWorkspace(body.workspace);
    } catch (caught) {
      if (caught instanceof ApiError && caught.code === 'already_set_up') return props.onAlreadyDone();
      throw caught;
    }
  });

  return (
    <Gate product={props.product} title={`Set up ${props.name}`}>
      <p>Make the first account. You need the setup code from the server log.</p>
      {error !== undefined && <ErrorState error={error} />}
      <form onSubmit={onSubmit}>
        <TextField
          label="Setup code"
          value={code}
          onChange={(event) => setCode(event.target.value)}
          autoComplete="off"
          autoFocus
          required
        />
        {account.fields(false)}
        <Button type="submit" size="large" busy={busy}>
          Create account
        </Button>
      </form>
    </Gate>
  );
}

function SignInScreen(props: {
  product: DoorProps['product'];
  name: string;
  notice?: string;
  canSignUp: boolean;
  github: boolean;
  onGitHubOff: () => void;
  onDone: (session: Session) => void;
}) {
  const path = usePath();
  const search = useSearch();
  const [key, setKey] = useState('');
  const [password, setPassword] = useState('');
  const [workspace, setWorkspace] = useState(rememberedWorkspace);
  const { busy, error, onSubmit } = useSubmit(async () => {
    const body = { key: key.trim(), password, workspace: workspace.trim() || undefined };
    const session = await api.post<Session>('/v1/session', body);
    rememberWorkspace(workspace.trim());
    props.onDone(session);
  });
  const [withPassword, setWithPassword] = useState(false);
  const github = useGitHub({
    returnTo: path === SIGN_UP_PATH ? pageAfter(search) : `${path}${search.size ? `?${search}` : ''}`,
    onOff: props.onGitHubOff,
  });
  const showForm = !props.github || withPassword;

  return (
    <Gate product={props.product} title={`Sign in to ${props.name}`}>
      {props.notice && error === undefined && <Banner>{props.notice}</Banner>}
      {error !== undefined && <ErrorState error={error} />}
      <Wait error={error} />
      {github.error !== undefined && <ErrorState error={github.error} />}
      <Wait error={github.error} />
      {props.github && <GitHubButton busy={github.busy} onClick={() => void github.start()} />}
      {!showForm && (
        <Button variant="secondary" onClick={() => setWithPassword(true)}>
          Sign in with a password
        </Button>
      )}
      {showForm && (
        <form onSubmit={onSubmit}>
          <TextField
            label="Your key"
            value={key}
            onChange={(event) => setKey(event.target.value)}
            autoComplete="username"
            autoCapitalize="none"
            autoFocus
            required
          />
          <TextField
            label="Password"
            type="password"
            value={password}
            onChange={(event) => setPassword(event.target.value)}
            autoComplete="current-password"
            required
          />
          <TextField
            label={props.canSignUp ? 'Workspace' : 'Workspace name (optional)'}
            hint={
              props.canSignUp
                ? 'The name of your company or team.'
                : 'Only needed when this server has more than one workspace.'
            }
            value={workspace}
            onChange={(event) => setWorkspace(event.target.value)}
            autoComplete="organization"
          />
          <Button type="submit" size="large" variant={props.github ? 'secondary' : 'primary'} busy={busy}>
            Sign in
          </Button>
        </form>
      )}
      {props.canSignUp && (
        <p>
          New here? <Link href={signUpLink(path, search)}>Create a workspace</Link>
        </p>
      )}
    </Gate>
  );
}

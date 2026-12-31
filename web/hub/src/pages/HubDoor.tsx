/** First-time setup and password sign-in. Only Polder Hub has these. */
import { useEffect, useState } from 'react';
import {
  api,
  ApiError,
  Banner,
  Button,
  ErrorState,
  Gate,
  KEY_PATTERN,
  LoadingState,
  suggestKey,
  TextField,
  useSubmit,
  type DoorProps,
  type Session,
} from '@polder/ui';

export function HubDoor(props: DoorProps) {
  const { product, name } = props;
  const [needed, setNeeded] = useState<boolean>();
  const [error, setError] = useState<unknown>();
  const [notice, setNotice] = useState(props.notice);

  async function load() {
    setError(undefined);
    try {
      setNeeded((await api.get<{ needed: boolean }>('/v1/setup')).needed);
    } catch (caught) {
      setError(caught);
    }
  }
  useEffect(() => void load(), []);

  if (needed === undefined) {
    return error === undefined ? (
      <LoadingState />
    ) : (
      <Gate product={product} title={name}>
        <ErrorState error={error} onRetry={() => void load()} />
      </Gate>
    );
  }
  if (needed) {
    return (
      <SetupScreen
        product={product}
        name={name}
        onDone={props.onDone}
        onAlreadyDone={() => {
          setNotice('This server is already set up. Sign in.');
          setNeeded(false);
        }}
      />
    );
  }
  return <SignInScreen product={product} name={name} notice={notice} onDone={props.onDone} />;
}

function SetupScreen(props: {
  product: DoorProps['product'];
  name: string;
  onDone: (session: Session) => void;
  onAlreadyDone: () => void;
}) {
  const [code, setCode] = useState('');
  const [workspace, setWorkspace] = useState('');
  const [name, setName] = useState('');
  const [typedKey, setKey] = useState<string>();
  const [password, setPassword] = useState('');
  const key = typedKey ?? suggestKey(name);
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      const body = { code: code.trim(), workspace: workspace.trim(), key, name: name.trim(), password };
      props.onDone(await api.post<Session>('/v1/setup', body));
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
        <TextField
          label="Workspace name"
          hint="Your company or team."
          value={workspace}
          onChange={(event) => setWorkspace(event.target.value)}
          autoComplete="organization"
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
          hint="You sign in with this. Lowercase letters, digits, hyphens and underscores."
          value={key}
          onChange={(event) => setKey(event.target.value)}
          autoComplete="username"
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
  onDone: (session: Session) => void;
}) {
  const [key, setKey] = useState('');
  const [password, setPassword] = useState('');
  const [workspace, setWorkspace] = useState('');
  const { busy, error, onSubmit } = useSubmit(async () => {
    const body = { key: key.trim(), password, workspace: workspace.trim() || undefined };
    props.onDone(await api.post<Session>('/v1/session', body));
  });
  const wait = error instanceof ApiError ? error.retryAfter : undefined;

  return (
    <Gate product={props.product} title={`Sign in to ${props.name}`}>
      {props.notice && error === undefined && <Banner>{props.notice}</Banner>}
      {error !== undefined && <ErrorState error={error} />}
      {wait !== undefined && <p>You can try again in {wait} seconds.</p>}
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
          label="Workspace name (optional)"
          hint="Only needed when this server has more than one workspace."
          value={workspace}
          onChange={(event) => setWorkspace(event.target.value)}
          autoComplete="organization"
        />
        <Button type="submit" size="large" busy={busy}>
          Sign in
        </Button>
      </form>
    </Gate>
  );
}

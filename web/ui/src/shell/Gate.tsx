/** The screens before you are signed in. */
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';
import { api, ApiError } from '../api';
import { Button } from '../components/Button';
import { Banner } from '../components/display';
import { TextField } from '../components/fields';
import { ProductIcon, type Product } from '../components/ProductIcon';
import { ErrorState } from '../components/states';
import { KEY_PATTERN, suggestKey } from '../people';
import type { Session } from '../session';
import { ThemeSelect } from './ThemeSelect';

export function Gate({ product, title, children }: { product: Product; title: string; children: ReactNode }) {
  useEffect(() => {
    document.title = title;
  }, [title]);
  return (
    <div className="pl-gate">
      <main>
        <ProductIcon product={product} size={40} />
        <h1 className="pl-title">{title}</h1>
        {children}
        <ThemeSelect />
      </main>
    </div>
  );
}

export function useSubmit(submit: () => Promise<void>) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  async function onSubmit(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await submit();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }
  return { busy, error, onSubmit };
}

export function SetupScreen(props: {
  product: Product;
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

export function SignInScreen(props: {
  product: Product;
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

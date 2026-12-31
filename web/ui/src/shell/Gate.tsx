/** The screens before you are signed in. */
import { useEffect, useState, type FormEvent, type ReactNode } from 'react';
import { api, ApiError } from '../api';
import { Button } from '../components/Button';
import { Banner } from '../components/display';
import { Select, TextField } from '../components/fields';
import { ProductIcon, type Product } from '../components/ProductIcon';
import { ErrorState } from '../components/states';
import { browser, HUB, isNotEncrypted, type HubLink, type Redirect } from '../hub';
import { KEY_PATTERN, suggestKey } from '../people';
import type { Session } from '../session';
import { HubAddress } from './HubAddress';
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
  const [withHub, setWithHub] = useState(false);
  const [address, setAddress] = useState('');
  const [accepted, setAccepted] = useState(false);
  const key = typedKey ?? suggestKey(name);
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      if (withHub) {
        const body = { code: code.trim(), address: address.trim(), accept_http: accepted, password };
        return browser.go((await api.post<Redirect>('/v1/setup/hub', body)).redirect);
      }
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
      {withHub && (
        <p>You go to {HUB} to approve this. You need to be an administrator there, and become the first account here.</p>
      )}
      {error !== undefined && !isNotEncrypted(error) && <ErrorState error={error} />}
      <form onSubmit={onSubmit}>
        <TextField
          label="Setup code"
          value={code}
          onChange={(event) => setCode(event.target.value)}
          autoComplete="off"
          autoFocus
          required
        />
        {props.product !== 'hub' && (
          <Select
            label={`Do you use ${HUB}?`}
            hint="A separate program that keeps one account per person for all your Polder products. You can also connect it later."
            value={withHub ? 'yes' : 'no'}
            onChange={(event) => setWithHub(event.target.value === 'yes')}
            options={[
              { value: 'no', label: 'No, use accounts of this product' },
              { value: 'yes', label: 'Yes, sign in with it' },
            ]}
          />
        )}
        {withHub ? (
          <HubAddress
            value={address}
            onChange={setAddress}
            notEncrypted={isNotEncrypted(error) || accepted}
            accepted={accepted}
            onAccept={setAccepted}
          />
        ) : (
          <>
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
          </>
        )}
        <TextField
          label={withHub ? 'Password for emergencies' : 'Password'}
          hint={
            withHub
              ? `To get in here with your key when ${HUB} does not work. Choose another one than in ${HUB}. At least 12 characters.`
              : 'At least 12 characters.'
          }
          type="password"
          value={password}
          onChange={(event) => setPassword(event.target.value)}
          autoComplete="new-password"
          minLength={12}
          maxLength={200}
          required
        />
        <Button type="submit" size="large" busy={busy}>
          {withHub ? `Continue in ${HUB}` : 'Create account'}
        </Button>
      </form>
    </Gate>
  );
}

export function SignInScreen(props: {
  product: Product;
  name: string;
  notice?: string;
  /** Set when this product is connected to Hub. */
  hub?: HubLink | null;
  onDone: (session: Session) => void;
}) {
  const [key, setKey] = useState('');
  const [password, setPassword] = useState('');
  const [workspace, setWorkspace] = useState('');
  const [typing, setTyping] = useState(!props.hub);
  const atHub = useSubmit(async () => {
    const page = window.location.pathname + window.location.search;
    browser.go((await api.post<Redirect>('/v1/hub/sign-in', { return_to: page })).redirect);
  });
  const own = useSubmit(async () => {
    const body = { key: key.trim(), password, workspace: workspace.trim() || undefined };
    props.onDone(await api.post<Session>('/v1/session', body));
  });
  const error = own.error ?? atHub.error;
  const wait = error instanceof ApiError ? error.retryAfter : undefined;

  return (
    <Gate product={props.product} title={`Sign in to ${props.name}`}>
      {props.notice && error === undefined && <Banner>{props.notice}</Banner>}
      {error !== undefined && <ErrorState error={error} />}
      {wait !== undefined && <p>You can try again in {wait} seconds.</p>}
      {props.hub && (
        <form onSubmit={atHub.onSubmit}>
          <Button type="submit" size="large" busy={atHub.busy} autoFocus>
            Sign in with {props.hub.name}
          </Button>
        </form>
      )}
      {!typing && (
        <Button variant="quiet" onClick={() => setTyping(true)}>
          Use a password
        </Button>
      )}
      {props.hub && typing && (
        <p>For administrators, when {props.hub.name} does not work. This is the password of {props.name} itself.</p>
      )}
      {typing && (
        <form onSubmit={own.onSubmit}>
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
          <Button type="submit" size="large" variant={props.hub ? 'secondary' : 'primary'} busy={own.busy}>
            Sign in
          </Button>
        </form>
      )}
    </Gate>
  );
}

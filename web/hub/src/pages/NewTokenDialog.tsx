import {
  api,
  Button,
  Checkbox,
  Dialog,
  ErrorState,
  formatDateTime,
  Select,
  ShownOnce,
  TextField,
  useSession,
  useSubmit,
  useWorkspaces,
} from '@polder/ui';
import { useState } from 'react';
import type { Available, Token, Tokens } from './TokensPage';

const MANAGE = 'accounts:write';
const HUB_ID = 'hub';
const KINDS: Record<Token['kind'], string> = {
  person: 'Me, in a script or tool',
  agent: 'An agent that acts for me',
  service: 'A service, such as a CI pipeline',
};
const CHOICES = {
  read: 'Only look',
  most: 'Everything I can do, except accounts',
  some: 'Choose from a list',
};
type Choice = keyof typeof CHOICES;
export const EXPIRIES = { '7': '7 days', '30': '30 days', '90': '90 days', '365': '1 year', never: 'Never' };

export function ExpirySelect({ value, onChange }: { value: string; onChange: (value: string) => void }) {
  return (
    <Select
      label="Stops working after"
      hint={value === 'never' ? 'If it leaks, it works until someone revokes it.' : undefined}
      value={value}
      onChange={(event) => onChange(event.target.value)}
      options={Object.entries(EXPIRIES).map(([value, label]) => ({ value, label }))}
    />
  );
}

/** What `expires_in_days` takes for a choice of `EXPIRIES`. */
export const expiresInDays = (choice: string) => (choice === 'never' ? 'never' : Number(choice));

/** The only time that the secret of a token is shown. */
export function SecretDialog({ made, onClose }: { made: { secret: string; token: Token }; onClose: () => void }) {
  const { expires_at } = made.token;
  return (
    <Dialog key="made" open title={`Token ${made.token.name}`} onClose={onClose}>
      <ShownOnce
        label="Token"
        value={made.secret}
        hint={`${expires_at ? `Works until ${formatDateTime(expires_at)}.` : 'Never expires.'} You cannot see it again after this.`}
        onDone={onClose}
      >
        Copy it now and keep it secret. Send it as <span className="pl-key">Authorization: Bearer</span> followed by the
        token. A product can take two minutes to accept it.
      </ShownOnce>
    </Dialog>
  );
}

/** Makes a token and shows its secret once. */
export function NewTokenDialog({
  found,
  onClose,
  onChanged,
}: {
  found: Tokens;
  onClose: () => void;
  onChanged: () => void;
}) {
  const { can } = useSession();
  const { current, name: workspaceName } = useWorkspaces();
  const [name, setName] = useState('');
  const [kind, setKind] = useState<Token['kind']>('person');
  // Nothing is chosen at first, so that a token never reaches more than was meant.
  const [on, setOn] = useState<string[]>([]);
  const [choice, setChoice] = useState<Choice>('read');
  /** Such as `work/items:read`. */
  const [chosen, setChosen] = useState<string[]>([]);
  const [expiry, setExpiry] = useState('90');
  const [picked, setPicked] = useState<string>();
  const [made, setMade] = useState<{ secret: string; token: Token }>();
  const workspaces = found.service_workspaces;
  const mayMakeService = can(MANAGE) || workspaces.length > 0;
  // A token of a service for Hub sees the whole organisation, so only who manages it.
  const offered = found.products.filter((product) => kind !== 'service' || product.id !== HUB_ID || can(MANAGE));
  const products = offered.filter((product) => on.includes(product.id));
  // Agents and services are never allowed to manage accounts.
  const possible = (product: Available) =>
    product.permissions.filter((permission) => kind === 'person' || permission !== MANAGE);
  const permissionsOf = (product: Available) =>
    possible(product).filter(
      {
        read: (permission: string) => permission.endsWith(':read'),
        most: (permission: string) => permission !== MANAGE,
        some: (permission: string) => chosen.includes(`${product.id}/${permission}`),
      }[choice],
    );
  const empty = products.find((product) => permissionsOf(product).length === 0);
  const inWorkspace = kind === 'service' && products.some((product) => product.id !== HUB_ID);
  const workspace =
    picked ?? (current !== null && workspaces.includes(current) ? current : (workspaces[0] ?? null));
  const ready = products.length > 0 && empty === undefined && (!inWorkspace || workspace !== null);
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      setMade(
        await api.put<{ secret: string; token: Token }>('/v1/tokens', {
          name: name.trim(),
          kind,
          products: Object.fromEntries(products.map((product) => [product.id, permissionsOf(product)])),
          expires_in_days: expiresInDays(expiry),
          ...(inWorkspace ? { workspace } : {}),
        }),
      );
    } finally {
      // Also after an error, because the token may exist when only the answer was lost.
      onChanged();
    }
  });

  if (made) return <SecretDialog made={made} onClose={onClose} />;

  const toggle = (list: string[], value: string, isOn: boolean) =>
    isOn ? [...list, value] : list.filter((other) => other !== value);

  return (
    <Dialog key="new" open title="Make token" onClose={onClose}>
      <form className="pl-stack" onSubmit={onSubmit}>
        {error !== undefined && <ErrorState error={error} />}
        <TextField
          label="Name"
          hint="Where you will use it, such as Deploy script."
          value={name}
          onChange={(event) => setName(event.target.value)}
          maxLength={100}
          autoComplete="off"
          required
        />
        <Select
          label="Who uses it?"
          hint={
            kind !== 'service'
              ? 'Never has more than you: it sees and changes only what you can, and stops when you are blocked.'
              : 'It keeps working when you leave.'
          }
          value={kind}
          onChange={(event) => setKind(event.target.value as Token['kind'])}
          options={Object.entries(KINDS)
            .filter(([value]) => value !== 'service' || mayMakeService)
            .map(([value, label]) => ({ value, label }))}
        />
        <fieldset className="pl-checks">
          <legend>Works on</legend>
          {offered.map((product) => (
            <Checkbox
              key={product.id}
              label={product.name}
              checked={on.includes(product.id)}
              onChange={(event) => setOn(toggle(on, product.id, event.target.checked))}
            />
          ))}
        </fieldset>
        {inWorkspace && workspace !== null && (
          <Select
            label="Workspace"
            hint="It sees and can change only what is in this workspace."
            value={workspace}
            onChange={(event) => setPicked(event.target.value)}
            options={workspaces.map((key) => ({ value: key, label: workspaceName(key) }))}
          />
        )}
        <Select
          label="What may it do?"
          value={choice}
          onChange={(event) => {
            const next = event.target.value as Choice;
            // The list starts with what was chosen before it.
            if (next === 'some') {
              setChosen(
                products.flatMap((product) => permissionsOf(product).map((permission) => `${product.id}/${permission}`)),
              );
            }
            setChoice(next);
          }}
          options={Object.entries(CHOICES).map(([value, label]) => ({ value, label }))}
        />
        {choice === 'some' &&
          products.map((product) => (
            <fieldset className="pl-checks" key={product.id}>
              <legend>Permissions in {product.name}</legend>
              {possible(product).map((permission) => (
                <Checkbox
                  key={permission}
                  label={permission}
                  hint={permission === MANAGE ? 'Can invite and block people. Be careful.' : undefined}
                  checked={chosen.includes(`${product.id}/${permission}`)}
                  onChange={(event) =>
                    setChosen(toggle(chosen, `${product.id}/${permission}`, event.target.checked))
                  }
                />
              ))}
            </fieldset>
          ))}
        <ExpirySelect value={expiry} onChange={setExpiry} />
        {!ready && (
          <p className="pl-muted" role="status">
            {products.length === 0
              ? 'Choose at least one product.'
              : empty
                ? `Choose at least one permission in ${empty.name}.`
                : 'There is no workspace that you can make this for.'}
          </p>
        )}
        <div className="pl-actions">
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" busy={busy} disabled={!ready}>
            Make token
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

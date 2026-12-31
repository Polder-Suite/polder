import { useState } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { Checkbox, TextField } from './components/fields';
import { Select } from './components/Select';
import { ShownOnce } from './components/ShownOnce';
import { ErrorState } from './components/states';
import { useSession } from './session';
import { useSubmit } from './shell/Gate';
import { useData } from './useData';
import { useWorkspaces } from './workspaces';
import { formatDateTime } from './time';
import type { Token } from './TokensPage';

const MANAGE = 'accounts:write';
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
const EXPIRIES = { '7': '7 days', '30': '30 days', '90': '90 days', '365': '1 year', never: 'Never' };

/** Makes a token and shows its secret once. */
export function NewTokenDialog({ onClose, onChanged }: { onClose: () => void; onChanged: () => void }) {
  const { permissions: own, can } = useSession();
  const [name, setName] = useState('');
  const [kind, setKind] = useState<Token['kind']>('person');
  const [choice, setChoice] = useState<Choice>('read');
  const [chosen, setChosen] = useState<string[]>([]);
  const [expiry, setExpiry] = useState('90');
  const [made, setMade] = useState<{ secret: string; token: Token }>();
  const { current, name: workspaceName } = useWorkspaces();
  // A product says where a token of a service can be made. Such a token is of that one
  // workspace. Hub says nothing, and its tokens are of the organisation.
  const found = useData('where a token can be made', (signal) =>
    api.get<{ service_workspaces?: string[] }>('/v1/tokens', { signal }),
  ).data;
  const inWorkspaces = found?.service_workspaces;
  const workspace = inWorkspaces && current !== null && inWorkspaces.includes(current) ? current : null;
  const mayMakeService = found !== undefined && (inWorkspaces === undefined ? can(MANAGE) : workspace !== null);
  // Agents and services are never allowed to manage accounts.
  const possible = own.filter((permission) => kind === 'person' || permission !== MANAGE);
  const permissions = possible.filter(
    {
      read: (permission: string) => permission.endsWith(':read'),
      most: (permission: string) => permission !== MANAGE,
      some: (permission: string) => chosen.includes(permission),
    }[choice],
  );
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      setMade(
        await api.put<{ secret: string; token: Token }>('/v1/tokens', {
          name: name.trim(),
          kind,
          permissions,
          expires_in_days: expiry === 'never' ? 'never' : Number(expiry),
          ...(kind === 'service' && workspace !== null ? { workspace } : {}),
        }),
      );
    } finally {
      // Also after an error, because the token may exist when only the answer was lost.
      onChanged();
    }
  });

  if (made) {
    const { expires_at } = made.token;
    return (
      <Dialog key="made" open title={`Token ${made.token.name}`} onClose={onClose}>
        <ShownOnce
          label="Token"
          value={made.secret}
          hint={`${expires_at ? `Works until ${formatDateTime(expires_at)}.` : 'Never expires.'} You cannot see it again after this.`}
          onDone={onClose}
        >
          Copy it now and keep it secret. Send it as <span className="pl-key">Authorization: Bearer</span>{' '}
          followed by the token.
        </ShownOnce>
      </Dialog>
    );
  }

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
              : workspace === null
                ? 'Sees and can change everything in the organisation. It keeps working when you leave.'
                : `Sees and can change only what is in ${workspaceName(workspace)}, the workspace you are in. It keeps working when you leave.`
          }
          value={kind}
          onChange={(event) => setKind(event.target.value as Token['kind'])}
          options={Object.entries(KINDS)
            .filter(([value]) => value !== 'service' || mayMakeService)
            .map(([value, label]) => ({ value, label }))}
        />
        <Select
          label="What may it do?"
          value={choice}
          onChange={(event) => {
            const next = event.target.value as Choice;
            // The list starts with what was chosen before it.
            if (next === 'some') setChosen(permissions);
            setChoice(next);
          }}
          options={Object.entries(CHOICES).map(([value, label]) => ({ value, label }))}
        />
        {choice === 'some' && (
          <fieldset className="pl-checks">
            <legend>Permissions</legend>
            {possible.map((permission) => (
              <Checkbox
                key={permission}
                label={permission}
                hint={permission === MANAGE ? 'Can invite and block people. Be careful.' : undefined}
                checked={chosen.includes(permission)}
                onChange={(event) =>
                  setChosen(
                    event.target.checked ? [...chosen, permission] : chosen.filter((other) => other !== permission),
                  )
                }
              />
            ))}
          </fieldset>
        )}
        <Select
          label="Stops working after"
          hint={expiry === 'never' ? 'If it leaks, it works until someone revokes it.' : undefined}
          value={expiry}
          onChange={(event) => setExpiry(event.target.value)}
          options={Object.entries(EXPIRIES).map(([value, label]) => ({ value, label }))}
        />
        {permissions.length === 0 && (
          <p className="pl-muted" role="status">
            {choice === 'some' ? 'Choose at least one permission.' : 'You have none of these permissions yourself.'}
          </p>
        )}
        <div className="pl-actions">
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" busy={busy} disabled={permissions.length === 0}>
            Make token
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

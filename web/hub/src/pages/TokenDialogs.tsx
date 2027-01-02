import { api, Button, Dialog, ErrorState, TextField, useSubmit, useWorkspaces } from '@polder/ui';
import { useState } from 'react';
import { expiresInDays, ExpirySelect, SecretDialog } from './NewTokenDialog';
import { actsAs, type Token } from './TokensPage';

const pathOf = (token: Token) => `/v1/tokens/${encodeURIComponent(token.id)}`;

export function RenameDialog({
  token,
  onClose,
  onChanged,
}: {
  token: Token;
  onClose: () => void;
  /** Runs after every try, because someone else may have changed it too. */
  onChanged: () => void;
}) {
  const [name, setName] = useState(token.name);
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      await api.patch(pathOf(token), { name: name.trim() });
      onClose();
    } finally {
      onChanged();
    }
  });
  return (
    <Dialog open title={`Rename ${token.name}`} onClose={onClose}>
      <form className="pl-stack" onSubmit={onSubmit}>
        {error !== undefined && <ErrorState error={error} />}
        <TextField
          label="Name"
          value={name}
          onChange={(event) => setName(event.target.value)}
          maxLength={100}
          autoComplete="off"
          required
        />
        <div className="pl-actions">
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" busy={busy}>
            Rename
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

/** Gives a token a new secret and shows it once. */
export function RegenerateDialog({
  token,
  onClose,
  onChanged,
}: {
  token: Token;
  onClose: () => void;
  onChanged: () => void;
}) {
  const { name } = useWorkspaces();
  const [expiry, setExpiry] = useState('90');
  const [made, setMade] = useState<{ secret: string; token: Token }>();
  const { busy, error, onSubmit } = useSubmit(async () => {
    try {
      setMade(
        await api.put<{ secret: string; token: Token }>(`${pathOf(token)}/secret`, {
          expires_in_days: expiresInDays(expiry),
        }),
      );
    } finally {
      // Also after an error, because the secret may be new when only the answer was lost.
      onChanged();
    }
  });

  if (made) return <SecretDialog made={made} onClose={onClose} />;

  return (
    <Dialog key="ask" open title={`Regenerate ${token.name}`} onClose={onClose}>
      <form className="pl-stack" onSubmit={onSubmit}>
        {error !== undefined && <ErrorState error={error} />}
        <p>
          This token acts as: {actsAs(token, name)}. It gets a new secret and keeps its name and permissions. The old
          secret stops working at once in Hub, and in the other products within two minutes. Whatever uses it needs the
          new one.
        </p>
        <ExpirySelect value={expiry} onChange={setExpiry} />
        <div className="pl-actions">
          <Button variant="secondary" autoFocus onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" variant="danger" busy={busy}>
            Regenerate token
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

import { useEffect, useRef, useState } from 'react';
import { api } from './api';
import { Button } from './components/Button';
import { Dialog } from './components/Dialog';
import { StatusTag } from './components/display';
import { EmptyState, ErrorState, Loaded, PageHeader } from './components/states';
import { Time } from './components/Time';
import { useSession } from './session';
import { NewTokenDialog } from './NewTokenDialog';
import { useData } from './useData';
import { useWorkspaces } from './workspaces';

/** In the shell of every product. */
export const TOKENS_PATH = '/api-tokens';

export interface Token {
  id: string;
  name: string;
  kind: 'person' | 'agent' | 'service';
  /** The key of the person, or of the person an agent acts for. */
  person: string | null;
  person_name: string | null;
  /** What it can do now. */
  permissions: string[];
  /** Empty for a token from the command line. */
  made_by: string | null;
  created_at: string;
  expires_at: string | null;
  last_used_at: string | null;
  /** The key of the only workspace of a token of a service. Null in Hub. */
  workspace?: string | null;
}

function actsAs(token: Token, workspaceName: (key: string) => string): string {
  if (token.kind === 'service') return token.workspace ? `Service in ${workspaceName(token.workspace)}` : 'Service';
  return token.kind === 'agent' ? `Agent for ${token.person_name}` : (token.person_name ?? '');
}

export function TokensPage() {
  const { can } = useSession();
  const { name } = useWorkspaces();
  const tokens = useData('/v1/tokens', (signal) => api.all<Token>('/v1/tokens', { signal }));
  const [making, setMaking] = useState(false);
  const [revoking, setRevoking] = useState<Token | null>(null);
  const revoked = useRef(false);
  // The button that opened the dialog is gone with its row, and the focus with it.
  useEffect(() => {
    if (revoked.current && document.activeElement === document.body) document.getElementById('main')?.focus();
    revoked.current = false;
  }, [tokens.data]);
  const make = (
    <Button icon="plus" onClick={() => setMaking(true)}>
      Make token
    </Button>
  );

  return (
    <>
      <PageHeader title="API tokens" actions={make}>
        {can('accounts:write')
          ? 'For scripts, agents and services. You see those of everyone.'
          : 'For your scripts, and for agents that act for you.'}
      </PageHeader>
      <Loaded data={tokens}>
        {(items) =>
          items.length === 0 ? (
            <EmptyState title="There are no tokens yet">
              A token lets a script or an agent use the API and MCP without signing in.
            </EmptyState>
          ) : (
            <div className="pl-scroll">
              <table className="pl-table pl-tokens">
                <thead>
                  <tr>
                    <th scope="col">Name</th>
                    <th scope="col">Acts as</th>
                    <th scope="col">Permissions</th>
                    <th scope="col">Made</th>
                    <th scope="col">Last used</th>
                    <th scope="col">Expires</th>
                    <th scope="col">
                      <span className="pl-hidden">Actions</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {items.map((token) => (
                    <tr key={token.id}>
                      <th scope="row">{token.name}</th>
                      <td>{actsAs(token, name)}</td>
                      <td>
                        <Permissions names={token.permissions} />
                      </td>
                      <td>
                        <Time value={token.created_at} />
                        <div className="pl-muted">{token.made_by ? `by ${token.made_by}` : 'on the command line'}</div>
                      </td>
                      <td>
                        {token.last_used_at ? (
                          <Time value={token.last_used_at} />
                        ) : (
                          <span className="pl-muted">Not used yet</span>
                        )}
                      </td>
                      <td>
                        <Expiry at={token.expires_at} />
                      </td>
                      <td>
                        <Button variant="quiet" onClick={() => setRevoking(token)}>
                          Revoke<span className="pl-hidden"> {token.name}</span>
                        </Button>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )
        }
      </Loaded>
      {making && <NewTokenDialog onClose={() => setMaking(false)} onChanged={() => void tokens.refetch()} />}
      {revoking && (
        <RevokeDialog
          token={revoking}
          onClose={() => setRevoking(null)}
          onChanged={() => {
            revoked.current = true;
            void tokens.refetch();
          }}
        />
      )}
    </>
  );
}

function Permissions({ names }: { names: string[] }) {
  if (names.length === 0) return <StatusTag tone="warning">None left</StatusTag>;
  return (
    <details>
      <summary>{names.length === 1 ? '1 permission' : `${names.length} permissions`}</summary>
      <ul>
        {names.map((name) => (
          <li key={name} className="pl-key">
            {name}
          </li>
        ))}
      </ul>
    </details>
  );
}

function Expiry({ at }: { at: string | null }) {
  if (at === null) return <>Never</>;
  if (new Date(at) <= new Date()) return <StatusTag tone="danger">Expired</StatusTag>;
  return <Time value={at} />;
}

function RevokeDialog({
  token,
  onClose,
  onChanged,
}: {
  token: Token;
  onClose: () => void;
  /** Runs after every try, because someone else may have revoked it too. */
  onChanged: () => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const { name } = useWorkspaces();

  async function revoke() {
    setBusy(true);
    setError(undefined);
    try {
      await api.delete(`/v1/tokens/${encodeURIComponent(token.id)}`);
      onClose();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
    onChanged();
  }

  return (
    <Dialog open title={`Revoke ${token.name}`} onClose={onClose}>
      <div className="pl-stack">
        {error !== undefined && <ErrorState error={error} />}
        <p>
          This token acts as: {actsAs(token, name)}. It stops working at once, and whatever uses it loses access. You cannot
          turn it on again.
        </p>
        <div className="pl-actions">
          <Button variant="secondary" autoFocus onClick={onClose}>
            Cancel
          </Button>
          <Button variant="danger" busy={busy} onClick={() => void revoke()}>
            Revoke token
          </Button>
        </div>
      </div>
    </Dialog>
  );
}

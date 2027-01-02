import {
  api,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Loaded,
  PageHeader,
  StatusTag,
  TextField,
  Time,
  useData,
  useSession,
  useWorkspaces,
} from '@polder/ui';
import { useEffect, useRef, useState } from 'react';
import { NewTokenDialog } from './NewTokenDialog';
import { RegenerateDialog, RenameDialog } from './TokenDialogs';

export interface Token {
  id: string;
  name: string;
  kind: 'person' | 'agent' | 'service';
  /** The key of the person, or of the person an agent acts for. */
  person: string | null;
  person_name: string | null;
  /** What it may do in each product that it works on. */
  products: Record<string, string[]>;
  /** Empty for a token from the command line. */
  made_by: string | null;
  created_at: string;
  expires_at: string | null;
  last_used_at: string | null;
  /** Only in `revoked`. */
  revoked_at?: string | null;
  /** The key of the only workspace of a token of a service. */
  workspace: string | null;
}

/** A product that a token can be for, with what you can give there. */
export interface Available {
  /** Such as `on-call`. */
  id: string;
  name: string;
  permissions: string[];
}

export interface Tokens {
  items: Token[];
  /** Those revoked in the last 30 days. */
  revoked: Token[];
  products: Available[];
  /** The keys of the workspaces that you can make a token of a service for. */
  service_workspaces: string[];
}

export function actsAs(token: Token, workspaceName: (key: string) => string): string {
  if (token.kind === 'service') return token.workspace ? `Service in ${workspaceName(token.workspace)}` : 'Service';
  return token.kind === 'agent' ? `Agent for ${token.person_name}` : (token.person_name ?? '');
}

export function TokensPage() {
  const { can, person } = useSession();
  const tokens = useData('/v1/tokens', (signal) => api.get<Tokens>('/v1/tokens', { signal }));
  const [making, setMaking] = useState(false);
  const [revoking, setRevoking] = useState<Token | null>(null);
  const [renaming, setRenaming] = useState<Token | null>(null);
  const [regenerating, setRegenerating] = useState<Token | null>(null);
  const revoked = useRef(false);
  // The button that opened the dialog is gone with its row, and the focus with it.
  useEffect(() => {
    if (revoked.current && document.activeElement === document.body) document.getElementById('main')?.focus();
    revoked.current = false;
  }, [tokens.data]);
  const make = (
    <Button icon="plus" disabled={!tokens.data} onClick={() => setMaking(true)}>
      Make token
    </Button>
  );

  return (
    <>
      <PageHeader title="API tokens" actions={make} column="wide">
        {can('accounts:write')
          ? 'For scripts, agents and services. One token can work on several products. You see those of everyone.'
          : 'For your scripts, and for agents that act for you. One token can work on several products.'}
      </PageHeader>
      <Loaded data={tokens}>
        {({ items, revoked: gone, products }) => (
          <>
            {items.length === 0 ? (
              <EmptyState title={gone.length === 0 ? 'There are no tokens yet' : 'There are no active tokens'}>
                A token lets a script or an agent use the API and MCP without signing in.
              </EmptyState>
            ) : (
              <TokenTable
                tokens={items}
                products={products}
                // Whoever has the secret can act as the person, so only they get a new one.
                mayRegenerate={(token) => token.kind === 'service' || token.person === person.key}
                onRename={setRenaming}
                onRegenerate={setRegenerating}
                onRevoke={setRevoking}
              />
            )}
            {gone.length > 0 && <RevokedTable tokens={gone} products={products} />}
          </>
        )}
      </Loaded>
      {making && tokens.data && (
        <NewTokenDialog found={tokens.data} onClose={() => setMaking(false)} onChanged={() => void tokens.refetch()} />
      )}
      {renaming && (
        <RenameDialog token={renaming} onClose={() => setRenaming(null)} onChanged={() => void tokens.refetch()} />
      )}
      {regenerating && (
        <RegenerateDialog
          token={regenerating}
          onClose={() => setRegenerating(null)}
          onChanged={() => void tokens.refetch()}
        />
      )}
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

/** Kept as a table, because the dates are there to compare. */
function TokenTable({
  tokens,
  products,
  mayRegenerate,
  onRename,
  onRegenerate,
  onRevoke,
}: {
  tokens: Token[];
  products: Available[];
  mayRegenerate: (token: Token) => boolean;
  onRename: (token: Token) => void;
  onRegenerate: (token: Token) => void;
  onRevoke: (token: Token) => void;
}) {
  const { name } = useWorkspaces();
  const [filter, setFilter] = useState('');
  const wanted = filter.trim().toLowerCase();
  const shown = tokens.filter((token) => `${token.name} ${actsAs(token, name)}`.toLowerCase().includes(wanted));
  return (
    <>
      <div className="pl-find">
        <TextField
          label="Find a token"
          type="search"
          value={filter}
          onChange={(event) => setFilter(event.target.value)}
        />
      </div>
      <p className={shown.length === 0 ? 'pl-muted' : 'pl-hidden'} role="status">
        {shown.length === 0 ? 'No token has that in its name or in who it acts as.' : wanted && `${shown.length} shown.`}
      </p>
      {shown.length > 0 && (
        <div className="pl-scroll pl-compact">
          <table className="pl-table pl-tokens">
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">Acts as</th>
                <th scope="col">Works on</th>
                <th scope="col">Made</th>
                <th scope="col">Last used</th>
                <th scope="col">Expires</th>
                <th scope="col">
                  <span className="pl-hidden">Actions</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {shown.map((token) => (
                <tr key={token.id}>
                  <th scope="row">{token.name}</th>
                  <td>{actsAs(token, name)}</td>
                  <td>
                    <WorksOn token={token} products={products} />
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
                    <Button variant="quiet" onClick={() => onRename(token)}>
                      Rename<span className="pl-hidden"> {token.name}</span>
                    </Button>
                    {mayRegenerate(token) && (
                      <Button variant="quiet" onClick={() => onRegenerate(token)}>
                        Regenerate<span className="pl-hidden"> {token.name}</span>
                      </Button>
                    )}
                    <Button variant="quiet" onClick={() => onRevoke(token)}>
                      Revoke<span className="pl-hidden"> {token.name}</span>
                    </Button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
    </>
  );
}

function RevokedTable({ tokens, products }: { tokens: Token[]; products: Available[] }) {
  const { name } = useWorkspaces();
  return (
    <section aria-labelledby="revoked-tokens">
      <h2 id="revoked-tokens">Revoked</h2>
      <p className="pl-muted">These do not work anymore. Each is listed for 30 days.</p>
      <div className="pl-scroll pl-compact">
        <table className="pl-table pl-tokens" aria-labelledby="revoked-tokens">
          <thead>
            <tr>
              <th scope="col">Name</th>
              <th scope="col">Acts as</th>
              <th scope="col">Works on</th>
              <th scope="col">Last used</th>
              <th scope="col">Revoked</th>
            </tr>
          </thead>
          <tbody>
            {tokens.map((token) => (
              <tr key={token.id}>
                <th scope="row">{token.name}</th>
                <td>{actsAs(token, name)}</td>
                <td>
                  <WorksOn token={token} products={products} />
                </td>
                <td>
                  {token.last_used_at ? (
                    <Time value={token.last_used_at} />
                  ) : (
                    <span className="pl-muted">Never used</span>
                  )}
                </td>
                <td>{token.revoked_at && <Time value={token.revoked_at} />}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}

function WorksOn({ token, products }: { token: Token; products: Available[] }) {
  const entries = Object.entries(token.products);
  if (entries.length === 0) return <StatusTag tone="warning">Nothing</StatusTag>;
  const nameOf = (id: string) => products.find((product) => product.id === id)?.name ?? id;
  return (
    <>
      {entries.map(([id, permissions]) => (
        <details key={id}>
          <summary>
            {nameOf(id)}: {permissions.length === 1 ? '1 permission' : `${permissions.length} permissions`}
          </summary>
          <ul>
            {permissions.map((permission) => (
              <li key={permission} className="pl-key">
                {permission}
              </li>
            ))}
          </ul>
        </details>
      ))}
    </>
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
          This token acts as: {actsAs(token, name)}. It stops working at once in Hub, and in the other products within two
          minutes. Whatever uses it loses access. You cannot turn it on again.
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

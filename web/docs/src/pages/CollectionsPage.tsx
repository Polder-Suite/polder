/** Making, renaming and removing the collections of a workspace. */
import { useState, type FormEvent } from 'react';
import {
  api,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Loaded,
  PageHeader,
  ReadOnly,
  TextField,
  useSession,
  useWorkspaces,
} from '@polder/ui';
import { chooseCollection, collectionPath, useCollections, type Collection } from '../collections';
import { useAttempt } from '../data';
import { Actions } from '../parts';

export function CollectionsPage() {
  const { can } = useSession();
  const { current, many, name, canMake } = useWorkspaces();
  const found = useCollections();
  const canArrange = can('pages:write') && canMake;
  const [dialog, setDialog] = useState<{ what: 'rename' | 'delete'; collection: Collection }>();
  return (
    <>
      <PageHeader title="Collections">
        {many && current !== null ? `What the pages of ${name(current)} are kept in.` : 'What your pages are kept in.'}
      </PageHeader>
      <ReadOnly />
      {!can('pages:read') ? (
        <EmptyState title="You cannot read pages">Ask an admin of your organisation.</EmptyState>
      ) : (
        <>
          {canArrange && <NewCollection />}
          <Loaded data={found}>
            {() =>
              found.all.length === 0 ? (
                <EmptyState title="There are no collections yet">The first page makes one by itself.</EmptyState>
              ) : (
                <ul className="dc-list">
                  {found.all.map((one) => (
                    <li key={one.id}>
                      <div className="dc-list__main">{one.name}</div>
                      {canArrange && (
                        <>
                          <Button variant="secondary" onClick={() => setDialog({ what: 'rename', collection: one })}>
                            Rename<span className="pl-hidden"> {one.name}</span>
                          </Button>
                          <Button variant="quiet" onClick={() => setDialog({ what: 'delete', collection: one })}>
                            Delete<span className="pl-hidden"> {one.name}</span>
                          </Button>
                        </>
                      )}
                    </li>
                  ))}
                </ul>
              )
            }
          </Loaded>
        </>
      )}
      {dialog?.what === 'rename' && <Rename collection={dialog.collection} onClose={() => setDialog(undefined)} />}
      {dialog?.what === 'delete' && <Delete collection={dialog.collection} onClose={() => setDialog(undefined)} />}
    </>
  );
}

function NewCollection() {
  const { current } = useWorkspaces();
  const [text, setText] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function add(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const body = { ...(current !== null ? { workspace: current } : {}), name: text.trim() };
    try {
      const made = await api.post<Collection>('/v1/collections', body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      chooseCollection(made.workspace, made.id);
      setText('');
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
    }
    setBusy(false);
  }

  return (
    <>
      {error !== undefined && <ErrorState error={error} />}
      <form className="dc-filters" onSubmit={add}>
        <TextField label="New collection" value={text} onChange={(event) => setText(event.target.value)} maxLength={100} required />
        <Button type="submit" busy={busy}>
          Make collection
        </Button>
      </form>
    </>
  );
}

function Rename({ collection, onClose }: { collection: Collection; onClose: () => void }) {
  const [text, setText] = useState(collection.name);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();

  async function save(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.patch(collectionPath(collection.id), { name: text.trim() });
      onClose();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <Dialog open title="Rename this collection" onClose={onClose}>
      <form className="pl-stack" onSubmit={save}>
        {error !== undefined && <ErrorState error={error} />}
        <TextField label="Name" value={text} onChange={(event) => setText(event.target.value)} maxLength={100} required />
        <Actions busy={busy} label="Rename" onCancel={onClose} />
      </form>
    </Dialog>
  );
}

function Delete({ collection, onClose }: { collection: Collection; onClose: () => void }) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();

  async function remove(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    try {
      await api.delete(collectionPath(collection.id));
      onClose();
    } catch (caught) {
      setError(caught);
      setBusy(false);
    }
  }

  return (
    <Dialog open title="Delete this collection" onClose={onClose}>
      <form className="pl-stack" onSubmit={remove}>
        {error !== undefined && <ErrorState error={error} />}
        <p>“{collection.name}” can only be deleted when it has no pages, also no archived ones.</p>
        <Actions busy={busy} label="Delete" variant="danger" onCancel={onClose} />
      </form>
    </Dialog>
  );
}

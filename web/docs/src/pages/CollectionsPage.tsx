/** Making, renaming and removing the collections of a workspace. */
import { useState, type FormEvent } from 'react';
import {
  api,
  Button,
  Dialog,
  EmptyState,
  ErrorState,
  Loaded,
  navigate,
  PageHeader,
  ReadOnly,
  TextField,
  useSession,
  useWorkspaces,
  Row,
  Rows,
} from '@polder/ui';
import { chooseCollection, collectionPath, useCollections, useNewCollection, type Collection } from '../collections';
import { Actions } from '../parts';

export function CollectionsPage() {
  const { can } = useSession();
  const { current, many, name, canMake } = useWorkspaces();
  const found = useCollections();
  const canArrange = can('pages:write') && canMake;
  const [dialog, setDialog] = useState<{ what: 'rename' | 'delete'; collection: Collection }>();
  return (
    <>
      <PageHeader title="Collections" column>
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
                <Rows label="Collections">
                  {found.all.map((one) => (
                    <Row
                      key={one.id}
                      title={one.name}
                      onOpen={() => {
                        chooseCollection(one.workspace, one.id);
                        navigate('/');
                      }}
                      menu={{
                        of: one.name,
                        actions: canArrange
                          ? [
                              { label: 'Rename', onSelect: () => setDialog({ what: 'rename', collection: one }) },
                              {
                                label: 'Delete',
                                danger: true,
                                onSelect: () => setDialog({ what: 'delete', collection: one }),
                              },
                            ]
                          : [],
                      }}
                    />
                  ))}
                </Rows>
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
  const { text, setText, busy, error, add } = useNewCollection();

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

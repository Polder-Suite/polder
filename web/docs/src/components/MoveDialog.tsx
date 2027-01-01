import { useState, type FormEvent } from 'react';
import { api, Banner, Dialog, ErrorState, Loaded, Select } from '@polder/ui';
import { chooseCollection, useCollections } from '../collections';
import { isConflict, pagePath, useTree, type FullPage } from '../data';
import { useDraft } from '../draft';
import { Actions } from '../parts';
import { Placement } from './Placement';

export function MoveDialog({ page, etag, reload, onClose }: {
  page: FullPage;
  etag: string | null;
  reload: () => Promise<void>;
  onClose: () => void;
}) {
  const tree = useTree(page.workspace);
  const collections = useCollections().all.filter((one) => one.workspace === page.workspace);
  const draft = useDraft({
    collection: page.collection,
    parent: page.parent ?? '',
    position: String(page.position),
  });
  const collection = draft.value('collection');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();

  async function move(event: FormEvent) {
    event.preventDefault();
    if (draft.changed.length === 0) return onClose();
    setBusy(true);
    setError(undefined);
    try {
      await api.patch(
        pagePath(page.id),
        {
          ...(collection !== page.collection ? { collection } : {}),
          parent: draft.value('parent') || null,
          // Past the end of another collection is the end of it.
          position: Number(draft.value('position')),
        },
        { ifMatch: etag ?? undefined },
      );
      chooseCollection(page.workspace, collection);
      await reload();
      return onClose();
    } catch (caught) {
      setError(caught);
      if (isConflict(caught)) {
        await reload();
        await tree.refetch();
      }
    }
    setBusy(false);
  }

  return (
    <Dialog open title="Move this page" onClose={onClose}>
      <form className="pl-stack" onSubmit={move}>
        {isConflict(error) ? (
          <Banner tone="warning" title="Someone else changed this page.">
            It was not moved. Check the place and try again.
          </Banner>
        ) : (
          error !== undefined && <ErrorState error={error} />
        )}
        {collections.length > 1 && (
          <Select
            label="Collection"
            value={collection}
            onChange={(event) => {
              draft.set('collection', event.target.value);
              // The pages over there are others, so it starts at the end of the top.
              draft.set('parent', '');
              draft.set('position', '1000000');
            }}
            options={collections.map((one) => ({ value: one.id, label: one.name }))}
          />
        )}
        <Loaded data={tree}>
          {({ items }) => (
            <Placement
              tree={items.filter((node) => node.collection === collection)}
              page={page.id}
              parent={draft.value('parent')}
              position={draft.value('position')}
              onChange={(parent, position) => {
                draft.set('parent', parent);
                draft.set('position', position);
              }}
            />
          )}
        </Loaded>
        <p className="pl-muted">
          Pages under this one move along.
        </p>
        <Actions busy={busy} label="Move" onCancel={onClose} />
      </form>
    </Dialog>
  );
}

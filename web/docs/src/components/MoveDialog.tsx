import { useState, type FormEvent } from 'react';
import { api, Banner, Dialog, ErrorState, Loaded, useWorkspaces } from '@polder/ui';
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
  const { many } = useWorkspaces();
  const draft = useDraft({ parent: page.parent ?? '', position: String(page.position) });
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
        { parent: draft.value('parent') || null, position: Number(draft.value('position')) },
        { ifMatch: etag ?? undefined },
      );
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
        <Loaded data={tree}>
          {({ items }) => (
            <Placement
              tree={items}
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
          Pages under this one move along.{many && ' To move it to another workspace, edit the page.'}
        </p>
        <Actions busy={busy} label="Move" onCancel={onClose} />
      </form>
    </Dialog>
  );
}

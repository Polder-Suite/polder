/** Asks for the name of a new collection, and goes to it. */
import { Dialog, ErrorState, navigate, TextField, usePath, useWorkspaces } from '@polder/ui';
import { useNewCollection } from '../collections';
import { Actions } from '../parts';

export function NewCollectionDialog({ onClose }: { onClose: () => void }) {
  const { current, many, name } = useWorkspaces();
  const path = usePath();
  const { text, setText, busy, error, add } = useNewCollection(() => {
    onClose();
    // A page of the other collection would not be in the tree, so go to the list.
    if (path.startsWith('/pages/')) navigate('/');
  });

  return (
    <Dialog open title="New collection" onClose={onClose}>
      <form className="pl-stack" onSubmit={add}>
        {error !== undefined && <ErrorState error={error} />}
        {many && current !== null && <p>It is made in {name(current)}.</p>}
        <TextField label="Name" value={text} onChange={(event) => setText(event.target.value)} maxLength={100} required />
        <Actions busy={busy} label="Make collection" onCancel={onClose} />
      </form>
    </Dialog>
  );
}

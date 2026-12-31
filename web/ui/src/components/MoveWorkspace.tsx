/**
 * Moving something to another workspace: a button with its own dialog. It is only there
 * when you may change it and there is another workspace that you can change.
 */
import { useState } from 'react';
import { useSubmit } from '../shell/Gate';
import { useWorkspaces } from '../workspaces';
import { Button } from './Button';
import { Dialog } from './Dialog';
import { Select } from './Select';
import { ErrorState } from './states';

export interface MoveWorkspaceProps {
  /** Such as the title of the page. */
  what: string;
  /** Where it is now. */
  workspace: string;
  /** A sentence about what moves along, or stays behind. */
  along: string;
  /** Moves it. A failure is shown in the dialog. */
  onMove: (to: string) => Promise<void>;
}

export function MoveWorkspace(props: MoveWorkspaceProps) {
  const { writable, canChange } = useWorkspaces();
  const [open, setOpen] = useState(false);
  const targets = writable.filter((one) => one.key !== props.workspace);
  // Stays while the dialog is open, so that it can finish.
  if (!open && (targets.length === 0 || !canChange(props.workspace))) return null;
  return (
    <>
      <Button variant="secondary" onClick={() => setOpen(true)}>
        Move to another workspace
      </Button>
      <Dialog open={open} title={`Move ${props.what}`} onClose={() => setOpen(false)}>
        <MoveForm {...props} targets={targets} onDone={() => setOpen(false)} />
      </Dialog>
    </>
  );
}

function MoveForm({
  along,
  onMove,
  targets,
  onDone,
}: MoveWorkspaceProps & { targets: { key: string; name: string }[]; onDone: () => void }) {
  const { choose } = useWorkspaces();
  const [to, setTo] = useState('');
  const { busy, error, onSubmit } = useSubmit(async () => {
    await onMove(to);
    onDone();
    // The screen goes along.
    choose(to);
  });
  return (
    <form className="pl-stack" onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      <p>{along}</p>
      <Select
        label="To which workspace?"
        placeholder="Choose a workspace"
        value={to}
        onChange={(event) => setTo(event.target.value)}
        options={targets.map((one) => ({ value: one.key, label: one.name }))}
        required
      />
      <div className="pl-actions">
        <Button variant="quiet" onClick={onDone}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Move
        </Button>
      </div>
    </form>
  );
}

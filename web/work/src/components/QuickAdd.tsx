/** A new card at the bottom of a column, with only a title. */
import { useState, type FormEvent } from 'react';
import { api, Button, ErrorState, TextField } from '@polder/ui';
import { useAttempt, type Saved } from '../data';

export function QuickAdd({ project, status, column, cycle, onAdded }: {
  project: string;
  status: string;
  column: string;
  cycle: string | null;
  onAdded: (item: Saved) => void;
}) {
  const [open, setOpen] = useState(false);
  const [title, setTitle] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();

  async function add(event: FormEvent) {
    event.preventDefault();
    if (!title.trim() || busy) return;
    setBusy(true);
    setError(undefined);
    const body = { project, title: title.trim(), status, cycle: cycle ?? undefined };
    try {
      const saved = await api.post<Saved>('/v1/items', body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      setTitle('');
      onAdded(saved);
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
    }
    setBusy(false);
  }

  if (!open) {
    return (
      <Button variant="quiet" icon="plus" className="wk-add" onClick={() => setOpen(true)}>
        Add a card<span className="pl-hidden"> to {column}</span>
      </Button>
    );
  }
  return (
    <form className="pl-stack wk-add__form" onSubmit={add} onKeyDown={(event) => event.key === 'Escape' && setOpen(false)}>
      {error !== undefined && <ErrorState error={error} />}
      <TextField
        label={`New card in ${column}`}
        value={title}
        onChange={(event) => setTitle(event.target.value)}
        maxLength={200}
        autoFocus
        required
      />
      <div className="pl-row">
        <Button type="submit" busy={busy}>
          Add
        </Button>
        <Button variant="quiet" onClick={() => setOpen(false)}>
          Close
        </Button>
      </div>
    </form>
  );
}

import { useState, type FormEvent } from 'react';
import { api, Banner, Button, Dialog, ErrorState, Loaded, Select, useData } from '@polder/ui';
import { etagOf, isConflict, projectPath, useAttempt, type Cycle, type Item } from '../data';
import { Actions } from '../parts';

export function CompleteCycle({ cycle, cycles, onClose, onChanged }: {
  cycle: Cycle;
  cycles: Cycle[];
  onClose: () => void;
  onChanged: () => void;
}) {
  const path = `/v1/items?project=${encodeURIComponent(cycle.project)}&cycle=${encodeURIComponent(cycle.id)}&limit=200`;
  const items = useData(path, (signal) => api.all<Item>(path, { signal }));
  const [to, setTo] = useState('backlog');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [done, setDone] = useState<number>();
  const attempt = useAttempt();
  const planned = cycles.filter((other) => other.state === 'planned');

  async function complete(event: FormEvent) {
    event.preventDefault();
    setBusy(true);
    setError(undefined);
    const body = { unfinished_to: to };
    try {
      const result = await api.post<{ moved: string[] }>(
        `${projectPath(cycle.project)}/cycles/${encodeURIComponent(cycle.id)}/complete`,
        body,
        { ifMatch: etagOf(cycle.version), idempotencyKey: attempt.key([body, cycle.version]) },
      );
      setDone(result.moved.length);
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
      // `cycle` then comes in with its new version.
      if (isConflict(caught)) onChanged();
      setBusy(false);
    }
  }

  const count = (number: number) => (number === 1 ? '1 item' : `${number} items`);

  function close() {
    if (done !== undefined) onChanged();
    onClose();
  }

  return (
    <Dialog open title={`Complete ${cycle.name}`} onClose={close}>
      {done !== undefined ? (
        <div className="pl-stack">
          <Banner tone="success" title={`${cycle.name} is completed.`}>
            {done === 0 ? 'Nothing had to move.' : `${count(done)} moved on.`}
          </Banner>
          <div className="pl-actions">
            <Button onClick={close} autoFocus>
              Done
            </Button>
          </div>
        </div>
      ) : (
        <Loaded data={items}>
          {(all) => {
            const open = all.filter((item) => item.status_group !== 'done').length;
            return (
              <form className="pl-stack" onSubmit={complete}>
                {isConflict(error) ? (
                  <Banner tone="warning" title="Someone else changed this cycle.">
                    Nothing happened. Check it and try again.
                  </Banner>
                ) : (
                  error !== undefined && <ErrorState error={error} />
                )}
                <p>
                  {all.length - open} of {count(all.length)} {all.length - open === 1 ? 'is' : 'are'} done.{' '}
                  {open === 0
                    ? 'Nothing is unfinished.'
                    : `${count(open)} ${open === 1 ? 'is' : 'are'} not done.`}
                </p>
                <Select label="Move unfinished items to" value={to} onChange={(event) => setTo(event.target.value)}>
                  <option value="backlog">The backlog</option>
                  {planned.map((other) => (
                    <option key={other.id} value={other.id}>
                      {other.name}
                    </option>
                  ))}
                </Select>
                <p className="pl-muted">Done items stay in this cycle. A completed cycle cannot be opened again.</p>
                <Actions busy={busy} label="Complete cycle" onCancel={close} />
              </form>
            );
          }}
        </Loaded>
      )}
    </Dialog>
  );
}

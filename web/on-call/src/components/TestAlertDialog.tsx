import { useRef, useState, type FormEvent } from 'react';
import {
  api,
  Banner,
  Button,
  Dialog,
  ErrorState,
  LinkButton,
  newIdempotencyKey,
  Select,
  TextField,
  ComboField,
  useWorkspaces,
} from '@polder/ui';

interface Received {
  alert_id: string | null;
  result: string;
  warning?: string;
}

export function TestAlertDialog({
  open,
  services,
  onClose,
  onSent,
}: {
  open: boolean;
  /** Suggestions for the service field. */
  services: string[];
  onClose: () => void;
  onSent: () => void;
}) {
  return (
    <Dialog open={open} title="Send a test alert" onClose={onClose}>
      <TestAlertForm services={services} onClose={onClose} onSent={onSent} />
    </Dialog>
  );
}

function TestAlertForm({ services, onClose, onSent }: { services: string[]; onClose: () => void; onSent: () => void }) {
  const [service, setService] = useState(services[0] ?? '');
  const [title, setTitle] = useState('Test alert');
  const [severity, setSeverity] = useState('3');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const [received, setReceived] = useState<Received>();
  const { current, many, name } = useWorkspaces();
  // Sending the same again after a lost answer must not make a second alert.
  const attempt = useRef({ body: '', key: '' });

  async function send(event: FormEvent) {
    event.preventDefault();
    const body = {
      action: 'trigger',
      service: service.trim(),
      title: title.trim(),
      severity: Number(severity),
      ...(current !== null ? { workspace: current } : {}),
    };
    const text = JSON.stringify(body);
    if (attempt.current.body !== text) attempt.current = { body: text, key: newIdempotencyKey() };
    setBusy(true);
    setError(undefined);
    try {
      setReceived(await api.post<Received>('/v1/events', body, { idempotencyKey: attempt.current.key }));
      onSent();
    } catch (caught) {
      setError(caught);
    }
    setBusy(false);
  }

  if (received) {
    return (
      <div className="pl-stack">
        {received.warning ? (
          <Banner tone="warning" title="The alert was stored.">
            {received.warning}.
          </Banner>
        ) : (
          <Banner tone="success" title="The alert was created.">
            It follows the escalation policy of the service.
          </Banner>
        )}
        <div className="pl-actions">
          <Button variant="secondary" onClick={onClose}>
            Close
          </Button>
          {received.alert_id && <LinkButton href={`/alerts/${received.alert_id}`}>Open the alert</LinkButton>}
        </div>
      </div>
    );
  }

  return (
    <form className="pl-stack" onSubmit={send}>
      {many && current !== null && (
        <p>
          The alert goes to {name(current)}. A monitoring tool sends here with a token of a service that was made in this
          workspace.
        </p>
      )}
      {error !== undefined && <ErrorState error={error} />}
      <p>This makes a real alert. It follows the escalation policy, so tell the people in it first.</p>
      <ComboField
        label="Service"
        hint="The key of the service, such as checkout-api."
        value={service}
        onChange={setService}
        suggestions={services}
        autoCapitalize="none"
        maxLength={200}
        required
      />
      <TextField label="Title" value={title} onChange={(event) => setTitle(event.target.value)} maxLength={500} required />
      <Select
        label="Severity"
        value={severity}
        onChange={(event) => setSeverity(event.target.value)}
        options={[
          { value: '1', label: 'SEV 1, the most serious' },
          { value: '2', label: 'SEV 2' },
          { value: '3', label: 'SEV 3' },
          { value: '4', label: 'SEV 4, the least serious' },
        ]}
      />
      <div className="pl-actions">
        <Button variant="secondary" onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" busy={busy}>
          Send
        </Button>
      </div>
    </form>
  );
}

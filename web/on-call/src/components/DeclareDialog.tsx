import { useState, type FormEvent } from 'react';
import { api, ApiError, Banner, Button, Dialog, ErrorState, Link, navigate, Select, TextField, useWorkspaces, useWorkspaceValue, WorkspaceField } from '@polder/ui';
import { useAttempt } from '../common';
import type { Alert, Incident } from '../model';

export const SEVERITIES = [
  { value: '1', label: 'SEV 1, the most serious' },
  { value: '2', label: 'SEV 2' },
  { value: '3', label: 'SEV 3' },
  { value: '4', label: 'SEV 4, the least serious' },
];

/**
 * What is typed stays here while the dialog is closed, so that closing it by
 * accident or an error loses nothing.
 */
export function DeclareDialog({ open, alert, onClose }: { open: boolean; alert?: Alert; onClose: () => void }) {
  const [title, setTitle] = useState(alert?.title ?? '');
  const [severity, setSeverity] = useState(String(alert?.severity ?? 3));
  const [services, setServices] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<unknown>();
  const attempt = useAttempt();
  // An alert without a workspace, or in an archived one, gives nothing to start from.
  const { open: workspaces } = useWorkspaces();
  const ofAlert = workspaces.find((one) => one.key === alert?.workspace)?.key;
  const where = useWorkspaceValue(ofAlert);

  async function declare(event: FormEvent) {
    event.preventDefault();
    const body = {
      title: title.trim(),
      severity: Number(severity),
      services: services.split(',').map((service) => service.trim()).filter(Boolean),
      from_alert: alert?.id,
      // Left out copies that of the alert.
      ...(where.value && where.value !== alert?.workspace && workspaces.length > 1 ? { workspace: where.value } : {}),
    };
    setBusy(true);
    setError(undefined);
    try {
      const incident = await api.post<Incident>('/v1/incidents', body, { idempotencyKey: attempt.key(body) });
      attempt.done();
      navigate(`/incidents/${incident.key}`);
    } catch (caught) {
      attempt.failed(caught);
      setError(caught);
      setBusy(false);
    }
  }

  const existing =
    error instanceof ApiError && error.code === 'incident_exists' ? /INC-\d+/.exec(error.title)?.[0] : undefined;

  return (
    <Dialog open={open} title="Declare an incident" onClose={onClose}>
      <form className="pl-stack" onSubmit={declare}>
        {existing ? (
          <Banner tone="warning" title={`${existing} is already open for this alert.`}>
            <Link href={`/incidents/${existing}`}>Open {existing}</Link>
          </Banner>
        ) : (
          error !== undefined && <ErrorState error={error} />
        )}
        <p>
          An incident is one shared timeline for the people who are fixing it. You become the lead. Declaring does
          not acknowledge an alert or stop paging.
        </p>
        <TextField
          label="Title"
          value={title}
          onChange={(event) => setTitle(event.target.value)}
          maxLength={200}
          required
        />
        <WorkspaceField value={where.value} onChange={where.setValue} />
        <Select
          label="Severity"
          value={severity}
          onChange={(event) => setSeverity(event.target.value)}
          options={SEVERITIES}
        />
        <TextField
          label={alert ? 'Other services affected' : 'Services affected'}
          hint={
            alert
              ? `${alert.service} is added from the alert. Separate more keys with commas.`
              : 'Keys such as checkout-api, separated by commas. May be empty.'
          }
          value={services}
          onChange={(event) => setServices(event.target.value)}
          autoCapitalize="none"
        />
        <div className="pl-actions">
          <Button variant="secondary" onClick={onClose}>
            Cancel
          </Button>
          <Button type="submit" busy={busy}>
            Declare incident
          </Button>
        </div>
      </form>
    </Dialog>
  );
}

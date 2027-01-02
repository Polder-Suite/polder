import { useState } from 'react';
import {
  api,
  Avatar,
  browser,
  Button,
  Dialog,
  ErrorState,
  Loaded,
  PageHeader,
  Row,
  Rows,
  StatusTag,
  TextField,
  useData,
  useSession,
  useSubmit,
} from '@polder/ui';

import { useProvider } from '../provider';

export const ORGANISATIONS_PATH = '/organisations';

/** One item of `GET /v1/session/organisations`. */
interface Organisation {
  name: string;
  current: boolean;
}

/** The organisations that your account at the sign-in provider is in. */
export function OrganisationsPage() {
  const { can } = useSession();
  const provider = useProvider();
  const organisations = useData('/v1/session/organisations', (signal) =>
    api.all<Organisation>('/v1/session/organisations', { signal }),
  );
  return (
    <>
      <PageHeader title="Organisations" column>
        The organisations you are in with your {provider?.name ?? 'sign-in'} account. A product stays in the old organisation until you log out
        there.
      </PageHeader>
      <Loaded data={organisations}>
        {(items) => (
          <Rows label="Organisations">
            {items.map((organisation) => (
              <Row
                key={organisation.name}
                lead={<Avatar name={organisation.name} kind="organisation" size={36} decorative />}
                title={organisation.name}
                side={
                  organisation.current ? (
                    <>
                      <StatusTag tone="success">You are here</StatusTag>
                      {can('accounts:write') && <Rename from={organisation.name} />}
                    </>
                  ) : (
                    <Switch to={organisation.name} />
                  )
                }
              />
            ))}
          </Rows>
        )}
      </Loaded>
    </>
  );
}

function Rename({ from }: { from: string }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button variant="secondary" onClick={() => setOpen(true)}>
        Rename<span className="pl-hidden"> {from}</span>
      </Button>
      <Dialog open={open} title="Rename organisation" onClose={() => setOpen(false)}>
        <RenameForm from={from} />
      </Dialog>
    </>
  );
}

function RenameForm({ from }: { from: string }) {
  const [name, setName] = useState(from);
  const { busy, error, onSubmit } = useSubmit(async () => {
    await api.put('/v1/organisation', { name: name.trim() });
    // The name is on every screen, so load it all again.
    browser.go(ORGANISATIONS_PATH);
  });
  return (
    <form className="pl-stack" onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      <TextField
        label="Organisation name"
        hint="Everyone in it sees this name. Its first letters are its icon."
        value={name}
        onChange={(event) => setName(event.target.value)}
        maxLength={100}
        required
      />
      <div className="pl-actions">
        <Button type="submit" busy={busy}>
          Save
        </Button>
      </div>
    </form>
  );
}

function Switch({ to }: { to: string }) {
  const { busy, error, onSubmit } = useSubmit(async () => {
    await api.put('/v1/session/organisation', { organisation: to });
    // Everything on the screen belongs to the other organisation, so start again.
    browser.go('/');
  });
  return (
    <form onSubmit={onSubmit}>
      {error !== undefined && <ErrorState error={error} />}
      <Button type="submit" variant="secondary" busy={busy}>
        Switch<span className="pl-hidden"> to {to}</span>
      </Button>
    </form>
  );
}

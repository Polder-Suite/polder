import { api, browser, Button, ErrorState, Loaded, PageHeader, StatusTag, useData, useSubmit } from '@polder/ui';

import { useProvider } from '../provider';

export const ORGANISATIONS_PATH = '/organisations';

/** One item of `GET /v1/session/organisations`. */
interface Organisation {
  name: string;
  current: boolean;
}

/** The organisations that your account at the sign-in provider is in. */
export function OrganisationsPage() {
  const provider = useProvider();
  const organisations = useData('/v1/session/organisations', (signal) =>
    api.all<Organisation>('/v1/session/organisations', { signal }),
  );
  return (
    <>
      <PageHeader title="Organisations">
        The organisations you are in with your {provider?.name ?? 'sign-in'} account. A product stays in the old organisation until you log out
        there.
      </PageHeader>
      <Loaded data={organisations}>
        {(items) => (
          <table className="pl-table">
            <thead>
              <tr>
                <th scope="col">Name</th>
                <th scope="col">
                  <span className="pl-hidden">Switch</span>
                </th>
              </tr>
            </thead>
            <tbody>
              {items.map((organisation) => (
                <tr key={organisation.name}>
                  <th scope="row">{organisation.name}</th>
                  <td>{organisation.current ? <StatusTag tone="success">You are here</StatusTag> : <Switch to={organisation.name} />}</td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </Loaded>
    </>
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

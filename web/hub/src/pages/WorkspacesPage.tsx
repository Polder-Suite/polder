import { api, browser, Button, ErrorState, Loaded, PageHeader, StatusTag, useData, useSubmit } from '@polder/ui';

export const WORKSPACES_PATH = '/workspaces';

/** One item of `GET /v1/session/workspaces`. */
interface Workspace {
  name: string;
  current: boolean;
}

/** The workspaces that this GitHub account is in. */
export function WorkspacesPage() {
  const workspaces = useData('/v1/session/workspaces', (signal) =>
    api.all<Workspace>('/v1/session/workspaces', { signal }),
  );
  return (
    <>
      <PageHeader title="Workspaces">
        The workspaces you are in with your GitHub account. A product stays in the old workspace until you log out
        there.
      </PageHeader>
      <Loaded data={workspaces}>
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
              {items.map((workspace) => (
                <tr key={workspace.name}>
                  <th scope="row">{workspace.name}</th>
                  <td>{workspace.current ? <StatusTag tone="success">You are here</StatusTag> : <Switch to={workspace.name} />}</td>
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
    await api.put('/v1/session/workspace', { workspace: to });
    // Everything on the screen belongs to the other workspace, so start again.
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

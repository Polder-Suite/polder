/** Loads the workspaces for a product, and keeps the choice. */
import { useEffect, useState, type ReactNode } from 'react';
import { api } from '../api';
import { useSession } from '../session';
import { useSharedData } from '../shared';
import {
  addChoice,
  forwarded,
  readChoice,
  writeChoice,
  WorkspacesContext,
  NO_WORKSPACES,
  type Workspace,
  type Workspaces,
} from '../workspaces';

const PATH = '/v1/workspaces';

/** Asks the product to copy the workspaces from Hub now. Failing is harmless. */
function useHubRefresh(reload: () => Promise<void>) {
  useEffect(() => {
    api
      .post<{ refreshed: boolean }>('/v1/hub/refresh')
      .then((answer) => (answer.refreshed ? reload() : undefined))
      .catch(() => {});
  }, []);
}

function ProductWorkspaces({ children }: { children: ReactNode }) {
  const { organisation } = useSession();
  const found = useSharedData(PATH, (signal) => api.all<Workspace>(PATH, { signal }), { pollMs: 60_000 });
  const [choice, setChoice] = useState(() => readChoice(organisation.name));
  useHubRefresh(found.refetch);

  const all = found.data ?? [];
  const open = all.filter((one) => !one.archived);
  const many = open.length > 1;
  // An unknown or archived one quietly counts as all of them.
  const chosen = many && open.some((one) => one.key === choice) ? choice : null;
  const value: Workspaces = {
    all,
    open,
    many,
    chosen,
    name: (key) => all.find((one) => one.key === key)?.name ?? key,
    choose(key) {
      setChoice(key ?? '');
      writeChoice(organisation.name, key ?? '');
    },
    carry: (url) => (many ? addChoice(url, chosen ?? '') : url),
    loading: found.loading,
    error: found.data === undefined ? found.error : undefined,
    retry: () => void found.refetch(),
  };
  return <WorkspacesContext.Provider value={value}>{children}</WorkspacesContext.Provider>;
}

/** Hub shows the organisation and no workspaces. */
function HubWorkspaces({ children }: { children: ReactNode }) {
  const [choice] = useState(forwarded);
  const value: Workspaces = {
    ...NO_WORKSPACES,
    carry: (url) => (choice === null ? url : addChoice(url, choice)),
  };
  return <WorkspacesContext.Provider value={value}>{children}</WorkspacesContext.Provider>;
}

export function WorkspacesProvider({ hub, children }: { hub: boolean; children: ReactNode }) {
  const Provider = hub ? HubWorkspaces : ProductWorkspaces;
  return <Provider>{children}</Provider>;
}

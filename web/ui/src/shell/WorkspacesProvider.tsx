/** Loads the workspaces for a product, and keeps the choice. */
import { useEffect, useLayoutEffect, useState, type ReactNode } from 'react';
import { api } from '../api';
import { useSession } from '../session';
import { useSharedData } from '../shared';
import { expectTheme, type Theme } from '../theme';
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

/**
 * Asks the product to copy the workspaces from Hub now, and takes the theme, which can be
 * newer than the session said. Failing is harmless.
 */
function useHubRefresh(reload: () => Promise<void>) {
  useEffect(() => {
    const takeTheme = expectTheme();
    api
      .post<{ refreshed: boolean; theme?: Theme }>('/v1/hub/refresh')
      .then((answer) => {
        takeTheme(answer.theme);
        return answer.refreshed ? reload() : undefined;
      })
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
  const many = all.length > 1 || all.length > open.length;
  const writable = open.filter((one) => one.can_change !== false);
  // The one that came along or was remembered. An unknown one quietly gives the first
  // that can be changed, or else the first that can be seen.
  const here = all.find((one) => one.key === choice) ?? writable[0] ?? open[0] ?? all[0];
  const current = here?.key ?? null;
  // Stays there, also when a workspace with an earlier name appears.
  useLayoutEffect(() => {
    if (current !== null && current !== choice) setChoice(current);
  }, [current, choice]);
  const value: Workspaces = {
    all,
    open,
    writable,
    // Without the list, the server decides.
    canMake: found.data === undefined || (!!here && !here.archived && here.can_change !== false),
    canChange: (key) => all.find((one) => one.key === key)?.can_change !== false,
    many,
    current,
    name: (key) => all.find((one) => one.key === key)?.name ?? key,
    choose(key) {
      setChoice(key);
      writeChoice(organisation.name, key);
    },
    carry: (url) => (many && current !== null ? addChoice(url, current) : url),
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

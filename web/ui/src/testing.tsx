/** Helpers for the tests of this package and the apps. */
import type { ReactNode } from 'react';
import { screen, waitFor } from '@testing-library/react';
import { vi } from 'vitest';
import { SessionContext, type Session } from './session';
import { WorkspacesProvider } from './shell/WorkspacesProvider';
import { useWorkspaces } from './workspaces';

export interface Reply {
  status?: number;
  body?: unknown;
  headers?: Record<string, string>;
}

export interface Call {
  method: string;
  path: string;
  body: unknown;
  headers: Record<string, string>;
}

const GENERAL = { key: 'general', name: 'General', archived: false, private: false, can_change: true };

/** What the screens of a product ask when they open, answered as with one workspace. */
const ALWAYS: Record<string, Reply> = {
  'GET /v1/workspaces': { body: { items: [GENERAL], next_cursor: null } },
  'POST /v1/hub/refresh': { body: { refreshed: false } },
};

/** A list of the one workspace of `ALWAYS` is answered by the route without it. */
const withoutGeneral = (path: string) =>
  path.replace(/([?&])workspace=general(&|$)/, (_, before: string, after: string) => (after ? before : ''));

/**
 * Replaces `fetch`. The routes are named like `'GET /v1/people'`, including anything after `?`.
 * A call without a route answers 404. Returns the calls that were made.
 */
export function mockApi(routes: Record<string, Reply | ((call: Call) => Reply)>): Call[] {
  const calls: Call[] = [];
  vi.stubGlobal('fetch', async (path: string, init: RequestInit = {}) => {
    const call: Call = {
      method: init.method ?? 'GET',
      path,
      body: typeof init.body === 'string' ? JSON.parse(init.body) : undefined,
      headers: (init.headers ?? {}) as Record<string, string>,
    };
    calls.push(call);
    const route =
      routes[`${call.method} ${call.path}`] ??
      routes[`${call.method} ${withoutGeneral(call.path)}`] ??
      ALWAYS[`${call.method} ${call.path}`];
    const reply: Reply = (typeof route === 'function' ? route(call) : route) ?? {
      status: 404,
      body: { code: 'not_found', title: 'No mock for this call', fix: `Add ${call.method} ${call.path}` },
    };
    const status = reply.status ?? 200;
    const body = reply.body === undefined ? null : JSON.stringify(reply.body);
    return new Response(status === 204 ? null : body, { status, headers: reply.headers });
  });
  return calls;
}

/** Puts the app under a path, as the server does, at the app path `page`. Undone after each test. */
export function serveUnder(base: string, page = '/') {
  if (base) {
    const meta = document.createElement('meta');
    meta.name = 'polder-base';
    meta.content = base;
    document.head.append(meta);
  }
  window.history.replaceState(null, '', base + page);
}

/** Opens a `Select` and picks an option, by its value or by its text. */
export async function choose(user: { click: (element: Element) => Promise<void> }, field: HTMLElement, wanted: string) {
  await user.click(field);
  const list = document.getElementById(field.getAttribute('aria-controls')!)!;
  const options = [...list.querySelectorAll<HTMLElement>('[role="option"]')];
  const option =
    options.find((each) => each.dataset.value === wanted) ?? options.find((each) => each.textContent === wanted);
  if (!option) throw new Error(`No option "${wanted}" in ${options.map((each) => each.textContent).join(', ')}`);
  await user.click(option);
}

/** The row in `Rows` with this title. */
export async function findRow(title: string): Promise<HTMLElement> {
  return waitFor(() => {
    const titles = [...document.querySelectorAll<HTMLElement>('.pl-rows__title')];
    const found = titles.find((each) => each.textContent === title)?.closest('li');
    if (!found) throw new Error(`No row "${title}" in ${titles.map((each) => each.textContent).join(', ')}`);
    return found;
  });
}

/** Opens the menu of a row and picks an action. `of` is the name of what the row is about. */
export async function pickAction(user: { click: (element: Element) => Promise<void> }, of: string, action: string) {
  await user.click(await screen.findByRole('button', { name: `Actions for ${of}` }));
  await user.click(screen.getByRole('menuitem', { name: action }));
}

export const TEST_SESSION: Session = {
  product: 'Polder On-call',
  organisation: { name: 'Acme' },
  person: { key: 'noor', name: 'Noor Bakker' },
  permissions: ['people:read', 'people:write'],
  products: [],
};

/** Gives a page the session that the shell would give it. */
export function WithSession({ children, session = TEST_SESSION }: { children: ReactNode; session?: Session }) {
  const value = {
    ...session,
    can: (permission: string) => session.permissions.includes(permission),
    signOut: async () => {},
  };
  return <SessionContext.Provider value={value}>{children}</SessionContext.Provider>;
}

/** As in the shell, a page starts when the workspaces are known. */
function WhenLoaded({ children }: { children: ReactNode }) {
  return useWorkspaces().loading ? null : children;
}

/** Like `WithSession`, and with the workspaces of the organisation, loaded from the mock. */
export function WithWorkspaces({ children, session }: { children: ReactNode; session?: Session }) {
  return (
    <WithSession session={session}>
      <WorkspacesProvider hub={false}>
        <WhenLoaded>{children}</WhenLoaded>
      </WorkspacesProvider>
    </WithSession>
  );
}

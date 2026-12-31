import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, type Call, type Reply } from '../testing';
import { useWorkspaces } from '../workspaces';
import { PolderApp } from './PolderApp';

const HUB = 'https://hub.acme.example';
const CATALOG = 'https://catalog.acme.example';
const SESSION = {
  ...TEST_SESSION,
  permissions: ['accounts:write'],
  products: [
    { key: 'on-call', name: 'On-call', description: 'Alerts', url: null },
    { key: 'catalog', name: 'Catalog', description: 'Services', url: CATALOG },
    { key: 'hub', name: 'Polder Hub', description: 'Sign in', url: HUB },
  ],
};
const workspace = (key: string, name: string, archived = false) => ({ key, name, archived });
const GENERAL = workspace('general', 'General');
const PAYMENTS = workspace('payments', 'Payments');
const list = (...items: unknown[]): Reply => ({ body: { items, next_cursor: null } });

function Page() {
  return <h1>Showing {useWorkspaces().chosen ?? 'everything'}</h1>;
}

function show(routes: Record<string, Reply | ((call: Call) => Reply)> = {}, address = '/') {
  window.history.replaceState(null, '', address);
  const calls = mockApi({
    'GET /v1/session': { body: SESSION },
    'GET /v1/workspaces': list(GENERAL, PAYMENTS),
    ...routes,
  });
  render(<PolderApp product="oncall" productName="On-call" nav={[]} routes={[{ path: '/', render: () => <Page /> }]} />);
  return calls;
}
const page = (chosen: string) => screen.findByRole('heading', { name: `Showing ${chosen}` });
const switcher = () => screen.queryByRole('button', { name: /switch workspace/ });
const catalogLink = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(screen.getByRole('button', { name: /switch product/ }));
  return screen.getByRole('menuitem', { name: 'Catalog' }).getAttribute('href');
};

describe('Workspaces', () => {
  it('shows nothing about them when only one is not archived', async () => {
    const user = userEvent.setup();
    localStorage.setItem('polder.workspace.Acme', 'general');
    show({ 'GET /v1/workspaces': list(GENERAL, workspace('old', 'Old', true)) });
    await page('everything');
    expect(switcher()).toBeNull();
    screen.getByText('Acme');
    expect(await catalogLink(user)).toBe(CATALOG);
  });

  it('switches, remembers the choice and takes it to other products', async () => {
    const user = userEvent.setup();
    show({ 'GET /v1/workspaces': list(GENERAL, workspace('old', 'Old', true), PAYMENTS) });
    await page('everything');
    expect(switcher()!.textContent).toContain('All workspaces');
    expect(switcher()!.textContent).toContain('Acme');
    await user.click(switcher()!);
    const menu = within(screen.getByRole('menu', { name: 'Workspaces' }));
    expect(menu.getAllByRole('menuitemradio').map((item) => item.textContent)).toEqual([
      'General',
      'Payments',
      'All workspaces',
    ]);
    expect(menu.getByRole('menuitem', { name: 'Manage workspaces' }).getAttribute('href')).toBe(`${HUB}/workspaces`);
    await user.click(menu.getByRole('menuitemradio', { name: 'Payments' }));
    await page('payments');
    expect(screen.queryByRole('menu')).toBeNull();
    expect(localStorage.getItem('polder.workspace.Acme')).toBe('payments');
    expect(await catalogLink(user)).toBe(`${CATALOG}?polder_workspace=payments`);
  });

  it('works with the keyboard', async () => {
    const user = userEvent.setup();
    show();
    await page('everything');
    switcher()!.focus();
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.textContent).toBe('All workspaces');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).toBeNull();
    expect(document.activeElement).toBe(switcher());
    await user.keyboard('{Enter}{Home}{ArrowDown}{Enter}');
    await page('payments');
  });

  it('offers no way to Hub to someone who does not manage it', async () => {
    const user = userEvent.setup();
    show({ 'GET /v1/session': { body: { ...SESSION, permissions: [] } } });
    await page('everything');
    await user.click(switcher()!);
    expect(screen.queryByRole('menuitem', { name: 'Manage workspaces' })).toBeNull();
  });

  it('takes a choice from the address and removes it there', async () => {
    show({}, '/?service=ledger&polder_workspace=payments');
    await page('payments');
    expect(window.location.search).toBe('?service=ledger');
    expect(localStorage.getItem('polder.workspace.Acme')).toBe('payments');
  });

  it('takes all workspaces from the address over what was remembered', async () => {
    localStorage.setItem('polder.workspace.Acme', 'payments');
    show({}, '/?polder_workspace=');
    await page('everything');
  });

  it.each([
    ['unknown', 'nothing'],
    ['archived', 'old'],
  ])('falls back to all workspaces for an %s one', async (_, key) => {
    show({ 'GET /v1/workspaces': list(GENERAL, PAYMENTS, workspace('old', 'Old', true)) }, `/?polder_workspace=${key}`);
    await page('everything');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('copies them from Hub in the background, and shows what changed', async () => {
    let copied = false;
    show({
      'GET /v1/workspaces': () => (copied ? list(GENERAL, PAYMENTS) : list(GENERAL)),
      'POST /v1/hub/refresh': () => {
        copied = true;
        return { body: { refreshed: true } };
      },
    });
    await waitFor(() => expect(switcher()).not.toBeNull());
  });

  it('works on when copying from Hub fails', async () => {
    const calls = show({ 'POST /v1/hub/refresh': { status: 502, body: { title: 'Hub is not there' } } });
    await page('everything');
    await waitFor(() => expect(calls.some((call) => call.path === '/v1/hub/refresh')).toBe(true));
    expect(switcher()).not.toBeNull();
    expect(screen.queryByRole('alert')).toBeNull();
    expect(screen.queryByText('Hub is not there')).toBeNull();
    expect(calls.filter((call) => call.path === '/v1/workspaces')).toHaveLength(1);
  });

  it('shows the page, and says so, when the list cannot be loaded', async () => {
    let down = true;
    const user = userEvent.setup();
    show({
      'GET /v1/workspaces': () => (down ? { status: 503, body: { title: 'Not ready' } } : list(GENERAL, PAYMENTS)),
    });
    await page('everything');
    screen.getByText('The workspaces could not be loaded.');
    down = false;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(switcher()).not.toBeNull());
  });
});

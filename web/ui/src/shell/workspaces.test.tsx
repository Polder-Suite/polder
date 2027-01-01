import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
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
  return <h1>In {useWorkspaces().current ?? 'none'}</h1>;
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
const page = (current: string) => screen.findByRole('heading', { name: `In ${current}` });
const switcher = () => screen.queryByRole('button', { name: /switch workspace/ });
const catalogLink = async (user: ReturnType<typeof userEvent.setup>) => {
  await user.click(screen.getByRole('button', { name: /switch product/ }));
  return screen.getByRole('menuitem', { name: 'Catalog' }).getAttribute('href');
};

describe('Workspaces', () => {
  it('marks a private one with a lock that a screen reader hears', async () => {
    const user = userEvent.setup();
    show({ 'GET /v1/workspaces': list(GENERAL, { ...PAYMENTS, private: true }) });
    await page('general');
    await user.click(switcher()!);
    screen.getByRole('menuitemradio', { name: /Payments.*Private/ });
    expect(screen.queryByRole('menuitemradio', { name: /General.*Private/ })).toBeNull();
    await user.click(screen.getByRole('menuitemradio', { name: /Payments/ }));
    expect(switcher()!.textContent).toContain('Payments');
    within(switcher()!).getByRole('img', { name: 'Private' });
  });

  it('shows nothing about them when there is only one', async () => {
    const user = userEvent.setup();
    localStorage.setItem('polder.workspace.Acme', 'general');
    show({ 'GET /v1/workspaces': list(GENERAL) });
    await page('general');
    expect(switcher()).toBeNull();
    screen.getByText('Acme');
    expect(await catalogLink(user)).toBe(CATALOG);
  });

  it('switches, remembers the choice and takes it to other products', async () => {
    const user = userEvent.setup();
    show({ 'GET /v1/workspaces': list(GENERAL, workspace('old', 'Old', true), PAYMENTS) });
    await page('general');
    expect(switcher()!.textContent).toContain('General');
    expect(switcher()!.textContent).toContain('Acme');
    await user.click(switcher()!);
    const menu = within(screen.getByRole('menu', { name: 'Workspaces' }));
    expect(menu.getAllByRole('menuitemradio').map((item) => item.textContent)).toEqual([
      'General',
      'Payments',
    ]);
    // Archived ones are behind a fold.
    const fold = menu.getByRole('menuitem', { name: 'Archived' });
    expect(fold.getAttribute('aria-expanded')).toBe('false');
    await user.click(fold);
    menu.getByRole('menuitemradio', { name: 'Old' });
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
    await page('general');
    switcher()!.focus();
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.textContent).toBe('General');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('menu')).toBeNull();
    expect(document.activeElement).toBe(switcher());
    await user.keyboard('{Enter}{Home}{ArrowDown}{Enter}');
    await page('payments');
  });

  it('offers no way to Hub to someone who does not manage it', async () => {
    const user = userEvent.setup();
    show({ 'GET /v1/session': { body: { ...SESSION, permissions: [] } } });
    await page('general');
    await user.click(switcher()!);
    expect(screen.queryByRole('menuitem', { name: 'Manage workspaces' })).toBeNull();
  });

  it('takes a choice from the address and removes it there', async () => {
    show({}, '/?service=ledger&polder_workspace=payments');
    await page('payments');
    expect(window.location.search).toBe('?service=ledger');
    expect(localStorage.getItem('polder.workspace.Acme')).toBe('payments');
  });

  const WEB = { ...workspace('web', 'Web'), can_change: true };
  const readOnly = (one: object) => ({ ...one, can_change: false });

  it('starts in the first that can be changed, or else the first that can be seen', async () => {
    show({ 'GET /v1/workspaces': list(readOnly(GENERAL), PAYMENTS) });
    await page('payments');
    cleanup();
    localStorage.clear();
    show({ 'GET /v1/workspaces': list(readOnly(GENERAL), readOnly(PAYMENTS)) });
    await page('general');
  });

  it('prefers what came along over what was remembered', async () => {
    localStorage.setItem('polder.workspace.Acme', 'payments');
    show({ 'GET /v1/workspaces': list(GENERAL, PAYMENTS, WEB) }, '/?polder_workspace=web');
    await page('web');
  });

  it('quietly takes the fallback for an unknown one', async () => {
    show({}, '/?polder_workspace=nothing');
    await page('general');
    expect(screen.queryByRole('alert')).toBeNull();
  });

  it('keeps an archived one that can be seen, and says so in the switcher', async () => {
    show({ 'GET /v1/workspaces': list(GENERAL, workspace('old', 'Old', true)) }, '/?polder_workspace=old');
    await page('old');
    expect(switcher()!.textContent).toContain('archived');
  });

  it('says when there is none that the person can see', async () => {
    show({ 'GET /v1/workspaces': list() });
    await page('none');
    screen.getByText('You cannot see any workspace.');
    screen.getByText('An admin of your organisation can add you to one.');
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

  it('takes the theme of the profile, also a newer one from the copy', async () => {
    const calls = show({
      'GET /v1/session': { body: { ...SESSION, theme: 'light' } },
      'POST /v1/hub/refresh': { body: { refreshed: false, theme: 'dark' } },
    });
    await waitFor(() => expect(document.documentElement.dataset.theme).toBe('dark'));
    expect(localStorage.getItem('polder-theme')).toBe('dark');
    expect(calls.some((call) => call.method === 'PUT')).toBe(false);
  });

  it('keeps a chosen theme in the profile', async () => {
    const user = userEvent.setup();
    const calls = show({ 'PUT /v1/session/theme': { status: 204 } });
    await page('general');
    await user.click(screen.getByRole('button', { name: /Your account/ }));
    const theme = within(screen.getByRole('group', { name: 'Theme' }));
    await user.click(theme.getByRole('button', { name: 'Dark' }));
    expect(theme.getByRole('button', { name: 'Dark' }).getAttribute('aria-pressed')).toBe('true');
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(calls.find((call) => call.method === 'PUT')?.body).toEqual({ theme: 'dark' });
  });

  it('works on when copying from Hub fails', async () => {
    const calls = show({ 'POST /v1/hub/refresh': { status: 502, body: { title: 'Hub is not there' } } });
    await page('general');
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
    await page('none');
    screen.getByText('The workspaces could not be loaded.');
    down = false;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await waitFor(() => expect(switcher()).not.toBeNull());
  });
});

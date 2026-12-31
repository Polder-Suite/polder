import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { browser, PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION, type Reply } from '@polder/ui/testing';
import { HubDoor } from './pages/HubDoor';
import { account, entrances, gates, nav, routes } from './routes';

const OPEN = { body: { needed: false, sign_up: true, github: false } };
const CLOSED = { body: { needed: false, sign_up: false, github: false } };
const PRODUCTS = { body: { items: [], next_cursor: null } };
const go = vi.fn();

beforeEach(() => {
  go.mockReset();
  browser.go = go;
  window.localStorage.clear();
});

function show(address: string, others: Record<string, Reply> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({
    'GET /v1/setup': OPEN,
    'GET /v1/session': { status: 401 },
    'GET /v1/products': PRODUCTS,
    ...others,
  });
  render(
    <PolderApp
      product="hub"
      productName="Hub"
      nav={nav}
      routes={routes}
      account={account}
      door={HubDoor}
      entrances={entrances}
      gates={gates}
    />,
  );
  return calls;
}

async function fillIn(user: ReturnType<typeof userEvent.setup>) {
  await user.type(await screen.findByLabelText('Workspace name'), 'Acme');
  await user.type(screen.getByLabelText('Your name'), 'Eva Smit');
  await user.type(screen.getByLabelText('Password'), 'correct horse battery');
  await user.click(screen.getByRole('button', { name: 'Create workspace' }));
}

describe('signing up', () => {
  it('creates the workspace and starts at the products', async () => {
    const user = userEvent.setup();
    const calls = show('/sign-up', { 'POST /v1/sign-up': { status: 201, body: TEST_SESSION } });
    await fillIn(user);
    await screen.findByRole('heading', { name: 'Products' });
    expect(window.location.pathname).toBe('/');
    expect(calls.find((call) => call.method === 'POST')!.body).toEqual({
      workspace: 'Acme',
      key: 'eva-smit',
      name: 'Eva Smit',
      password: 'correct horse battery',
    });
    expect(window.localStorage.getItem('polder.hub.workspace')).toBe('Acme');
  });

  it('says that it is closed', async () => {
    show('/sign-up', { 'GET /v1/setup': CLOSED });
    await screen.findByRole('heading', { name: 'Sign-up is closed' });
    expect(screen.queryByLabelText('Password')).toBeNull();
  });

  it('says that it is closed when it closed in the meantime', async () => {
    const user = userEvent.setup();
    const reply = { status: 403, body: { code: 'sign_up_closed', title: 'Closed', fix: 'Ask' } };
    show('/sign-up', { 'POST /v1/sign-up': reply });
    await fillIn(user);
    await screen.findByRole('heading', { name: 'Sign-up is closed' });
  });

  it('says that the name is taken', async () => {
    const user = userEvent.setup();
    const reply = { status: 409, body: { code: 'workspace_taken', title: 'That name is taken', fix: 'Pick another' } };
    show('/sign-up', { 'POST /v1/sign-up': reply });
    await fillIn(user);
    expect((await screen.findByRole('alert')).textContent).toContain('That name is taken');
    expect(screen.getByLabelText<HTMLInputElement>('Workspace name').value).toBe('Acme');
  });

  it('says how long to wait after too many tries', async () => {
    const user = userEvent.setup();
    const reply = {
      status: 429,
      headers: { 'Retry-After': '30' },
      body: { code: 'rate_limited', title: 'Too many tries', fix: 'Wait' },
    };
    show('/sign-up', { 'POST /v1/sign-up': reply });
    await fillIn(user);
    await screen.findByText('You can try again in 30 seconds.');
  });

  it('sends someone who is signed in to the start', async () => {
    show('/sign-up', { 'GET /v1/session': { body: TEST_SESSION } });
    await screen.findByRole('heading', { name: 'Products' });
    expect(window.location.pathname).toBe('/');
  });

  it('comes back to the product that asked', async () => {
    const user = userEvent.setup();
    const redirect = 'https://work.acme.example/signed-in?code=x&state=s';
    const calls = show('/authorize?client_id=work&state=s', {
      'POST /v1/sign-up': { status: 201, body: TEST_SESSION },
      'PUT /v1/oauth/authorize': { body: { redirect } },
    });
    await user.click(await screen.findByRole('link', { name: 'Create a workspace' }));
    await fillIn(user);
    await waitFor(() => expect(go).toHaveBeenCalledWith(redirect));
    expect(calls.at(-1)!.body).toEqual({ client_id: 'work', state: 's' });
  });
});

describe('the sign-in form', () => {
  it('remembers the workspace and links to sign-up', async () => {
    window.localStorage.setItem('polder.hub.workspace', 'Acme');
    show('/');
    expect((await screen.findByLabelText<HTMLInputElement>('Workspace')).value).toBe('Acme');
    expect(screen.getByRole('link', { name: 'Create a workspace' }).getAttribute('href')).toBe('/sign-up');
  });

  it('has no link to sign-up when it is closed', async () => {
    show('/', { 'GET /v1/setup': CLOSED });
    await screen.findByLabelText('Workspace name (optional)');
    expect(screen.queryByRole('link', { name: 'Create a workspace' })).toBeNull();
  });
});

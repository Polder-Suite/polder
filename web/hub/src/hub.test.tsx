import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { browser, PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION, type Reply } from '@polder/ui/testing';
import { HubDoor } from './pages/HubDoor';
import { account, entrances, gates, nav, routes } from './routes';

const ADMIN = { ...TEST_SESSION, permissions: ['products:use', 'people:read', 'people:write', 'accounts:write'] };
const PERSON = { ...TEST_SESSION, permissions: ['products:use'] };
const PRODUCT = {
  id: 'prd_1',
  name: 'Polder Work',
  address: 'https://work.acme.example',
  last_sign_in_at: '2026-12-31T12:00:00Z',
  approved_by: 'Noor Bakker',
  approved_at: '2026-12-31T11:00:00Z',
  last_contact_at: '2026-12-31T12:00:00Z',
};
const ASK = '/connect?name=Polder+Work&address=https%3A%2F%2Fwork.acme.example&state=s&challenge=c';
const go = vi.fn();
const list = (can_connect: boolean) => ({ body: { items: [PRODUCT], next_cursor: null, can_connect } });

beforeEach(() => {
  go.mockReset();
  browser.go = go;
});

function show(address: string, session: Reply, others: Record<string, Reply> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({ 'GET /v1/setup': { body: { needed: false } }, 'GET /v1/session': session, ...others });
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

describe('connecting a product', () => {
  it('shows who asks, and goes back with the approval', async () => {
    const user = userEvent.setup();
    const redirect = 'https://work.acme.example/signed-in?code=x&state=s';
    const calls = show(ASK, { body: ADMIN }, { 'PUT /v1/products/approve': { body: { redirect } } });
    await screen.findByRole('heading', { name: 'Connect Polder Work?' });
    screen.getByText('https://work.acme.example');
    // Nothing happens before someone decides.
    expect(calls.some((call) => call.method === 'PUT')).toBe(false);
    await user.click(screen.getByRole('button', { name: 'Approve' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(redirect));
    expect(calls.at(-1)!.body).toEqual({
      name: 'Polder Work',
      address: 'https://work.acme.example',
      state: 's',
      challenge: 'c',
      accept_http: false,
    });
  });

  it('stays here when someone refuses', async () => {
    const user = userEvent.setup();
    const calls = show(ASK, { body: ADMIN });
    await user.click(await screen.findByRole('button', { name: 'Refuse' }));
    await screen.findByText(/You refused Polder Work/);
    expect(go).not.toHaveBeenCalled();
    expect(calls.some((call) => call.method === 'PUT')).toBe(false);
  });

  it('does not offer it to someone who is not an administrator', async () => {
    show(ASK, { body: PERSON });
    await screen.findByText(/Only an administrator of Polder Hub can connect Polder Work/);
    expect(screen.queryByRole('button', { name: 'Approve' })).toBeNull();
  });
});

describe('signing in to a product', () => {
  const asked = '/authorize?client_id=prd_1&state=s';
  it('asks for a password only when there is no session, and then goes on', async () => {
    const user = userEvent.setup();
    const redirect = 'https://work.acme.example/signed-in?code=x&state=s';
    const calls = show(asked, { status: 401 }, {
      'POST /v1/session': { body: PERSON },
      'PUT /v1/oauth/authorize': { body: { redirect } },
    });
    await user.type(await screen.findByLabelText('Your key'), 'noor');
    await user.type(screen.getByLabelText('Password'), 'correct horse battery');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(redirect));
    expect(calls.at(-1)!.body).toEqual({ client_id: 'prd_1', state: 's' });
  });

  it('shows a mistake here and sends nobody anywhere', async () => {
    const reply = { status: 400, body: { code: 'invalid_request', title: 'Another address', fix: 'Open it there' } };
    show(asked, { body: PERSON }, { 'PUT /v1/oauth/authorize': reply });
    expect((await screen.findByRole('alert')).textContent).toContain('Another address');
    expect(go).not.toHaveBeenCalled();
  });
});

describe('the products', () => {
  it('warns before it removes one', async () => {
    const user = userEvent.setup();
    const calls = show('/', { body: ADMIN }, {
      'GET /v1/products': list(true),
      'DELETE /v1/products/prd_1': { status: 204 },
    });
    await user.click(await screen.findByRole('button', { name: 'Remove Polder Work' }));
    screen.getByText(/sign-in command/);
    await user.click(screen.getByRole('button', { name: 'Remove' }));
    await waitFor(() => expect(calls.some((call) => call.method === 'DELETE')).toBe(true));
  });

  it('shows someone else only where they can go', async () => {
    show('/', { body: PERSON }, { 'GET /v1/products': list(false) });
    const open = await screen.findByRole('link', { name: 'Open Polder Work' });
    expect(open.getAttribute('href')).toBe('https://work.acme.example/#sign-in');
    expect(screen.queryByRole('button', { name: /Remove/ })).toBeNull();
    expect(screen.queryByRole('link', { name: 'People' })).toBeNull();
    expect(screen.queryByRole('link', { name: 'Invite colleagues' })).toBeNull();
  });

  it('gives an administrator of another workspace no way to remove one, but a way to invite', async () => {
    show('/', { body: ADMIN }, { 'GET /v1/products': list(false) });
    await screen.findByRole('link', { name: 'Open Polder Work' });
    expect(screen.getByRole('link', { name: 'Invite colleagues' }).getAttribute('href')).toBe('/people');
    expect(screen.queryByRole('button', { name: /Remove/ })).toBeNull();
    expect(screen.queryByText('Approved by')).toBeNull();
  });
});

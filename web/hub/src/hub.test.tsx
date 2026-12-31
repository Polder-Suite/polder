import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { browser, PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION, type Reply } from '@polder/ui/testing';
import { HubDoor } from './pages/HubDoor';
import { account, entrances, gates, nav, routes } from './routes';

const ADMIN = { ...TEST_SESSION, permissions: ['products:use', 'people:read', 'people:write', 'accounts:write'] };
const PERSON = { ...TEST_SESSION, permissions: ['products:use'] };
const PRODUCT = { id: 'work', name: 'Polder Work', address: 'https://work.acme.example' };
const go = vi.fn();
const list = (items: unknown[]) => ({ body: { items, next_cursor: null } });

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

describe('signing in to a product', () => {
  const asked = '/authorize?client_id=work&state=s';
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
    expect(calls.at(-1)!.body).toEqual({ client_id: 'work', state: 's' });
  });

  it('shows a mistake here and sends nobody anywhere', async () => {
    const reply = { status: 400, body: { code: 'invalid_request', title: 'Another address', fix: 'Open it there' } };
    show(asked, { body: PERSON }, { 'PUT /v1/oauth/authorize': reply });
    expect((await screen.findByRole('alert')).textContent).toContain('Another address');
    expect(go).not.toHaveBeenCalled();
  });
});

describe('the products', () => {
  it('opens each one, signing in there', async () => {
    show('/', { body: PERSON }, { 'GET /v1/products': list([PRODUCT]) });
    const open = await screen.findByRole('link', { name: 'Open Polder Work' });
    expect(open.getAttribute('href')).toBe('https://work.acme.example/#sign-in');
    expect(screen.queryByRole('link', { name: 'Invite colleagues' })).toBeNull();
  });

  it('gives an administrator a way to invite', async () => {
    show('/', { body: ADMIN }, { 'GET /v1/products': list([PRODUCT]) });
    const invite = await screen.findByRole('link', { name: 'Invite colleagues' });
    expect(invite.getAttribute('href')).toBe('/people');
  });

  it('says that the addresses are not set on the server', async () => {
    show('/', { body: ADMIN }, { 'GET /v1/products': list([]) });
    await screen.findByText(/addresses of the products are not set on the server/);
  });

  it('says when they cannot be loaded', async () => {
    const reply = { status: 500, body: { code: 'internal_error', title: 'Broken', fix: 'Wait' } };
    show('/', { body: PERSON }, { 'GET /v1/products': reply });
    expect((await screen.findByRole('alert')).textContent).toContain('Broken');
  });
});

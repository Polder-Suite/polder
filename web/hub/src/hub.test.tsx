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
  const calls = mockApi({ 'GET /v1/setup': { body: { needed: false, provider: { kind: 'github', name: 'GitHub' } } }, 'GET /v1/session': session, ...others });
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
  it('goes straight back with a live session, without a button', async () => {
    const redirect = 'https://work.acme.example/signed-in?code=x&state=s';
    const calls = show(asked, { body: PERSON }, { 'PUT /v1/oauth/authorize': { body: { redirect } } });
    await waitFor(() => expect(go).toHaveBeenCalledWith(redirect));
    expect(screen.queryByRole('button', { name: /GitHub/ })).toBeNull();
    expect(calls.some((call) => call.path === '/v1/login/start')).toBe(false);
    expect(calls.at(-1)!.body).toEqual({ client_id: 'work', state: 's' });
  });

  it('shows the button without a session, and comes back to the same request', async () => {
    const user = userEvent.setup();
    const calls = show(asked, { status: 401 }, {
      'POST /v1/login/start': { body: { redirect: 'https://github.example/authorize' } },
    });
    const button = await screen.findByRole('button', { name: 'Log in with GitHub' });
    expect(go).not.toHaveBeenCalled();
    await user.click(button);
    await waitFor(() => expect(go).toHaveBeenCalledWith('https://github.example/authorize'));
    expect(calls.at(-1)!.body).toEqual({ return_to: asked });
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

  it('says what each one is for, and not its address', async () => {
    const installed = [{ key: 'work', name: 'Work', description: 'Tasks, bugs and sprints', url: PRODUCT.address }];
    show('/', { body: { ...PERSON, products: installed } }, { 'GET /v1/products': list([PRODUCT]) });
    await screen.findByText('Tasks, bugs and sprints');
    expect(document.body.textContent).not.toContain(PRODUCT.address);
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

import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { browser } from '../hub';
import { mockApi, TEST_SESSION, type Call, type Reply } from '../testing';
import { mayStart } from './autoSignIn';
import { PolderApp } from './PolderApp';

const HUB = { address: 'https://hub.acme.example' };
const NEXT = { body: { redirect: 'https://hub.acme.example/authorize?client_id=oncall' } };
const ADMIN = {
  ...TEST_SESSION,
  permissions: ['people:read', 'people:write', 'accounts:write'],
  products: [{ key: 'hub', name: 'Polder Hub', description: 'Sign in', url: HUB.address }],
};
const go = vi.fn();

beforeEach(() => {
  go.mockReset();
  browser.go = go;
});

function show(address: string, routes: Record<string, Reply | ((call: Call) => Reply)> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({
    'GET /v1/session': { status: 401 },
    ...routes,
  });
  const pages = [{ path: '/', render: () => <h1>Alerts</h1> }];
  render(<PolderApp product="oncall" productName="On-call" nav={[]} routes={pages} />);
  return calls;
}
const last = (calls: Call[], method: string) => calls.filter((call) => call.method === method).at(-1);

describe('signing in with Hub', () => {
  it('goes to Hub by itself and remembers the page, without showing the button', async () => {
    const calls = show('/schedules?day=1', { 'POST /v1/hub/sign-in': NEXT });
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'POST')!.body).toEqual({ return_to: '/schedules?day=1' });
    expect(screen.queryByRole('button', { name: 'Sign in' })).toBeNull();
  });

  it('shows the button with what went wrong when it cannot start, and works with a click', async () => {
    const user = userEvent.setup();
    let isDown = true;
    const calls = show('/', {
      'POST /v1/hub/sign-in': () =>
        isDown ? { status: 500, body: { code: 'broken', title: 'Hub did not answer', fix: 'Try again' } } : NEXT,
    });
    await screen.findByText(/Hub did not answer/);
    expect(calls.filter((call) => call.method === 'POST')).toHaveLength(1);
    isDown = false;
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
  });

  it('starts by itself once when Hub opened the product', async () => {
    const calls = show('/#sign-in', {
      'POST /v1/hub/sign-in': { status: 500, body: { code: 'broken', title: 'Hub did not answer', fix: 'Try again' } },
    });
    await screen.findByText(/Hub did not answer/);
    expect(window.location.hash).toBe('');
    expect(calls.filter((call) => call.method === 'POST')).toHaveLength(1);
    expect(calls.find((call) => call.method === 'POST')!.body).toEqual({ return_to: '/' });
  });

  it('only removes the hash for someone who is signed in', async () => {
    const calls = show('/#sign-in', { 'GET /v1/session': { body: ADMIN } });
    await screen.findByRole('heading', { name: 'Alerts' });
    await waitFor(() => expect(window.location.hash).toBe(''));
    expect(calls.some((call) => call.method === 'POST' && call.path !== '/v1/hub/refresh')).toBe(false);
  });

  it('finishes once, without the code in the address, and shows the product', async () => {
    let signedIn = false;
    const calls = show('/signed-in?code=polder_abc&state=polder_def', {
      'GET /v1/session': () => (signedIn ? { body: ADMIN } : { status: 401 }),
      'POST /v1/hub/finish': () => {
        signedIn = true;
        return { body: { result: 'signed_in', return_to: '/', session: ADMIN } };
      },
    });
    expect(window.location.search).toBe('');
    await screen.findByRole('heading', { name: 'Alerts' });
    const finishes = calls.filter((call) => call.path === '/v1/hub/finish');
    expect(finishes.map((call) => call.body)).toEqual([{ state: 'polder_def', code: 'polder_abc' }]);
  });

  it('says what went wrong', async () => {
    const reply = { status: 503, body: { code: 'hub_unavailable', title: 'Hub did not answer', fix: 'Check it' } };
    show('/signed-in?code=a&state=b', { 'POST /v1/hub/finish': reply });
    expect((await screen.findByRole('alert')).textContent).toContain('Hub did not answer');
    screen.getByRole('link', { name: 'Go to Polder On-call' });
    // The link leads to the button, not round again.
    expect(mayStart()).toBe(false);
  });

  it('tells someone without access who can help, with a way back to Hub', async () => {
    const user = userEvent.setup();
    const reply = {
      status: 403,
      body: { code: 'no_access', title: 'You have no access', fix: 'Ask someone who manages accounts here' },
    };
    show('/signed-in?code=a&state=b', { 'POST /v1/hub/finish': reply, 'POST /v1/hub/sign-in': NEXT });
    expect((await screen.findByRole('alert')).textContent).toContain('Ask someone who manages accounts here');
    await user.click(screen.getByRole('button', { name: 'Back to Polder Hub' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(HUB.address));
  });
});

describe('emergency sign-in link', () => {
  it('uses the secret from the hash and signs in', async () => {
    const user = userEvent.setup();
    const calls = show('/sign-in-link#polder_abc', {
      'POST /v1/sign-in-links/use': { body: ADMIN },
    });
    expect(window.location.hash).toBe('');
    await user.click(await screen.findByRole('button', { name: 'Sign in' }));
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(calls.find((call) => call.path === '/v1/sign-in-links/use')!.body).toEqual({ secret: 'polder_abc' });
  });
});

describe('the sign-in settings', () => {
  const settings = (everyone_permissions: string[] | null) => ({ body: { hub: HUB, everyone_permissions } });

  it('lets everybody in with chosen permissions', async () => {
    const user = userEvent.setup();
    const calls = show('/sign-in-settings', {
      'GET /v1/session': { body: ADMIN },
      'GET /v1/hub': settings(null),
      'PUT /v1/hub/everyone': { status: 204 },
    });
    await user.click(await screen.findByLabelText('Everybody in your organisation gets in'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(last(calls, 'PUT')!.body).toEqual({ permissions: ['people:read'] });
  });

  it('says when it cannot save', async () => {
    const user = userEvent.setup();
    const calls = show('/sign-in-settings', {
      'GET /v1/session': { body: ADMIN },
      'GET /v1/hub': settings(['people:read']),
      'PUT /v1/hub/everyone': { status: 500, body: { code: 'broken', title: 'Not saved', fix: 'Try again' } },
    });
    await user.click(await screen.findByLabelText('Everybody in your organisation gets in'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Not saved');
    expect(screen.queryByText('Saved.')).toBeNull();
    expect(last(calls, 'PUT')!.body).toEqual({ permissions: null });
  });
});

describe('person menu', () => {
  it('links to Manage your account in Hub', async () => {
    const user = userEvent.setup();
    show('/', { 'GET /v1/session': { body: ADMIN } });
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    const account = screen.getByRole('link', { name: 'Manage your account' });
    expect(account.getAttribute('href')).toBe(HUB.address);
  });
});

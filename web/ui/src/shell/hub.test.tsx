import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { browser } from '../hub';
import { mockApi, TEST_SESSION, type Call, type Reply } from '../testing';
import { PolderApp } from './PolderApp';

const HUB = { name: 'Polder Hub', address: 'https://hub.acme.example' };
const NEXT = { body: { redirect: 'https://hub.acme.example/authorize?client_id=prd_1' } };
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
    'GET /v1/hub/state': { body: { hub: HUB, state: 'connected' } },
    ...routes,
  });
  const pages = [{ path: '/', render: () => <h1>Alerts</h1> }];
  render(<PolderApp product="oncall" productName="On-call" nav={[]} routes={pages} />);
  return calls;
}
const last = (calls: Call[], method: string) => calls.filter((call) => call.method === method).at(-1);

describe('connecting a product to Hub', () => {
  it('connects a new product straight away', async () => {
    const user = userEvent.setup();
    const calls = show('/', {
      'GET /v1/hub/state': { body: { hub: HUB, state: 'new' } },
      'POST /v1/hub/connect': NEXT,
    });
    await screen.findByRole('heading', { name: 'Connect Polder On-call' });
    expect(screen.queryByLabelText('Your key here')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Connect to Polder Hub' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'POST')!.body).toEqual({});
  });

  it('asks for key and old password when the product has existing accounts', async () => {
    const user = userEvent.setup();
    const calls = show('/', {
      'GET /v1/hub/state': { body: { hub: HUB, state: 'has_accounts' } },
      'POST /v1/hub/connect': NEXT,
    });
    await user.type(await screen.findByLabelText('Your key here'), 'noor');
    await user.type(screen.getByLabelText('Your password here'), 'correct horse battery');
    await user.click(screen.getByRole('button', { name: 'Connect to Polder Hub' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'POST')!.body).toEqual({ key: 'noor', password: 'correct horse battery' });
  });
});

describe('signing in with Hub', () => {
  it('goes to Hub and remembers the page, with no password option', async () => {
    const user = userEvent.setup();
    const calls = show('/schedules?day=1', { 'POST /v1/hub/sign-in': NEXT });
    const button = await screen.findByRole('button', { name: 'Sign in with Polder Hub' });
    expect(document.activeElement).toBe(button);
    expect(screen.queryByLabelText('Password')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Use a password' })).toBeNull();
    await user.click(button);
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'POST')!.body).toEqual({ return_to: '/schedules?day=1' });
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
    expect(calls.some((call) => call.method === 'POST')).toBe(false);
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
  });

  it('lets someone show once with their old password which account is theirs', async () => {
    const user = userEvent.setup();
    const unknown = { result: 'unknown', return_to: '/', state: 's', person: { name: 'Eva Smit', login: 'eva' } };
    let right = false;
    const calls = show('/signed-in?code=a&state=b', {
      'POST /v1/hub/finish': { body: { ...unknown, can_claim: true, can_join: false } },
      'POST /v1/hub/claim-account': () => {
        if (!right) return { status: 401, body: { code: 'wrong_login', title: 'Wrong password', fix: 'Again' } };
        return { body: { result: 'signed_in', return_to: '/', session: ADMIN } };
      },
    });
    await screen.findByText(/signed in at Polder Hub as Eva Smit/);
    await user.type(screen.getByLabelText('Your key here'), 'e-smit');
    await user.type(screen.getByLabelText('Your password here'), 'correct horse battery');
    await user.click(screen.getByRole('button', { name: 'This is my account' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Wrong password');
    right = true;
    await user.click(screen.getByRole('button', { name: 'This is my account' }));
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(last(calls, 'POST')!.body).toEqual({ state: 's', key: 'e-smit', password: 'correct horse battery' });
  });

  it('tells someone without an account what to do', async () => {
    const unknown = { result: 'unknown', return_to: '/', state: 's', person: { name: 'Eva Smit', login: 'eva' } };
    show('/signed-in?code=a&state=b', {
      'POST /v1/hub/finish': { body: { ...unknown, can_claim: false, can_join: false } },
    });
    await screen.findByRole('heading', { name: 'You have no access yet' });
    expect(screen.queryByLabelText('Your key here')).toBeNull();
    screen.getByText(/give you access/);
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
    expect(last(calls, 'POST')!.body).toEqual({ secret: 'polder_abc' });
  });
});

describe('the sign-in settings', () => {
  const settings = (connection: unknown, people = {}) => ({
    body: { hub: HUB, connection, not_linked: [], old_passwords: [], ...people },
  });
  const CONNECTION = {
    connected_at: '2026-12-31T12:00:00Z',
    everyone_permissions: null,
  };

  it('starts connecting when not connected yet', async () => {
    const user = userEvent.setup();
    const calls = show('/sign-in-settings', {
      'GET /v1/session': { body: { ...ADMIN, connected_to_hub: false } },
      'GET /v1/hub': settings(null, { can_connect: true }),
      'POST /v1/hub/connect': NEXT,
    });
    await user.click(await screen.findByRole('button', { name: 'Connect to Polder Hub' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'POST')!.body).toEqual({});
  });

  it('offers no connect button to another workspace', async () => {
    show('/sign-in-settings', {
      'GET /v1/session': { body: { ...ADMIN, connected_to_hub: false } },
      'GET /v1/hub': settings(null),
    });
    await screen.findByText(/the workspace that set up Polder Hub can connect it/);
    expect(screen.queryByRole('button', { name: 'Connect to Polder Hub' })).toBeNull();
  });

  it('lets everybody in with chosen permissions and removes old passwords', async () => {
    const user = userEvent.setup();
    let oldPasswords = ['Eva Smit'];
    const calls = show('/sign-in-settings', {
      'GET /v1/session': { body: ADMIN },
      'GET /v1/hub': () => settings(CONNECTION, { not_linked: ['Tom Vos'], old_passwords: oldPasswords }),
      'PUT /v1/hub/everyone': { status: 204 },
      'DELETE /v1/hub/old-passwords': () => {
        oldPasswords = [];
        return { status: 204 };
      },
    });
    await screen.findByText('Tom Vos');
    await user.click(screen.getByLabelText('Everybody in Polder Hub gets in'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(last(calls, 'PUT')!.body).toEqual({ permissions: ['people:read'] });
    await user.click(screen.getByRole('button', { name: 'Remove old passwords' }));
    expect(calls.some((call) => call.method === 'DELETE')).toBe(false);
    const dialog = screen.getByRole('dialog');
    const confirm = dialog.querySelector('button[type="submit"]') as HTMLButtonElement;
    await user.click(confirm);
    await waitFor(() => expect(calls.some((call) => call.method === 'DELETE')).toBe(true));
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

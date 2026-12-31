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
  sign_in: { with: HUB, linked: true, password: 'set' as const },
};
const go = vi.fn();

beforeEach(() => {
  go.mockReset();
  browser.go = go;
});

function show(address: string, routes: Record<string, Reply | ((call: Call) => Reply)> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({
    'GET /v1/setup': { body: { needed: false, sign_in_with: HUB } },
    'GET /v1/session': { status: 401 },
    ...routes,
  });
  const pages = [{ path: '/', render: () => <h1>Alerts</h1> }];
  render(<PolderApp product="oncall" productName="On-call" nav={[]} routes={pages} />);
  return calls;
}
const last = (calls: Call[], method: string) => calls.filter((call) => call.method === method).at(-1);

describe('setting up a product with Hub', () => {
  it('asks for the address, and warns before it goes without encryption', async () => {
    const user = userEvent.setup();
    let accept = false;
    const calls = show('/', {
      'GET /v1/setup': { body: { needed: true, sign_in_with: null } },
      'POST /v1/setup/hub': (call) => {
        accept = (call.body as { accept_http: boolean }).accept_http;
        return accept ? NEXT : { status: 409, body: { code: 'not_encrypted', title: 't', fix: 'f' } };
      },
    });
    await user.type(await screen.findByLabelText('Setup code'), 'abc');
    await user.selectOptions(screen.getByLabelText('Do you use Polder Hub?'), 'Yes, sign in with it');
    // The name and the workspace come from Hub.
    expect(screen.queryByLabelText('Your name')).toBeNull();
    await user.type(screen.getByLabelText('Address of Polder Hub'), 'http://hub.acme.example');
    await user.type(screen.getByLabelText('Password for emergencies'), 'correct horse battery');
    await user.click(screen.getByRole('button', { name: 'Continue in Polder Hub' }));
    await screen.findByText('That address is not encrypted.');
    expect(go).not.toHaveBeenCalled();
    await user.click(screen.getByLabelText('Use this address without encryption'));
    await user.click(screen.getByRole('button', { name: 'Continue in Polder Hub' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'POST')!.body).toEqual({
      code: 'abc',
      address: 'http://hub.acme.example',
      accept_http: true,
      password: 'correct horse battery',
    });
  });
});

describe('signing in with Hub', () => {
  it('goes to Hub and remembers the page, and keeps a password for administrators', async () => {
    const user = userEvent.setup();
    const calls = show('/schedules?day=1', { 'POST /v1/hub/sign-in': NEXT });
    const button = await screen.findByRole('button', { name: 'Sign in with Polder Hub' });
    expect(document.activeElement).toBe(button);
    expect(screen.queryByLabelText('Password')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Use a password' }));
    screen.getByLabelText('Password');
    await user.click(button);
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'POST')!.body).toEqual({ return_to: '/schedules?day=1' });
  });

  it('finishes once, without the code in the address, and shows the product', async () => {
    let signedIn = false;
    const calls = show('/signed-in?code=polder_abc&state=polder_def', {
      'GET /v1/session': () => (signedIn ? { body: ADMIN } : { status: 401 }),
      'POST /v1/hub/finish': () => {
        signedIn = true;
        return { body: { result: 'signed_in', return_to: '/' } };
      },
    });
    expect(window.location.search).toBe('');
    await screen.findByRole('heading', { name: 'Alerts' });
    const finishes = calls.filter((call) => call.path === '/v1/hub/finish');
    expect(finishes.map((call) => call.body)).toEqual([{ state: 'polder_def', code: 'polder_abc' }]);
  });

  it('signs in once more after connecting', async () => {
    const body = { result: 'connected', return_to: '/sign-in-settings', ...NEXT.body };
    show('/signed-in?code=a&state=b', { 'POST /v1/hub/finish': { body } });
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
  });

  it('says what went wrong', async () => {
    const reply = { status: 503, body: { code: 'hub_unavailable', title: 'Hub did not answer', fix: 'Check it' } };
    show('/signed-in?code=a&state=b', { 'POST /v1/hub/finish': reply });
    expect((await screen.findByRole('alert')).textContent).toContain('Hub did not answer');
    screen.getByRole('link', { name: 'Go to Polder On-call' });
  });

  it('lets someone show once which account is theirs', async () => {
    const user = userEvent.setup();
    let signedIn = false;
    const unknown = { result: 'unknown', return_to: '/', state: 's', person: { name: 'Eva Smit', login: 'eva' } };
    let right = false;
    const calls = show('/signed-in?code=a&state=b', {
      'GET /v1/session': () => (signedIn ? { body: ADMIN } : { status: 401 }),
      'POST /v1/hub/finish': { body: { ...unknown, can_claim: true, can_join: false } },
      'POST /v1/hub/claim-account': () => {
        if (!right) return { status: 401, body: { code: 'wrong_login', title: 'Wrong password', fix: 'Again' } };
        signedIn = true;
        return { body: { result: 'signed_in', return_to: '/' } };
      },
    });
    await screen.findByText(/signed in at Polder Hub as Eva Smit/);
    await user.type(screen.getByLabelText('Your key here'), 'e-smit');
    await user.type(screen.getByLabelText('Your password here'), 'correct horse battery');
    await user.click(screen.getByRole('button', { name: 'Link this account' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Wrong password');
    right = true;
    await user.click(screen.getByRole('button', { name: 'Link this account' }));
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
    screen.getByText(/for an invitation/);
  });
});

describe('an invitation with Hub', () => {
  const LINK = {
    workspace: { name: 'Acme' },
    person: { key: 'eva', name: 'Eva Smit' },
    is_reset: false,
    expires_at: '2027-01-08T12:00:00Z',
    sign_in_with: HUB,
    can_choose_password: false,
  };
  it('continues in Hub, and only offers a password to who may use one', async () => {
    const user = userEvent.setup();
    const calls = show('/set-password#polder_abc', {
      'POST /v1/sign-in-links/look-up': { body: LINK },
      'POST /v1/sign-in-links/hub': NEXT,
    });
    await user.click(await screen.findByRole('button', { name: 'Continue with Polder Hub' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'POST')!.body).toEqual({ secret: 'polder_abc' });
    expect(screen.queryByRole('button', { name: /password/ })).toBeNull();
  });
});

describe('someone who is signed in', () => {
  it('links an account that is not linked yet', async () => {
    const user = userEvent.setup();
    const session = { ...ADMIN, sign_in: { with: HUB, linked: false, password: 'not_used' } };
    show('/', { 'GET /v1/session': { body: session }, 'PUT /v1/hub/link': NEXT });
    await user.click(await screen.findByRole('button', { name: 'Link account' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    await user.click(screen.getByRole('button', { name: 'Your account, Noor Bakker' }));
    expect(screen.queryByRole('button', { name: /password/ })).toBeNull();
    const account = screen.getByRole('link', { name: 'Manage your account' });
    expect(account.getAttribute('href')).toBe(HUB.address);
  });

  it('chooses a first password for when Hub does not work', async () => {
    const user = userEvent.setup();
    const session = { ...ADMIN, sign_in: { with: HUB, linked: true, password: 'none' } };
    const calls = show('/', { 'GET /v1/session': { body: session }, 'PUT /v1/session/password': { status: 204 } });
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    await user.click(screen.getByRole('button', { name: 'Choose a password' }));
    expect(screen.queryByLabelText('Current password')).toBeNull();
    await user.type(screen.getByLabelText('New password'), 'correct horse battery');
    await user.click(screen.getByRole('button', { name: 'Save password' }));
    await screen.findByText(/Your password is changed/);
    expect(last(calls, 'PUT')!.body).toEqual({ new_password: 'correct horse battery' });
  });
});

describe('the sign-in settings', () => {
  const settings = (connection: unknown, people = {}) => ({
    body: { connection, not_linked: [], without_password: [], ...people },
  });
  const CONNECTION = {
    address: HUB.address,
    everyone_permissions: null,
    connected_at: '2026-12-31T12:00:00Z',
    confirmed_at: '2026-12-31T12:01:00Z',
  };

  it('starts connecting', async () => {
    const user = userEvent.setup();
    const calls = show('/sign-in-settings', {
      'GET /v1/session': { body: { ...ADMIN, sign_in: { with: null, linked: false, password: 'set' } } },
      'GET /v1/hub': settings(null),
      'PUT /v1/hub/connect': NEXT,
    });
    await user.type(await screen.findByLabelText('Address of Polder Hub'), 'https://hub.acme.example');
    await user.click(screen.getByRole('button', { name: 'Continue in Polder Hub' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(last(calls, 'PUT')!.body).toEqual({ address: 'https://hub.acme.example', accept_http: false });
  });

  it('lets everybody in with chosen permissions, and says who has no password before it disconnects', async () => {
    const user = userEvent.setup();
    const calls = show('/sign-in-settings', {
      'GET /v1/session': { body: ADMIN },
      'GET /v1/hub': settings(CONNECTION, { not_linked: ['Tom Vos'], without_password: ['Eva Smit'] }),
      'PUT /v1/hub/everyone': { status: 204 },
    });
    await screen.findByText('Tom Vos');
    await user.click(screen.getByLabelText('Everybody in Polder Hub gets in'));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByText('Saved.');
    expect(last(calls, 'PUT')!.body).toEqual({ permissions: ['people:read'] });
    await user.click(screen.getByRole('button', { name: 'Disconnect Polder Hub' }));
    screen.getByText('Eva Smit');
    expect(calls.some((call) => call.method === 'DELETE')).toBe(false);
  });
});

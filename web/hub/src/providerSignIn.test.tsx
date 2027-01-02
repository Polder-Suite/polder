import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { browser, PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION, type Reply, findRow } from '@polder/ui/testing';
import { HubDoor } from './pages/HubDoor';
import { account, entrances, gates, nav, routes } from './routes';

const REDIRECT = 'https://github.example/authorize?state=s';
const ON = { body: { needed: false, sign_up: true, provider: { kind: 'github', name: 'GitHub' } } };
const CLOSED = { body: { needed: false, sign_up: false, provider: { kind: 'github', name: 'GitHub' } } };
const NEEDED = { body: { needed: true, sign_up: false, provider: { kind: 'github', name: 'GitHub' } } };
const BACK = '/github?code=c&state=s';
const finished = (return_to = '/') => ({ body: { ...TEST_SESSION, return_to, is_new: true } });
const refusal = (status: number, code: string) => ({ status, body: { code, title: 'Refused', fix: 'Ask' } });
const go = vi.fn();

beforeEach(() => {
  go.mockReset();
  browser.go = go;
  window.sessionStorage.clear();
});

function show(address: string, others: Record<string, Reply | (() => Reply)> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({
    'GET /v1/setup': ON,
    'GET /v1/session': { status: 401 },
    'GET /v1/products': { body: { items: [], next_cursor: null } },
    'POST /v1/login/start': { body: { redirect: REDIRECT } },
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
  const starts = () => calls.filter((call) => call.path === '/v1/login/start').map((call) => call.body);
  return { calls, starts };
}

const button = () => screen.findByRole('button', { name: 'Log in with GitHub' });

describe('the pages with the button', () => {
  it.each([
    ['/sign-in', 'Sign in to Polder Hub'],
    ['/sign-up', 'Create an organisation'],
    ['/', 'Sign in to Polder Hub'],
  ])('%s does not go to GitHub until the button is pressed', async (address, title) => {
    const user = userEvent.setup();
    const { starts } = show(address);
    await screen.findByRole('heading', { name: title });
    await button();
    expect(starts()).toEqual([]);
    expect(go).not.toHaveBeenCalled();
    expect(screen.queryByLabelText('Password')).toBeNull();
    await user.click(await button());
    await waitFor(() => expect(go).toHaveBeenCalledWith(REDIRECT));
    expect(starts()).toEqual([{ return_to: '/' }]);
  });

  it.each(['/sign-in', '/sign-up'])('%s shows the button to someone who is signed in too', async (address) => {
    const user = userEvent.setup();
    const { starts } = show(address, { 'GET /v1/session': { body: TEST_SESSION } });
    await button();
    expect(screen.queryByRole('heading', { name: 'Products' })).toBeNull();
    expect(window.location.pathname).toBe(address);
    expect(starts()).toEqual([]);
    await user.click(await button());
    await waitFor(() => expect(starts()).toEqual([{ return_to: '/' }]));
  });

  it('says that there are no new organisations, and still has the button', async () => {
    show('/sign-up', { 'GET /v1/setup': CLOSED });
    await screen.findByText(/does not take new organisations/);
    await button();
  });

  it('keeps the other pages for someone who is signed in', async () => {
    show('/', { 'GET /v1/session': { body: TEST_SESSION } });
    await screen.findByRole('heading', { name: 'Products' });
    expect(screen.queryByRole('button', { name: 'Log in with GitHub' })).toBeNull();
  });

  it('shows a mistake and offers the button again', async () => {
    const user = userEvent.setup();
    const { starts } = show('/sign-in', { 'POST /v1/login/start': refusal(500, 'internal') });
    await user.click(await button());
    await screen.findByRole('alert');
    await user.click(await button());
    await waitFor(() => expect(starts()).toHaveLength(2));
    expect(go).not.toHaveBeenCalled();
  });
});

describe('first-time setup', () => {
  async function fillIn(user: ReturnType<typeof userEvent.setup>) {
    await user.type(await screen.findByLabelText('Setup code'), 'abc');
    await user.type(screen.getByLabelText('Organisation name'), 'Acme');
    await user.click(await button());
  }

  it('sends the code and the organisation name before going to GitHub', async () => {
    const user = userEvent.setup();
    let wrong = true;
    const { starts } = show('/sign-up', {
      'GET /v1/setup': NEEDED,
      'POST /v1/login/start': () => (wrong ? refusal(403, 'wrong_code') : { body: { redirect: REDIRECT } }),
    });
    await fillIn(user);
    await screen.findByRole('alert');
    expect(go).not.toHaveBeenCalled();

    wrong = false;
    await user.click(await button());
    await waitFor(() => expect(go).toHaveBeenCalledWith(REDIRECT));
    expect(starts().at(-1)).toEqual({ return_to: '/', setup: { code: 'abc', organisation: 'Acme' } });
    expect(window.sessionStorage.getItem('polder.hub.sign-in')).not.toContain('abc');
  });

  it('goes to logging in when someone else was first', async () => {
    const user = userEvent.setup();
    show('/', { 'GET /v1/setup': NEEDED, 'POST /v1/login/start': refusal(409, 'already_set_up') });
    await fillIn(user);
    await screen.findByText('This server is already set up. Log in.');
    expect(screen.queryByLabelText('Setup code')).toBeNull();
  });
});

describe('coming back from GitHub', () => {
  it('signs in and takes the code out of the address', async () => {
    const { calls } = show(BACK, { 'POST /v1/login/finish': finished() });
    await screen.findByRole('heading', { name: 'Products' });
    expect(window.location.href).not.toContain('code=');
    expect(calls.find((call) => call.path === '/v1/login/finish')!.body).toEqual({ state: 's', code: 'c' });
  });

  it('goes on to /authorize', async () => {
    const redirect = 'https://work.example/signed-in?code=x';
    show(BACK, {
      'POST /v1/login/finish': finished('/authorize?client_id=work'),
      'PUT /v1/oauth/authorize': { body: { redirect } },
    });
    await waitFor(() => expect(go).toHaveBeenCalledWith(redirect));
  });

  it('says that access was denied, and tries again with the same page', async () => {
    const user = userEvent.setup();
    window.sessionStorage.setItem('polder.hub.sign-in', JSON.stringify({ return_to: '/people', from: 'page' }));
    const { calls, starts } = show('/github?error=access_denied&state=s');
    await screen.findByText(/did not allow access/);
    expect(calls.some((call) => call.path === '/v1/login/finish')).toBe(false);
    expect(starts()).toEqual([]);
    await user.click(await button());
    await waitFor(() => expect(starts()).toEqual([{ return_to: '/people' }]));
  });

  it('does not try again without the invitation', async () => {
    window.sessionStorage.setItem('polder.hub.sign-in', JSON.stringify({ return_to: '/', from: 'invitation' }));
    show('/github?error=access_denied');
    await screen.findByText(/Open your invitation link again/);
    expect(screen.queryByRole('button', { name: /GitHub/ })).toBeNull();
  });

  it('does not try again without the setup code', async () => {
    window.sessionStorage.setItem('polder.hub.sign-in', JSON.stringify({ return_to: '/', from: 'setup' }));
    show('/github?error=access_denied');
    await screen.findByRole('link', { name: 'Go to Polder Hub' });
    expect(screen.queryByRole('button', { name: /GitHub/ })).toBeNull();
  });

  it('shows a failure with a button to try again', async () => {
    show(BACK, { 'POST /v1/login/finish': refusal(502, 'github_failed') });
    await screen.findByRole('alert');
    await button();
  });

  it.each([
    ['no_access', 403, 'You cannot sign in'],
    ['already_set_up', 409, 'This server is already set up'],
    ['sign_up_closed', 403, 'Sign-up is closed'],
  ])('explains %s', async (code, status, title) => {
    show(BACK, { 'POST /v1/login/finish': refusal(status, code) });
    await screen.findByRole('heading', { name: title });
    expect(screen.queryByRole('button', { name: /GitHub/ })).toBeNull();
  });
});

describe('an invitation', () => {
  const LINK = {
    'POST /v1/sign-in-links/look-up': {
      body: { organisation: { name: 'Acme' }, person: { key: 'eva', name: 'Eva Smit' } },
    },
  };

  it('is accepted with GitHub, with the secret only in the body', async () => {
    const user = userEvent.setup();
    const { starts, calls } = show('/invitation#polder_abc', LINK);
    await screen.findByText(/For Eva Smit in the organisation Acme/);
    expect(window.location.href).not.toContain('polder_abc');
    expect(starts()).toEqual([]);
    await user.click(await button());
    await waitFor(() => expect(go).toHaveBeenCalledWith(REDIRECT));
    expect(starts()).toEqual([{ return_to: '/', invitation: 'polder_abc' }]);
    expect(calls.every((call) => !call.path.includes('polder_abc'))).toBe(true);
    expect(window.sessionStorage.getItem('polder.hub.sign-in')).not.toContain('polder_abc');
  });

  it('can be accepted by someone who is signed in', async () => {
    show('/invitation#polder_abc', { ...LINK, 'GET /v1/session': { body: TEST_SESSION } });
    await screen.findByText(/now signed in as Noor Bakker/);
    await button();
  });

  it('says so when the link does not work', async () => {
    const user = userEvent.setup();
    const reply = { status: 404, body: { code: 'not_found', title: 'This link does not work', fix: 'Ask' } };
    show('/invitation#polder_old', { 'POST /v1/sign-in-links/look-up': reply });
    expect((await screen.findByRole('alert')).textContent).toContain('This link does not work');
    await user.click(screen.getByRole('link', { name: 'Go to sign in' }));
    await screen.findByRole('heading', { name: 'Sign in to Polder Hub' });
  });

  it('asks for the link again after a reload', async () => {
    const { calls } = show('/invitation');
    await screen.findByText(/Open the link that you got again/);
    expect(calls.some((call) => call.method === 'POST')).toBe(false);
  });
});

describe('your organisations', () => {
  it('switches to another one and starts again there', async () => {
    const user = userEvent.setup();
    const items = [
      { name: 'Acme', current: true },
      { name: 'Globex', current: false },
    ];
    const { calls } = show('/', {
      'GET /v1/session': { body: TEST_SESSION },
      'GET /v1/session/organisations': { body: { items, next_cursor: null } },
      'PUT /v1/session/organisation': { body: TEST_SESSION },
    });
    await user.click(await screen.findByRole('button', { name: /Your account/ }));
    await user.click(screen.getByRole('link', { name: 'Organisations' }));
    expect((await findRow('Acme')).textContent).toMatch(/You are here/);
    await user.click(screen.getByRole('button', { name: 'Switch to Globex' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith('/'));
    expect(calls.at(-1)!.body).toEqual({ organisation: 'Globex' });
  });

  it('lets an admin rename the organisation they are in', async () => {
    const user = userEvent.setup();
    const items = [{ name: 'Acme', current: true }];
    const { calls } = show('/organisations', {
      'GET /v1/session': { body: { ...TEST_SESSION, permissions: ['accounts:write'] } },
      'GET /v1/session/organisations': { body: { items, next_cursor: null } },
      'PUT /v1/organisation': { body: { name: 'Polder Suite' } },
    });
    await user.click(await screen.findByRole('button', { name: 'Rename Acme' }));
    const field = screen.getByLabelText('Organisation name');
    await user.clear(field);
    await user.type(field, 'Polder Suite');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith('/organisations'));
    expect(calls.at(-1)!.body).toEqual({ name: 'Polder Suite' });
  });
});

describe('someone new who comes back from GitHub', () => {
  const NEEDED_NAME = { body: { organisation_needed: { state: 'n', suggested_name: 'eva' } } };

  it('names their organisation, and can try another name', async () => {
    const user = userEvent.setup();
    let taken = true;
    const { calls } = show(BACK, {
      'POST /v1/login/finish': NEEDED_NAME,
      'POST /v1/login/organisation': () => (taken ? refusal(409, 'name_taken') : finished()),
    });
    const field = await screen.findByLabelText<HTMLInputElement>('Organisation name');
    expect(field.value).toBe('eva');
    await user.clear(field);
    await user.type(field, ' Acme ');
    await user.click(screen.getByRole('button', { name: 'Create organisation' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Refused');

    taken = false;
    await user.clear(field);
    await user.type(field, 'Globex');
    await user.click(screen.getByRole('button', { name: 'Create organisation' }));
    await screen.findByRole('heading', { name: 'Products' });
    const sent = calls.filter((call) => call.path === '/v1/login/organisation').map((call) => call.body);
    expect(sent).toEqual([
      { state: 'n', organisation: 'Acme' },
      { state: 'n', organisation: 'Globex' },
    ]);
  });
});

describe('an installation with its own OpenID Connect provider', () => {
  const OWN = { body: { needed: false, sign_up: true, provider: { kind: 'oidc', name: 'Acme login' } } };

  it('names that provider on the button, and offers no other', async () => {
    const user = userEvent.setup();
    const { starts } = show('/sign-in', { 'GET /v1/setup': OWN });
    await user.click(await screen.findByRole('button', { name: 'Log in with Acme login' }));
    expect(starts()).toHaveLength(1);
    expect(screen.queryByRole('button', { name: /GitHub|Google/ })).toBeNull();
  });

  it('finishes on its own return address', async () => {
    const { calls } = show('/oidc?code=c&state=s', { 'GET /v1/setup': OWN, 'POST /v1/login/finish': finished() });
    await waitFor(() => expect(calls.some((call) => call.path === '/v1/login/finish')).toBe(true));
    expect(calls.find((call) => call.path === '/v1/login/finish')!.body).toEqual({ state: 's', code: 'c' });
  });
});

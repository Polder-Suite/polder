import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { browser, PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION, type Reply } from '@polder/ui/testing';
import { HubDoor } from './pages/HubDoor';
import { account, entrances, gates, nav, routes } from './routes';

const REDIRECT = 'https://github.example/authorize?state=s';
const ON = { body: { needed: false, sign_up: true, github: true } };
const BACK = '/github?code=c&state=s';
const finished = (return_to = '/') => ({
  body: { ...TEST_SESSION, has_password: false, return_to, is_new: true },
});
const refusal = (status: number, code: string) => ({ status, body: { code, title: 'Refused', fix: 'Ask' } });
const go = vi.fn();

beforeEach(() => {
  go.mockReset();
  browser.go = go;
  window.localStorage.clear();
  window.sessionStorage.clear();
});

function show(address: string, others: Record<string, Reply> = {}, state: unknown = null) {
  window.history.replaceState(state, '', address);
  const calls = mockApi({
    'GET /v1/setup': ON,
    'GET /v1/session': { status: 401 },
    'GET /v1/products': { body: { items: [], next_cursor: null } },
    'POST /v1/github/start': { body: { redirect: REDIRECT } },
    ...others,
  });
  const view = render(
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
  const starts = () => calls.filter((call) => call.path === '/v1/github/start').map((call) => call.body);
  return { calls, starts, view };
}

const button = (name = 'Continue with GitHub') => screen.findByRole('button', { name });

describe('signing up with GitHub', () => {
  it('goes to GitHub at once, and only once per visit', async () => {
    const first = show('/sign-up');
    await screen.findByRole('heading', { name: 'Taking you to GitHub' });
    await waitFor(() => expect(go).toHaveBeenCalledWith(REDIRECT));
    expect(first.starts()).toEqual([{ return_to: '/' }]);

    // The back button: the same entry in the history.
    first.view.unmount();
    const again = show('/sign-up', {}, window.history.state);
    await button();
    expect(again.starts()).toEqual([]);
  });

  it('offers a button after an error, without trying by itself again', async () => {
    const user = userEvent.setup();
    const { starts } = show('/sign-up', { 'POST /v1/github/start': refusal(500, 'internal') });
    await screen.findByRole('alert');
    expect(starts()).toHaveLength(1);
    await user.click(await button());
    await waitFor(() => expect(starts()).toHaveLength(2));
    expect(go).not.toHaveBeenCalled();
  });

  it('shows the form when GitHub turns out to be off', async () => {
    show('/sign-up', { 'POST /v1/github/start': refusal(404, 'github_off') });
    await screen.findByLabelText('Workspace name');
    expect(screen.queryByRole('button', { name: 'Continue with GitHub' })).toBeNull();
  });

  it('does not go to GitHub when sign-up is closed', async () => {
    const { starts } = show('/sign-up', { 'GET /v1/setup': { body: { needed: false, sign_up: false, github: true } } });
    await screen.findByRole('heading', { name: 'Sign-up is closed' });
    expect(starts()).toEqual([]);
  });
});

describe('the sign-in page with GitHub', () => {
  it('keeps the password form behind a button', async () => {
    const user = userEvent.setup();
    show('/');
    await button();
    expect(screen.queryByLabelText('Password')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Sign in with a password' }));
    screen.getByLabelText('Password');
  });

  it('returns to /authorize', async () => {
    const user = userEvent.setup();
    const { starts } = show('/authorize?client_id=work&state=s');
    await user.click(await button());
    await waitFor(() => expect(go).toHaveBeenCalledWith(REDIRECT));
    expect(starts()).toEqual([{ return_to: '/authorize?client_id=work&state=s' }]);
  });
});

describe('coming back from GitHub', () => {
  it('signs in, takes the code out of the address and offers no password change', async () => {
    const user = userEvent.setup();
    const { calls } = show(BACK, { 'POST /v1/github/finish': finished() });
    await screen.findByRole('heading', { name: 'Products' });
    expect(window.location.href).not.toContain('code=');
    expect(calls.find((call) => call.path === '/v1/github/finish')!.body).toEqual({ state: 's', code: 'c' });
    await user.click(screen.getByRole('button', { name: /Your account/ }));
    expect(screen.queryByRole('link', { name: 'Change password' })).toBeNull();
  });

  it('goes on to /authorize', async () => {
    const redirect = 'https://work.example/signed-in?code=x';
    show(BACK, {
      'POST /v1/github/finish': finished('/authorize?client_id=work'),
      'PUT /v1/oauth/authorize': { body: { redirect } },
    });
    await waitFor(() => expect(go).toHaveBeenCalledWith(redirect));
  });

  it('says that access was denied, and tries again with the same page', async () => {
    const user = userEvent.setup();
    window.sessionStorage.setItem('polder.hub.github', JSON.stringify({ return_to: '/people', invited: false }));
    const { calls, starts } = show('/github?error=access_denied&state=s');
    await screen.findByText(/did not allow access/);
    expect(calls.some((call) => call.path === '/v1/github/finish')).toBe(false);
    expect(starts()).toEqual([]);
    await user.click(await button('Try again with GitHub'));
    await waitFor(() => expect(starts()).toEqual([{ return_to: '/people' }]));
  });

  it('does not try again without the invitation', async () => {
    window.sessionStorage.setItem('polder.hub.github', JSON.stringify({ return_to: '/', invited: true }));
    show('/github?error=access_denied');
    await screen.findByText(/Open your invitation link again/);
    expect(screen.queryByRole('button', { name: /GitHub/ })).toBeNull();
  });

  it('shows a failure with a button to try again', async () => {
    show(BACK, { 'POST /v1/github/finish': refusal(502, 'github_failed') });
    await screen.findByRole('alert');
    await button('Try again with GitHub');
  });

  it.each([
    ['no_access', 403, 'You cannot sign in'],
    ['has_workspace', 409, 'You already have a workspace'],
    ['sign_up_closed', 403, 'Sign-up is closed'],
  ])('explains %s', async (code, status, title) => {
    show(BACK, { 'POST /v1/github/finish': refusal(status, code) });
    await screen.findByRole('heading', { name: title });
    expect(screen.queryByRole('button', { name: /GitHub/ })).toBeNull();
  });
});

describe('an invitation', () => {
  const link = (is_reset: boolean) => ({
    'POST /v1/sign-in-links/look-up': {
      body: { workspace: { name: 'Acme' }, person: { key: 'eva', name: 'Eva Smit' }, is_reset },
    },
  });

  it('can be joined with GitHub, with the secret only in the body', async () => {
    const user = userEvent.setup();
    const { starts, calls } = show('/set-password#secret', link(false));
    await user.click(await button('Join with GitHub'));
    await waitFor(() => expect(go).toHaveBeenCalledWith(REDIRECT));
    expect(starts()).toEqual([{ return_to: '/', invitation: 'secret' }]);
    expect(calls.every((call) => !call.path.includes('secret'))).toBe(true);
    expect(window.sessionStorage.getItem('polder.hub.github')).not.toContain('secret');
  });

  it('keeps only the password for a reset link', async () => {
    show('/set-password#secret', link(true));
    await screen.findByLabelText('Password');
    expect(screen.queryByRole('button', { name: 'Join with GitHub' })).toBeNull();
  });
});

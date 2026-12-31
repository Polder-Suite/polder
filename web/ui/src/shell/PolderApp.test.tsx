import { cleanup, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { browser } from '../hub';
import { mockApi, TEST_SESSION, type Call } from '../testing';
import { mayStart } from './autoSignIn';
import { PolderApp } from './PolderApp';

const NEXT = { body: { redirect: 'https://hub.acme.example/authorize?client_id=prd_1' } };
const routes = [
  { path: '/', render: () => <h1>Alerts</h1> },
  { path: '/schedules', render: () => <h1>Schedules</h1> },
];
const nav = [{ label: 'Schedules', icon: 'timeline' as const, href: '/schedules' }];
const show = () => render(<PolderApp product="oncall" productName="On-call" nav={nav} routes={routes} />);
const go = vi.fn();

beforeEach(() => {
  go.mockReset();
  browser.go = go;
});

describe('sign-in state', () => {
  it('goes to Hub by itself when the session ends, and keeps the page', async () => {
    const calls = mockApi({
      'GET /v1/session': { body: TEST_SESSION },
      'GET /v1/alerts': { status: 401 },
      'POST /v1/hub/sign-in': NEXT,
    });
    window.history.replaceState(null, '', '/schedules');
    show();
    await screen.findByRole('heading', { name: 'Schedules' });
    expect(screen.getByRole('link', { name: 'Schedules' }).getAttribute('aria-current')).toBe('page');

    await api.get('/v1/alerts').catch(() => {});
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
    expect(screen.queryByRole('button', { name: 'Sign in' })).toBeNull();
    expect(window.location.pathname).toBe('/schedules');
    expect(calls.at(-1)!.body).toEqual({ return_to: '/schedules' });
  });

  const signOut = async () => {
    const user = userEvent.setup();
    show();
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    await user.click(screen.getByRole('button', { name: 'Sign out' }));
  };
  const withHub = (url: string) => ({
    body: { ...TEST_SESSION, products: [{ key: 'hub', name: 'Polder Hub', description: 'Sign in', url }] },
  });
  const deleted = (calls: Call[]) => calls.filter((call) => call.method === 'DELETE').map((call) => call.path);

  it('signs out of Hub too when it is at the same address, and goes to its button', async () => {
    const hub = window.location.origin;
    const calls = mockApi({
      'GET /v1/session': withHub(hub),
      [`DELETE ${hub}/v1/session`]: { status: 204 },
      'DELETE /v1/session': { status: 204 },
    });
    await signOut();
    await waitFor(() => expect(go).toHaveBeenCalledWith(`${hub}/sign-in`));
    expect(deleted(calls)).toEqual([`${hub}/v1/session`, '/v1/session']);
    expect(mayStart()).toBe(true);
  });

  it('stays signed in and says so when Hub does not sign out', async () => {
    const hub = window.location.origin;
    const calls = mockApi({
      'GET /v1/session': withHub(hub),
      [`DELETE ${hub}/v1/session`]: { status: 500 },
    });
    await signOut();
    await screen.findByText(/You are still signed in/);
    expect(deleted(calls)).toEqual([`${hub}/v1/session`]);
    expect(go).not.toHaveBeenCalled();
  });

  it('ends only its own session when Hub is elsewhere, and does not sign in again by itself', async () => {
    let signedIn = true;
    const calls = mockApi({
      'GET /v1/session': () => (signedIn ? withHub('https://hub.acme.example') : { status: 401 }),
      'DELETE /v1/session': () => {
        signedIn = false;
        return { status: 204 };
      },
    });
    await signOut();
    await waitFor(() => expect(go).toHaveBeenCalledWith('https://hub.acme.example/sign-in'));
    expect(deleted(calls)).toEqual(['/v1/session']);

    // Such as with the back button.
    cleanup();
    show();
    await screen.findByRole('button', { name: 'Sign in' });
    expect(calls.some((call) => call.method === 'POST' && call.path !== '/v1/hub/refresh')).toBe(false);
  });

  it('does not start again when signing in did not stick', async () => {
    const calls = mockApi({ 'GET /v1/session': { status: 401 }, 'POST /v1/hub/sign-in': NEXT });
    show();
    await waitFor(() => expect(go).toHaveBeenCalledTimes(1));
    // Back again without a session.
    cleanup();
    show();
    await screen.findByRole('button', { name: 'Sign in' });
    expect(calls.filter((call) => call.method === 'POST')).toHaveLength(1);
  });

  it('offers to try again when the server does not answer', async () => {
    mockApi({ 'GET /v1/session': { status: 500, body: { code: 'internal_error', title: 'Broken', fix: 'Wait' } } });
    show();
    await screen.findByRole('button', { name: 'Try again' });
  });
});

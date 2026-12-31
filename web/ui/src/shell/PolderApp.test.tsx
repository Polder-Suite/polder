import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { api } from '../api';
import { browser } from '../hub';
import { mockApi, TEST_SESSION } from '../testing';
import { PolderApp } from './PolderApp';

const HUB = { name: 'Polder Hub', address: 'https://hub.acme.example' };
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
  it('shows the product and returns to Hub sign-in when the session ends', async () => {
    const user = userEvent.setup();
    mockApi({
      'GET /v1/session': { body: TEST_SESSION },
      'GET /v1/hub/state': { body: { hub: HUB, state: 'connected' } },
      'GET /v1/alerts': { status: 401 },
      'POST /v1/hub/sign-in': NEXT,
    });
    window.history.replaceState(null, '', '/schedules');
    show();
    await screen.findByRole('heading', { name: 'Schedules' });
    expect(screen.getByRole('link', { name: 'Schedules' }).getAttribute('aria-current')).toBe('page');

    await api.get('/v1/alerts').catch(() => {});
    await screen.findByText('You are signed out. Sign in again to continue.');
    expect(window.location.pathname).toBe('/schedules');

    await user.click(screen.getByRole('button', { name: 'Sign in with Polder Hub' }));
    await waitFor(() => expect(go).toHaveBeenCalledWith(NEXT.body.redirect));
  });

  it('signs out', async () => {
    const user = userEvent.setup();
    mockApi({
      'GET /v1/session': { body: TEST_SESSION },
      'GET /v1/hub/state': { body: { hub: HUB, state: 'connected' } },
      'DELETE /v1/session': { status: 204 },
    });
    window.history.replaceState(null, '', '/');
    show();
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    await user.click(screen.getByRole('button', { name: 'Sign out' }));
    await screen.findByRole('heading', { name: 'Sign in to Polder On-call' });
  });

  it('offers to try again when the server does not answer', async () => {
    mockApi({ 'GET /v1/session': { status: 500, body: { code: 'internal_error', title: 'Broken', fix: 'Wait' } } });
    show();
    await screen.findByRole('button', { name: 'Try again' });
  });
});

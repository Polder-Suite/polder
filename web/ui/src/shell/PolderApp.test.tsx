import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { api } from '../api';
import { mockApi, TEST_SESSION } from '../testing';
import { PolderApp } from './PolderApp';

const routes = [
  { path: '/', render: () => <h1>Alerts</h1> },
  { path: '/schedules', render: () => <h1>Schedules</h1> },
];
const nav = [{ label: 'Schedules', icon: 'timeline' as const, href: '/schedules' }];
const show = () => render(<PolderApp product="oncall" productName="On-call" nav={nav} routes={routes} />);

describe('first-time setup', () => {
  it('suggests a key from the name and creates the account', async () => {
    const user = userEvent.setup();
    let wrong = true;
    const calls = mockApi({
      'GET /v1/setup': { body: { needed: true } },
      'POST /v1/setup': () =>
        wrong
          ? { status: 403, body: { code: 'wrong_code', title: 'The code is wrong', fix: 'Copy it from the log' } }
          : { status: 201, body: TEST_SESSION },
    });
    show();
    await screen.findByRole('heading', { name: 'Set up Polder On-call' });
    await user.type(screen.getByLabelText('Setup code'), 'abc');
    await user.type(screen.getByLabelText('Workspace name'), 'Acme');
    await user.type(screen.getByLabelText('Your name'), 'Noor Bakker');
    expect(screen.getByLabelText<HTMLInputElement>('Your key').value).toBe('noor-bakker');
    await user.type(screen.getByLabelText('Password'), 'correct horse battery');
    await user.click(screen.getByRole('button', { name: 'Create account' }));
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', 'The code is wrong. Copy it from the log');

    wrong = false;
    await user.click(screen.getByRole('button', { name: 'Create account' }));
    await screen.findByRole('heading', { name: 'Alerts' });
    expect(calls.at(-1)!.body).toEqual({
      code: 'abc',
      workspace: 'Acme',
      key: 'noor-bakker',
      name: 'Noor Bakker',
      password: 'correct horse battery',
    });
  });

  it('goes to sign-in when someone else was first', async () => {
    const user = userEvent.setup();
    mockApi({
      'GET /v1/setup': { body: { needed: true } },
      'POST /v1/setup': { status: 409, body: { code: 'already_set_up', title: 't', fix: 'f' } },
    });
    show();
    await user.type(await screen.findByLabelText('Setup code'), 'abc');
    await user.type(screen.getByLabelText('Workspace name'), 'Acme');
    await user.type(screen.getByLabelText('Your name'), 'Noor');
    await user.type(screen.getByLabelText('Password'), 'correct horse battery');
    await user.click(screen.getByRole('button', { name: 'Create account' }));
    await screen.findByRole('heading', { name: 'Sign in to Polder On-call' });
  });
});

describe('sign-in', () => {
  it('shows a wrong login, signs in, and returns here when the session ends', async () => {
    const user = userEvent.setup();
    let password = '';
    mockApi({
      'GET /v1/setup': { body: { needed: false } },
      'GET /v1/session': { status: 401 },
      'POST /v1/session': (call) => {
        password = (call.body as { password: string }).password;
        return password === 'right'
          ? { body: TEST_SESSION }
          : { status: 401, body: { code: 'wrong_login', title: 'Wrong key or password', fix: 'Try again' } };
      },
      'GET /v1/alerts': { status: 401 },
      'DELETE /v1/session': { status: 204 },
    });
    window.history.replaceState(null, '', '/schedules');
    show();
    await user.type(await screen.findByLabelText('Your key'), 'noor');
    await user.type(screen.getByLabelText('Password'), 'wrong');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Wrong key or password');

    await user.clear(screen.getByLabelText('Password'));
    await user.type(screen.getByLabelText('Password'), 'right');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    await screen.findByRole('heading', { name: 'Schedules' });
    expect(screen.getByRole('link', { name: 'Schedules' }).getAttribute('aria-current')).toBe('page');

    await api.get('/v1/alerts').catch(() => {});
    await screen.findByText('You are signed out. Sign in again to continue.');
    expect(window.location.pathname).toBe('/schedules');

    await user.type(screen.getByLabelText('Your key'), 'noor');
    await user.type(screen.getByLabelText('Password'), 'right');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    await user.click(screen.getByRole('button', { name: 'Sign out' }));
    await screen.findByRole('heading', { name: 'Sign in to Polder On-call' });
  });

  it('offers to try again when the server does not answer', async () => {
    mockApi({ 'GET /v1/setup': { status: 500, body: { code: 'internal_error', title: 'Broken', fix: 'Wait' } } });
    show();
    await screen.findByRole('button', { name: 'Try again' });
  });
});

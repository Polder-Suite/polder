import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, type Reply } from '../testing';
import { PolderApp } from './PolderApp';

const PASSWORD = 'correct horse battery';
const LINK = {
  workspace: { name: 'Acme' },
  person: { key: 'eva', name: 'Eva Smit' },
  is_reset: false,
  expires_at: '2027-01-08T12:00:00Z',
};
const eva = { ...TEST_SESSION, person: LINK.person };

function show(address: string, session: Reply, routes: Record<string, Reply | (() => Reply)> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({ 'GET /v1/setup': { body: { needed: false } }, 'GET /v1/session': session, ...routes });
  render(
    <PolderApp product="oncall" productName="On-call" nav={[]} routes={[{ path: '/', render: () => <h1>Alerts</h1> }]} />,
  );
  return calls;
}

describe('a link to choose a password', () => {
  it('takes the secret out of the address, and signs in', async () => {
    const user = userEvent.setup();
    const calls = show('/set-password#polder_abc', { status: 401 }, {
      'POST /v1/sign-in-links/look-up': { body: LINK },
      'POST /v1/sign-in-links/use': { body: eva },
    });
    await screen.findByText(/For Eva Smit in the workspace Acme/);
    expect(window.location.href).not.toContain('polder_abc');
    expect(screen.getByLabelText<HTMLInputElement>('Your key').value).toBe('eva');
    await user.type(screen.getByLabelText('Password'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Save and sign in' }));
    await screen.findByRole('heading', { name: 'Alerts' });
    screen.getByRole('button', { name: 'Your account, Eva Smit' });
    expect(window.location.pathname).toBe('/');
    expect(calls.at(-1)!.body).toEqual({ secret: 'polder_abc', password: PASSWORD });
    expect(calls.every((call) => !call.path.includes('polder_abc'))).toBe(true);
  });

  it('warns someone who is signed in as another person', async () => {
    show('/set-password#polder_abc', { body: TEST_SESSION }, { 'POST /v1/sign-in-links/look-up': { body: LINK } });
    await screen.findByText(/now signed in as Noor Bakker/);
  });

  it('says so when the link does not work, or is gone after a reload', async () => {
    const user = userEvent.setup();
    const reply = { status: 404, body: { code: 'not_found', title: 'This link does not work', fix: 'Ask' } };
    show('/set-password#polder_old', { status: 401 }, { 'POST /v1/sign-in-links/look-up': reply });
    expect((await screen.findByRole('alert')).textContent).toContain('This link does not work');
    await user.click(screen.getByRole('link', { name: 'Go to sign in' }));
    await screen.findByRole('heading', { name: 'Sign in to Polder On-call' });
  });

  it('asks for the link again after a reload', async () => {
    const calls = show('/set-password', { status: 401 });
    await screen.findByText(/Open the link that you got again/);
    expect(calls.some((call) => call.method === 'POST')).toBe(false);
  });
});

describe('changing your password', () => {
  it('explains a wrong password, saves, and gives the focus back', async () => {
    const user = userEvent.setup();
    let reply: Reply = { status: 403, body: { code: 'wrong_password', title: 'Not right', fix: 'Again' } };
    const calls = show('/', { body: TEST_SESSION }, { 'PUT /v1/session/password': () => reply });
    const button = await screen.findByRole('button', { name: 'Your account, Noor Bakker' });
    await user.click(button);
    await user.click(screen.getByRole('button', { name: 'Change password' }));
    expect(document.activeElement).toBe(screen.getByLabelText('Current password'));
    await user.type(screen.getByLabelText('Current password'), 'old password');
    await user.type(screen.getByLabelText('New password'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Change password' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Not right');
    expect(calls.at(-1)!.body).toEqual({ current_password: 'old password', new_password: PASSWORD });

    reply = { status: 204 };
    await user.click(screen.getByRole('button', { name: 'Change password' }));
    await screen.findByText(/Your password is changed/);
    await user.click(screen.getByRole('button', { name: 'Done' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.activeElement).toBe(button);
  });
});

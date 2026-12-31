import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION, type Reply } from '@polder/ui/testing';
import { HubDoor } from './pages/HubDoor';
import { account, entrances, nav, routes } from './routes';

const PASSWORD = 'correct horse battery';
const LINK = {
  workspace: { name: 'Acme' },
  person: { key: 'eva', name: 'Eva Smit' },
  is_reset: false,
  expires_at: '2027-01-08T12:00:00Z',
};
const eva = { ...TEST_SESSION, person: LINK.person };

function show(address: string, session: Reply, others: Record<string, Reply | (() => Reply)> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({ 'GET /v1/setup': { body: { needed: false } }, 'GET /v1/session': session, ...others });
  render(
    <PolderApp
      product="hub"
      productName="Hub"
      nav={nav}
      routes={routes}
      account={account}
      door={HubDoor}
      entrances={entrances}
    />,
  );
  return calls;
}

describe('first-time setup in Hub', () => {
  it('suggests a key from the name and creates the account', async () => {
    const user = userEvent.setup();
    let wrong = true;
    const calls = show('/', { status: 401 }, {
      'GET /v1/setup': { body: { needed: true } },
      'POST /v1/setup': () =>
        wrong
          ? { status: 403, body: { code: 'wrong_code', title: 'The code is wrong', fix: 'Copy it from the log' } }
          : { status: 201, body: TEST_SESSION },
    });
    await screen.findByRole('heading', { name: 'Set up Polder Hub' });
    await user.type(screen.getByLabelText('Setup code'), 'abc');
    await user.type(screen.getByLabelText('Workspace name'), 'Acme');
    await user.type(screen.getByLabelText('Your name'), 'Noor Bakker');
    expect(screen.getByLabelText<HTMLInputElement>('Your key').value).toBe('noor-bakker');
    await user.type(screen.getByLabelText('Password'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Create account' }));
    expect(await screen.findByRole('alert')).toHaveProperty('textContent', 'The code is wrong. Copy it from the log');

    wrong = false;
    await user.click(screen.getByRole('button', { name: 'Create account' }));
    await screen.findByRole('heading', { name: 'Products' });
    expect(calls.filter((call) => call.method === 'POST').at(-1)!.body).toEqual({
      code: 'abc',
      workspace: 'Acme',
      key: 'noor-bakker',
      name: 'Noor Bakker',
      password: PASSWORD,
    });
  });

  it('goes to sign-in when someone else was first', async () => {
    const user = userEvent.setup();
    show('/', { status: 401 }, {
      'GET /v1/setup': { body: { needed: true } },
      'POST /v1/setup': { status: 409, body: { code: 'already_set_up', title: 't', fix: 'f' } },
    });
    await user.type(await screen.findByLabelText('Setup code'), 'abc');
    await user.type(screen.getByLabelText('Workspace name'), 'Acme');
    await user.type(screen.getByLabelText('Your name'), 'Noor');
    await user.type(screen.getByLabelText('Password'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Create account' }));
    await screen.findByRole('heading', { name: 'Sign in to Polder Hub' });
  });
});

describe('a link to choose a password', () => {
  it('takes the secret out of the address, and signs in', async () => {
    const user = userEvent.setup();
    const calls = show('/set-password#polder_abc', { status: 401 }, {
      'POST /v1/sign-in-links/look-up': { body: LINK },
      'POST /v1/sign-in-links/use': { body: eva },
      'GET /v1/products': { body: { items: [], next_cursor: null } },
    });
    await screen.findByText(/For Eva Smit in the workspace Acme/);
    expect(window.location.href).not.toContain('polder_abc');
    expect(screen.getByLabelText<HTMLInputElement>('Your key').value).toBe('eva');
    await user.type(screen.getByLabelText('Password'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Save and sign in' }));
    await screen.findByRole('heading', { name: 'Products' });
    screen.getByRole('button', { name: 'Your account, Eva Smit' });
    expect(window.location.pathname).toBe('/');
    expect(calls.find((call) => call.path === '/v1/sign-in-links/use')!.body).toEqual({
      secret: 'polder_abc',
      password: PASSWORD,
    });
    expect(calls.every((call) => !call.path.includes('polder_abc'))).toBe(true);
  });

  it('warns someone who is signed in as another person', async () => {
    show('/set-password#polder_abc', { body: TEST_SESSION }, { 'POST /v1/sign-in-links/look-up': { body: LINK } });
    await screen.findByText(/now signed in as Noor Bakker/);
  });

  it('says so when the link does not work', async () => {
    const user = userEvent.setup();
    const reply = { status: 404, body: { code: 'not_found', title: 'This link does not work', fix: 'Ask' } };
    show('/set-password#polder_old', { status: 401 }, { 'POST /v1/sign-in-links/look-up': reply });
    expect((await screen.findByRole('alert')).textContent).toContain('This link does not work');
    await user.click(screen.getByRole('link', { name: 'Go to sign in' }));
    await screen.findByRole('heading', { name: 'Sign in to Polder Hub' });
  });

  it('asks for the link again after a reload', async () => {
    const calls = show('/set-password', { status: 401 });
    await screen.findByText(/Open the link that you got again/);
    expect(calls.some((call) => call.method === 'POST')).toBe(false);
  });
});

describe('changing your password', () => {
  it('explains a wrong password and saves the new one', async () => {
    const user = userEvent.setup();
    let reply: Reply = { status: 403, body: { code: 'wrong_password', title: 'Not right', fix: 'Again' } };
    const calls = show('/', { body: TEST_SESSION }, {
      'GET /v1/products': { body: { items: [], next_cursor: null } },
      'PUT /v1/session/password': () => reply,
    });
    await user.click(await screen.findByRole('button', { name: 'Your account, Noor Bakker' }));
    await user.click(screen.getByRole('link', { name: 'Change password' }));
    await user.type(await screen.findByLabelText('Current password'), 'old password');
    await user.type(screen.getByLabelText('New password'), PASSWORD);
    await user.click(screen.getByRole('button', { name: 'Change password' }));
    expect((await screen.findByRole('alert')).textContent).toContain('Not right');
    expect(calls.at(-1)!.body).toEqual({ current_password: 'old password', new_password: PASSWORD });

    reply = { status: 204 };
    await user.click(screen.getByRole('button', { name: 'Change password' }));
    await screen.findByText(/Your password is changed/);
  });
});

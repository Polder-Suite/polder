import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { browser, PolderApp } from '@polder/ui';
import { mockApi, TEST_SESSION, type Reply } from '@polder/ui/testing';
import { HubDoor } from './pages/HubDoor';
import { account, entrances, gates, nav, routes } from './routes';

const go = vi.fn();

beforeEach(() => {
  go.mockReset();
  browser.go = go;
  window.sessionStorage.clear();
});

function show(address: string, others: Record<string, Reply> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockApi({
    'GET /v1/setup': { body: { needed: false, sign_up: true, provider: { kind: 'github', name: 'GitHub' } } },
    'GET /v1/session': { status: 401 },
    'POST /v1/login/start': { body: { redirect: 'https://github.example/authorize' } },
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
  return calls;
}

const google = () => screen.findByRole<HTMLButtonElement>('button', { name: 'Log in with Google' });
const github = () => screen.getByRole('button', { name: 'Log in with GitHub' });

/** It is under the GitHub button, says that it cannot be used, and pressing it does nothing. */
async function expectUnavailable(calls: ReturnType<typeof mockApi>) {
  const button = await google();
  expect(button.disabled).toBe(true);
  expect(document.getElementById(button.getAttribute('aria-describedby')!)?.textContent).toBe('Not available yet');
  expect(github().compareDocumentPosition(button)).toBe(Node.DOCUMENT_POSITION_FOLLOWING);
  const before = calls.length;
  await userEvent.setup().click(button);
  expect(calls).toHaveLength(before);
  expect(go).not.toHaveBeenCalled();
}

describe('the Google button', () => {
  it.each([
    ['/sign-in', {}],
    ['/sign-up', {}],
    ['/', {}],
    ['/sign-up', { 'GET /v1/setup': { body: { needed: false, sign_up: false, provider: { kind: 'github', name: 'GitHub' } } } }],
    ['/sign-in', { 'GET /v1/session': { body: TEST_SESSION } }],
  ])('is not available on %s', async (address, others) => {
    await expectUnavailable(show(address, others));
  });

  it('is not available during first-time setup, also with the form filled in', async () => {
    const user = userEvent.setup();
    const calls = show('/', { 'GET /v1/setup': { body: { needed: true, sign_up: false, provider: { kind: 'github', name: 'GitHub' } } } });
    await user.type(await screen.findByLabelText('Setup code'), 'abc');
    await user.type(screen.getByLabelText('Organisation name'), 'Acme');
    await expectUnavailable(calls);
    // Enter still goes to GitHub.
    await user.type(screen.getByLabelText('Organisation name'), '{Enter}');
    await waitFor(() => expect(go).toHaveBeenCalled());
  });

  it('is not available on an invitation', async () => {
    const calls = show('/invitation#polder_abc', {
      'POST /v1/sign-in-links/look-up': {
        body: { organisation: { name: 'Acme' }, person: { key: 'eva', name: 'Eva Smit' } },
      },
    });
    await expectUnavailable(calls);
  });

  it('is not available when trying again after coming back from GitHub', async () => {
    await expectUnavailable(show('/github?error=access_denied'));
  });
});

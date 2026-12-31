import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PolderApp } from '@polder/ui';
import { type Reply } from '@polder/ui/testing';
import { DocsMenu } from './Menu';
import { nav, routes, settings } from './routes';
import { list, mockDocs, PAYMENTS, SESSION, suggestion } from './testing';

const WAITING = 'GET /v1/suggestions?state=open&limit=100';
const TREE = 'GET /v1/tree?workspace=payments';

function show(address: string, others: Record<string, Reply | (() => Reply)> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockDocs({
    'GET /v1/session': { body: SESSION },
    'GET /v1/pages?workspace=payments': list(),
    'GET /v1/pages?kind=runbook': list(),
    [WAITING]: list(suggestion()),
    ...others,
  });
  render(<PolderApp product="docs" productName="Docs" nav={nav} menu={DocsMenu} settings={settings} routes={routes} />);
  return calls;
}

describe('the menu of Docs', () => {
  it('has the pages of the current workspace under it, and the number of suggestions', async () => {
    const calls = show('/');
    await screen.findByRole('link', { name: 'Suggestions 1 waiting' });
    const spaces = await screen.findByRole('region', { name: 'Workspaces' });
    expect(within(spaces).getByRole('link', { name: 'Payments' }).getAttribute('aria-current')).toBe('page');
    const tree = within(spaces).getByRole('navigation', { name: 'Pages in Payments' });
    await within(tree).findByRole('link', { name: 'Card payments failing' });
    expect(within(tree).getByRole('link', { name: 'Archived pages' }).getAttribute('href')).toBe('/archived?workspace=payments');
    expect(calls.filter((call) => `GET ${call.path}` === TREE)).toHaveLength(1);
    expect(calls.filter((call) => call.path === '/v1/workspaces')).toHaveLength(1);
  });

  it('opens another workspace', async () => {
    const user = userEvent.setup();
    show('/', {
      'GET /v1/workspaces': list(PAYMENTS, { ...PAYMENTS, key: 'web', name: 'Web' }),
      'GET /v1/tree?workspace=web': { body: { items: [] } },
      'GET /v1/pages?workspace=web': list(),
    });
    await user.click(await screen.findByRole('link', { name: 'Web' }));
    await screen.findByRole('navigation', { name: 'Pages in Web' });
    await screen.findByRole('heading', { level: 1, name: 'Web' });
    expect(screen.queryByRole('navigation', { name: 'Pages in Payments' })).toBeNull();
  });

  it('leaves the page working when the tree and the count cannot load', async () => {
    show('/runbooks', { [TREE]: { status: 500 }, [WAITING]: { status: 500 } });
    await screen.findByRole('heading', { name: 'There are no runbooks yet' });
    await screen.findByRole('link', { name: 'Payments' });
    screen.getByRole('link', { name: 'Suggestions' });
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

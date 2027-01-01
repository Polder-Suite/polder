import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PolderApp } from '@polder/ui';
import { type Reply } from '@polder/ui/testing';
import { DocsMenu } from './Menu';
import { nav, routes, settings } from './routes';
import { found, list, mockDocs, page, PAYMENTS, SESSION, suggestion, writes } from './testing';

const WAITING = 'GET /v1/suggestions?state=open&limit=100';
const WEB = { key: 'web', name: 'Web', archived: false };
const OLD = { key: 'old', name: 'Old', archived: true };
const node = (id: string, title: string, workspace: string) => ({
  id,
  title,
  kind: 'page',
  link: `/pages/${id}`,
  workspace,
  children: [],
});
const two = {
  'GET /v1/workspaces': list(OLD, PAYMENTS, WEB),
  'GET /v1/tree': { body: { items: [node('pag_1', 'Card payments failing', 'payments'), node('pag_2', 'Caching', 'web')] } },
  'GET /v1/tree?workspace=payments': { body: { items: [node('pag_1', 'Card payments failing', 'payments')] } },
  'GET /v1/tree?workspace=web': { body: { items: [node('pag_2', 'Caching', 'web')] } },
};

function show(address: string, others: Record<string, Reply | (() => Reply)> = {}) {
  window.history.replaceState(null, '', address);
  const calls = mockDocs({
    'GET /v1/session': { body: SESSION },
    'GET /v1/pages': list(),
    'GET /v1/pages?kind=runbook': list(),
    [WAITING]: list(suggestion()),
    'GET /v1/pages?workspace=payments': list(),
    'GET /v1/pages?workspace=web': list(),
    'GET /v1/pages?kind=runbook&workspace=payments': list(),
    [`${WAITING}&workspace=payments`]: list(suggestion()),
    [`${WAITING}&workspace=web`]: list(),
    'GET /v1/tree?workspace=payments': { body: { items: [node('pag_1', 'Card payments failing', 'payments')] } },
    ...others,
  });
  render(<PolderApp product="docs" productName="Docs" nav={nav} menu={DocsMenu} settings={settings} routes={routes} />);
  return calls;
}
const menu = () => screen.findByRole('region', { name: 'Pages' });

describe('the menu of Docs', () => {
  it('has the tree of pages and nothing about workspaces when there is one', async () => {
    const calls = show('/', { 'GET /v1/workspaces': list(PAYMENTS) });
    await screen.findByRole('link', { name: 'Suggestions 1 waiting' });
    const tree = within(await menu()).getByRole('navigation', { name: 'Pages' });
    await within(tree).findByRole('link', { name: 'Card payments failing' });
    expect(within(await menu()).getByRole('link', { name: 'Archived pages' }).getAttribute('href')).toBe('/archived');
    screen.getByRole('heading', { level: 1, name: 'Pages' });
    expect(screen.queryByRole('button', { name: /switch workspace/ })).toBeNull();
    expect(screen.queryByText('Payments')).toBeNull();
    expect(calls.map((call) => call.path)).toContain('/v1/tree?workspace=payments');
  });

  it('shows the pages of the workspace you are in, and of the one you switch to', async () => {
    const user = userEvent.setup();
    show('/', two);
    await within(await menu()).findByRole('navigation', { name: 'Pages in Payments' });
    await within(await menu()).findByRole('link', { name: 'Card payments failing' });
    expect(within(await menu()).queryByRole('link', { name: 'Caching' })).toBeNull();

    await user.click(screen.getByRole('button', { name: /Payments.*switch workspace/ }));
    await user.click(screen.getByRole('menuitemradio', { name: 'Web' }));
    await screen.findByRole('heading', { level: 1, name: 'Web' });
    await within(await menu()).findByRole('link', { name: 'Caching' });
    expect(within(await menu()).queryByRole('link', { name: 'Card payments failing' })).toBeNull();
  });

  it('switches to the workspace of a page that is opened from a link', async () => {
    localStorage.setItem('polder.workspace.Acme', 'web');
    show('/pages/pag_1', two);
    await screen.findByRole('heading', { level: 1, name: 'Card payments failing' });
    await screen.findByRole('button', { name: /Payments.*switch workspace/ });
    await within(await menu()).findByRole('link', { name: 'Card payments failing' });
    expect(localStorage.getItem('polder.workspace.Acme')).toBe('payments');
  });

  it('makes a new page in the workspace you are in, without asking', async () => {
    const user = userEvent.setup();
    localStorage.setItem('polder.workspace.Acme', 'web');
    const calls = show('/new', {
      ...two,
      'POST /v1/pages': { body: page({ id: 'pag_3', workspace: 'web' }) },
      'GET /v1/pages/pag_3': found(page({ id: 'pag_3', workspace: 'web' })),
    });
    await user.type(await screen.findByLabelText('Title'), 'New');
    expect(screen.queryByRole('combobox', { name: 'Workspace' })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Make page' }));
    await screen.findByRole('heading', { level: 1, name: 'Card payments failing' });
    expect(writes(calls)[0]!.body).toMatchObject({ workspace: 'web', parent: null });
  });

  it('moves a page to another workspace from its actions, and goes along', async () => {
    const user = userEvent.setup();
    let moved = false;
    const calls = show('/pages/pag_1', {
      ...two,
      'GET /v1/pages/pag_1': () => found(page(moved ? { workspace: 'web' } : {})),
      'PATCH /v1/pages/pag_1': () => {
        moved = true;
        return found(page({ workspace: 'web' }));
      },
    });
    await user.click(await screen.findByRole('button', { name: 'More' }));
    await user.click(screen.getByRole('button', { name: 'Move to another workspace' }));
    screen.getByText(/Pages under this one move along/);
    await user.click(screen.getByRole('combobox', { name: 'To which workspace?' }));
    await user.click(screen.getByRole('option', { name: 'Web' }));
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Move' }));
    await screen.findByRole('button', { name: /Web.*switch workspace/ });
    expect(writes(calls)[0]!.body).toEqual({ workspace: 'web' });
  });

  it('has no screen for a space of before', async () => {
    show('/spaces/payments', { 'GET /v1/workspaces': list(PAYMENTS) });
    await screen.findByRole('heading', { name: 'This page does not exist' });
  });

  it('leaves the page working when the tree and the count cannot load', async () => {
    show('/runbooks', {
      'GET /v1/tree?workspace=payments': { status: 500 },
      [`${WAITING}&workspace=payments`]: { status: 500 },
    });
    await screen.findByRole('heading', { name: 'There are no runbooks yet' });
    screen.getByRole('link', { name: 'Suggestions' });
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

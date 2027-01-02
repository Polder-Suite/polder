import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { PolderApp } from '@polder/ui';
import { type Reply, pickAction } from '@polder/ui/testing';
import { DocsHeader } from './Frame';
import { DocsMenu } from './Menu';
import { nav, routes, settings } from './routes';
import { COLLECTION, found, list, mockDocs, page, PAYMENTS, SESSION, suggestion, writes } from './testing';

const WAITING = 'GET /v1/suggestions?state=open&limit=100';
const WEB = { key: 'web', name: 'Web', archived: false };
const OLD = { key: 'old', name: 'Old', archived: true };
const node = (id: string, title: string, workspace: string) => ({
  id,
  title,
  kind: 'page',
  link: `/pages/${id}`,
  workspace,
  collection: workspace === 'web' ? 'col_web' : 'col_1',
  children: [],
});
const RUNBOOKS = { id: 'col_2', workspace: 'payments', name: 'Runbooks' };
const CACHES = { id: 'col_web', workspace: 'web', name: 'Web docs' };
const two = {
  'GET /v1/collections?workspace=web': list(CACHES),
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
  render(<PolderApp product="docs" productName="Docs" nav={nav} header={DocsHeader} menu={DocsMenu} settings={settings} routes={routes} />);
  return calls;
}
const menu = () => screen.findByRole('region', { name: 'Pages' });
const switcher = () => screen.findByRole('button', { name: /^Collections/ });

describe('the menu of Docs', () => {
  it('has the tree of pages and nothing about workspaces when there is one', async () => {
    const calls = show('/', { 'GET /v1/workspaces': list(PAYMENTS) });
    const tree = await within(await menu()).findByRole('navigation', { name: 'Pages in Handbook' });
    await within(tree).findByRole('link', { name: 'Card payments failing' });
    // Only the collection, its pages and a plus for each.
    expect(within(await menu()).getAllByRole('link').map((link) => link.textContent)).toEqual(['Handbook', 'Card payments failing', '']);
    expect(within(tree).getByRole('link', { name: 'New page under Card payments failing' }).getAttribute('href')).toBe('/new?parent=pag_1');
    await screen.findByRole('heading', { level: 1, name: 'Handbook' });
    expect(screen.queryByRole('button', { name: /switch workspace/ })).toBeNull();
    expect(screen.queryByText('Payments')).toBeNull();
    expect(calls.map((call) => call.path)).toContain('/v1/tree?workspace=payments');
  });

  it('shows the pages of the workspace you are in, and of the one you switch to', async () => {
    const user = userEvent.setup();
    show('/', two);
    await within(await menu()).findByRole('navigation', { name: 'Pages in Handbook' });
    await within(await menu()).findByRole('link', { name: 'Card payments failing' });
    expect(within(await menu()).queryByRole('link', { name: 'Caching' })).toBeNull();

    await user.click(screen.getByRole('button', { name: /Payments.*switch workspace/ }));
    await user.click(screen.getByRole('menuitemradio', { name: 'Web' }));
    await screen.findByRole('heading', { level: 1, name: 'Web docs' });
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

  it('has the pages of one collection, and of the one you switch to', async () => {
    const user = userEvent.setup();
    show('/', {
      'GET /v1/collections?workspace=payments': list(COLLECTION, RUNBOOKS),
      'GET /v1/tree?workspace=payments': {
        body: { items: [node('pag_1', 'Card payments failing', 'payments'), { ...node('pag_9', 'Restart', 'payments'), collection: 'col_2' }] },
      },
      'GET /v1/pages?collection=col_1': list(),
      'GET /v1/pages?collection=col_2': list(),
    });
    await within(await menu()).findByRole('link', { name: 'Card payments failing' });
    expect(within(await menu()).queryByRole('link', { name: 'Restart' })).toBeNull();

    await user.click(await switcher());
    await user.click(screen.getByRole('button', { name: 'Runbooks' }));
    await screen.findByRole('heading', { level: 1, name: 'Runbooks' });
    await within(await menu()).findByRole('link', { name: 'Restart' });
    expect(within(await menu()).queryByRole('link', { name: 'Card payments failing' })).toBeNull();
    expect(localStorage.getItem('polder-docs.collection.payments')).toBe('col_2');
  });

  it('makes a new page in the collection you are in', async () => {
    const user = userEvent.setup();
    localStorage.setItem('polder-docs.collection.payments', 'col_2');
    const calls = show('/new', {
      'GET /v1/collections?workspace=payments': list(COLLECTION, RUNBOOKS),
      'POST /v1/pages': { body: page({ id: 'pag_3', collection: 'col_2' }) },
      'GET /v1/pages/pag_3': found(page({ id: 'pag_3', collection: 'col_2' })),
    });
    await user.type(await screen.findByLabelText('Title'), 'New');
    await user.click(screen.getByRole('button', { name: 'Make page' }));
    await screen.findByRole('heading', { level: 1, name: 'Card payments failing' });
    expect(writes(calls)[0]!.body).toMatchObject({ collection: 'col_2', parent: null });
  });

  it('makes a collection and goes to it, and says why one cannot be deleted', async () => {
    const user = userEvent.setup();
    const calls = show('/collections', {
      'POST /v1/collections': { status: 201, body: RUNBOOKS },
      'DELETE /v1/collections/col_1': {
        status: 409,
        body: { code: 'collection_has_pages', title: 'There are pages in this collection', fix: 'Move them first.' },
      },
    });
    await user.type(await screen.findByLabelText('New collection'), 'Runbooks');
    await user.click(screen.getByRole('button', { name: 'Make collection' }));
    await pickAction(user, 'Handbook', 'Delete');
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await screen.findByText(/There are pages in this collection/);
    expect(writes(calls).map((call) => [call.method, call.path])).toEqual([
      ['POST', '/v1/collections'],
      ['DELETE', '/v1/collections/col_1'],
    ]);
    expect(writes(calls)[0]!.body).toEqual({ workspace: 'payments', name: 'Runbooks' });
  });

  it('has the other lists under Collections, with what is waiting', async () => {
    const user = userEvent.setup();
    show('/', { 'GET /v1/workspaces': list(PAYMENTS) });
    await user.click(await screen.findByRole('button', { name: 'Collections 1 waiting' }));
    expect(screen.getByRole('link', { name: 'All collections' }).getAttribute('href')).toBe('/collections');
    expect(screen.getByRole('link', { name: 'Archived pages' }).getAttribute('href')).toBe('/archived');
    await user.click(screen.getByRole('link', { name: 'Suggestions 1 waiting' }));
    expect(window.location.pathname).toBe('/suggestions');
    expect(screen.queryByRole('link', { name: 'All collections' })).toBeNull();
  });

  it('opens a collection from the list of all of them', async () => {
    const user = userEvent.setup();
    show('/collections', {
      'GET /v1/collections?workspace=payments': list(COLLECTION, RUNBOOKS),
      'GET /v1/pages?collection=col_2': list(),
    });
    await user.click(await screen.findByRole('button', { name: 'Runbooks' }));
    await screen.findByRole('heading', { level: 1, name: 'Runbooks' });
    expect(window.location.pathname).toBe('/');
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
    await userEvent.setup().click(await switcher());
    screen.getByRole('link', { name: 'Suggestions' });
    expect(screen.queryByRole('alert')).toBeNull();
  });
});

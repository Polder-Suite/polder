import { render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession } from '@polder/ui/testing';
import { DocsMenu } from '../Menu';
import { found, list, mockDocs, page, SESSION, suggestion, writes } from '../testing';
import { PageView } from './PageView';

const show = (permissions = SESSION.permissions) =>
  render(
    <WithSession session={{ ...SESSION, permissions }}>
      <DocsMenu />
      <PageView id="pag_1" />
    </WithSession>,
  );

describe('Page', () => {
  it('goes to the section in the address and moves the focus there', async () => {
    mockDocs();
    window.history.replaceState(null, '', '/pages/pag_1#roll-back');
    show();
    const heading = await screen.findByRole('heading', { level: 3, name: 'Roll back' });
    await waitFor(() => expect(document.activeElement).toBe(heading));
    expect(screen.getByRole('link', { name: 'Check' }).getAttribute('href')).toBe('/pages/pag_1#check');
  });

  it('copies the link to a heading', async () => {
    const user = userEvent.setup();
    mockDocs();
    show();
    await user.click(await screen.findByRole('button', { name: 'Copy link to Roll back' }));
    expect(await navigator.clipboard.readText()).toBe(`${window.location.origin}/pages/pag_1#roll-back`);
    screen.getByText('Link copied.');
  });

  it('shows how many suggestions wait and marks the page in the tree', async () => {
    mockDocs({ 'GET /v1/pages/pag_1/suggestions?state=open&limit=200': list(suggestion(), suggestion({ id: 'sug_2' })) });
    window.history.replaceState(null, '', '/pages/pag_1');
    show();
    await screen.findByText('2 suggestions are waiting.');
    const inTree = await screen.findByRole('link', { name: 'Card payments failing', current: 'page' });
    expect(inTree.getAttribute('href')).toBe('/pages/pag_1');
  });

  it('archives only after asking, and says why it cannot', async () => {
    const user = userEvent.setup();
    const calls = mockDocs({
      'POST /v1/pages/pag_1/archive': { status: 409, body: { code: 'page_has_children', title: 'Has pages', fix: 'Move' } },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'More' }));
    await user.click(screen.getByRole('button', { name: 'Archive' }));
    expect(writes(calls)).toHaveLength(0);
    await user.click(screen.getAllByRole('button', { name: 'Archive' }).at(-1)!);
    await screen.findByText('There are pages under this one.');
    expect(writes(calls)[0]!.headers['If-Match']).toBe('"rev-1"');
  });

  it('gives a page an emoji', async () => {
    const user = userEvent.setup();
    const calls = mockDocs({ 'PATCH /v1/pages/pag_1': found(page({ emoji: '🚀', revision: 2 })) });
    show();
    await user.click(await screen.findByRole('button', { name: 'Add emoji' }));
    await user.click(screen.getByRole('button', { name: '🚀' }));
    await waitFor(() => expect(writes(calls)).toHaveLength(1));
    expect(writes(calls)[0]!.body).toEqual({ emoji: '🚀' });
    expect(writes(calls)[0]!.headers['If-Match']).toBe('"rev-1"');
  });

  it('makes the page wide or narrow, and keeps that in this browser', async () => {
    const user = userEvent.setup();
    mockDocs();
    show();
    await user.click(await screen.findByRole('button', { name: 'Make page wide' }));
    expect(localStorage.getItem('polder-docs.width')).toBe('wide');
    await user.click(screen.getByRole('button', { name: 'Make page narrow' }));
    expect(localStorage.getItem('polder-docs.width')).toBe('narrow');
  });

  it('offers no changes to someone who can only read', async () => {
    mockDocs({ 'GET /v1/pages/pag_1': found(page()) });
    show(['pages:read', 'spaces:read']);
    await screen.findByRole('heading', { level: 1 });
    expect(screen.queryByRole('link', { name: 'Edit' })).toBeNull();
    expect(screen.queryByRole('button', { name: /Archive|Move/ })).toBeNull();
    expect(screen.queryByRole('link', { name: 'New page' })).toBeNull();
  });
});

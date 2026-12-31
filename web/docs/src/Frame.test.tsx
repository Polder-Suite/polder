import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession } from '@polder/ui/testing';
import { SpaceFrame } from './Frame';
import { DocsMenu } from './Menu';
import { list, mockDocs, PAYMENTS, SESSION } from './testing';

const show = () =>
  render(
    <WithSession session={SESSION}>
      <DocsMenu />
      <SpaceFrame required>{(space) => <h1>{space.name}</h1>}</SpaceFrame>
    </WithSession>,
  );

describe('Workspaces', () => {
  it('offers no new page in an archived workspace', async () => {
    window.history.replaceState(null, '', '/?workspace=old');
    mockDocs({
      'GET /v1/workspaces': list(PAYMENTS, { key: 'old', name: 'Old', archived: true }),
      'GET /v1/tree?workspace=old': { body: { items: [] } },
    });
    show();
    await screen.findByRole('heading', { name: 'Old' });
    await screen.findByRole('link', { name: 'Old (archived)' });
    expect(screen.queryByRole('link', { name: 'New page' })).toBeNull();
  });

  it('remembers the workspace, and moves through the tree with the arrow keys', async () => {
    const user = userEvent.setup();
    const node = (id: string, title: string, children: unknown[] = []) => ({ id, title, kind: 'page', link: `/pages/${id}`, children });
    localStorage.setItem('polder-docs.workspace', 'web');
    mockDocs({
      'GET /v1/workspaces': list(PAYMENTS, { ...PAYMENTS, key: 'web', name: 'Web' }),
      'GET /v1/tree?workspace=web': { body: { items: [node('a', 'Alpha', [node('b', 'Beta')]), node('c', 'Gamma')] } },
    });
    show();
    await screen.findByRole('heading', { name: 'Web' });
    const alpha = await screen.findByRole('link', { name: 'Alpha' });
    alpha.focus();
    await user.keyboard('{ArrowDown}');
    expect(document.activeElement?.textContent).toBe('Beta');
    await user.keyboard('{ArrowLeft}');
    expect(document.activeElement).toBe(alpha);
    await user.keyboard('{ArrowLeft}');
    expect(screen.queryByRole('link', { name: 'Beta' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Pages under Alpha' }).getAttribute('aria-expanded')).toBe('false');
    await user.keyboard('{ArrowRight}{ArrowRight}');
    expect(document.activeElement?.textContent).toBe('Beta');
  });
});

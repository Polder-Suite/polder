import { render, screen } from '@testing-library/react';
import { WithWorkspaces } from '@polder/ui/testing';
import type { ReactNode } from 'react';
import { describe, expect, it } from 'vitest';
import { ProjectFrame } from './Frame';
import { BoardPage } from './pages/BoardPage';
import { ItemPage } from './pages/ItemPage';
import { SettingsPage } from './pages/SettingsPage';
import { board, BOARD, item, list, mockWork, PAY, SESSION } from './testing';

const READ_ONLY = /You can read this, but not change it. An admin of/;
const GENERAL = { key: 'general', name: 'General', archived: false, private: false, can_change: false };

function show(page: ReactNode) {
  mockWork({
    'GET /v1/workspaces': list(GENERAL),
    [BOARD]: { body: board([[item(1)]]) },
    'GET /v1/projects/PAY/board?limit=1': { body: board([]) },
    'GET /v1/items/PAY-1': { body: item(1), headers: { ETag: '"1"' } },
    'GET /v1/items/PAY-1/comments?limit=200': list(),
    'GET /v1/items/PAY-1/history?limit=200': list(),
  });
  render(<WithWorkspaces session={SESSION}>{page}</WithWorkspaces>);
}
const nothingToDo = () => {
  expect(screen.queryByRole('button', { name: /Actions for|Create|Save|Move|Add|Delete|Edit|Comment|New|Make/ })).toBeNull();
  expect(screen.queryByRole('textbox')).toBeNull();
};

describe('Work for someone who can only read', () => {
  it('shows the board without ways to change it', async () => {
    show(<ProjectFrame>{(project) => <BoardPage project={project} />}</ProjectFrame>);
    await screen.findByRole('link', { name: /Item 1/ });
    screen.getByText(READ_ONLY);
    nothingToDo();
  });

  it('shows an item without ways to change it', async () => {
    show(<ItemPage itemKey="PAY-1" />);
    await screen.findByRole('heading', { level: 1, name: 'Item 1' });
    await screen.findByText(READ_ONLY);
    nothingToDo();
  });

  it('shows the settings of a project without saving them', async () => {
    show(<SettingsPage project={PAY} />);
    await screen.findByText(READ_ONLY);
    expect(screen.queryByRole('button', { name: /Save|Add|Remove|Up|Down/ })).toBeNull();
    for (const field of screen.getAllByRole('textbox')) expect(field).toHaveProperty('readOnly', true);
  });
});

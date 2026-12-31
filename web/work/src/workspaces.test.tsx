import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { choose, WithWorkspaces } from '@polder/ui/testing';
import { describe, expect, it } from 'vitest';
import { ProjectFrame } from './Frame';
import { SettingsPage } from './pages/SettingsPage';
import { board, list, mockWork, PAY, SESSION, writes } from './testing';

const workspaces = list(
  { key: 'general', name: 'General', archived: false },
  { key: 'web', name: 'Web', archived: false },
);
const SITE = { ...PAY, key: 'SITE', name: 'Site', workspace: 'web' };

const show = () =>
  render(
    <WithWorkspaces session={SESSION}>
      <ProjectFrame>{(project) => <h1>{project.name}</h1>}</ProjectFrame>
    </WithWorkspaces>,
  );
const chosen = () => localStorage.getItem('polder.workspace.Acme');

describe('Projects in workspaces', () => {
  it('shows one of the chosen workspace', async () => {
    localStorage.setItem('polder.workspace.Acme', 'web');
    mockWork({ 'GET /v1/workspaces': workspaces, 'GET /v1/projects?limit=200': list(PAY, SITE) });
    show();
    await screen.findByRole('heading', { name: 'Site' });
  });

  it('switches to the workspace of a project that was linked to', async () => {
    localStorage.setItem('polder.workspace.Acme', 'general');
    window.history.replaceState(null, '', '/?project=SITE');
    mockWork({ 'GET /v1/workspaces': workspaces, 'GET /v1/projects?limit=200': list(PAY, SITE) });
    show();
    await screen.findByRole('heading', { name: 'Site' });
    await waitFor(() => expect(chosen()).toBe('web'));
  });

  it('makes a new project in the workspace you are in', async () => {
    localStorage.setItem('polder.workspace.Acme', 'web');
    const user = userEvent.setup();
    const calls = mockWork({
      'GET /v1/workspaces': workspaces,
      'GET /v1/projects?limit=200': list(PAY),
      'PUT /v1/projects/WEB': { body: {} },
    });
    show();
    await screen.findByRole('heading', { name: 'This workspace has no projects yet' }).catch(() => {});
    await user.click(await screen.findByRole('button', { name: 'Make a project' }));
    const dialog = within(screen.getByRole('dialog'));
    await user.type(dialog.getByLabelText('Name'), 'Web');
    expect(dialog.queryByRole('combobox')).toBeNull();
    await user.click(dialog.getByRole('button', { name: 'Make project' }));
    await waitFor(() => expect(writes(calls)[0]?.body).toEqual({ name: 'Web', workspace: 'web' }));
  });

  it('moves a project from its settings, with everything else as it was', async () => {
    const user = userEvent.setup();
    const calls = mockWork({
      'GET /v1/workspaces': workspaces,
      'GET /v1/projects/PAY/board?limit=1': { body: board([]) },
      'PUT /v1/projects/PAY': { body: { ...PAY, workspace: 'web', version: 2 } },
    });
    render(
      <WithWorkspaces session={SESSION}>
        <SettingsPage project={PAY} />
      </WithWorkspaces>,
    );
    await user.click(await screen.findByRole('button', { name: 'Move to another workspace' }));
    screen.getByText('Its items and cycles move along.');
    await choose(user, screen.getByRole('combobox', { name: /To which workspace/ }), 'web');
    await user.click(screen.getByRole('button', { name: 'Move' }));
    await waitFor(() => expect(chosen()).toBe('web'));
    expect(writes(calls)[0]!.body).toEqual({ name: PAY.name, workspace: 'web', statuses: PAY.statuses });
  });
});

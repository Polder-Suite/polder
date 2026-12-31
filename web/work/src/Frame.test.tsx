import { render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { WithSession } from '@polder/ui/testing';
import { ProjectFrame } from './Frame';
import { WorkMenu } from './Menu';
import { item, list, mockWork, PAY, SESSION, writes } from './testing';

const show = (permissions = SESSION.permissions, menu = false) =>
  render(
    <WithSession session={{ ...SESSION, permissions }}>
      {menu && <WorkMenu />}
      <ProjectFrame>{(project) => <h1>{project.name}</h1>}</ProjectFrame>
    </WithSession>,
  );

describe('Projects', () => {
  it('starts with making one, with a suggested key that can be changed', async () => {
    const user = userEvent.setup();
    let made = false;
    const calls = mockWork({
      'GET /v1/projects?limit=200': () => (made ? list({ ...PAY, key: 'PMT' }) : list()),
      'PUT /v1/projects/PMT': () => {
        made = true;
        return { body: { ...PAY, key: 'PMT' } };
      },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Make a project' }));
    await user.type(screen.getByLabelText('Name'), 'Payments');
    const key = screen.getByLabelText<HTMLInputElement>('Key');
    expect(key.value).toBe('PAY');
    await user.clear(key);
    await user.type(key, 'pmt');
    await user.click(screen.getByRole('button', { name: 'Make project' }));
    await screen.findByRole('heading', { name: 'Payments' });
    expect(writes(calls)[0]!.body).toEqual({ name: 'Payments' });
    expect(localStorage.getItem('polder-work.project')).toBe('PMT');
  });

  it('remembers the chosen project', async () => {
    const user = userEvent.setup();
    mockWork({ 'GET /v1/projects?limit=200': list(PAY, { ...PAY, key: 'WEB', name: 'Web' }) });
    const view = show(SESSION.permissions, true);
    await screen.findByRole('heading', { name: 'Payments' });
    await user.click(screen.getByRole('link', { name: 'Web' }));
    await screen.findByRole('heading', { name: 'Web' });
    view.unmount();
    window.history.replaceState(null, '', '/');
    show();
    await screen.findByRole('heading', { name: 'Web' });
  });

  it('makes an item from anywhere and shows the warnings kindly', async () => {
    const user = userEvent.setup();
    const calls = mockWork({
      'POST /v1/items': { status: 201, body: { ...item(9), warnings: ['There is no description'] } },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Create' }));
    const dialog = screen.getByRole('dialog', { name: 'Create an item' });
    await user.type(within(dialog).getByLabelText('Title'), 'Check codes');
    await user.click(within(dialog).getByRole('button', { name: 'Create' }));
    await within(dialog).findByText('There is no description');
    expect(within(dialog).queryByRole('alert')).toBeNull();
    expect(writes(calls)[0]!.body).toEqual({
      project: 'PAY', title: 'Check codes', type: 'task', priority: 'medium',
      // On the board of the active cycle it belongs there.
      cycle: 'cyc_24',
    });
  });

  it('offers no new project or item without the permissions', async () => {
    mockWork();
    show(['projects:read', 'items:read']);
    await screen.findByRole('heading', { name: 'Payments' });
    expect(screen.queryByRole('button')).toBeNull();
  });
});

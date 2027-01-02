import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { expect, it, vi } from 'vitest';
import { Row, Rows } from './Rows';

function show(busy = false) {
  const edit = vi.fn();
  const remove = vi.fn();
  render(
    <Rows label="Teams">
      <Row
        title="Orders"
        href="/teams/orders"
        menu={{
          of: 'Orders',
          busy,
          actions: [
            { label: 'Edit', onSelect: edit },
            { label: 'Remove', onSelect: remove, danger: true },
          ],
        }}
      />
      <Row title="Search" menu={{ of: 'Search', actions: [] }} />
    </Rows>,
  );
  return { user: userEvent.setup(), edit, remove, button: screen.getByRole('button', { name: 'Actions for Orders' }) };
}

it('links a row by its title, and has no menu without actions', () => {
  show();
  expect(screen.getByRole('link', { name: 'Orders' }).getAttribute('href')).toBe('/teams/orders');
  expect(screen.queryByRole('link', { name: 'Search' })).toBeNull();
  expect(screen.queryByRole('button', { name: 'Actions for Search' })).toBeNull();
});

it('picks an action with the keyboard and gives the focus back', async () => {
  const { user, edit, remove, button } = show();
  button.focus();
  await user.keyboard('{ArrowDown}');
  expect(document.activeElement).toBe(screen.getByRole('menuitem', { name: 'Edit' }));
  await user.keyboard('{ArrowUp}{Enter}');
  expect(remove).toHaveBeenCalledOnce();
  expect(edit).not.toHaveBeenCalled();
  expect(screen.queryByRole('menu')).toBeNull();
  expect(document.activeElement).toBe(button);
});

it('closes on Escape without doing anything', async () => {
  const { user, edit, remove, button } = show();
  await user.click(button);
  await user.keyboard('{Escape}');
  expect(screen.queryByRole('menu')).toBeNull();
  expect(document.activeElement).toBe(button);
  expect(edit.mock.calls.length + remove.mock.calls.length).toBe(0);
});

it('does not open while an action runs', async () => {
  const { user, button } = show(true);
  await user.click(button);
  expect(screen.queryByRole('menu')).toBeNull();
});

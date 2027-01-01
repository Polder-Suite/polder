import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it } from 'vitest';
import { mockApi, TEST_SESSION, WithSession } from '@polder/ui/testing';
import { PeopleList } from './pages/PeopleList';

const noor = { id: 'per_1', key: 'noor', name: 'Noor Bakker', email: null };
const list = (...items: unknown[]) => ({ body: { items, next_cursor: null } });
const show = (session = TEST_SESSION) =>
  render(
    <WithSession session={session}>
      <PeopleList columns={[]} manage={() => null} dialog={() => null}>
        Everyone in your organisation.
      </PeopleList>
    </WithSession>,
  );

describe('List of people', () => {
  it('adds a person, and does not replace someone with the same key', async () => {
    const user = userEvent.setup();
    let people = [noor];
    const calls = mockApi({
      'GET /v1/people': () => list(...people),
      'PUT /v1/people/eva-smit': () => {
        people = [noor, { id: 'per_2', key: 'eva-smit', name: 'Eva Smit', email: null }];
        return { body: people[1] };
      },
    });
    show();
    await screen.findByRole('rowheader', { name: 'Noor Bakker' });
    await user.click(screen.getByRole('button', { name: 'Add person' }));
    await user.type(screen.getByLabelText('Name'), 'Noor');
    screen.getByText('Someone already has this key. Choose another one.');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(calls.filter((call) => call.method === 'PUT')).toHaveLength(0);

    await user.clear(screen.getByLabelText('Name'));
    await user.type(screen.getByLabelText('Name'), 'Eva Smit');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    await screen.findByRole('rowheader', { name: 'Eva Smit' });
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(calls.find((call) => call.method === 'PUT')!.body).toEqual({ name: 'Eva Smit', email: null });
  });

  it('edits a person and keeps the dialog open when saving fails', async () => {
    const user = userEvent.setup();
    const calls = mockApi({
      'GET /v1/people': list(noor),
      'PUT /v1/people/noor': { status: 400, body: { title: 'The name is empty', fix: 'Send a name' } },
    });
    show();
    await user.click(await screen.findByRole('button', { name: 'Edit Noor Bakker' }));
    expect(screen.getByLabelText<HTMLInputElement>('Key').readOnly).toBe(true);
    await user.type(screen.getByLabelText('Email (optional)'), 'noor@example.com');
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect((await screen.findByRole('alert')).textContent).toContain('The name is empty');
    screen.getByRole('dialog');
    expect(calls.at(-1)!.body).toEqual({ name: 'Noor Bakker', email: 'noor@example.com' });
  });

  it('shows the error when the list cannot be loaded', async () => {
    mockApi({ 'GET /v1/people': { status: 403, body: { title: 'No permission', fix: 'Ask for it' } } });
    show();
    expect((await screen.findByRole('alert')).textContent).toContain('No permission');
  });

  it('has no buttons to change people without the permission', async () => {
    mockApi({ 'GET /v1/people': list(noor) });
    show({ ...TEST_SESSION, permissions: ['people:read'] });
    await screen.findByRole('rowheader', { name: 'Noor Bakker' });
    expect(screen.queryByRole('button')).toBeNull();
  });
});

describe('Someone who deleted their account', () => {
  it('is listed, without anything to do with them', async () => {
    const gone = { id: 'per_2', key: 'deleted-person', name: 'Deleted person', email: null, deleted: true };
    mockApi({ 'GET /v1/people': list(noor, gone) });
    show();
    await screen.findByRole('rowheader', { name: 'Deleted person' });
    screen.getByRole('button', { name: 'Edit Noor Bakker' });
    expect(screen.queryByRole('button', { name: 'Edit Deleted person' })).toBeNull();
  });
});
